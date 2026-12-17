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
    /// Resolved MSI-X table/PBA windows, when the function advertises
    /// an MSI-X capability. Both-or-neither, memory-space only: the
    /// structures are MMIO by definition, and a lone window would
    /// mean the capability was decoded incompletely. Retained (not
    /// just validated and dropped) so the MMIO planner can map them
    /// under the same device policy as the VirtIO windows before any
    /// vector is programmed.
    pub msix_table: Option<Bar>,
    pub msix_pba: Option<Bar>,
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
        match (self.msix_table, self.msix_pba) {
            (Some(table), Some(pba)) => {
                if table.is_io || pba.is_io {
                    return Err(PciError::InvalidBar);
                }
                table.validate()?;
                pba.validate()?;
            }
            (None, None) => {}
            _ => return Err(PciError::InvalidBar),
        }
        // Resolved windows in the same address space must be
        // disjoint. The capability parser proves same-BAR regions
        // do not overlap, but regions in different BARs (or caps
        // constructed directly) can still resolve to overlapping
        // absolute ranges when BAR windows alias, letting e.g. a
        // notify write land inside the common config structure.
        let windows = [
            Some(self.common_cfg),
            Some(self.notify_cfg),
            self.device_cfg,
            self.isr_cfg,
            self.msix_table,
            self.msix_pba,
        ];
        for (index, first) in windows.iter().enumerate() {
            for second in &windows[index + 1..] {
                if let (Some(first), Some(second)) = (first, second)
                    && first.is_io == second.is_io
                    && first.base < second.end()?
                    && second.base < first.end()?
                {
                    return Err(PciError::InvalidBar);
                }
            }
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
const PCI_CAP_ID_AGP: u8 = 0x02;
const PCI_CAP_ID_VPD: u8 = 0x03;
const PCI_CAP_ID_SLOTID: u8 = 0x04;
const PCI_CAP_ID_MSI: u8 = 0x05;
const PCI_CAP_ID_CHSWP: u8 = 0x06;
const PCI_CAP_ID_PCIX: u8 = 0x07;
const PCI_CAP_ID_HT: u8 = 0x08;
const PCI_CAP_ID_DBG: u8 = 0x0a;
const PCI_CAP_ID_CCRC: u8 = 0x0b;
const PCI_CAP_ID_SHPC: u8 = 0x0c;
const PCI_CAP_ID_SSVID: u8 = 0x0d;
const PCI_CAP_ID_AGP3: u8 = 0x0e;
const PCI_CAP_ID_SECDEV: u8 = 0x0f;
const PCI_CAP_ID_PCIE: u8 = 0x10;
const PCI_CAP_ID_MSIX: u8 = 0x11;
const PCI_CAP_ID_SATA: u8 = 0x12;
const PCI_CAP_ID_AF: u8 = 0x13;
const PCI_CAP_ID_EA: u8 = 0x14;
const PCI_CAP_ID_FPB: u8 = 0x15;

/// Minimum extent of a standard capability whose layout is known,
/// `None` when this driver cannot size it (it is then skipped after
/// pointer/duplicate validation only), or `Some(Err(..))` when a
/// sized structure is itself malformed (declared length below its
/// register block, or a variable-length entry walk running off the
/// snapshot). Lengths are conservative lower bounds, never larger
/// than the real structure: VPD is 8 bytes, MSI-X is 12, PM and
/// PCIe capabilities are validated/sized from their capability
/// registers (see their arms below), SATA is 8 or 16 with inline
/// registers, and MSI grows with its 64-bit-address and
/// per-vector-masking bits in the message-control register. AF
/// declares its own length; EA's extent is the header plus its
/// sized entries. The
/// remaining assigned IDs are sized too, however implausible on a
/// VirtIO function: AGP/AGP-8x carry version, status, and command
/// dwords (12), PCI-X carries command plus status (8 in the type-0
/// form; the bridge form is larger), SHPC and bridge subsystem-ID
/// carry a second dword (base offset / subsystem IDs, 8), and
/// every HyperTransport block carries at least a dword past its
/// command word (8; link blocks run far longer). Slot-ID,
/// CompactPCI hot-swap, debug-port, central-resource-control, and
/// secure-device register blocks fit their first dword, so 4.
/// Flattening Portal Bridge (0x15, the last assigned standard ID)
/// carries header, capabilities, RID/MEM vector-control, and
/// vector access control/data dwords: 36 bytes, however implausible
/// on a type-0 VirtIO function (FPB is defined for bridge ports).
/// Without these extents the chain could converge into the payload
/// of e.g. an EA entry, the PCIe device-control dword, or an AGP
/// status dword and reinterpret those bytes as a fabricated
/// VirtIO capability, which the visited-pointer cycle check alone
/// cannot see: the converging pointer names a fresh offset, not a
/// revisited one. Truly unassigned/future IDs stay unsized: the
/// standard header has no generic length byte (byte +2 is
/// structure-specific — a version, a control word, a BAR/offset
/// encoding), so inventing a length from it would reject valid
/// future layouts; they are skipped after pointer/duplicate
/// validation only.
fn standard_cap_min_len(cap_id: u8, config: &[u8], at: usize) -> Option<Result<usize, PciError>> {
    // Caller guarantees at + 4 <= 256 (dword-aligned pointer inside
    // the snapshot), so the first dword is always readable; reads
    // past it are bounds-checked per structure below.
    let len = match cap_id {
        PCI_CAP_ID_SLOTID | PCI_CAP_ID_CHSWP | PCI_CAP_ID_DBG | PCI_CAP_ID_CCRC
        | PCI_CAP_ID_SECDEV => 4,
        PCI_CAP_ID_VPD | PCI_CAP_ID_PCIX | PCI_CAP_ID_HT | PCI_CAP_ID_SHPC | PCI_CAP_ID_SSVID => 8,
        PCI_CAP_ID_PM => {
            // PMC register at +2: version bits 2:0. The assigned
            // versions (1, 2, and 3 for PM 1.0, 1.1, and 1.2) all
            // carry the same register block — PMC at +2, PMCSR at
            // +4, and the PMCSR_BSE/Data bytes at +6/+7 — so the
            // extent is 8 bytes regardless of version. Version 0
            // is unassigned, so (as with a version-0 PCIe
            // capability) the structure is malformed rather than
            // sized by guesswork: a zeroed or fabricated payload
            // must not pass as a PM capability merely because its
            // next pointer happens to land past +8. A later
            // version is sized by the same 8-byte lower bound
            // instead of rejected, matching the PCIe arm's
            // later-version handling. No other PMC bit is checked:
            // the remaining fields describe optional power states
            // and wake support this driver does not consume.
            if read_u16le(config, at + 2) & 0x7 == 0 {
                return Some(Err(PciError::InvalidCapabilityList));
            }
            8
        }
        PCI_CAP_ID_AGP | PCI_CAP_ID_AGP3 => 12,
        PCI_CAP_ID_MSI => {
            let control = read_u16le(config, at + 2);
            // Message Control layout: enable bit 0, multiple-message
            // capable 3:1, multiple-message enable 6:4, 64-bit
            // address bit 7, per-vector masking bit 8, extended
            // message data capable bit 9 / enable bit 10, and bits
            // 15:11 reserved. A nonzero reserved field, or extended
            // data enabled without being capable, cannot come from a
            // real function: the structure is malformed rather than
            // sized by guesswork (same rule as version-0 PM/PCIe).
            // The enable/MMC/MME fields themselves are not checked:
            // they describe interrupt state this driver does not
            // consume, and firmware may legitimately leave MSI
            // enabled. Extended message data rides in the upper
            // half of the message-data dword, so it adds no extent.
            if control & 0xf800 != 0 || (control & (1 << 10) != 0 && control & (1 << 9) == 0) {
                return Some(Err(PciError::InvalidCapabilityList));
            }
            let mut len = 12;
            if control & (1 << 7) != 0 {
                len += 4; // 64-bit message address
            }
            if control & (1 << 8) != 0 {
                len += 8; // mask + pending dwords
            }
            len
        }
        PCI_CAP_ID_PCIE => {
            // Capability register at +2: version bits 3:0,
            // device/port type bits 7:4. Every function carries
            // device capabilities (+4) and device control/status
            // (+8). Endpoints (types 0/1) also carry link
            // capabilities/control-status at +12/+16, which
            // root-complex integrated endpoints and event
            // collectors (9/0xa) omit, so v1 is 20 or 12 bytes.
            // Version 2 appends device capabilities/control 2 at
            // the fixed offsets +36/+40 — the slot/root dwords
            // between are reserved space inside the structure,
            // not free config space a later capability may occupy
            // — and endpoints add link capabilities/control 2 at
            // +44/+48, so v2 is 52 or 44 bytes. A later version
            // can only append past those fixed offsets, so it is
            // sized as v2. Version 0 is unassigned, and bridge
            // port types (4..=8) are header-type-1 functions
            // while types 2, 3, and 0xb..=0xf are reserved: any
            // of those contradicts the header-type-0 function the
            // caller required, so the structure is malformed
            // here rather than sized by guesswork. Without this,
            // the chain could converge into e.g. the link or
            // device-2 registers of a v2 endpoint (the common
            // VirtIO presentation) and reinterpret them as a
            // fabricated VirtIO capability.
            let cap_reg = read_u16le(config, at + 2);
            let version = cap_reg & 0xf;
            let port_type = (cap_reg >> 4) & 0xf;
            if version == 0 {
                return Some(Err(PciError::InvalidCapabilityList));
            }
            let endpoint = match port_type {
                0 | 1 => true,
                9 | 0xa => false,
                _ => return Some(Err(PciError::InvalidCapabilityList)),
            };
            match (version >= 2, endpoint) {
                (false, true) => 20,
                (false, false) => 12,
                (true, true) => 52,
                (true, false) => 44,
            }
        }
        PCI_CAP_ID_MSIX => {
            // Message Control at +2: table size bits 10:0, bits
            // 13:11 reserved, function mask bit 14, enable bit 15.
            // A nonzero reserved field cannot come from a real
            // function: malformed rather than sized by guesswork
            // (same rule as MSI reserved bits / version-0 PM/PCIe).
            // Table size, mask, and enable are not checked here:
            // the table/PBA windows are cross-checked by the
            // caller, and firmware may leave MSI-X enabled.
            if read_u16le(config, at + 2) & 0x3800 != 0 {
                return Some(Err(PciError::InvalidCapabilityList));
            }
            12
        }
        PCI_CAP_ID_FPB => 36,
        PCI_CAP_ID_SATA => {
            // Register-location dword at +4; the inline form
            // (specifier 0xf) appends the HBA registers in config
            // space, doubling the structure to 16 bytes. A SATA
            // capability truncated before +8 is rejected by the
            // caller's extent check either way.
            if at + 8 <= 256 && read_u32le(config, at + 4) & 0xf == 0xf {
                16
            } else {
                8
            }
        }
        PCI_CAP_ID_AF => {
            // Byte +2 declares the structure length; the register
            // block (capabilities/control/status) needs 6 bytes.
            let declared = config[at + 2] as usize;
            if declared < 6 {
                return Some(Err(PciError::InvalidCapabilityList));
            }
            declared
        }
        PCI_CAP_ID_EA => {
            // Header dword (entry count in byte +2, masked to 6
            // bits), then that many entries from +4 (header type 0
            // is enforced by the caller, so no bridge bus-number
            // dword). Each entry header's low 3 bits count the
            // dwords after the header dword itself.
            let entries = (config[at + 2] & 0x3f) as usize;
            let mut cursor = at + 4;
            for _ in 0..entries {
                if cursor + 4 > 256 {
                    return Some(Err(PciError::InvalidCapabilityList));
                }
                let entry_dwords = (read_u32le(config, cursor) & 0x7) as usize;
                cursor += 4 * (entry_dwords + 1);
            }
            cursor - at
        }
        _ => return None,
    };
    Some(Ok(len))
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

/// MSI-X table and PBA windows decoded from the MSI-X
/// capability. Locations only, like `VirtioCapRegion`: the
/// parser proves the BIRs name real BAR slots, the extents do
/// not wrap, and both windows are disjoint from each other and
/// from every VirtIO region in the same BAR. Whether each BIR
/// names an assigned memory BAR (not I/O, reserved, the upper
/// slot of a 64-bit BAR, or an absent/zero-size BAR) and the
/// window fits inside that BAR's sized length is the probe
/// layer's check, since only it owns BAR types and lengths.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MsixCapRegions {
    /// Config-space offset of the MSI-X capability structure
    /// itself (Message Control at +2), retained so the probe
    /// layer can plan the masked enable without re-walking the
    /// capability chain or trusting a caller-supplied offset.
    pub capability_offset: u16,
    pub table: VirtioCapRegion,
    pub pba: VirtioCapRegion,
}

/// VirtIO config regions discovered from the PCI capability list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioPciCapRegions {
    pub common: VirtioCapRegion,
    pub notify: VirtioNotifyRegion,
    pub isr: Option<VirtioCapRegion>,
    pub device: Option<VirtioCapRegion>,
    /// PCI_CFG access window (cfg_type 5), retained rather than
    /// dropped after validation so a later config-access step does
    /// not have to re-walk the chain. It legitimately aliases BAR
    /// space (it is a window *into* a BAR, steered by writing the
    /// capability's offset field), so it is exempt from the
    /// same-BAR disjointness proof in `validate`; nothing here
    /// plans or performs such an access.
    pub pci_cfg: Option<VirtioCapRegion>,
    pub msix: Option<MsixCapRegions>,
}

