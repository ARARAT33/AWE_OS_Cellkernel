#![no_std]

use super::pci::{ConfigSpace, PciFunction};
use super::virtio::VirtioFeatures;
use super::virtio_pci::{
    Bar, PciError, PciId, VIRTIO_VENDOR_ID, VirtioCapRegion, VirtioPciCapabilities,
    VirtioPciTransport, parse_virtio_pci_capabilities,
};

/// Maximum number of VirtIO functions admitted by one bounded probe pass.
pub const MAX_VIRTIO_PROBES: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VirtioDeviceKind {
    Unknown,
    Network,
    Block,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProbeError {
    NotVirtio,
    InvalidBar,
    UnsupportedTransport,
    CapacityExceeded,
    /// A config-space read/write failed while collecting the
    /// snapshot or sizing BARs; original BAR/command values are
    /// restored on a best-effort basis before this is returned.
    ConfigAccessFailed,
}

/// Inputs `prepare` needs from the platform: the function's
/// 256-byte config-space snapshot and its sized BAR lengths
/// (0 = unimplemented/unassigned/unsized, upper half of a
/// 64-bit BAR always 0).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioProbeInputs {
    pub config: [u8; 256],
    pub bar_sizes: [u64; 6],
}

impl From<PciError> for ProbeError {
    fn from(value: PciError) -> Self {
        match value {
            PciError::NotVirtio => Self::NotVirtio,
            PciError::InvalidBar | PciError::AddressOverflow => Self::InvalidBar,
            PciError::UnsupportedTransport
            | PciError::MissingCommonCapability
            | PciError::MissingNotifyCapability
            | PciError::InvalidCapabilityList
            | PciError::DuplicateCapability
            | PciError::InvalidConfigOffset => Self::UnsupportedTransport,
            PciError::InvalidQueueCount => Self::CapacityExceeded,
        }
    }
}

/// Pure admission/translation layer between bounded PCI enumeration and the
/// validated modern VirtIO PCI transport. It performs no MMIO writes; the
/// platform-specific register-access layer owns that step.
pub struct VirtioPciProbe;

impl VirtioPciProbe {
    pub const fn classify(function: &PciFunction) -> Result<VirtioDeviceKind, ProbeError> {
        if function.vendor_id != VIRTIO_VENDOR_ID {
            return Err(ProbeError::NotVirtio);
        }
        Ok(match function.device_id {
            0x1041 => VirtioDeviceKind::Network,
            0x1042 => VirtioDeviceKind::Block,
            _ => VirtioDeviceKind::Unknown,
        })
    }

    /// Prepare a transport from the device's own capability list.
    ///
    /// `config` is the caller's 256-byte config-space snapshot for
    /// `function`; `bar_sizes` are the platform-sized BAR lengths
    /// (0 = unassigned/unsized). Common/notify/device/ISR windows
    /// are resolved from the BAR index and offset each capability
    /// actually names — there is no BAR0/BAR1 assumption — and any
    /// missing capability, snapshot/function mismatch, overlapping
    /// or wrapping BAR window, or region (VirtIO or MSI-X
    /// table/PBA) that does not fit an assigned memory BAR
    /// fails closed.
    pub fn prepare(
        function: PciFunction,
        config: &[u8],
        bar_sizes: [u64; 6],
        features: VirtioFeatures,
        queue_limit: u16,
    ) -> Result<(VirtioDeviceKind, VirtioPciTransport), ProbeError> {
        let kind = Self::classify(&function)?;
        if function.header_type != 0
            || function.bar0 != function.bars[0]
            || function.bar1 != function.bars[1]
        {
            return Err(ProbeError::InvalidBar);
        }
        // The snapshot must describe this exact function: same
        // device and the same BAR registers enumeration decoded,
        // otherwise capability offsets would be applied to the
        // wrong windows.
        if config.len() < 256
            || u16::from_le_bytes([config[0x02], config[0x03]]) != function.device_id
            || (0..6).any(|index| {
                let at = 0x10 + 4 * index;
                u32::from_le_bytes([config[at], config[at + 1], config[at + 2], config[at + 3]])
                    != function.bars[index]
            })
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let regions = parse_virtio_pci_capabilities(config).map_err(ProbeError::from)?;
        // Validate the BAR windows themselves, not only the regions
        // resolved inside them: overlapping or address-wrapping BAR
        // windows make decode ambiguous even when the resolved
        // regions happen to be disjoint. collect_inputs enforces
        // this while sizing; the pure path must not admit what the
        // platform path rejects.
        Self::validate_bar_windows(&function, &bar_sizes)?;
        // MSI-X table/PBA windows get the same BAR resolution as
        // the VirtIO regions: the parser proved BIR range,
        // non-wrapping extents, and same-BAR disjointness, but
        // only this layer knows whether each BIR names an
        // assigned memory BAR (not I/O, reserved, a 64-bit BAR's
        // upper slot, or an absent/zero-size BAR) and whether
        // offset+length fits that BAR's sized length. The device
        // must not be admitted with interrupt windows that would
        // fault or alias when programmed, even though this
        // transport does not program MSI-X yet. Resolved windows
        // cannot alias the VirtIO regions: same-BAR disjointness
        // is the parser's proof, and validate_bar_windows has
        // already rejected overlapping assigned BAR windows.
        if let Some(msix) = regions.msix {
            Self::resolve_region(&function, msix.table, &bar_sizes)?;
            Self::resolve_region(&function, msix.pba, &bar_sizes)?;
        }
        let caps = VirtioPciCapabilities {
            common_cfg: Self::resolve_region(&function, regions.common, &bar_sizes)?,
            notify_cfg: Self::resolve_region(&function, regions.notify.region, &bar_sizes)?,
            device_cfg: regions
                .device
                .map(|region| Self::resolve_region(&function, region, &bar_sizes))
                .transpose()?,
            isr_cfg: regions
                .isr
                .map(|region| Self::resolve_region(&function, region, &bar_sizes))
                .transpose()?,
            notify_off_multiplier: regions.notify.notify_off_multiplier,
            is_modern: true,
        };
        let transport = VirtioPciTransport::new(function_id(function), caps, features, queue_limit)
            .map_err(ProbeError::from)?;
        Ok((kind, transport))
    }

