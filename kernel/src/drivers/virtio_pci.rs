#![no_std]

use super::virtio::{VirtioFeatures, VirtioTransportState};

pub const PCI_VENDOR_ANY: u16 = 0xffff;
pub const PCI_DEVICE_ANY: u16 = 0xffff;
pub const VIRTIO_VENDOR_ID: u16 = 0x1af4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PciId {
    pub vendor: u16,
    pub device: u16,
    pub class: u8,
    pub subclass: u8,
    pub prog_if: u8,
}

impl PciId {
    pub const fn matches(self, vendor: u16, device: u16) -> bool {
        (vendor == PCI_VENDOR_ANY || self.vendor == vendor)
            && (device == PCI_DEVICE_ANY || self.device == device)
    }

    pub const fn is_virtio(self) -> bool {
        self.vendor == VIRTIO_VENDOR_ID
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bar {
    pub base: u64,
    pub size: u64,
    pub is_io: bool,
    pub prefetchable: bool,
}

impl Bar {
    /// Validate a resolved config-region window. A region is a
    /// sub-window of a BAR at a capability-supplied offset, so its
    /// length need not be a power of two and its base need not be
    /// aligned to its length (the BAR itself, checked during
    /// resolution, is the power-of-two-aligned object). What must
    /// hold here: a real, non-empty window that does not wrap.
    pub fn validate(self) -> Result<(), PciError> {
        if self.base == 0 || self.size == 0 {
            return Err(PciError::InvalidBar);
        }
        if self.is_io && self.base > u32::MAX as u64 {
            return Err(PciError::InvalidBar);
        }
        self.end()?;
        Ok(())
    }

    pub fn end(self) -> Result<u64, PciError> {
        self.base
            .checked_add(self.size)
            .ok_or(PciError::AddressOverflow)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PciError {
    InvalidBar,
    AddressOverflow,
    InvalidConfigOffset,
    NotVirtio,
    MissingCommonCapability,
    MissingNotifyCapability,
    /// The PCI capability list is malformed: bad/cyclic/overlapping
    /// pointers, truncated vendor capability, or an out-of-range
    /// BAR/offset/length inside a VirtIO capability.
    InvalidCapabilityList,
    /// Two capabilities claim the same VirtIO config type (or the
    /// same standard PCI capability ID), so which one is
    /// authoritative is ambiguous.
    DuplicateCapability,
    UnsupportedTransport,
    InvalidQueueCount,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioPciCapabilities {
    pub common_cfg: Bar,
    pub notify_cfg: Bar,
    pub device_cfg: Option<Bar>,
    pub isr_cfg: Option<Bar>,
    /// Per-queue notify offset multiplier from the notify capability.
    pub notify_off_multiplier: u32,
    pub is_modern: bool,
}

impl VirtioPciCapabilities {
    pub fn validate(self) -> Result<(), PciError> {
        if !self.is_modern {
            return Err(PciError::UnsupportedTransport);
        }
        self.common_cfg.validate()?;
        self.notify_cfg.validate()?;
        if let Some(cfg) = self.device_cfg {
            // Device-specific config is optional, but when present it must be a
            // real MMIO/IO window just like the mandatory capabilities.
            cfg.validate()?;
        }
        if let Some(cfg) = self.isr_cfg {
            cfg.validate()?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioPciTransport {
    pub id: PciId,
    pub caps: VirtioPciCapabilities,
    pub transport: VirtioTransportState,
    queue_limit: u16,
}

impl VirtioPciTransport {
    pub fn new(
        id: PciId,
        caps: VirtioPciCapabilities,
        device_features: VirtioFeatures,
        queue_limit: u16,
    ) -> Result<Self, PciError> {
        if !id.is_virtio() {
            return Err(PciError::NotVirtio);
        }
        caps.validate()?;
        if queue_limit == 0 {
            return Err(PciError::InvalidQueueCount);
        }
        Ok(Self {
            id,
            caps,
            transport: VirtioTransportState::new(device_features),
            queue_limit,
        })
    }

    pub const fn queue_limit(&self) -> u16 {
        self.queue_limit
    }

    pub fn negotiate(
        &mut self,
        driver_features: VirtioFeatures,
    ) -> Result<VirtioFeatures, PciError> {
        self.transport
            .acknowledge()
            .map_err(|_| PciError::UnsupportedTransport)?;
        self.transport
            .set_driver()
            .map_err(|_| PciError::UnsupportedTransport)?;
        self.transport
            .negotiate(driver_features)
            .map_err(|_| PciError::UnsupportedTransport)
    }

    pub fn configure_queue_count(&mut self, count: u16) -> Result<(), PciError> {
        if count == 0 || count > self.queue_limit {
            return Err(PciError::InvalidQueueCount);
        }
        self.transport
            .configure_queues(count)
            .map_err(|_| PciError::InvalidQueueCount)
    }

    pub fn ready(&mut self) -> Result<(), PciError> {
        self.transport
            .driver_ok()
            .map_err(|_| PciError::UnsupportedTransport)
    }
}

/// PCI vendor-specific capability ID; VirtIO modern config structures
/// are advertised through these.
pub const PCI_CAP_ID_VENDOR: u8 = 0x09;
/// Standard PCI capability IDs a VirtIO function may also carry.
/// Their structures have known extents, so a later capability
/// pointer landing inside one is an overlapping interpretation,
/// exactly as for a VirtIO vendor capability.
const PCI_CAP_ID_PM: u8 = 0x01;
const PCI_CAP_ID_MSI: u8 = 0x05;
const PCI_CAP_ID_PCIE: u8 = 0x10;
const PCI_CAP_ID_MSIX: u8 = 0x11;

/// Minimum extent of a standard capability whose layout is known,
/// or `None` when this driver cannot size it (it is then skipped
/// after pointer/duplicate validation only). Lengths are
/// conservative lower bounds, never larger than the real structure:
/// PM is 8 bytes, MSI-X is 12, a PCIe capability always carries at
/// least its capability register and device-capabilities dword, and
/// MSI grows with its 64-bit-address and per-vector-masking bits in
/// the message-control register.
fn standard_cap_min_len(cap_id: u8, config: &[u8], at: usize) -> Option<usize> {
    match cap_id {
        PCI_CAP_ID_PM => Some(8),
        PCI_CAP_ID_MSI => {
            // Caller guarantees at + 4 <= 256 (dword-aligned pointer
            // inside the snapshot), so message control is readable.
            let control = read_u16le(config, at + 2);
            let mut len = 12;
            if control & (1 << 7) != 0 {
                len += 4; // 64-bit message address
            }
            if control & (1 << 8) != 0 {
                len += 8; // mask + pending dwords
            }
            Some(len)
        }
        PCI_CAP_ID_PCIE => Some(8),
        PCI_CAP_ID_MSIX => Some(12),
        _ => None,
    }
}
/// VirtIO capability `cfg_type` values (virtio spec, PCI transport).
pub const VIRTIO_PCI_CAP_COMMON_CFG: u8 = 1;
pub const VIRTIO_PCI_CAP_NOTIFY_CFG: u8 = 2;
pub const VIRTIO_PCI_CAP_ISR_CFG: u8 = 3;
pub const VIRTIO_PCI_CAP_DEVICE_CFG: u8 = 4;
pub const VIRTIO_PCI_CAP_PCI_CFG: u8 = 5;
/// Bounded capability-list walk: a 256-byte config space cannot hold
/// more distinct dword-aligned capabilities than this.
pub const MAX_PCI_CAPABILITIES: usize = 48;
/// Size of `virtio_pci_common_cfg`; a shorter common region cannot
/// contain the queue fields the driver must program.
pub const VIRTIO_COMMON_CFG_MIN_LEN: u32 = 56;

/// One validated VirtIO config region inside a BAR. This is a location
/// only: no BAR base has been resolved and no MMIO is touched here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioCapRegion {
    pub bar: u8,
    pub offset: u32,
    pub length: u32,
}

impl VirtioCapRegion {
    pub const fn end(self) -> Option<u32> {
        self.offset.checked_add(self.length)
    }
}

/// The notify region plus its per-queue offset multiplier.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioNotifyRegion {
    pub region: VirtioCapRegion,
    pub notify_off_multiplier: u32,
}

/// VirtIO config regions discovered from the PCI capability list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioPciCapRegions {
    pub common: VirtioCapRegion,
    pub notify: VirtioNotifyRegion,
    pub isr: Option<VirtioCapRegion>,
    pub device: Option<VirtioCapRegion>,
}

impl VirtioPciCapRegions {
    /// BAR offset of the 2-byte queue-notify write for a queue whose
    /// `queue_notify_off` (from the common config) is given:
    /// `notify.offset + queue_notify_off * notify_off_multiplier`.
    /// Fail-closed: the multiplication/addition are checked, the
    /// result must be 2-byte aligned, and the whole 2-byte write must
    /// lie inside the notify region the capability advertised. A
    /// hostile device can otherwise steer the notify write outside
    /// its BAR window (or wrap it back into another config region)
    /// via a huge multiplier or queue_notify_off. A multiplier of 0
    /// is the spec's shared-notify-address case and is accepted when
    /// the base offset itself fits.
    pub fn notify_write_offset(&self, queue_notify_off: u16) -> Result<u32, PciError> {
        let scaled = (queue_notify_off as u32)
            .checked_mul(self.notify.notify_off_multiplier)
            .ok_or(PciError::InvalidCapabilityList)?;
        let at = self
            .notify
            .region
            .offset
            .checked_add(scaled)
            .ok_or(PciError::InvalidCapabilityList)?;
        let end = self
            .notify
            .region
            .end()
            .ok_or(PciError::InvalidCapabilityList)?;
        if !at.is_multiple_of(2) || at.checked_add(2).is_none_or(|write_end| write_end > end) {
            return Err(PciError::InvalidCapabilityList);
        }
        Ok(at)
    }
}

fn read_u16le(config: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([config[offset], config[offset + 1]])
}

fn read_u32le(config: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        config[offset],
        config[offset + 1],
        config[offset + 2],
        config[offset + 3],
    ])
}

fn validate_region(
    bar: u8,
    offset: u32,
    length: u32,
    min_length: u32,
    alignment: u32,
) -> Result<VirtioCapRegion, PciError> {
    // Header type 0 has exactly BAR0..BAR5; anything else names a
    // register that is not a BAR at all.
    if bar > 5 || length < min_length || !offset.is_multiple_of(alignment) {
        return Err(PciError::InvalidCapabilityList);
    }
    let region = VirtioCapRegion {
        bar,
        offset,
        length,
    };
    if region.end().is_none() {
        return Err(PciError::InvalidCapabilityList);
    }
    Ok(region)
}

/// Parse and harden the VirtIO PCI capability list from a 256-byte
/// config-space snapshot (the caller owns config reads; this performs
/// no I/O). Fail-closed on every structural defect a hostile or broken
/// device could present:
///
/// * status register must advertise a capability list, header type 0;
/// * every capability pointer is dword-aligned, at/after 0x40 (never
///   into the standard header), inside the snapshot, never revisited
///   (cycles) and never inside an earlier VirtIO capability;
/// * the walk is bounded by MAX_PCI_CAPABILITIES;
/// * each VirtIO vendor capability is at least the 16-byte base
///   structure (20 for notify, which carries the multiplier) and lies
///   wholly inside the snapshot;
/// * BAR index, region alignment, minimum length and offset+length
///   overflow are checked per config type;
/// * duplicate common/notify/ISR/device capabilities are rejected
///   rather than letting a later one silently win;
/// * regions sharing a BAR must not overlap each other;
/// * standard (non-vendor) capabilities are not trusted blindly
///   either: the reserved null ID (0) is rejected, each standard ID
///   may appear at most once, and where the structure extent is
///   known (PM/MSI/PCIe/MSI-X) it must fit the snapshot and no
///   capability pointer may land inside it — otherwise payload
///   bytes of e.g. an MSI-X capability could be reinterpreted as a
///   fabricated VirtIO capability.
///
/// Unknown capability IDs and future VirtIO `cfg_type`s are skipped
/// (after the same pointer validation), so newer devices still parse.
/// The PCI_CFG access capability (type 5) is recognized, validated
/// (duplicate/truncated/bad-BAR rejected) but not returned: this
/// driver does not use config-space BAR access.
pub fn parse_virtio_pci_capabilities(config: &[u8]) -> Result<VirtioPciCapRegions, PciError> {
    if config.len() < 256 {
        return Err(PciError::InvalidCapabilityList);
    }
    if read_u16le(config, 0x00) != VIRTIO_VENDOR_ID {
        return Err(PciError::NotVirtio);
    }
    // Header type (0x0e, low 7 bits) must be general device, and the
    // status register (0x06) capabilities-list bit must be set before
    // the pointer at 0x34 means anything.
    if config[0x0e] & 0x7f != 0 || read_u16le(config, 0x06) & (1 << 4) == 0 {
        return Err(PciError::InvalidCapabilityList);
    }

    let mut common = None;
    let mut notify = None;
    let mut isr = None;
    let mut device = None;
    let mut pci_cfg_seen = false;
    let mut visited = [0u8; MAX_PCI_CAPABILITIES];
    let mut visited_count = 0usize;
    // Byte ranges of capabilities with a known extent (VirtIO
    // vendor caps and sized standard caps), to reject a later
    // pointer landing inside one (overlapping interpretations).
    let mut cap_ranges = [(0u16, 0u16); MAX_PCI_CAPABILITIES];
    let mut cap_range_count = 0usize;
    // Standard capability IDs seen; unlike vendor-specific caps,
    // each may appear at most once per function.
    let mut standard_ids = [0u8; MAX_PCI_CAPABILITIES];
    let mut standard_id_count = 0usize;

    let mut pointer = config[0x34];
    while pointer != 0 {
        // Low two bits are reserved; capabilities live after the
        // 64-byte standard header and need at least id+next bytes.
        if pointer & 0x03 != 0 || pointer < 0x40 {
            return Err(PciError::InvalidCapabilityList);
        }
        let at = pointer as usize;
        if at + 2 > 256 || visited_count >= MAX_PCI_CAPABILITIES {
            return Err(PciError::InvalidCapabilityList);
        }
        if visited[..visited_count].contains(&pointer) {
            return Err(PciError::InvalidCapabilityList);
        }
        if cap_ranges[..cap_range_count]
            .iter()
            .any(|&(start, end)| (at as u16) >= start && (at as u16) < end)
        {
            return Err(PciError::InvalidCapabilityList);
        }
        visited[visited_count] = pointer;
        visited_count += 1;

        let cap_id = config[at];
        let next = config[at + 1];
        // Capability ID 0 is reserved (null): a pointer into zeroed
        // config space is a malformed list, not a terminator.
        if cap_id == 0 {
            return Err(PciError::InvalidCapabilityList);
        }
        if cap_id == PCI_CAP_ID_VENDOR {
            // virtio_pci_cap: id, next, cap_len, cfg_type, bar,
            // padding[3], offset le32, length le32 = 16 bytes.
            if at + 16 > 256 {
                return Err(PciError::InvalidCapabilityList);
            }
            let cap_len = config[at + 2] as usize;
            let cfg_type = config[at + 3];
            if cap_len < 16 || at + cap_len > 256 {
                return Err(PciError::InvalidCapabilityList);
            }
            if cfg_type == 0 {
                return Err(PciError::InvalidCapabilityList);
            }
            // The claimed extent must not swallow an earlier
            // capability start either.
            if visited[..visited_count - 1]
                .iter()
                .any(|&seen| (seen as usize) > at && (seen as usize) < at + cap_len)
            {
                return Err(PciError::InvalidCapabilityList);
            }
            cap_ranges[cap_range_count] = (at as u16, (at + cap_len) as u16);
            cap_range_count += 1;

            let bar = config[at + 4];
            let offset = read_u32le(config, at + 8);
            let length = read_u32le(config, at + 12);
            match cfg_type {
                VIRTIO_PCI_CAP_COMMON_CFG => {
                    if common.is_some() {
                        return Err(PciError::DuplicateCapability);
                    }
                    common = Some(validate_region(
                        bar,
                        offset,
                        length,
                        VIRTIO_COMMON_CFG_MIN_LEN,
                        4,
                    )?);
                }
                VIRTIO_PCI_CAP_NOTIFY_CFG => {
                    if notify.is_some() {
                        return Err(PciError::DuplicateCapability);
                    }
                    // Notify capability appends notify_off_multiplier.
                    if cap_len < 20 {
                        return Err(PciError::InvalidCapabilityList);
                    }
                    let region = validate_region(bar, offset, length, 2, 2)?;
                    notify = Some(VirtioNotifyRegion {
                        region,
                        notify_off_multiplier: read_u32le(config, at + 16),
                    });
                }
                VIRTIO_PCI_CAP_ISR_CFG => {
                    if isr.is_some() {
                        return Err(PciError::DuplicateCapability);
                    }
                    isr = Some(validate_region(bar, offset, length, 1, 1)?);
                }
                VIRTIO_PCI_CAP_DEVICE_CFG => {
                    if device.is_some() {
                        return Err(PciError::DuplicateCapability);
                    }
                    device = Some(validate_region(bar, offset, length, 1, 1)?);
                }
                VIRTIO_PCI_CAP_PCI_CFG => {
                    // Recognized but not used (no config-space BAR
                    // access). Still fail closed on a duplicate or a
                    // malformed one: virtio_pci_cfg_cap appends the
                    // 4-byte pci_cfg_data window, so cap_len < 20 is
                    // truncated, and its BAR/offset/length must name
                    // a real BAR window like every other capability.
                    // Not overlap-checked against the returned
                    // regions: PCI_CFG legitimately aliases BAR space.
                    if pci_cfg_seen {
                        return Err(PciError::DuplicateCapability);
                    }
                    pci_cfg_seen = true;
                    if cap_len < 20 {
                        return Err(PciError::InvalidCapabilityList);
                    }
                    validate_region(bar, offset, length, 1, 1)?;
                }
                // Future cfg_types: structurally validated above,
                // not used by this driver.
                _ => {}
            }
        } else {
            // Standard capability: skipped, but not blindly. A
            // second capability with the same ID is ambiguous, and
            // a known-size structure must fit the snapshot without
            // swallowing an earlier capability start; recording its
            // range also stops a later pointer landing inside it
            // and reinterpreting its payload as another capability.
            if standard_ids[..standard_id_count].contains(&cap_id) {
                return Err(PciError::DuplicateCapability);
            }
            standard_ids[standard_id_count] = cap_id;
            standard_id_count += 1;
            if let Some(cap_len) = standard_cap_min_len(cap_id, config, at) {
                if at + cap_len > 256
                    || visited[..visited_count - 1]
                        .iter()
                        .any(|&seen| (seen as usize) > at && (seen as usize) < at + cap_len)
                {
                    return Err(PciError::InvalidCapabilityList);
                }
                cap_ranges[cap_range_count] = (at as u16, (at + cap_len) as u16);
                cap_range_count += 1;
            }
        }
        pointer = next;
    }

    let common = common.ok_or(PciError::MissingCommonCapability)?;
    let notify = notify.ok_or(PciError::MissingNotifyCapability)?;

    // Regions in the same BAR must be disjoint; overlapping common /
    // notify / device windows would let queue programming corrupt
    // another config structure.
    let regions = [Some(common), Some(notify.region), isr, device];
    for (index, first) in regions.iter().enumerate() {
        for second in &regions[index + 1..] {
            if let (Some(first), Some(second)) = (first, second)
                && first.bar == second.bar
                && first.offset < second.end().unwrap_or(u32::MAX)
                && second.offset < first.end().unwrap_or(u32::MAX)
            {
                return Err(PciError::InvalidCapabilityList);
            }
        }
    }

    Ok(VirtioPciCapRegions {
        common,
        notify,
        isr,
        device,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn virtio_id() -> PciId {
        PciId {
            vendor: VIRTIO_VENDOR_ID,
            device: 0x1041,
            class: 0x02,
            subclass: 0,
            prog_if: 0,
        }
    }

    const fn caps() -> VirtioPciCapabilities {
        VirtioPciCapabilities {
            common_cfg: Bar {
                base: 0x1000,
                size: 0x1000,
                is_io: false,
                prefetchable: false,
            },
            notify_cfg: Bar {
                base: 0x2000,
                size: 0x1000,
                is_io: false,
                prefetchable: false,
            },
            device_cfg: None,
            isr_cfg: None,
            notify_off_multiplier: 4,
            is_modern: true,
        }
    }

    #[test]
    fn rejects_non_virtio_device() {
        let id = PciId {
            vendor: 0x1234,
            ..virtio_id()
        };
        assert_eq!(
            VirtioPciTransport::new(id, caps(), VirtioFeatures::VERSION_1, 8),
            Err(PciError::NotVirtio)
        );
    }

    #[test]
    fn validates_bar_alignment_and_overflow() {
        assert!(
            Bar {
                base: 0x1000,
                size: 0x1000,
                is_io: false,
                prefetchable: false
            }
            .validate()
            .is_ok()
        );
        // A resolved region window: non-power-of-two length at a
        // capability offset inside its BAR is valid.
        assert!(
            Bar {
                base: 0x3040,
                size: 56,
                is_io: false,
                prefetchable: false
            }
            .validate()
            .is_ok()
        );
        // Zero base / zero size are never real windows.
        for bar in [
            Bar {
                base: 0,
                size: 0x1000,
                is_io: false,
                prefetchable: false,
            },
            Bar {
                base: 0x1000,
                size: 0,
                is_io: false,
                prefetchable: false,
            },
        ] {
            assert_eq!(bar.validate(), Err(PciError::InvalidBar));
        }
        assert_eq!(
            Bar {
                base: u64::MAX - 3,
                size: 8,
                is_io: false,
                prefetchable: false
            }
            .end(),
            Err(PciError::AddressOverflow)
        );
    }

    #[test]
    fn modern_virtio_reaches_driver_ready() {
        let mut t = VirtioPciTransport::new(
            virtio_id(),
            caps(),
            VirtioFeatures::VERSION_1 | VirtioFeatures::RING_INDIRECT_DESC,
            8,
        )
        .unwrap();
        let negotiated = t
            .negotiate(VirtioFeatures::VERSION_1 | VirtioFeatures::RING_INDIRECT_DESC)
            .unwrap();
        assert!(negotiated.contains(VirtioFeatures::VERSION_1));
        t.configure_queue_count(2).unwrap();
        t.ready().unwrap();
    }

    #[test]
    fn queue_limit_is_hard_bounded() {
        let mut t =
            VirtioPciTransport::new(virtio_id(), caps(), VirtioFeatures::VERSION_1, 4).unwrap();
        t.negotiate(VirtioFeatures::VERSION_1).unwrap();
        assert_eq!(t.configure_queue_count(5), Err(PciError::InvalidQueueCount));
    }

    // --- Capability-list parser fixtures ---

    fn put_virtio_cap(
        config: &mut [u8; 256],
        at: usize,
        next: u8,
        cap_len: u8,
        cfg_type: u8,
        bar: u8,
        offset: u32,
        length: u32,
    ) {
        config[at] = PCI_CAP_ID_VENDOR;
        config[at + 1] = next;
        config[at + 2] = cap_len;
        config[at + 3] = cfg_type;
        config[at + 4] = bar;
        config[at + 8..at + 12].copy_from_slice(&offset.to_le_bytes());
        config[at + 12..at + 16].copy_from_slice(&length.to_le_bytes());
    }

    /// Common @0x40 -> notify @0x50 -> device @0x64 -> ISR @0x74.
    fn valid_config() -> [u8; 256] {
        let mut config = [0u8; 256];
        config[0x00..0x02].copy_from_slice(&VIRTIO_VENDOR_ID.to_le_bytes());
        config[0x02..0x04].copy_from_slice(&0x1041u16.to_le_bytes());
        config[0x06..0x08].copy_from_slice(&(1u16 << 4).to_le_bytes());
        config[0x34] = 0x40;
        put_virtio_cap(
            &mut config,
            0x40,
            0x50,
            16,
            VIRTIO_PCI_CAP_COMMON_CFG,
            0,
            0,
            56,
        );
        put_virtio_cap(
            &mut config,
            0x50,
            0x64,
            20,
            VIRTIO_PCI_CAP_NOTIFY_CFG,
            0,
            0x1000,
            0x100,
        );
        config[0x50 + 16..0x50 + 20].copy_from_slice(&4u32.to_le_bytes());
        put_virtio_cap(
            &mut config,
            0x64,
            0x74,
            16,
            VIRTIO_PCI_CAP_DEVICE_CFG,
            0,
            0x2000,
            0x40,
        );
        put_virtio_cap(
            &mut config,
            0x74,
            0,
            16,
            VIRTIO_PCI_CAP_ISR_CFG,
            0,
            0x3000,
            1,
        );
        config
    }

    #[test]
    fn parses_valid_capability_list() {
        let regions = parse_virtio_pci_capabilities(&valid_config()).unwrap();
        assert_eq!(
            regions.common,
            VirtioCapRegion {
                bar: 0,
                offset: 0,
                length: 56
            }
        );
        assert_eq!(regions.notify.region.offset, 0x1000);
        assert_eq!(regions.notify.notify_off_multiplier, 4);
        assert_eq!(regions.device.unwrap().offset, 0x2000);
        assert_eq!(regions.isr.unwrap().length, 1);
    }

    #[test]
    fn skips_unknown_capabilities_and_future_cfg_types() {
        let mut config = valid_config();
        // Prepend an MSI-X cap (0x11, 12 bytes at 0x84) and a future
        // virtio cfg_type after it.
        config[0x34] = 0x84;
        config[0x84] = 0x11;
        config[0x85] = 0x90;
        put_virtio_cap(&mut config, 0x90, 0x40, 16, 0x7f, 0, 0, 16);
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
    }

    #[test]
    fn rejects_cyclic_misaligned_and_header_pointers() {
        // Cycle: ISR points back to common.
        let mut config = valid_config();
        config[0x74 + 1] = 0x40;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Misaligned first pointer and pointer into the standard header.
        for pointer in [0x42u8, 0x10, 0x3c] {
            let mut config = valid_config();
            config[0x34] = pointer;
            assert_eq!(
                parse_virtio_pci_capabilities(&config),
                Err(PciError::InvalidCapabilityList),
                "pointer {pointer:#x}"
            );
        }
        // Next pointer landing inside the common capability.
        let mut config = valid_config();
        config[0x40 + 1] = 0x44;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
    }

    #[test]
    fn rejects_truncated_and_undersized_vendor_capabilities() {
        // cap_len claims past the end of config space.
        let mut config = valid_config();
        config[0x74 + 2] = 0xff;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // cap_len below the 16-byte base structure.
        let mut config = valid_config();
        config[0x40 + 2] = 12;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Notify without room for the multiplier.
        let mut config = valid_config();
        config[0x50 + 2] = 16;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Short snapshot.
        assert_eq!(
            parse_virtio_pci_capabilities(&valid_config()[..128]),
            Err(PciError::InvalidCapabilityList)
        );
    }

    #[test]
    fn rejects_duplicate_and_missing_capabilities() {
        // Device cap becomes a second common cap.
        let mut config = valid_config();
        config[0x64 + 3] = VIRTIO_PCI_CAP_COMMON_CFG;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::DuplicateCapability)
        );
        // No capabilities advertised in status.
        let mut config = valid_config();
        config[0x06] = 0;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Empty list: common is missing first.
        let mut config = valid_config();
        config[0x34] = 0;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::MissingCommonCapability)
        );
        // Common only: notify missing.
        let mut config = valid_config();
        config[0x40 + 1] = 0;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::MissingNotifyCapability)
        );
        // Non-virtio vendor.
        let mut config = valid_config();
        config[0x00..0x02].copy_from_slice(&0x1234u16.to_le_bytes());
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::NotVirtio)
        );
    }

    #[test]
    fn rejects_bad_bar_alignment_length_and_overflow() {
        // BAR index beyond BAR5.
        let mut config = valid_config();
        config[0x40 + 4] = 6;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Common region shorter than virtio_pci_common_cfg.
        let mut config = valid_config();
        config[0x40 + 12..0x40 + 16].copy_from_slice(&32u32.to_le_bytes());
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Unaligned common offset.
        let mut config = valid_config();
        config[0x40 + 8..0x40 + 12].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Offset + length wraps u32.
        let mut config = valid_config();
        config[0x64 + 8..0x64 + 12].copy_from_slice(&(u32::MAX - 3).to_le_bytes());
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // cfg_type 0 is reserved, not a future extension.
        let mut config = valid_config();
        config[0x64 + 3] = 0;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
    }

    #[test]
    fn rejects_overlapping_regions_in_same_bar() {
        // Notify moved inside the common region (same BAR).
        let mut config = valid_config();
        config[0x50 + 8..0x50 + 12].copy_from_slice(&16u32.to_le_bytes());
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Same offsets in a different BAR are a different window.
        let mut config = valid_config();
        config[0x50 + 4] = 2;
        config[0x50 + 8..0x50 + 12].copy_from_slice(&16u32.to_le_bytes());
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
    }
    #[test]
    fn notify_write_offset_is_checked_against_region() {
        // Valid fixture: notify at BAR0+0x1000, length 0x100,
        // multiplier 4.
        let regions = parse_virtio_pci_capabilities(&valid_config()).unwrap();
        assert_eq!(regions.notify_write_offset(0), Ok(0x1000));
        assert_eq!(regions.notify_write_offset(3), Ok(0x100c));
        // Last in-region write: 0x1000 + 62*4 = 0x10f8, +2 <= 0x1100.
        assert_eq!(regions.notify_write_offset(62), Ok(0x10f8));
        // One queue further lands past the advertised region end.
        assert_eq!(
            regions.notify_write_offset(64),
            Err(PciError::InvalidCapabilityList)
        );

        // Huge multiplier: multiplication overflow is rejected, not
        // wrapped into another window.
        let mut config = valid_config();
        config[0x50 + 16..0x50 + 20].copy_from_slice(&u32::MAX.to_le_bytes());
        let regions = parse_virtio_pci_capabilities(&config).unwrap();
        assert_eq!(
            regions.notify_write_offset(2),
            Err(PciError::InvalidCapabilityList)
        );
        assert_eq!(regions.notify_write_offset(0), Ok(0x1000));

        // Odd multiplier can produce an unaligned 2-byte write.
        let mut config = valid_config();
        config[0x50 + 16..0x50 + 20].copy_from_slice(&3u32.to_le_bytes());
        let regions = parse_virtio_pci_capabilities(&config).unwrap();
        assert_eq!(
            regions.notify_write_offset(1),
            Err(PciError::InvalidCapabilityList)
        );
        assert_eq!(regions.notify_write_offset(2), Ok(0x1006));

        // Multiplier 0 = shared notify address; base must still fit.
        let mut config = valid_config();
        config[0x50 + 16..0x50 + 20].copy_from_slice(&0u32.to_le_bytes());
        let regions = parse_virtio_pci_capabilities(&config).unwrap();
        assert_eq!(regions.notify_write_offset(9), Ok(0x1000));
    }

    #[test]
    fn rejects_duplicate_or_malformed_pci_cfg_capability() {
        // One well-formed PCI_CFG cap appended after ISR parses.
        let mut config = valid_config();
        config[0x74 + 1] = 0x84;
        put_virtio_cap(
            &mut config,
            0x84,
            0,
            20,
            VIRTIO_PCI_CAP_PCI_CFG,
            0,
            0,
            0x100,
        );
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        // A second PCI_CFG cap is a duplicate, not last-one-wins.
        config[0x84 + 1] = 0x98;
        put_virtio_cap(
            &mut config,
            0x98,
            0,
            20,
            VIRTIO_PCI_CAP_PCI_CFG,
            0,
            0,
            0x100,
        );
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::DuplicateCapability)
        );
        // Truncated PCI_CFG (no pci_cfg_data window) is rejected.
        let mut config = valid_config();
        config[0x74 + 1] = 0x84;
        put_virtio_cap(
            &mut config,
            0x84,
            0,
            16,
            VIRTIO_PCI_CAP_PCI_CFG,
            0,
            0,
            0x100,
        );
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // PCI_CFG naming a non-BAR register is rejected.
        let mut config = valid_config();
        config[0x74 + 1] = 0x84;
        put_virtio_cap(
            &mut config,
            0x84,
            0,
            20,
            VIRTIO_PCI_CAP_PCI_CFG,
            6,
            0,
            0x100,
        );
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
    }

    #[test]
    fn rejects_overlapping_duplicate_and_null_standard_capabilities() {
        // Next pointer landing inside a prepended MSI-X structure
        // (12 bytes at 0x84): its payload must not be reinterpreted
        // as the common capability.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_MSIX;
        config[0x85] = 0x88;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Same for an 8-byte PM capability at 0x84 pointing to 0x88.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_PM;
        config[0x85] = 0x88;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // A standard capability whose extent swallows an earlier
        // capability start (future virtio cap at 0x90, MSI-X at
        // 0x88 claiming through 0x94).
        let mut config = valid_config();
        config[0x34] = 0x90;
        put_virtio_cap(&mut config, 0x90, 0x88, 16, 0x7f, 0, 0, 16);
        config[0x88] = PCI_CAP_ID_MSIX;
        config[0x89] = 0x40;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Truncated MSI-X at the end of config space.
        let mut config = valid_config();
        config[0x74 + 1] = 0xf8;
        config[0xf8] = PCI_CAP_ID_MSIX;
        config[0xf9] = 0;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Two MSI-X capabilities are ambiguous, not first-one-wins.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_MSIX;
        config[0x85] = 0x90;
        config[0x90] = PCI_CAP_ID_MSIX;
        config[0x91] = 0x40;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::DuplicateCapability)
        );
        // Reserved null capability ID (pointer into zeroed space).
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = 0;
        config[0x85] = 0x40;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
    }

    #[test]
    fn msi_capability_extent_follows_message_control() {
        // 64-bit + per-vector masking: MSI structure is 24 bytes,
        // so a next pointer 16 bytes in is still inside it.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_MSI;
        config[0x85] = 0x94;
        config[0x86..0x88].copy_from_slice(&((1u16 << 7) | (1u16 << 8)).to_le_bytes());
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Pointing just past the 24-byte structure parses.
        config[0x85] = 0x9c;
        put_virtio_cap(&mut config, 0x9c, 0x40, 16, 0x7f, 0, 0, 16);
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        // Plain 32-bit MSI without masking is 12 bytes: next at
        // 0x90 is already past it.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_MSI;
        config[0x85] = 0x90;
        put_virtio_cap(&mut config, 0x90, 0x40, 16, 0x7f, 0, 0, 16);
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
    }
}