impl VirtioPciCapRegions {
    /// Re-prove every invariant the capability parser establishes,
    /// for regions that did not come from it: the fields are
    /// public, so a directly constructed value could otherwise
    /// name a non-BAR register, a zero-length or wrapping window,
    /// an undersized/unaligned common or notify region, or
    /// same-BAR windows that overlap each other (letting queue
    /// programming corrupt another config structure, or interrupt
    /// programming corrupt VirtIO config). MSI-X windows must
    /// additionally keep the shape the capability encoding
    /// guarantees: qword-aligned offsets, a whole number of
    /// 16-byte table entries, and a whole number of PBA qwords.
    /// Pure validation: no BAR is resolved and no MMIO is touched.
    pub fn validate(&self) -> Result<(), PciError> {
        validate_region(
            self.common.bar,
            self.common.offset,
            self.common.length,
            VIRTIO_COMMON_CFG_MIN_LEN,
            4,
        )?;
        validate_region(
            self.notify.region.bar,
            self.notify.region.offset,
            self.notify.region.length,
            2,
            2,
        )?;
        for region in [self.isr, self.device].into_iter().flatten() {
            validate_region(region.bar, region.offset, region.length, 1, 1)?;
        }
        // PCI_CFG is the one region whose length may be zero: the
        // window is steered through the capability's own fields,
        // and real devices (QEMU virtio-blk-pci, observed
        // 2026-12-17) advertise bar/offset/length all zero. A
        // zero length names no BAR window at all, so accepting it
        // cannot alias anything; a non-BAR index still refuses.
        if let Some(region) = self.pci_cfg {
            validate_region(region.bar, region.offset, region.length, 0, 1)?;
        }
        if let Some(msix) = self.msix {
            // The 12-byte MSI-X structure must fit the legacy
            // config space at a dword-aligned capability offset,
            // exactly as the parser's bounded walk guarantees.
            if msix.capability_offset % 4 != 0 || !(0x40..=0xf4).contains(&msix.capability_offset) {
                return Err(PciError::InvalidCapabilityList);
            }
            for (region, min_length, granularity) in [(msix.table, 16, 16), (msix.pba, 8, 8)] {
                validate_region(region.bar, region.offset, region.length, min_length, 8)?;
                if !region.length.is_multiple_of(granularity) {
                    return Err(PciError::InvalidCapabilityList);
                }
            }
        }
        // Windows sharing a BAR must be disjoint. PCI_CFG is the
        // one exemption: aliasing BAR space is its defined
        // purpose, and this layer never accesses through it.
        let windows = [
            Some(self.common),
            Some(self.notify.region),
            self.isr,
            self.device,
            self.msix.map(|msix| msix.table),
            self.msix.map(|msix| msix.pba),
        ];
        for (index, first) in windows.iter().enumerate() {
            for second in &windows[index + 1..] {
                if let (Some(first), Some(second)) = (first, second)
                    && first.bar == second.bar
                    && first.offset < second.end().unwrap_or(u32::MAX)
                    && second.offset < first.end().unwrap_or(u32::MAX)
                {
                    return Err(PciError::InvalidCapabilityList);
                }
            }
        }
        Ok(())
    }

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

/// A validated plan of one function's VirtIO PCI config regions:
/// the capability-chain parse (or an equivalent direct
/// construction) with every structural invariant re-proved.
/// Planning only, in the same sense as the MMIO and MSI-X vector
/// plans built on top of it: constructing this resolves no BAR,
/// installs no mapping, unmasks nothing, and touches no MMIO or
/// config register. The regions are private so the invariant
/// cannot be edited away after validation; callers read them
/// through `regions()` and hand them to the probe layer, which
/// owns BAR resolution against sized BAR windows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioPciCapabilityPlan {
    regions: VirtioPciCapRegions,
}