    /// Platform caller for `prepare`: read the 256-byte config
    /// snapshot for `function` through `config_space`, size every
    /// BAR with the standard write-all-ones probe, and validate
    /// the resulting windows. Decode (command bits 0/1) is
    /// disabled while BARs are probed; every BAR and the command
    /// register are restored to their original values and the
    /// restore is read-back verified, on success and on failure.
    /// Fails closed on a snapshot that does not match the
    /// enumerated function, non-contiguous sizing masks, and
    /// assigned BAR windows that are misaligned, wrap, or overlap
    /// another BAR in the same address space.
    pub fn collect_inputs<C: ConfigSpace>(
        config_space: &mut C,
        function: &PciFunction,
    ) -> Result<VirtioProbeInputs, ProbeError> {
        Self::classify(function)?;
        if function.header_type != 0
            || function.device >= 32
            || function.function >= 8
            || function.bar0 != function.bars[0]
            || function.bar1 != function.bars[1]
        {
            return Err(ProbeError::InvalidBar);
        }
        let mut config = [0u8; 256];
        for index in 0..64 {
            let value = config_space
                .read32(
                    function.bus,
                    function.device,
                    function.function,
                    (index * 4) as u8,
                )
                .map_err(|_| ProbeError::ConfigAccessFailed)?;
            config[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        // The snapshot must be this exact function before any BAR
        // is touched; sizing a different function than the one
        // whose capabilities will be parsed would be unsound.
        if u16::from_le_bytes([config[0x00], config[0x01]]) != function.vendor_id
            || u16::from_le_bytes([config[0x02], config[0x03]]) != function.device_id
            || config[0x0e] & 0x7f != 0
            || (0..6).any(|index| {
                let at = 0x10 + 4 * index;
                u32::from_le_bytes([config[at], config[at + 1], config[at + 2], config[at + 3]])
                    != function.bars[index]
            })
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let command = u16::from_le_bytes([config[0x04], config[0x05]]);
        // Disable I/O + memory decode while BARs hold all-ones so
        // the device cannot claim transactions at the probe mask.
        // Only the command half is written (status half zero) so
        // write-1-to-clear status bits are never cleared.
        Self::write_command(config_space, function, command & !0x3)?;
        let sized = Self::size_bars(config_space, function)
            .and_then(|sizes| Self::validate_bar_windows(function, &sizes).map(|()| sizes));
        let restored = Self::write_command(config_space, function, command);
        match (sized, restored) {
            (Ok(bar_sizes), Ok(())) => Ok(VirtioProbeInputs { config, bar_sizes }),
            (Err(error), Ok(())) => Err(error),
            // A failed command restore leaves decode state unknown:
            // report that over any sizing result.
            (_, Err(error)) => Err(error),
        }
    }

    /// Collect the snapshot + BAR sizes from the platform config
    /// space and prepare the transport in one call.
    pub fn prepare_from_config_space<C: ConfigSpace>(
        config_space: &mut C,
        function: PciFunction,
        features: VirtioFeatures,
        queue_limit: u16,
    ) -> Result<(VirtioDeviceKind, VirtioPciTransport), ProbeError> {
        let inputs = Self::collect_inputs(config_space, &function)?;
        Self::prepare(
            function,
            &inputs.config,
            inputs.bar_sizes,
            features,
            queue_limit,
        )
    }

    fn write_command<C: ConfigSpace>(
        config_space: &mut C,
        function: &PciFunction,
        command: u16,
    ) -> Result<(), ProbeError> {
        config_space
            .write32(
                function.bus,
                function.device,
                function.function,
                0x04,
                command as u32,
            )
            .map_err(|_| ProbeError::ConfigAccessFailed)?;
        let readback = config_space
            .read32(function.bus, function.device, function.function, 0x04)
            .map_err(|_| ProbeError::ConfigAccessFailed)?;
        if readback as u16 != command {
            return Err(ProbeError::ConfigAccessFailed);
        }
        Ok(())
    }

    fn size_bars<C: ConfigSpace>(
        config_space: &mut C,
        function: &PciFunction,
    ) -> Result<[u64; 6], ProbeError> {
        let mut sizes = [0u64; 6];
        let mut index = 0;
        while index < 6 {
            let (size, width) = Self::size_one_bar(config_space, function, index)?;
            sizes[index] = size;
            index += width;
        }
        Ok(sizes)
    }

    /// Size BAR `index`, returning its length and slot width
    /// (2 for a 64-bit BAR, whose upper slot is probed and
    /// restored with it). The original value(s) are always
    /// restored and read-back verified before returning.
    fn size_one_bar<C: ConfigSpace>(
        config_space: &mut C,
        function: &PciFunction,
        index: usize,
    ) -> Result<(u64, usize), ProbeError> {
        let offset = (0x10 + 4 * index) as u8;
        let original = function.bars[index];
        let probed = (|| {
            config_space
                .write32(
                    function.bus,
                    function.device,
                    function.function,
                    offset,
                    u32::MAX,
                )
                .map_err(|_| ProbeError::ConfigAccessFailed)?;
            let mask_low = config_space
                .read32(function.bus, function.device, function.function, offset)
                .map_err(|_| ProbeError::ConfigAccessFailed)?;
            if mask_low == 0 {
                return Ok((0, 1));
            }
            if mask_low & 1 != 0 {
                // I/O BAR: address bits are 31:2.
                if mask_low & !0x3 == 0 {
                    return Err(ProbeError::InvalidBar);
                }
                let mask = (mask_low & !0x3) as u64 | 0xffff_ffff_0000_0000;
                return Ok((Self::decode_bar_size(mask, true)?, 1));
            }
            match (mask_low >> 1) & 0x3 {
                0 => {
                    if mask_low & !0xf == 0 {
                        return Err(ProbeError::InvalidBar);
                    }
                    let mask = (mask_low & !0xf) as u64 | 0xffff_ffff_0000_0000;
                    Ok((Self::decode_bar_size(mask, false)?, 1))
                }
                2 => {
                    if index + 1 >= 6 {
                        return Err(ProbeError::InvalidBar);
                    }
                    let upper_offset = offset + 4;
                    config_space
                        .write32(
                            function.bus,
                            function.device,
                            function.function,
                            upper_offset,
                            u32::MAX,
                        )
                        .map_err(|_| ProbeError::ConfigAccessFailed)?;
                    let mask_high = config_space
                        .read32(
                            function.bus,
                            function.device,
                            function.function,
                            upper_offset,
                        )
                        .map_err(|_| ProbeError::ConfigAccessFailed);
                    // Restore the upper half even if its mask read
                    // failed; the low half is restored by the caller
                    // path below either way.
                    let restored = Self::restore_bar(
                        config_space,
                        function,
                        upper_offset,
                        function.bars[index + 1],
                    );
                    let mask_high = mask_high?;
                    restored?;
                    let mask = ((mask_high as u64) << 32) | (mask_low & !0xf) as u64;
                    Ok((Self::decode_bar_size(mask, false)?, 2))
                }
                // Reserved BAR types cannot be sized; leave size 0
                // so capability resolution rejects them if named.
                _ => Ok((0, 1)),
            }
        })();
        let restored = Self::restore_bar(config_space, function, offset, original);
        match (probed, restored) {
            (Ok(result), Ok(())) => Ok(result),
            (Err(error), Ok(())) => Err(error),
            (_, Err(error)) => Err(error),
        }
    }

    fn restore_bar<C: ConfigSpace>(
        config_space: &mut C,
        function: &PciFunction,
        offset: u8,
        original: u32,
    ) -> Result<(), ProbeError> {
        config_space
            .write32(
                function.bus,
                function.device,
                function.function,
                offset,
                original,
            )
            .map_err(|_| ProbeError::ConfigAccessFailed)?;
        let readback = config_space
            .read32(function.bus, function.device, function.function, offset)
            .map_err(|_| ProbeError::ConfigAccessFailed)?;
        if readback != original {
            return Err(ProbeError::InvalidBar);
        }
        Ok(())
    }

    /// Decode a write-all-ones BAR mask (flag bits already
    /// cleared, upper bits all-ones for a 32-bit BAR) into a
    /// length. Pure and fail-closed: a zero mask is an
    /// unimplemented BAR (length 0); any other mask must be a
    /// contiguous run of high bits giving a power-of-two length
    /// of at least 16 bytes (memory) or 4 bytes (I/O).
    pub fn decode_bar_size(mask: u64, is_io: bool) -> Result<u64, ProbeError> {
        if mask == 0 {
            return Ok(0);
        }
        let size = (!mask).wrapping_add(1);
        let minimum = if is_io { 4 } else { 16 };
        if size < minimum || !size.is_power_of_two() || mask != !(size - 1) {
            return Err(ProbeError::InvalidBar);
        }
        Ok(size)
    }

    /// Validate sized BAR windows against each other: assigned
    /// BARs must be power-of-two sized, base-aligned, and
    /// non-wrapping, and no two assigned BARs in the same
    /// address space (memory vs I/O) may overlap. The sizes
    /// themselves must be ones BAR sizing could have produced
    /// (`decode_bar_size`): zero, or a power of two of at least
    /// 16 bytes (memory) / 4 bytes (I/O) — and exactly zero for
    /// reserved BAR types and for the upper slot of a 64-bit
    /// BAR, which sizing never sizes. `prepare` takes sizes
    /// from its caller, so without this the pure path would
    /// admit size tables `collect_inputs` can never return.
    /// Unassigned BARs (base 0) are left for capability
    /// resolution to reject if a capability names them; an
    /// assigned base with a zero sized length is inconsistent
    /// and fails here.
    pub fn validate_bar_windows(
        function: &PciFunction,
        bar_sizes: &[u64; 6],
    ) -> Result<(), ProbeError> {
        // (is_io, start, end) for assigned BARs seen so far.
        let mut windows = [(false, 0u64, 0u64); 6];
        let mut count = 0;
        let mut index = 0;
        while index < 6 {
            let raw = function.bars[index];
            let size = bar_sizes[index];
            let is_io = raw & 1 != 0;
            let is_64bit = is_64bit_memory_bar(raw);
            if !is_io && !is_64bit && (raw >> 1) & 0x3 != 0 {
                // Reserved type: sizing leaves its length at 0.
                if size != 0 {
                    return Err(ProbeError::InvalidBar);
                }
                index += 1;
                continue;
            }
            if is_64bit {
                // The walk jumps over the upper slot below, so its
                // (always-zero) sized length is checked here, at
                // the BAR that owns it.
                if index + 1 >= 6 || bar_sizes[index + 1] != 0 {
                    return Err(ProbeError::InvalidBar);
                }
            }
            let minimum = if is_io { 4 } else { 16 };
            if size != 0 && (size < minimum || !size.is_power_of_two()) {
                return Err(ProbeError::InvalidBar);
            }
            let base = if is_io {
                (raw & !0x3) as u64
            } else if is_64bit {
                if index + 1 >= 6 {
                    return Err(ProbeError::InvalidBar);
                }
                ((function.bars[index + 1] as u64) << 32) | (raw & !0xf) as u64
            } else {
                (raw & !0xf) as u64
            };
            if base != 0 {
                if size == 0 || !size.is_power_of_two() || base & (size - 1) != 0 {
                    return Err(ProbeError::InvalidBar);
                }
                let end = base.checked_add(size).ok_or(ProbeError::InvalidBar)?;
                for &(other_io, other_start, other_end) in &windows[..count] {
                    if other_io == is_io && base < other_end && other_start < end {
                        return Err(ProbeError::InvalidBar);
                    }
                }
                windows[count] = (is_io, base, end);
                count += 1;
            }
            index += if is_64bit { 2 } else { 1 };
        }
        Ok(())
    }

    /// Resolve one capability region to an absolute window inside
    /// the BAR it names. Fails closed on: BAR index past BAR5, a
    /// region naming the upper half of a 64-bit BAR, I/O or
    /// reserved BAR types, an unassigned/unsized, sub-16-byte, or
    /// non-power-of-two BAR, a BAR base misaligned to its size, and a region that
    /// overflows or extends past the end of its BAR. A genuine
    /// 64-bit memory BAR is decoded with its upper half.
    pub fn resolve_region(
        function: &PciFunction,
        region: VirtioCapRegion,
        bar_sizes: &[u64; 6],
    ) -> Result<Bar, ProbeError> {
        let index = region.bar as usize;
        if index >= function.bars.len() || region.length == 0 {
            return Err(ProbeError::InvalidBar);
        }
        // The slot after a 64-bit BAR holds its upper address bits,
        // not an independent BAR a capability may point into.
        if index > 0 && is_64bit_memory_bar(function.bars[index - 1]) {
            return Err(ProbeError::InvalidBar);
        }
        let raw = function.bars[index];
        // Modern VirtIO capability structures live in memory BARs.
        if raw & 1 != 0 {
            return Err(ProbeError::InvalidBar);
        }
        let base = match (raw >> 1) & 0x3 {
            0 => (raw & !0xf) as u64,
            2 if index + 1 < function.bars.len() => {
                ((function.bars[index + 1] as u64) << 32) | (raw & !0xf) as u64
            }
            // 1/3 reserved; 2 in BAR5 has no upper half.
            _ => return Err(ProbeError::InvalidBar),
        };
        let bar_size = bar_sizes[index];
        // Memory BARs are at least 16 bytes (see decode_bar_size);
        // a smaller supplied size cannot come from real sizing.
        if base == 0 || bar_size < 16 || !bar_size.is_power_of_two() || base & (bar_size - 1) != 0 {
            return Err(ProbeError::InvalidBar);
        }
        let region_end = (region.offset as u64)
            .checked_add(region.length as u64)
            .ok_or(ProbeError::InvalidBar)?;
        if region_end > bar_size {
            return Err(ProbeError::InvalidBar);
        }
        let bar = Bar {
            base: base
                .checked_add(region.offset as u64)
                .ok_or(ProbeError::InvalidBar)?,
            size: region.length as u64,
            is_io: false,
            prefetchable: raw & 0x8 != 0,
        };
        bar.validate().map_err(|_| ProbeError::InvalidBar)?;
        Ok(bar)
    }
}

const fn is_64bit_memory_bar(raw: u32) -> bool {
    raw & 1 == 0 && (raw >> 1) & 0x3 == 2
}

const fn function_id(function: PciFunction) -> PciId {
    PciId {
        vendor: function.vendor_id,
        device: function.device_id,
        class: function.class_code,
        subclass: function.subclass,
        prog_if: function.prog_if,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::virtio_pci::{
        PCI_CAP_ID_VENDOR, VIRTIO_PCI_CAP_COMMON_CFG, VIRTIO_PCI_CAP_DEVICE_CFG,
        VIRTIO_PCI_CAP_ISR_CFG, VIRTIO_PCI_CAP_NOTIFY_CFG,
    };

    /// Common/notify in BAR2, device/ISR in prefetchable BAR4;
    /// BAR0/BAR1 unassigned, proving no fixed-BAR assumption.
    const fn network_function() -> PciFunction {
        PciFunction {
            bus: 0,
            device: 5,
            function: 0,
            vendor_id: VIRTIO_VENDOR_ID,
            device_id: 0x1041,
            class_code: 0x02,
            subclass: 0,
            prog_if: 0,
            header_type: 0,
            multifunction: false,
            bar0: 0,
            bar1: 0,
            bars: [0, 0, 0x4000, 0, 0x6008, 0],
        }
    }

    const BAR_SIZES: [u64; 6] = [0, 0, 0x2000, 0, 0x1000, 0];

    fn put_cap(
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

    fn config_for(function: &PciFunction) -> [u8; 256] {
        let mut config = [0u8; 256];
        config[0x00..0x02].copy_from_slice(&function.vendor_id.to_le_bytes());
        config[0x02..0x04].copy_from_slice(&function.device_id.to_le_bytes());
        config[0x06..0x08].copy_from_slice(&(1u16 << 4).to_le_bytes());
        for (index, bar) in function.bars.iter().enumerate() {
            config[0x10 + 4 * index..0x14 + 4 * index].copy_from_slice(&bar.to_le_bytes());
        }
        config[0x34] = 0x40;
        put_cap(
            &mut config,
            0x40,
            0x50,
            16,
            VIRTIO_PCI_CAP_COMMON_CFG,
            2,
            0x40,
            56,
        );
        put_cap(
            &mut config,
            0x50,
            0x64,
            20,
            VIRTIO_PCI_CAP_NOTIFY_CFG,
            2,
            0x1000,
            0x100,
        );
        config[0x50 + 16..0x50 + 20].copy_from_slice(&4u32.to_le_bytes());
        put_cap(
            &mut config,
            0x64,
            0x74,
            16,
            VIRTIO_PCI_CAP_DEVICE_CFG,
            4,
            0x20,
            0x40,
        );
        put_cap(
            &mut config,
            0x74,
            0,
            16,
            VIRTIO_PCI_CAP_ISR_CFG,
            4,
            0x100,
            1,
        );
        config
    }

    fn prepare(
        function: PciFunction,
        config: &[u8],
    ) -> Result<(VirtioDeviceKind, VirtioPciTransport), ProbeError> {
        VirtioPciProbe::prepare(function, config, BAR_SIZES, VirtioFeatures::VERSION_1, 4)
    }

    #[test]
    fn classifies_supported_virtio_devices() {
        assert_eq!(
            VirtioPciProbe::classify(&network_function()),
            Ok(VirtioDeviceKind::Network)
        );
        let block = PciFunction {
            device_id: 0x1042,
            ..network_function()
        };
        assert_eq!(
            VirtioPciProbe::classify(&block),
            Ok(VirtioDeviceKind::Block)
        );
    }

    #[test]
    fn rejects_non_virtio_before_transport_creation() {
        let non_virtio = PciFunction {
            vendor_id: 0x1234,
            ..network_function()
        };
        assert_eq!(
            VirtioPciProbe::classify(&non_virtio),
            Err(ProbeError::NotVirtio)
        );
    }

    #[test]
    fn resolves_regions_from_capabilities_not_bar0_bar1() {
        let function = network_function();
        let (kind, mut transport) = prepare(function, &config_for(&function)).unwrap();
        assert_eq!(kind, VirtioDeviceKind::Network);
        assert_eq!(transport.caps.common_cfg.base, 0x4040);
        assert_eq!(transport.caps.common_cfg.size, 56);
        assert_eq!(transport.caps.notify_cfg.base, 0x5000);
        assert_eq!(transport.caps.notify_off_multiplier, 4);
        assert_eq!(transport.caps.device_cfg.unwrap().base, 0x6020);
        assert!(transport.caps.device_cfg.unwrap().prefetchable);
        assert_eq!(transport.caps.isr_cfg.unwrap().base, 0x6100);
        transport.negotiate(VirtioFeatures::VERSION_1).unwrap();
        transport.configure_queue_count(2).unwrap();
        transport.ready().unwrap();
    }

    #[test]
    fn resolves_64bit_bar_with_upper_half() {
        let mut function = network_function();
        // BAR2 = 64-bit memory BAR at 0x1_0000_4000, BAR3 = upper.
        function.bars[2] = 0x4004;
        function.bars[3] = 0x1;
        let (_, transport) = prepare(function, &config_for(&function)).unwrap();
        assert_eq!(transport.caps.common_cfg.base, 0x1_0000_4040);
        assert_eq!(transport.caps.notify_cfg.base, 0x1_0000_5000);
    }

    #[test]
    fn rejects_missing_capabilities() {
        let function = network_function();
        // No capability list at all.
        let mut config = config_for(&function);
        config[0x34] = 0;
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
        // Common only: notify missing.
        let mut config = config_for(&function);
        config[0x40 + 1] = 0;
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
        // Short snapshot.
        assert_eq!(
            prepare(function, &config_for(&function)[..128]),
            Err(ProbeError::UnsupportedTransport)
        );
    }

    #[test]
    fn rejects_invalid_bar_index_and_offset() {
        let function = network_function();
        // Capability names BAR6, which does not exist.
        let mut config = config_for(&function);
        config[0x40 + 4] = 6;
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
        // Direct resolution also fails closed on a bad index.
        assert_eq!(
            VirtioPciProbe::resolve_region(
                &function,
                VirtioCapRegion {
                    bar: 6,
                    offset: 0,
                    length: 56
                },
                &BAR_SIZES
            ),
            Err(ProbeError::InvalidBar)
        );
        // Notify offset past the end of BAR2 (size 0x2000).
        let mut config = config_for(&function);
        config[0x50 + 8..0x50 + 12].copy_from_slice(&0x2000u32.to_le_bytes());
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        // Region length extending past its BAR (ISR in BAR4).
        let mut config = config_for(&function);
        config[0x74 + 12..0x74 + 16].copy_from_slice(&0xf01u32.to_le_bytes());
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        // Unaligned common offset (parser alignment rule).
        let mut config = config_for(&function);
        config[0x40 + 8..0x40 + 12].copy_from_slice(&0x42u32.to_le_bytes());
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
    }

    #[test]
    fn rejects_io_reserved_unassigned_and_upper_half_bars() {
        // I/O BAR named by the common capability.
        let mut function = network_function();
        function.bars[2] = 0x4001;
        assert_eq!(
            prepare(function, &config_for(&function)),
            Err(ProbeError::InvalidBar)
        );
        // Reserved BAR type.
        let mut function = network_function();
        function.bars[2] = 0x4002;
        assert_eq!(
            prepare(function, &config_for(&function)),
            Err(ProbeError::InvalidBar)
        );
        // Unassigned BAR (base 0) and unsized BAR.
        let mut function = network_function();
        function.bars[2] = 0;
        assert_eq!(
            prepare(function, &config_for(&function)),
            Err(ProbeError::InvalidBar)
        );
        let function = network_function();
        assert_eq!(
            VirtioPciProbe::prepare(
                function,
                &config_for(&function),
                [0; 6],
                VirtioFeatures::VERSION_1,
                4,
            ),
            Err(ProbeError::InvalidBar)
        );
        // Notify pointing into BAR3, the upper half of 64-bit BAR2.
        let mut function = network_function();
        function.bars[2] = 0x4004;
        function.bars[3] = 0x1;
        let mut config = config_for(&function);
        config[0x50 + 4] = 3;
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        // 64-bit BAR in BAR5 has no upper half.
        let mut function = network_function();
        function.bars[2] = 0;
        function.bars[5] = 0x6004;
        let mut config = config_for(&function);
        config[0x40 + 4] = 5;
        config[0x50 + 4] = 5;
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
    }

    #[test]
    fn rejects_snapshot_function_mismatch() {
        let function = network_function();
        // Snapshot BARs differ from enumeration (stale snapshot).
        let mut config = config_for(&function);
        config[0x18..0x1c].copy_from_slice(&0x9000u32.to_le_bytes());
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
        // Snapshot is for a different device.
        let mut config = config_for(&function);
        config[0x02..0x04].copy_from_slice(&0x1042u16.to_le_bytes());
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
    }

    /// Fake config space with real BAR sizing semantics: writing
    /// all-ones to a BAR reads back its mask; any other write is
    /// stored verbatim so a missing restore is observable.
    struct FakeConfigSpace {
        config: [u8; 256],
        masks: [u32; 6],
        fail_write_offset: Option<u8>,
        write_count: usize,
        bar_write_with_decode_enabled: bool,
    }

    impl FakeConfigSpace {
        fn new(function: &PciFunction) -> Self {
            let mut config = config_for(function);
            // Command: memory decode + bus mastering enabled.
            config[0x04..0x06].copy_from_slice(&0x0006u16.to_le_bytes());
            Self {
                config,
                // BAR2: 0x2000 bytes, BAR4: 0x1000 prefetchable.
                masks: [0, 0, 0xffff_e000, 0, 0xffff_f008, 0],
                fail_write_offset: None,
                write_count: 0,
                bar_write_with_decode_enabled: false,
            }
        }

        fn dword(&self, offset: u8) -> u32 {
            let at = offset as usize;
            u32::from_le_bytes([
                self.config[at],
                self.config[at + 1],
                self.config[at + 2],
                self.config[at + 3],
            ])
        }
    }

    impl ConfigSpace for FakeConfigSpace {
        fn read32(
            &mut self,
            _bus: u8,
            _device: u8,
            _function: u8,
            offset: u8,
        ) -> Result<u32, super::super::pci::PciError> {
            Ok(self.dword(offset))
        }

        fn write32(
            &mut self,
            _bus: u8,
            _device: u8,
            _function: u8,
            offset: u8,
            value: u32,
        ) -> Result<(), super::super::pci::PciError> {
            if self.fail_write_offset == Some(offset) {
                return Err(super::super::pci::PciError::ConfigWriteFailed);
            }
            self.write_count += 1;
            let stored = if (0x10..0x28).contains(&offset) {
                if self.dword(0x04) & 0x3 != 0 {
                    self.bar_write_with_decode_enabled = true;
                }
                if value == u32::MAX {
                    self.masks[(offset - 0x10) as usize / 4]
                } else {
                    value
                }
            } else if offset == 0x04 {
                // Only the command half is writable here.
                (self.dword(0x04) & 0xffff_0000) | (value & 0xffff)
            } else {
                value
            };
            let at = offset as usize;
            self.config[at..at + 4].copy_from_slice(&stored.to_le_bytes());
            Ok(())
        }
    }

    #[test]
    fn collect_inputs_sizes_bars_and_restores_config() {
        let function = network_function();
        let mut space = FakeConfigSpace::new(&function);
        let inputs = VirtioPciProbe::collect_inputs(&mut space, &function).unwrap();
        assert_eq!(inputs.bar_sizes, BAR_SIZES);
        assert_eq!(inputs.config[0x34], 0x40);
        // BARs and command restored, decode was off while probing.
        assert_eq!(space.dword(0x18), 0x4000);
        assert_eq!(space.dword(0x20), 0x6008);
        assert_eq!(space.dword(0x04) as u16, 0x0006);
        assert!(!space.bar_write_with_decode_enabled);
    }

    #[test]
    fn prepare_from_config_space_resolves_capability_windows() {
        let function = network_function();
        let mut space = FakeConfigSpace::new(&function);
        let (kind, transport) = VirtioPciProbe::prepare_from_config_space(
            &mut space,
            function,
            VirtioFeatures::VERSION_1,
            4,
        )
        .unwrap();
        assert_eq!(kind, VirtioDeviceKind::Network);
        assert_eq!(transport.caps.common_cfg.base, 0x4040);
        assert_eq!(transport.caps.notify_cfg.base, 0x5000);
        assert_eq!(transport.caps.device_cfg.unwrap().base, 0x6020);
        assert_eq!(transport.caps.isr_cfg.unwrap().base, 0x6100);
    }

    #[test]
    fn collect_inputs_sizes_64bit_bar_with_upper_half() {
        let mut function = network_function();
        function.bars[2] = 0x4004;
        function.bars[3] = 0x1;
        let mut space = FakeConfigSpace::new(&function);
        space.masks[2] = 0xffff_e004;
        space.masks[3] = u32::MAX;
        let inputs = VirtioPciProbe::collect_inputs(&mut space, &function).unwrap();
        assert_eq!(inputs.bar_sizes[2], 0x2000);
        assert_eq!(inputs.bar_sizes[3], 0);
        assert_eq!(space.dword(0x18), 0x4004);
        assert_eq!(space.dword(0x1c), 0x1);
    }

    #[test]
    fn collect_inputs_rejects_noncontiguous_mask_and_restores() {
        let function = network_function();
        let mut space = FakeConfigSpace::new(&function);
        // Hole in the mask: not a power-of-two window.
        space.masks[2] = 0xff00_e000;
        assert_eq!(
            VirtioPciProbe::collect_inputs(&mut space, &function),
            Err(ProbeError::InvalidBar)
        );
        assert_eq!(space.dword(0x18), 0x4000);
        assert_eq!(space.dword(0x04) as u16, 0x0006);
    }

    #[test]
    fn collect_inputs_rejects_overlapping_bar_windows() {
        let mut function = network_function();
        // BAR4 window [0x5000, 0x6000) overlaps BAR2 [0x4000, 0x6000).
        function.bars[4] = 0x5008;
        let mut space = FakeConfigSpace::new(&function);
        assert_eq!(
            VirtioPciProbe::collect_inputs(&mut space, &function),
            Err(ProbeError::InvalidBar)
        );
        assert_eq!(space.dword(0x20), 0x5008);
        assert_eq!(space.dword(0x04) as u16, 0x0006);
    }

    #[test]
    fn collect_inputs_write_failure_restores_prior_bars_and_command() {
        let function = network_function();
        let mut space = FakeConfigSpace::new(&function);
        // BAR4 sizing write fails after BAR2 was already probed.
        space.fail_write_offset = Some(0x20);
        assert_eq!(
            VirtioPciProbe::collect_inputs(&mut space, &function),
            Err(ProbeError::ConfigAccessFailed)
        );
        assert_eq!(space.dword(0x18), 0x4000);
        assert_eq!(space.dword(0x20), 0x6008);
        assert_eq!(space.dword(0x04) as u16, 0x0006);
    }

    #[test]
    fn collect_inputs_snapshot_mismatch_touches_no_bars() {
        let function = network_function();
        let mut space = FakeConfigSpace::new(&function);
        space.config[0x02..0x04].copy_from_slice(&0x1042u16.to_le_bytes());
        assert_eq!(
            VirtioPciProbe::collect_inputs(&mut space, &function),
            Err(ProbeError::UnsupportedTransport)
        );
        assert_eq!(space.write_count, 0);
    }

    #[test]
    fn decode_bar_size_is_fail_closed() {
        assert_eq!(VirtioPciProbe::decode_bar_size(0, false), Ok(0));
        assert_eq!(
            VirtioPciProbe::decode_bar_size(0xffff_ffff_ffff_f000, false),
            Ok(0x1000)
        );
        assert_eq!(
            VirtioPciProbe::decode_bar_size(0xffff_ffff_ffff_ff00, true),
            Ok(0x100)
        );
        // Non-contiguous mask and sub-minimum memory window.
        assert_eq!(
            VirtioPciProbe::decode_bar_size(0xffff_ffff_ff00_e000, false),
            Err(ProbeError::InvalidBar)
        );
        assert_eq!(
            VirtioPciProbe::decode_bar_size(0xffff_ffff_ffff_fff8, false),
            Err(ProbeError::InvalidBar)
        );
    }

    #[test]
    fn prepare_rejects_overlapping_and_wrapping_bar_windows() {
        // BAR4 window [0x5000, 0x6000) overlaps BAR2 [0x4000,
        // 0x6000), while the resolved regions themselves stay
        // disjoint (device/ISR moved to BAR4+0x800/0x900). BAR
        // decode is ambiguous even when today's regions do not
        // collide; collect_inputs already rejects this, so the
        // pure prepare path must not admit it either.
        let mut function = network_function();
        function.bars[4] = 0x5008;
        let mut config = config_for(&function);
        config[0x64 + 8..0x64 + 12].copy_from_slice(&0x800u32.to_le_bytes());
        config[0x74 + 8..0x74 + 12].copy_from_slice(&0x900u32.to_le_bytes());
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        // A 64-bit BAR2 whose window wraps the top of the address
        // space (base 0xffff_ffff_ffff_e000, size 0x2000): the
        // resolved common/notify windows near its start do not
        // themselves wrap, but the BAR window does.
        let mut function = network_function();
        function.bars[2] = 0xffff_e004;
        function.bars[3] = 0xffff_ffff;
        let config = config_for(&function);
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
    }

    #[test]
    fn prepare_rejects_bar_sizes_sizing_could_never_produce() {
        // Nonzero size in the upper slot of a 64-bit BAR: sizing
        // leaves it 0, and the window walk jumps over the slot, so
        // this must be checked at the 64-bit BAR itself.
        let mut function = network_function();
        function.bars[2] = 0x4004;
        function.bars[3] = 0x1;
        let mut sizes = BAR_SIZES;
        sizes[3] = 0x1000;
        assert_eq!(
            VirtioPciProbe::prepare(
                function,
                &config_for(&function),
                sizes,
                VirtioFeatures::VERSION_1,
                4,
            ),
            Err(ProbeError::InvalidBar)
        );
        // Sub-minimum memory BAR (8 bytes; sizing enforces >= 16)
        // actually named by the device/ISR capabilities.
        let function = network_function();
        let mut config = config_for(&function);
        config[0x64 + 8..0x64 + 12].copy_from_slice(&0u32.to_le_bytes());
        config[0x64 + 12..0x64 + 16].copy_from_slice(&4u32.to_le_bytes());
        config[0x74 + 8..0x74 + 12].copy_from_slice(&4u32.to_le_bytes());
        let mut sizes = BAR_SIZES;
        sizes[4] = 8;
        assert_eq!(
            VirtioPciProbe::prepare(function, &config, sizes, VirtioFeatures::VERSION_1, 4),
            Err(ProbeError::InvalidBar)
        );
        // Direct resolution must not admit it either.
        assert_eq!(
            VirtioPciProbe::resolve_region(
                &function,
                VirtioCapRegion {
                    bar: 4,
                    offset: 4,
                    length: 1
                },
                &sizes
            ),
            Err(ProbeError::InvalidBar)
        );
        // Reserved BAR type carrying a size (sizing leaves it 0),
        // a non-power-of-two size on an unassigned BAR, and a
        // sub-minimum I/O BAR (2 bytes; sizing enforces >= 4) are
        // likewise impossible sizing outputs.
        for (bar0, size) in [(0x1002, 0x1000), (0, 3), (0x1001, 2)] {
            let mut function = network_function();
            function.bar0 = bar0;
            function.bars[0] = bar0;
            let mut sizes = BAR_SIZES;
            sizes[0] = size;
            assert_eq!(
                VirtioPciProbe::prepare(
                    function,
                    &config_for(&function),
                    sizes,
                    VirtioFeatures::VERSION_1,
                    4,
                ),
                Err(ProbeError::InvalidBar),
                "bar0={bar0:#x} size={size:#x}"
            );
        }
    }

    /// Append an MSI-X capability (4 vectors: 64-byte table,
    /// 8-byte PBA) after the ISR capability in the fixture.
    /// `table`/`pba` are raw offset|BIR dwords.
    fn with_msix(config: &mut [u8; 256], table: u32, pba: u32) {
        config[0x74 + 1] = 0x84;
        config[0x84] = 0x11; // PCI_CAP_ID_MSIX
        config[0x85] = 0;
        config[0x86..0x88].copy_from_slice(&3u16.to_le_bytes());
        config[0x88..0x8c].copy_from_slice(&table.to_le_bytes());
        config[0x8c..0x90].copy_from_slice(&pba.to_le_bytes());
    }

    #[test]
    fn msix_windows_must_fit_a_real_memory_bar() {
        let function = network_function();
        // Valid, exact-fit boundaries: table ends exactly at the
        // end of BAR2 (0x1fc0 + 64 = 0x2000), PBA ends exactly at
        // the end of BAR4 (0xff8 + 8 = 0x1000, BIR 4).
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4);
        assert!(prepare(function, &config).is_ok());
        // Table extending past its BAR, and PBA starting at the
        // very end of its BAR: the parser proves disjointness but
        // only the probe layer owns sized BAR lengths.
        for (table, pba) in [(0x1fc8 | 2, 0x1900 | 2), (0x1800 | 2, 0x2000 | 2)] {
            let mut config = config_for(&function);
            with_msix(&mut config, table, pba);
            assert_eq!(
                prepare(function, &config),
                Err(ProbeError::InvalidBar),
                "table {table:#x} pba {pba:#x}"
            );
        }
        // BIR naming an absent BAR (BAR1 unassigned, size 0).
        let mut config = config_for(&function);
        with_msix(&mut config, 1, 0x1900 | 2); // offset 0, BIR 1
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        // BIR naming an I/O BAR: MSI-X structures are MMIO only,
        // even when the I/O window is assigned and sized.
        let mut function = network_function();
        function.bar0 = 0x1001;
        function.bars[0] = 0x1001;
        let mut config = config_for(&function);
        with_msix(&mut config, 0x0, 0x1900 | 2);
        let mut sizes = BAR_SIZES;
        sizes[0] = 0x100;
        assert_eq!(
            VirtioPciProbe::prepare(function, &config, sizes, VirtioFeatures::VERSION_1, 4),
            Err(ProbeError::InvalidBar)
        );
        // BIR naming a reserved-type BAR, and the upper slot of a
        // 64-bit BAR, are likewise not memory BARs.
        let mut function = network_function();
        function.bar0 = 0x1002;
        function.bars[0] = 0x1002;
        let mut config = config_for(&function);
        with_msix(&mut config, 0x0, 0x1900 | 2);
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        let mut function = network_function();
        function.bars[2] = 0x4004;
        function.bars[3] = 0x1;
        let mut config = config_for(&function);
        with_msix(&mut config, 3, 0x1900 | 2); // offset 0, BIR 3
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
    }

    #[test]
    fn rejects_unbounded_queue_configuration() {
        let function = network_function();
        let result = VirtioPciProbe::prepare(
            function,
            &config_for(&function),
            BAR_SIZES,
            VirtioFeatures::VERSION_1,
            0,
        );
        assert_eq!(result, Err(ProbeError::CapacityExceeded));
    }
}