impl VirtioPciCapabilityPlan {
    /// Parse and validate the capability chain in a 256-byte
    /// config-space snapshot; see `parse_virtio_pci_capabilities`
    /// for the full fail-closed rule set (bounded walk, no
    /// cycles or converging pointers, per-type BAR/offset/length
    /// checks, duplicate rejection, same-BAR disjointness).
    pub fn parse(config: &[u8]) -> Result<Self, PciError> {
        Self::from_regions(parse_virtio_pci_capabilities(config)?)
    }

    /// Adopt regions from another source only after re-proving
    /// the parser's invariants on them (`VirtioPciCapRegions::
    /// validate`); a hand-built region set gets no shortcut.
    pub fn from_regions(regions: VirtioPciCapRegions) -> Result<Self, PciError> {
        regions.validate()?;
        Ok(Self { regions })
    }

    pub const fn regions(&self) -> VirtioPciCapRegions {
        self.regions
    }

    /// Checked BAR offset of a queue's 2-byte notify write; see
    /// `VirtioPciCapRegions::notify_write_offset`.
    pub fn notify_write_offset(&self, queue_notify_off: u16) -> Result<u32, PciError> {
        self.regions.notify_write_offset(queue_notify_off)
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
/// no I/O). The snapshot must be exactly 256 bytes: PCIe extended
/// capabilities live at 0x100+ in the 4 KiB extended config space,
/// which this parser neither receives nor needs (VirtIO discovery
/// uses standard vendor capabilities, and the platform config
/// accessor addresses only the legacy 256 bytes), so a longer
/// snapshot fails closed rather than silently ignoring the extended
/// region a caller might believe was audited. Fail-closed on every
/// structural defect a hostile or broken device could present:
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
///   may appear at most once (HyperTransport blocks excepted — they
///   legitimately repeat per link/feature), and every assigned
///   standard ID's known minimum extent must fit the snapshot with
///   no capability pointer landing inside it — otherwise the chain
///   could converge into payload bytes of e.g. an MSI-X, EA, or AGP
///   capability and reinterpret them as a fabricated VirtIO
///   capability, a fresh offset the cycle check cannot see;
/// * an MSI-X capability's table and PBA windows (BIR + offset,
///   sized from the message-control table-size field) must name a
///   real BAR (BIR 0..=5; 6/7 are reserved), must not wrap, and
///   must be disjoint from each other and from every returned
///   VirtIO region in the same BAR — otherwise programming
///   interrupt entries would corrupt VirtIO config, or queue
///   programming would corrupt the interrupt table. The windows
///   are returned in `msix` so the probe layer can complete the
///   check this parser cannot: each BIR must name an assigned
///   memory BAR and the window must fit its sized length.
///
/// Unknown (unassigned/future) capability IDs and future VirtIO
/// `cfg_type`s are skipped (after the same pointer validation), so
/// newer devices still parse; an unknown ID cannot be sized,
/// because the standard header carries no generic length byte,
/// and a future `cfg_type`'s trailing fields are not interpreted
/// at all — later types redefine them (shared-memory, type 8,
/// carries 64-bit offset/length), so validating the base
/// structure's bar/offset/length fields against them would
/// reject conforming newer devices. Only the generic header
/// extent (`cap_len` inside the snapshot, swallowing no earlier
/// capability) is enforced for them.
/// The PCI_CFG access capability (type 5) is validated
/// (duplicate/truncated/bad-BAR rejected) and retained in
/// `pci_cfg`, but this driver does not use config-space BAR
/// access, and its window is exempt from same-BAR disjointness
/// because aliasing BAR space is its defined purpose.
pub fn parse_virtio_pci_capabilities(config: &[u8]) -> Result<VirtioPciCapRegions, PciError> {
    if config.len() != 256 {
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
    let mut pci_cfg = None;
    // MSI-X (table, PBA) BAR windows, cross-checked against the
    // VirtIO regions once the whole list has been walked (the
    // MSI-X capability may precede the vendor capabilities).
    let mut msix_windows: Option<(u16, VirtioCapRegion, VirtioCapRegion)> = None;
    let mut visited = [0u8; MAX_PCI_CAPABILITIES];
    let mut visited_count = 0usize;
    // Byte ranges of capabilities with a known extent (VirtIO
    // vendor caps and sized standard caps), to reject a later
    // pointer landing inside one (overlapping interpretations).
    let mut cap_ranges = [(0u16, 0u16); MAX_PCI_CAPABILITIES];
    let mut cap_range_count = 0usize;
    // Standard capability IDs seen; unlike vendor-specific (and
    // HyperTransport) caps, each may appear at most once.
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
                    // Retained but not used (no config-space BAR
                    // access is planned here). Still fail closed on
                    // a duplicate or a malformed one:
                    // virtio_pci_cfg_cap appends the 4-byte
                    // pci_cfg_data window, so cap_len < 20 is
                    // truncated, and its BAR/offset/length must name
                    // a real BAR window like every other capability.
                    // Not overlap-checked against the other regions:
                    // PCI_CFG legitimately aliases BAR space.
                    if pci_cfg.is_some() {
                        return Err(PciError::DuplicateCapability);
                    }
                    if cap_len < 20 {
                        return Err(PciError::InvalidCapabilityList);
                    }
                    // Length may be zero (see `validate`): QEMU's
                    // PCI_CFG cap advertises bar/offset/length 0.
                    pci_cfg = Some(validate_region(bar, offset, length, 0, 1)?);
                }
                // Future cfg_types: structurally validated above,
                // not used by this driver.
                _ => {}
            }
        } else {
            // Standard capability: skipped, but not blindly. A
            // second capability with the same ID is ambiguous —
            // except HyperTransport, whose blocks legitimately
            // repeat (one per link/feature, distinguished by the
            // type bits in the command word; cf. Linux
            // pci_find_next_ht_capability) — and a known-size
            // structure must fit the snapshot without swallowing
            // an earlier capability start; recording its range
            // also stops a later pointer landing inside it and
            // reinterpreting its payload as another capability.
            if cap_id != PCI_CAP_ID_HT {
                if standard_ids[..standard_id_count].contains(&cap_id) {
                    return Err(PciError::DuplicateCapability);
                }
                standard_ids[standard_id_count] = cap_id;
                standard_id_count += 1;
            }
            if cap_id == PCI_CAP_ID_MSIX {
                // Message control at +2 (table size = vectors-1 in
                // bits 10:0), table offset|BIR at +4, PBA
                // offset|BIR at +8. Each table entry is 16 bytes;
                // the PBA holds one pending bit per vector, rounded
                // up to whole qwords. Decode both windows now
                // (rejecting reserved BIRs and wrapping extents);
                // overlap against the VirtIO regions is checked
                // after the walk.
                if at + 12 > 256 {
                    return Err(PciError::InvalidCapabilityList);
                }
                let vectors = (read_u16le(config, at + 2) & 0x7ff) as u32 + 1;
                let window = |dword: u32, length: u32| -> Result<VirtioCapRegion, PciError> {
                    let bar = (dword & 0x7) as u8;
                    if bar > 5 {
                        return Err(PciError::InvalidCapabilityList);
                    }
                    let region = VirtioCapRegion {
                        bar,
                        offset: dword & !0x7,
                        length,
                    };
                    if region.end().is_none() {
                        return Err(PciError::InvalidCapabilityList);
                    }
                    Ok(region)
                };
                msix_windows = Some((
                    at as u16,
                    window(read_u32le(config, at + 4), vectors * 16)?,
                    window(read_u32le(config, at + 8), vectors.div_ceil(64) * 8)?,
                ));
            }
            if let Some(cap_len) = standard_cap_min_len(cap_id, config, at).transpose()? {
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

    // Regions in the same BAR must be disjoint — overlapping
    // common/notify/device windows would let queue programming
    // corrupt another config structure, and an MSI-X table/PBA
    // aliasing one would let interrupt programming do the same.
    // That proof (and every per-region bound) lives in
    // `VirtioPciCapRegions::validate`, shared with directly
    // constructed regions, so the parser cannot drift from the
    // invariant the plan type re-proves.
    let regions = VirtioPciCapRegions {
        common,
        notify,
        isr,
        device,
        pci_cfg,
        msix: msix_windows.map(|(capability_offset, table, pba)| MsixCapRegions {
            capability_offset,
            table,
            pba,
        }),
    };
    regions.validate()?;
    Ok(regions)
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
            msix_table: None,
            msix_pba: None,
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

    #[test]
    fn rejects_overlapping_resolved_config_windows() {
        // Notify window starting inside the common window: queue
        // notify writes would land in the common config structure.
        // The capability parser only proves same-BAR regions are
        // disjoint, so cross-BAR (or directly constructed) windows
        // must be checked here, on the resolved absolute ranges.
        let mut overlapping = caps();
        overlapping.notify_cfg.base = 0x1800;
        assert_eq!(
            VirtioPciTransport::new(virtio_id(), overlapping, VirtioFeatures::VERSION_1, 8),
            Err(PciError::InvalidBar)
        );
        // Device and ISR windows overlapping the mandatory ones are
        // rejected the same way.
        let mut overlapping = caps();
        overlapping.device_cfg = Some(Bar {
            base: 0x2800,
            size: 0x40,
            is_io: false,
            prefetchable: false,
        });
        assert_eq!(overlapping.validate(), Err(PciError::InvalidBar));
        let mut overlapping = caps();
        overlapping.isr_cfg = Some(Bar {
            base: 0x1000,
            size: 1,
            is_io: false,
            prefetchable: false,
        });
        assert_eq!(overlapping.validate(), Err(PciError::InvalidBar));
        // Adjacent (touching but disjoint) windows stay valid.
        let mut adjacent = caps();
        adjacent.device_cfg = Some(Bar {
            base: 0x3000,
            size: 0x40,
            is_io: false,
            prefetchable: false,
        });
        assert!(adjacent.validate().is_ok());
    }

    // --- Capability-list parser fixtures ---

    #[allow(clippy::too_many_arguments)]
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
        // virtio cfg_type after it. Its table/PBA windows sit at
        // BAR0+0x4000/0x5000, disjoint from the VirtIO regions.
        config[0x34] = 0x84;
        config[0x84] = 0x11;
        config[0x85] = 0x90;
        config[0x88..0x8c].copy_from_slice(&0x4000u32.to_le_bytes());
        config[0x8c..0x90].copy_from_slice(&0x5000u32.to_le_bytes());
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
        // QEMU-shaped PCI_CFG (bar/offset/length all zero, as a
        // real virtio-blk-pci presents) parses: the steered
        // window names no BAR extent at length zero.
        let mut config = valid_config();
        config[0x74 + 1] = 0x84;
        put_virtio_cap(&mut config, 0x84, 0, 20, VIRTIO_PCI_CAP_PCI_CFG, 0, 0, 0);
        let regions = parse_virtio_pci_capabilities(&config).unwrap();
        assert_eq!(
            regions.pci_cfg,
            Some(VirtioCapRegion {
                bar: 0,
                offset: 0,
                length: 0
            })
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
    fn capability_plan_retains_pci_cfg_window() {
        // PCI_CFG appended after ISR, aliasing the common region
        // (offset 0 in BAR0): aliasing is its defined purpose, so
        // the plan accepts and retains the window instead of
        // dropping it after validation.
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
        let plan = VirtioPciCapabilityPlan::parse(&config).unwrap();
        assert_eq!(
            plan.regions().pci_cfg,
            Some(VirtioCapRegion {
                bar: 0,
                offset: 0,
                length: 0x100
            })
        );
        assert_eq!(plan.notify_write_offset(3), Ok(0x100c));
        // Without the capability the window is simply absent.
        let plan = VirtioPciCapabilityPlan::parse(&valid_config()).unwrap();
        assert_eq!(plan.regions().pci_cfg, None);
        // A truncated chain is rejected through the plan too.
        let mut config = valid_config();
        config[0x74 + 2] = 0xff;
        assert_eq!(
            VirtioPciCapabilityPlan::parse(&config),
            Err(PciError::InvalidCapabilityList)
        );
    }

    #[test]
    fn capability_plan_revalidates_directly_constructed_regions() {
        // Regions are public fields, so from_regions must re-prove
        // the parser's invariants rather than trust construction.
        let base = parse_virtio_pci_capabilities(&valid_config()).unwrap();
        assert!(VirtioPciCapabilityPlan::from_regions(base).is_ok());

        let mut bad = base;
        bad.common.bar = 6; // not a BAR register
        assert_eq!(
            VirtioPciCapabilityPlan::from_regions(bad),
            Err(PciError::InvalidCapabilityList)
        );
        let mut bad = base;
        bad.common.length = VIRTIO_COMMON_CFG_MIN_LEN - 1;
        assert_eq!(
            VirtioPciCapabilityPlan::from_regions(bad),
            Err(PciError::InvalidCapabilityList)
        );
        let mut bad = base;
        bad.notify.region.offset = 0x1001; // unaligned notify window
        assert_eq!(
            VirtioPciCapabilityPlan::from_regions(bad),
            Err(PciError::InvalidCapabilityList)
        );
        let mut bad = base;
        bad.device = Some(VirtioCapRegion {
            bar: 0,
            offset: 0x2000,
            length: 0, // zero-length window
        });
        assert_eq!(
            VirtioPciCapabilityPlan::from_regions(bad),
            Err(PciError::InvalidCapabilityList)
        );
        let mut bad = base;
        bad.isr = Some(VirtioCapRegion {
            bar: 0,
            offset: u32::MAX,
            length: 1, // offset + length wraps
        });
        assert_eq!(
            VirtioPciCapabilityPlan::from_regions(bad),
            Err(PciError::InvalidCapabilityList)
        );
        let mut bad = base;
        bad.notify.region.offset = 16; // inside common, same BAR
        assert_eq!(
            VirtioPciCapabilityPlan::from_regions(bad),
            Err(PciError::InvalidCapabilityList)
        );
        // PCI_CFG aliasing common is accepted, but a PCI_CFG
        // naming a non-BAR register is not.
        let mut aliased = base;
        aliased.pci_cfg = Some(VirtioCapRegion {
            bar: 0,
            offset: 0,
            length: 0x100,
        });
        assert!(VirtioPciCapabilityPlan::from_regions(aliased).is_ok());
        aliased.pci_cfg = Some(VirtioCapRegion {
            bar: 7,
            offset: 0,
            length: 0x100,
        });
        assert_eq!(
            VirtioPciCapabilityPlan::from_regions(aliased),
            Err(PciError::InvalidCapabilityList)
        );
        // MSI-X windows keep their encoding shape: disjoint from
        // the VirtIO regions, qword-aligned, whole entries/qwords.
        let mut with_msix = base;
        with_msix.msix = Some(MsixCapRegions {
            capability_offset: 0x84,
            table: VirtioCapRegion {
                bar: 0,
                offset: 0x4000,
                length: 64,
            },
            pba: VirtioCapRegion {
                bar: 0,
                offset: 0x5000,
                length: 8,
            },
        });
        assert!(VirtioPciCapabilityPlan::from_regions(with_msix).is_ok());
        let mut bad = with_msix;
        bad.msix.as_mut().unwrap().table.offset = 0x2000; // device window
        assert_eq!(
            VirtioPciCapabilityPlan::from_regions(bad),
            Err(PciError::InvalidCapabilityList)
        );
        let mut bad = with_msix;
        bad.msix.as_mut().unwrap().table.length = 24; // not whole entries
        assert_eq!(
            VirtioPciCapabilityPlan::from_regions(bad),
            Err(PciError::InvalidCapabilityList)
        );
        let mut bad = with_msix;
        bad.msix.as_mut().unwrap().pba.offset = 0x5004; // not qword-aligned
        assert_eq!(
            VirtioPciCapabilityPlan::from_regions(bad),
            Err(PciError::InvalidCapabilityList)
        );
        // A hand-built MSI-X region set whose capability offset
        // is misaligned, in the standard header, or too close to
        // the end for the 12-byte structure is rejected too: the
        // masked-enable planner must never be handed such an
        // offset through this type.
        for offset in [0x42u16, 0x3c, 0xf8] {
            let mut bad = with_msix;
            bad.msix.as_mut().unwrap().capability_offset = offset;
            assert_eq!(
                VirtioPciCapabilityPlan::from_regions(bad),
                Err(PciError::InvalidCapabilityList),
                "capability_offset {offset:#x}"
            );
        }
    }

    #[test]
    fn unknown_capabilities_are_skipped_without_interpreting_fields() {
        // An unassigned standard ID (0x16, the first past the
        // assigned range) and a future virtio cfg_type whose
        // trailing fields would be nonsense under the base
        // structure (BAR 6, wrapping offset, zero length) are
        // both skipped: newer types redefine those fields
        // (shared-memory carries 64-bit offset/length), so only
        // the generic header extent is enforced for them.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = 0x16;
        config[0x85] = 0x88;
        put_virtio_cap(&mut config, 0x88, 0x40, 16, 0x7f, 6, u32::MAX, 0);
        let plan = VirtioPciCapabilityPlan::parse(&config).unwrap();
        assert_eq!(plan.regions().common.offset, 0);
        // But a future cfg_type whose claimed extent runs off the
        // snapshot is still malformed, not skipped.
        config[0x88 + 2] = 0xff;
        assert_eq!(
            VirtioPciCapabilityPlan::parse(&config),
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
        // Same for an 8-byte PM capability at 0x84 pointing to 0x88
        // (PMC version 3, so the overlap is what rejects it).
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_PM;
        config[0x85] = 0x88;
        config[0x86..0x88].copy_from_slice(&0x0003u16.to_le_bytes());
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

    #[test]
    fn msi_message_control_reserved_and_emd_bits_are_validated() {
        // Plain 32-bit MSI at 0x84, chain continuing at 0x90.
        let base = |control: u16| {
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = PCI_CAP_ID_MSI;
            config[0x85] = 0x90;
            config[0x86..0x88].copy_from_slice(&control.to_le_bytes());
            put_virtio_cap(&mut config, 0x90, 0x40, 16, 0x7f, 0, 0, 16);
            config
        };
        // Enable + MMC/MME + EMD capable/enabled are legitimate.
        for control in [0x0000u16, 0x0001, 0x0077, 0x0600] {
            assert!(
                parse_virtio_pci_capabilities(&base(control)).is_ok(),
                "control {control:#x}"
            );
        }
        // Reserved bits 15:11 set, or EMD enabled without capable:
        // malformed even with an otherwise valid next pointer.
        for control in [0x0800u16, 0x8000, 0xf800, 0x0400] {
            assert_eq!(
                parse_virtio_pci_capabilities(&base(control)),
                Err(PciError::InvalidCapabilityList),
                "control {control:#x}"
            );
        }
    }

    #[test]
    fn msix_message_control_reserved_bits_are_validated() {
        // MSI-X at 0x84 (12 bytes), chain continuing at 0x90; table
        // and PBA windows in BAR 0 past the virtio regions.
        let base = |control: u16| {
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = PCI_CAP_ID_MSIX;
            config[0x85] = 0x90;
            config[0x86..0x88].copy_from_slice(&control.to_le_bytes());
            config[0x88..0x8c].copy_from_slice(&0x4000u32.to_le_bytes());
            config[0x8c..0x90].copy_from_slice(&0x5000u32.to_le_bytes());
            put_virtio_cap(&mut config, 0x90, 0x40, 16, 0x7f, 0, 0, 16);
            config
        };
        // Table sizes, function mask, and enable are legitimate.
        for control in [0x0000u16, 0x0003, 0x4000, 0x8003, 0xc003] {
            assert!(
                parse_virtio_pci_capabilities(&base(control)).is_ok(),
                "control {control:#x}"
            );
        }
        // Reserved bits 13:11 set: malformed even with an
        // otherwise valid next pointer and windows.
        for control in [0x0800u16, 0x1000, 0x2000, 0x3800] {
            assert_eq!(
                parse_virtio_pci_capabilities(&base(control)),
                Err(PciError::InvalidCapabilityList),
                "control {control:#x}"
            );
        }
    }

    #[test]
    fn pm_capability_version_and_extent_are_validated() {
        // PMC at +2, version bits 2:0: 1, 2, and 3 are the
        // assigned PM 1.0/1.1/1.2 versions and all carry the same
        // 8-byte register block, so each parses with the chain
        // continuing past it. Non-version PMC bits (here PME
        // support from D0, bit 11) are not this driver's concern.
        for pmc in [0x0001u16, 0x0002, 0x0803] {
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = PCI_CAP_ID_PM;
            config[0x85] = 0x40;
            config[0x86..0x88].copy_from_slice(&pmc.to_le_bytes());
            assert!(
                parse_virtio_pci_capabilities(&config).is_ok(),
                "pmc {pmc:#x}"
            );
        }
        // Version 0 is unassigned: malformed even with an
        // otherwise valid next pointer, and even when other PMC
        // bits are set — a zeroed/fabricated payload must not
        // pass as a PM capability.
        for pmc in [0x0000u16, 0x8000] {
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = PCI_CAP_ID_PM;
            config[0x85] = 0x40;
            config[0x86..0x88].copy_from_slice(&pmc.to_le_bytes());
            assert_eq!(
                parse_virtio_pci_capabilities(&config),
                Err(PciError::InvalidCapabilityList),
                "pmc {pmc:#x}"
            );
        }
        // The extent is the full register block: a next pointer
        // at +4 lands on PMCSR and is inside the structure, while
        // +8 (past PMCSR_BSE/Data) parses.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_PM;
        config[0x85] = 0x88;
        config[0x86..0x88].copy_from_slice(&0x0003u16.to_le_bytes());
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        config[0x85] = 0x8c;
        put_virtio_cap(&mut config, 0x8c, 0x40, 16, 0x7f, 0, 0, 16);
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        // A later (unassigned) version is sized by the same
        // 8-byte lower bound rather than rejected, matching the
        // PCIe arm's later-version handling.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_PM;
        config[0x85] = 0x40;
        config[0x86..0x88].copy_from_slice(&0x0007u16.to_le_bytes());
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        // Truncated PM capability at the end of config space: its
        // 8-byte extent runs off the snapshot.
        let mut config = valid_config();
        config[0x74 + 1] = 0xfc;
        config[0xfc] = PCI_CAP_ID_PM;
        config[0xfd] = 0;
        config[0xfe..0x100].copy_from_slice(&0x0003u16.to_le_bytes());
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
    }

    #[test]
    fn rejects_chain_converging_into_standard_capability_payload() {
        // PCIe capability at 0x84 (v1 RCiEP, capability register
        // 0x0091: the shortest form): the device control/status
        // dword at +8 is mandatory on every function, so a next
        // pointer there converges into the structure even though
        // it never revisits a capability start. +12 (past it)
        // parses; endpoint/v2 extents are covered separately.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_PCIE;
        config[0x85] = 0x8c;
        config[0x86..0x88].copy_from_slice(&0x0091u16.to_le_bytes());
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        config[0x85] = 0x90;
        put_virtio_cap(&mut config, 0x90, 0x40, 16, 0x7f, 0, 0, 16);
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        // VPD (8 bytes) at 0x84 pointing into its data dword.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_VPD;
        config[0x85] = 0x88;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // SATA with inline registers (specifier 0xf) is 16 bytes:
        // +8 is still inside it; the short form ends at +8.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_SATA;
        config[0x85] = 0x8c;
        config[0x88] = 0x0f;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        config[0x88] = 0x04; // registers in BAR0: short form
        put_virtio_cap(&mut config, 0x8c, 0x40, 16, 0x7f, 0, 0, 16);
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        // AF declares its length (8 here): +4 is inside it, and a
        // declared length below the 6-byte register block is
        // malformed even with an otherwise valid next pointer.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_AF;
        config[0x85] = 0x88;
        config[0x86] = 8;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        config[0x85] = 0x8c;
        config[0x86] = 4;
        put_virtio_cap(&mut config, 0x8c, 0x40, 16, 0x7f, 0, 0, 16);
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        config[0x86] = 8;
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        // EA at 0x84 with one entry of 2 trailing dwords
        // (header + base + max-offset): extent is 4 + 12 = 16
        // bytes, so +8 converges into the entry; +16 parses.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_EA;
        config[0x85] = 0x8c;
        config[0x86] = 1; // one entry
        config[0x88] = 2; // entry size: 2 dwords after the header
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        config[0x85] = 0x94;
        put_virtio_cap(&mut config, 0x94, 0x40, 16, 0x7f, 0, 0, 16);
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        // EA whose entries run off the snapshot, and EA whose
        // first entry header itself is past the end.
        let mut config = valid_config();
        config[0x74 + 1] = 0xf0;
        config[0xf0] = PCI_CAP_ID_EA;
        config[0xf1] = 0;
        config[0xf2] = 1;
        config[0xf4] = 7; // 8-dword entry: 0xf0 + 4 + 32 > 256
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        let mut config = valid_config();
        config[0x74 + 1] = 0xfc;
        config[0xfc] = PCI_CAP_ID_EA;
        config[0xfd] = 0;
        config[0xfe] = 1;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
    }

    #[test]
    fn pcie_capability_extent_follows_version_and_port_type() {
        // The PCIe capability register (+2: version bits 3:0,
        // device/port type bits 7:4) decides which register blocks
        // the structure carries, so a flat 12-byte extent lets the
        // chain converge into link/device-2 registers and
        // reinterpret them as a fabricated VirtIO capability.
        // Endpoint/legacy-endpoint (types 0/1) carry link
        // capabilities + control/status at +12/+16 even in v1;
        // RCiEP / RC event collector (9/0xa) omit the link block.
        for cap_reg in [0x0001u16, 0x0011] {
            for next in [0x90u8, 0x94] {
                let mut config = valid_config();
                config[0x34] = 0x84;
                config[0x84] = PCI_CAP_ID_PCIE;
                config[0x85] = next;
                config[0x86..0x88].copy_from_slice(&cap_reg.to_le_bytes());
                put_virtio_cap(&mut config, next as usize, 0x40, 16, 0x7f, 0, 0, 16);
                assert_eq!(
                    parse_virtio_pci_capabilities(&config),
                    Err(PciError::InvalidCapabilityList),
                    "cap_reg {cap_reg:#x} next {next:#x}"
                );
            }
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = PCI_CAP_ID_PCIE;
            config[0x85] = 0x98; // +20: just past link control/status
            config[0x86..0x88].copy_from_slice(&cap_reg.to_le_bytes());
            put_virtio_cap(&mut config, 0x98, 0x40, 16, 0x7f, 0, 0, 16);
            assert!(parse_virtio_pci_capabilities(&config).is_ok());
        }
        for cap_reg in [0x0091u16, 0x00a1] {
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = PCI_CAP_ID_PCIE;
            config[0x85] = 0x90; // +12: no link block to converge into
            config[0x86..0x88].copy_from_slice(&cap_reg.to_le_bytes());
            put_virtio_cap(&mut config, 0x90, 0x40, 16, 0x7f, 0, 0, 16);
            assert!(parse_virtio_pci_capabilities(&config).is_ok());
        }
        // Version 2 appends device capabilities/control 2 at the
        // fixed offsets +36/+40 (the slot/root dwords before them
        // are reserved space inside the structure, not free config
        // space), and endpoints also carry link capabilities/
        // control 2 at +44/+48: extent 52, not 12 or 20.
        for next in [0x98u8, 0xa8, 0xb0, 0xb4] {
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = PCI_CAP_ID_PCIE;
            config[0x85] = next;
            config[0x86..0x88].copy_from_slice(&0x0002u16.to_le_bytes());
            put_virtio_cap(&mut config, next as usize, 0x40, 16, 0x7f, 0, 0, 16);
            assert_eq!(
                parse_virtio_pci_capabilities(&config),
                Err(PciError::InvalidCapabilityList),
                "v2 endpoint next {next:#x}"
            );
        }
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_PCIE;
        config[0x85] = 0xb8; // +52
        config[0x86..0x88].copy_from_slice(&0x0002u16.to_le_bytes());
        put_virtio_cap(&mut config, 0xb8, 0x40, 16, 0x7f, 0, 0, 16);
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        // A v2 RCiEP has no link-2 block, but device control 2 at
        // +40 still bounds it: +44 parses, inside does not.
        for next in [0x98u8, 0xa8] {
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = PCI_CAP_ID_PCIE;
            config[0x85] = next;
            config[0x86..0x88].copy_from_slice(&0x0092u16.to_le_bytes());
            put_virtio_cap(&mut config, next as usize, 0x40, 16, 0x7f, 0, 0, 16);
            assert_eq!(
                parse_virtio_pci_capabilities(&config),
                Err(PciError::InvalidCapabilityList),
                "v2 RCiEP next {next:#x}"
            );
        }
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_PCIE;
        config[0x85] = 0xb0; // +44
        config[0x86..0x88].copy_from_slice(&0x0092u16.to_le_bytes());
        put_virtio_cap(&mut config, 0xb0, 0x40, 16, 0x7f, 0, 0, 16);
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        // Version 0 is not an assigned capability version, and
        // bridge port types (4..=8: root/switch/bridge ports are
        // header-type-1 functions) or reserved types (2, 3,
        // 0xb..=0xf) contradict the header-type-0 function this
        // parser already required: fail closed instead of sizing
        // a structure whose layout cannot be trusted here.
        for cap_reg in [
            0x0000u16, 0x0022, 0x0032, 0x0042, 0x0052, 0x0062, 0x0072, 0x0082, 0x00b2, 0x00f2,
        ] {
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = PCI_CAP_ID_PCIE;
            config[0x85] = 0x40;
            config[0x86..0x88].copy_from_slice(&cap_reg.to_le_bytes());
            assert_eq!(
                parse_virtio_pci_capabilities(&config),
                Err(PciError::InvalidCapabilityList),
                "cap_reg {cap_reg:#x}"
            );
        }
        // Truncated v2 endpoint capability at the end of config
        // space: its 52-byte extent runs off the snapshot.
        let mut config = valid_config();
        config[0x74 + 1] = 0xd0;
        config[0xd0] = PCI_CAP_ID_PCIE;
        config[0xd1] = 0;
        config[0xd2..0xd4].copy_from_slice(&0x0002u16.to_le_bytes());
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
    }

    #[test]
    fn assigned_standard_capabilities_are_sized_and_ht_may_repeat() {
        // AGP / AGP-8x (12 bytes: version, status, command) at
        // 0x84: a next pointer at +4 or +8 converges into the
        // status/command dwords; +12 parses. Previously these IDs
        // were unsized, so the payload could be reinterpreted as a
        // fabricated VirtIO capability.
        for cap_id in [PCI_CAP_ID_AGP, PCI_CAP_ID_AGP3] {
            for next in [0x88u8, 0x8c] {
                let mut config = valid_config();
                config[0x34] = 0x84;
                config[0x84] = cap_id;
                config[0x85] = next;
                assert_eq!(
                    parse_virtio_pci_capabilities(&config),
                    Err(PciError::InvalidCapabilityList),
                    "cap {cap_id:#x} next {next:#x}"
                );
            }
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = cap_id;
            config[0x85] = 0x90;
            put_virtio_cap(&mut config, 0x90, 0x40, 16, 0x7f, 0, 0, 16);
            assert!(parse_virtio_pci_capabilities(&config).is_ok());
        }
        // PCI-X / SHPC / bridge subsystem-ID (8 bytes) at 0x84:
        // +4 is the status / base-offset / subsystem-ID dword.
        for cap_id in [PCI_CAP_ID_PCIX, PCI_CAP_ID_SHPC, PCI_CAP_ID_SSVID] {
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = cap_id;
            config[0x85] = 0x88;
            assert_eq!(
                parse_virtio_pci_capabilities(&config),
                Err(PciError::InvalidCapabilityList),
                "cap {cap_id:#x}"
            );
            config[0x85] = 0x8c;
            put_virtio_cap(&mut config, 0x8c, 0x40, 16, 0x7f, 0, 0, 16);
            assert!(parse_virtio_pci_capabilities(&config).is_ok());
        }
        // Truncated AGP at the end of config space.
        let mut config = valid_config();
        config[0x74 + 1] = 0xf8;
        config[0xf8] = PCI_CAP_ID_AGP;
        config[0xf9] = 0;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // Two HyperTransport blocks are a legitimate layout (one
        // per link/feature), not a duplicate; but a next pointer
        // into an HT block's second dword still converges.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_HT;
        config[0x85] = 0x8c;
        config[0x8c] = PCI_CAP_ID_HT;
        config[0x8d] = 0x40;
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        config[0x85] = 0x88;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // A truly unknown/future ID is skipped (no generic length
        // byte exists to size it by), but a second one is still an
        // ambiguous duplicate.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = 0x42;
        config[0x85] = 0x40;
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        config[0x85] = 0x88;
        config[0x88] = 0x42;
        config[0x89] = 0x40;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::DuplicateCapability)
        );
    }

    #[test]
    fn fpb_capability_is_sized_and_oversized_snapshot_rejected() {
        // Flattening Portal Bridge (0x15) is the last assigned
        // standard capability ID: header, capabilities, RID/MEM
        // vector controls, and vector access control/data dwords
        // make a 36-byte structure. A next pointer into that
        // payload must not reinterpret it as another capability.
        for next in [0x88u8, 0x9c, 0xa4] {
            let mut config = valid_config();
            config[0x34] = 0x84;
            config[0x84] = PCI_CAP_ID_FPB;
            config[0x85] = next;
            // Fabricated capability inside the FPB payload.
            put_virtio_cap(&mut config, next as usize, 0x40, 16, 0x7f, 0, 0, 16);
            assert_eq!(
                parse_virtio_pci_capabilities(&config),
                Err(PciError::InvalidCapabilityList),
                "next {next:#x}"
            );
        }
        // Pointing just past the 36-byte structure parses.
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_FPB;
        config[0x85] = 0xa8;
        put_virtio_cap(&mut config, 0xa8, 0x40, 16, 0x7f, 0, 0, 16);
        assert!(parse_virtio_pci_capabilities(&config).is_ok());
        // Truncated FPB at the end of config space.
        let mut config = valid_config();
        config[0x74 + 1] = 0xe8;
        config[0xe8] = PCI_CAP_ID_FPB;
        config[0xe9] = 0;
        assert_eq!(
            parse_virtio_pci_capabilities(&config),
            Err(PciError::InvalidCapabilityList)
        );
        // The snapshot contract is exactly the 256-byte legacy
        // config space: PCIe extended capabilities (0x100+) are
        // outside it and not parsed, so a longer snapshot must
        // fail closed instead of silently ignoring that region.
        let mut oversized = [0u8; 4096];
        oversized[..256].copy_from_slice(&valid_config());
        assert_eq!(
            parse_virtio_pci_capabilities(&oversized),
            Err(PciError::InvalidCapabilityList)
        );
        assert_eq!(
            parse_virtio_pci_capabilities(&oversized[..512]),
            Err(PciError::InvalidCapabilityList)
        );
    }

    /// Prepend an MSI-X capability at 0x84 to the valid fixture.
    /// `vectors_minus_one` is the message-control table-size field;
    /// the table/PBA dwords are raw offset|BIR encodings.
    fn with_msix(vectors_minus_one: u16, table: u32, pba: u32) -> [u8; 256] {
        let mut config = valid_config();
        config[0x34] = 0x84;
        config[0x84] = PCI_CAP_ID_MSIX;
        config[0x85] = 0x40;
        config[0x86..0x88].copy_from_slice(&(vectors_minus_one & 0x7ff).to_le_bytes());
        config[0x88..0x8c].copy_from_slice(&table.to_le_bytes());
        config[0x8c..0x90].copy_from_slice(&pba.to_le_bytes());
        config
    }

    #[test]
    fn msix_table_and_pba_are_validated() {
        // Valid layout: 4 vectors, table (4*16 bytes) at BAR0+0x4000,
        // PBA (1 qword) at BAR0+0x5000, disjoint from every VirtIO
        // region in the fixture (common 0x0, notify 0x1000, device
        // 0x2000, ISR 0x3000, all BAR0).
        assert!(parse_virtio_pci_capabilities(&with_msix(3, 0x4000, 0x5000)).is_ok());
        // The decoded windows are returned for the probe layer's
        // BAR-type/fit check (4 vectors: 64-byte table, 8-byte PBA).
        let regions = parse_virtio_pci_capabilities(&with_msix(3, 0x4000, 0x5002)).unwrap();
        assert_eq!(
            regions.msix,
            Some(MsixCapRegions {
                capability_offset: 0x84,
                table: VirtioCapRegion {
                    bar: 0,
                    offset: 0x4000,
                    length: 64
                },
                pba: VirtioCapRegion {
                    bar: 2,
                    offset: 0x5000,
                    length: 8
                },
            })
        );
        // Same table/PBA offset in different BARs is a different window.
        assert!(parse_virtio_pci_capabilities(&with_msix(3, 0x4000, 0x4002)).is_ok());
        // BIR 6/7 are reserved: they name no BAR at all.
        for (table, pba) in [(0x4006, 0x5000), (0x4000, 0x5007)] {
            assert_eq!(
                parse_virtio_pci_capabilities(&with_msix(3, table, pba)),
                Err(PciError::InvalidCapabilityList),
                "table {table:#x} pba {pba:#x}"
            );
        }
        // Table overlapping the common config region, and PBA
        // overlapping the notify region: programming interrupt
        // entries would corrupt VirtIO config (or vice versa).
        assert_eq!(
            parse_virtio_pci_capabilities(&with_msix(3, 0x0000, 0x5000)),
            Err(PciError::InvalidCapabilityList)
        );
        assert_eq!(
            parse_virtio_pci_capabilities(&with_msix(3, 0x4000, 0x1000)),
            Err(PciError::InvalidCapabilityList)
        );
        // Table overlapping the device region via its extent
        // (2048 vectors * 16 bytes from 0x4000 reaches back over
        // nothing, so use a base whose extent crosses 0x2000).
        assert_eq!(
            parse_virtio_pci_capabilities(&with_msix(0x7ff, 0x0800, 0x9000)),
            Err(PciError::InvalidCapabilityList)
        );
        // Table and PBA overlapping each other in the same BAR.
        assert_eq!(
            parse_virtio_pci_capabilities(&with_msix(3, 0x4000, 0x4000)),
            Err(PciError::InvalidCapabilityList)
        );
        // Table extent wrapping u32 (offset 0xffff_fff8, max vectors).
        assert_eq!(
            parse_virtio_pci_capabilities(&with_msix(0x7ff, 0xffff_fff8, 0x5000)),
            Err(PciError::InvalidCapabilityList)
        );
    }

    #[test]
    fn caps_msix_windows_must_be_paired_memory_and_disjoint() {
        let window = |base: u64| Bar {
            base,
            size: 0x40,
            is_io: false,
            prefetchable: false,
        };
        // Paired, memory-space, disjoint: accepted.
        let mut c = caps();
        c.msix_table = Some(window(0x3000));
        c.msix_pba = Some(window(0x4000));
        assert_eq!(c.validate(), Ok(()));
        // Lone table or lone PBA: incomplete decode, rejected.
        let mut c = caps();
        c.msix_table = Some(window(0x3000));
        assert_eq!(c.validate(), Err(PciError::InvalidBar));
        let mut c = caps();
        c.msix_pba = Some(window(0x3000));
        assert_eq!(c.validate(), Err(PciError::InvalidBar));
        // I/O-space MSI-X window: structures are MMIO only.
        let mut c = caps();
        c.msix_table = Some(Bar {
            is_io: true,
            ..window(0x3000)
        });
        c.msix_pba = Some(window(0x4000));
        assert_eq!(c.validate(), Err(PciError::InvalidBar));
        // Table aliasing the common config window: rejected by the
        // same disjointness proof as the VirtIO windows.
        let mut c = caps();
        c.msix_table = Some(window(0x1000));
        c.msix_pba = Some(window(0x4000));
        assert_eq!(c.validate(), Err(PciError::InvalidBar));
        // Table and PBA aliasing each other: rejected.
        let mut c = caps();
        c.msix_table = Some(window(0x3000));
        c.msix_pba = Some(window(0x3020));
        assert_eq!(c.validate(), Err(PciError::InvalidBar));
    }
}
