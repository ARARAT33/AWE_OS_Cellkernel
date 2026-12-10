#![no_std]

use awe_boot_protocol::{AWE_BOOT_MAGIC, AWE_BOOT_VERSION, Architecture, BootInfo, MemoryRegion};

#[repr(C)]
pub struct EfiTableHeader {
    pub signature: u64,
    pub revision: u32,
    pub header_size: u32,
    pub crc32: u32,
    pub reserved: u32,
}

#[repr(C)]
pub struct EfiSystemTable {
    pub hdr: EfiTableHeader,
    pub firmware_vendor: *const u16,
    pub firmware_revision: u32,
    pub console_in_handle: usize,
    pub con_in: usize,
    pub console_out_handle: usize,
    pub con_out: usize,
    pub standard_error_handle: usize,
    pub std_err: usize,
    pub runtime_services: usize,
    pub boot_services: *const EfiBootServices,
    pub number_of_table_entries: usize,
    pub configuration_table: usize,
}

#[repr(C)]
pub struct EfiBootServices {
    pub hdr: EfiTableHeader,
    pub raise_tpl: usize,
    pub restore_tpl: usize,
    pub allocate_pages: usize,
    pub free_pages: usize,
    pub get_memory_map: usize,
    pub allocate_pool: usize,
    pub free_pool: usize,
    pub create_event: usize,
    pub set_timer: usize,
    pub wait_for_event: usize,
    pub signal_event: usize,
    pub close_event: usize,
    pub check_event: usize,
    pub install_protocol_interface: usize,
    pub reinstall_protocol_interface: usize,
    pub uninstall_protocol_interface: usize,
    pub handle_protocol: usize,
    pub reserved: usize,
    pub register_protocol_notify: usize,
    pub locate_handle: usize,
    pub locate_device_path: usize,
    pub install_configuration_table: usize,
    pub load_image: usize,
    pub start_image: usize,
    pub exit: usize,
    pub unload_image: usize,
    pub exit_boot_services: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct UefiMemoryDescriptor {
    pub typ: u32,
    pub pad: u32,
    pub physical_start: u64,
    pub virtual_start: u64,
    pub number_of_pages: u64,
    pub attribute: u64,
}

pub const EFI_SYSTEM_TABLE_SIGNATURE: u64 = 0x5453_5953_2049_4249;
pub const EFI_BOOT_SERVICES_SIGNATURE: u64 = 0x5652_4553_544F_4F42;
pub const EFI_TABLE_HEADER_SIZE: usize = 24;
/// Bound firmware-controlled table lengths before creating a byte slice.
pub const EFI_MAX_TABLE_SIZE: usize = 4096;

/// Standard UEFI CRC-32 (the reflected IEEE polynomial).
pub fn efi_crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

/// Compute a table header CRC while treating EFI_TABLE_HEADER.CRC32 as zero.
/// Returns None for truncated or unreasonably large firmware tables.
pub fn efi_table_header_crc32(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < EFI_TABLE_HEADER_SIZE {
        return None;
    }
    let header_size = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
    if !(EFI_TABLE_HEADER_SIZE..=EFI_MAX_TABLE_SIZE).contains(&header_size)
        || header_size > bytes.len()
    {
        return None;
    }

    let mut crc = !0u32;
    for (index, &raw_byte) in bytes[..header_size].iter().enumerate() {
        let byte = if (16..20).contains(&index) {
            0
        } else {
            raw_byte
        };
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    Some(!crc)
}

/// Validate an EFI table's signature, bounded header length, and CRC32.
pub fn validate_efi_table_header(
    bytes: &[u8],
    expected_signature: u64,
    minimum_size: usize,
) -> bool {
    if bytes.len() < EFI_TABLE_HEADER_SIZE
        || !(EFI_TABLE_HEADER_SIZE..=EFI_MAX_TABLE_SIZE).contains(&minimum_size)
    {
        return false;
    }

    let signature = u64::from_le_bytes(match bytes[0..8].try_into() {
        Ok(value) => value,
        Err(_) => return false,
    });
    let header_size = u32::from_le_bytes(match bytes[12..16].try_into() {
        Ok(value) => value,
        Err(_) => return false,
    }) as usize;
    let expected_crc = u32::from_le_bytes(match bytes[16..20].try_into() {
        Ok(value) => value,
        Err(_) => return false,
    });

    if signature != expected_signature
        || header_size < minimum_size
        || header_size > EFI_MAX_TABLE_SIZE
        || header_size > bytes.len()
    {
        return false;
    }

    efi_table_header_crc32(bytes) == Some(expected_crc)
}

pub const EFI_CONVENTIONAL_MEMORY: u32 = 7;
/// UEFI memory-map descriptor ABI version currently defined by the specification.
pub const EFI_MEMORY_DESCRIPTOR_VERSION: u32 = 1;

/// Reject unknown descriptor ABI versions instead of parsing them as version 1.
pub const fn memory_descriptor_version_supported(version: u32) -> bool {
    version == EFI_MEMORY_DESCRIPTOR_VERSION
}

/// Converts a UEFI memory descriptor into the AWEOS normalized memory-region form.
pub fn descriptor_to_region(d: &UefiMemoryDescriptor) -> Option<MemoryRegion> {
    if d.typ != EFI_CONVENTIONAL_MEMORY || d.number_of_pages == 0 {
        return None;
    }
    let length = d.number_of_pages.checked_mul(4096)?;
    d.physical_start.checked_add(length)?;
    Some(MemoryRegion {
        base: d.physical_start,
        length,
        kind: 1,
        reserved: 0,
    })
}

/// Smallest UEFI memory descriptor (the x86_64 `EFI_MEMORY_DESCRIPTOR`).
pub const EFI_DESCRIPTOR_MIN_SIZE: usize = core::mem::size_of::<UefiMemoryDescriptor>();
/// Upper bound accepted for firmware-reported descriptor sizes.
pub const EFI_DESCRIPTOR_MAX_SIZE: usize = 512;
/// Hard cap on normalized conventional-memory regions accepted at boot.
pub const MAX_MEMORY_REGIONS: usize = 256;

/// Bounded memory-map parsing failures. Every variant is fail-closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryMapParseError {
    /// The firmware-reported descriptor size is outside the accepted bounds.
    DescriptorSizeInvalid,
    /// The buffer is too short to contain even one descriptor.
    BufferTooShort,
    /// The byte count ends in the middle of a firmware descriptor.
    BufferLengthNotMultipleOfDescriptorSize,
    /// Conventional-memory regions exceeded the boot-time capacity bound.
    RegionCapacityExceeded,
}

/// Parse one memory descriptor from raw firmware bytes at fixed field
/// offsets, without reinterpreting unaligned or oversized entries.
pub fn parse_descriptor(bytes: &[u8]) -> Option<UefiMemoryDescriptor> {
    if bytes.len() < EFI_DESCRIPTOR_MIN_SIZE {
        return None;
    }
    Some(UefiMemoryDescriptor {
        typ: u32::from_le_bytes(bytes[0..4].try_into().ok()?),
        pad: u32::from_le_bytes(bytes[4..8].try_into().ok()?),
        physical_start: u64::from_le_bytes(bytes[8..16].try_into().ok()?),
        virtual_start: u64::from_le_bytes(bytes[16..24].try_into().ok()?),
        number_of_pages: u64::from_le_bytes(bytes[24..32].try_into().ok()?),
        attribute: u64::from_le_bytes(bytes[32..40].try_into().ok()?),
    })
}

/// Bounded parse of a firmware memory-map buffer into validated
/// descriptors. UEFI reports the exact byte length of the map; a partial
/// trailing descriptor is malformed and is rejected rather than discarded.
pub fn parse_memory_map<'a>(
    buffer: &'a [u8],
    descriptor_size: usize,
) -> Result<impl Iterator<Item = UefiMemoryDescriptor> + 'a, MemoryMapParseError> {
    if !(EFI_DESCRIPTOR_MIN_SIZE..=EFI_DESCRIPTOR_MAX_SIZE).contains(&descriptor_size) {
        return Err(MemoryMapParseError::DescriptorSizeInvalid);
    }
    if buffer.len() < descriptor_size {
        return Err(MemoryMapParseError::BufferTooShort);
    }
    if !buffer.len().is_multiple_of(descriptor_size) {
        return Err(MemoryMapParseError::BufferLengthNotMultipleOfDescriptorSize);
    }
    Ok(buffer
        .chunks_exact(descriptor_size)
        .filter_map(parse_descriptor))
}

/// Summary of a validated firmware memory map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryMapSummary {
    /// Total number of descriptors parsed from the buffer.
    pub descriptor_count: usize,
    /// Number of descriptors normalized into conventional-memory regions.
    pub conventional_region_count: usize,
}

/// Validate and summarize a firmware memory map, normalizing
/// conventional-memory descriptors into boot regions. Fails closed when
/// the region count exceeds `MAX_MEMORY_REGIONS`, so an unexpectedly large
/// firmware map can never be silently truncated.
pub fn summarize_memory_map(
    buffer: &[u8],
    descriptor_size: usize,
) -> Result<MemoryMapSummary, MemoryMapParseError> {
    let mut regions = [MemoryRegion {
        base: 0,
        length: 0,
        kind: 0,
        reserved: 0,
    }; MAX_MEMORY_REGIONS];
    let mut conventional_region_count = 0usize;
    let mut descriptor_count = 0usize;
    for descriptor in parse_memory_map(buffer, descriptor_size)? {
        descriptor_count += 1;
        if let Some(region) = descriptor_to_region(&descriptor) {
            let slot = regions
                .get_mut(conventional_region_count)
                .ok_or(MemoryMapParseError::RegionCapacityExceeded)?;
            *slot = region;
            conventional_region_count += 1;
        }
    }
    Ok(MemoryMapSummary {
        descriptor_count,
        conventional_region_count,
    })
}

pub const fn initial_boot_info() -> BootInfo {
    BootInfo {
        magic: AWE_BOOT_MAGIC,
        version: AWE_BOOT_VERSION,
        size: core::mem::size_of::<BootInfo>() as u32,
        architecture: Architecture::X86_64,
        cpu_count: 1,
        memory_regions: core::ptr::null(),
        memory_region_count: 0,
        framebuffer_address: 0,
        framebuffer_size: 0,
        framebuffer_width: 0,
        framebuffer_height: 0,
        framebuffer_pitch: 0,
        acpi_rsdp: 0,
        device_tree: 0,
        kernel_base: 0,
        kernel_size: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(physical_start: u64, number_of_pages: u64) -> UefiMemoryDescriptor {
        UefiMemoryDescriptor {
            typ: EFI_CONVENTIONAL_MEMORY,
            pad: 0,
            physical_start,
            virtual_start: 0,
            number_of_pages,
            attribute: 0,
        }
    }

    fn valid_table_header(signature: u64) -> [u8; 120] {
        let mut bytes = [0u8; 120];
        bytes[0..8].copy_from_slice(&signature.to_le_bytes());
        bytes[8..12].copy_from_slice(&0x0002_001Fu32.to_le_bytes());
        bytes[12..16].copy_from_slice(&120u32.to_le_bytes());
        let crc = efi_table_header_crc32(&bytes).unwrap();
        bytes[16..20].copy_from_slice(&crc.to_le_bytes());
        bytes
    }

    #[test]
    fn uefi_crc32_matches_the_standard_vector() {
        assert_eq!(efi_crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn valid_efi_table_header_signature_size_and_crc_are_accepted() {
        let bytes = valid_table_header(EFI_SYSTEM_TABLE_SIGNATURE);
        assert!(validate_efi_table_header(
            &bytes,
            EFI_SYSTEM_TABLE_SIGNATURE,
            120
        ));
    }

    #[test]
    fn efi_table_header_rejects_wrong_signature_and_corrupted_contents() {
        let bytes = valid_table_header(EFI_SYSTEM_TABLE_SIGNATURE);
        assert!(!validate_efi_table_header(
            &bytes,
            EFI_BOOT_SERVICES_SIGNATURE,
            120
        ));

        let mut corrupted = bytes;
        corrupted[40] ^= 0x80;
        assert!(!validate_efi_table_header(
            &corrupted,
            EFI_SYSTEM_TABLE_SIGNATURE,
            120
        ));
    }

    #[test]
    fn efi_table_header_rejects_truncated_undersized_and_oversized_lengths() {
        let valid = valid_table_header(EFI_SYSTEM_TABLE_SIGNATURE);
        assert!(!validate_efi_table_header(
            &valid[..EFI_TABLE_HEADER_SIZE - 1],
            EFI_SYSTEM_TABLE_SIGNATURE,
            EFI_TABLE_HEADER_SIZE
        ));

        let mut undersized = valid;
        undersized[12..16].copy_from_slice(&23u32.to_le_bytes());
        assert!(!validate_efi_table_header(
            &undersized,
            EFI_SYSTEM_TABLE_SIGNATURE,
            EFI_TABLE_HEADER_SIZE
        ));

        let mut beyond_buffer = valid;
        beyond_buffer[12..16].copy_from_slice(&121u32.to_le_bytes());
        assert!(!validate_efi_table_header(
            &beyond_buffer,
            EFI_SYSTEM_TABLE_SIGNATURE,
            EFI_TABLE_HEADER_SIZE
        ));

        let mut oversized = [0u8; EFI_MAX_TABLE_SIZE + 1];
        oversized[0..8].copy_from_slice(&EFI_SYSTEM_TABLE_SIGNATURE.to_le_bytes());
        oversized[12..16].copy_from_slice(&((EFI_MAX_TABLE_SIZE + 1) as u32).to_le_bytes());
        assert!(!validate_efi_table_header(
            &oversized,
            EFI_SYSTEM_TABLE_SIGNATURE,
            EFI_TABLE_HEADER_SIZE
        ));
    }

    #[test]
    fn conventional_memory_descriptor_is_normalized() {
        let region = descriptor_to_region(&descriptor(0x1000, 4)).unwrap();
        assert_eq!(region.base, 0x1000);
        assert_eq!(region.length, 0x4000);
        assert_eq!(region.kind, 1);
    }

    #[test]
    fn zero_page_and_overflowing_descriptors_are_rejected() {
        assert!(descriptor_to_region(&descriptor(0x1000, 0)).is_none());
        assert!(descriptor_to_region(&descriptor(u64::MAX - 0xfff, 2)).is_none());
    }

    fn raw_descriptor_bytes(typ: u32, physical_start: u64, number_of_pages: u64) -> [u8; 40] {
        let mut bytes = [0u8; 40];
        bytes[0..4].copy_from_slice(&typ.to_le_bytes());
        bytes[8..16].copy_from_slice(&physical_start.to_le_bytes());
        bytes[24..32].copy_from_slice(&number_of_pages.to_le_bytes());
        bytes
    }

    #[test]
    fn parse_descriptor_reads_every_field_from_raw_bytes() {
        let descriptor = parse_descriptor(&raw_descriptor_bytes(7, 0x20_0000, 16)).unwrap();
        assert_eq!(descriptor.typ, 7);
        assert_eq!(descriptor.pad, 0);
        assert_eq!(descriptor.physical_start, 0x20_0000);
        assert_eq!(descriptor.virtual_start, 0);
        assert_eq!(descriptor.number_of_pages, 16);
        assert_eq!(descriptor.attribute, 0);
        assert!(parse_descriptor(&[0u8; 39]).is_none());
    }

    #[test]
    fn memory_map_parsing_rejects_out_of_bounds_descriptor_sizes() {
        let buffer = [0u8; 128];
        assert!(matches!(
            parse_memory_map(&buffer, EFI_DESCRIPTOR_MIN_SIZE - 1),
            Err(MemoryMapParseError::DescriptorSizeInvalid)
        ));
        assert!(matches!(
            parse_memory_map(&buffer, EFI_DESCRIPTOR_MAX_SIZE + 1),
            Err(MemoryMapParseError::DescriptorSizeInvalid)
        ));
    }

    #[test]
    fn memory_map_parsing_rejects_buffers_shorter_than_one_descriptor() {
        let buffer = [0u8; EFI_DESCRIPTOR_MIN_SIZE - 1];
        assert!(matches!(
            parse_memory_map(&buffer, EFI_DESCRIPTOR_MIN_SIZE),
            Err(MemoryMapParseError::BufferTooShort)
        ));
    }

    #[test]
    fn summarize_counts_descriptors_and_skips_non_conventional_entries() {
        let mut buffer = [0u8; 3 * EFI_DESCRIPTOR_MIN_SIZE];
        buffer[0..40].copy_from_slice(&raw_descriptor_bytes(EFI_CONVENTIONAL_MEMORY, 0x1000, 4));
        buffer[40..80].copy_from_slice(&raw_descriptor_bytes(3, 0x8000, 8));
        buffer[80..120].copy_from_slice(&raw_descriptor_bytes(EFI_CONVENTIONAL_MEMORY, 0, 0));
        let summary = summarize_memory_map(&buffer, EFI_DESCRIPTOR_MIN_SIZE).unwrap();
        assert_eq!(summary.descriptor_count, 3);
        assert_eq!(summary.conventional_region_count, 1);
    }

    #[test]
    fn summarize_fails_closed_when_region_capacity_is_exceeded() {
        extern crate std;
        use std::vec::Vec;
        let mut buffer = Vec::new();
        for index in 0..=MAX_MEMORY_REGIONS {
            let mut entry =
                raw_descriptor_bytes(EFI_CONVENTIONAL_MEMORY, (index as u64) * 0x10_0000, 16);
            // Vary the first byte so each conventional region is distinct.
            entry[0] = (index % 256) as u8;
            buffer.extend_from_slice(&entry);
        }
        assert_eq!(
            summarize_memory_map(&buffer, EFI_DESCRIPTOR_MIN_SIZE).unwrap_err(),
            MemoryMapParseError::RegionCapacityExceeded
        );
    }

    #[test]
    fn trailing_partial_descriptor_is_rejected_instead_of_silently_ignored() {
        let mut buffer = [0u8; EFI_DESCRIPTOR_MIN_SIZE + 7];
        buffer[0..40].copy_from_slice(&raw_descriptor_bytes(EFI_CONVENTIONAL_MEMORY, 0x1000, 4));
        assert_eq!(
            summarize_memory_map(&buffer, EFI_DESCRIPTOR_MIN_SIZE).unwrap_err(),
            MemoryMapParseError::BufferLengthNotMultipleOfDescriptorSize
        );
    }

    #[test]
    fn descriptor_version_validation_accepts_only_the_supported_uefi_abi() {
        assert!(memory_descriptor_version_supported(
            EFI_MEMORY_DESCRIPTOR_VERSION
        ));
        assert!(!memory_descriptor_version_supported(0));
        assert!(!memory_descriptor_version_supported(
            EFI_MEMORY_DESCRIPTOR_VERSION + 1
        ));
    }

    #[test]
    fn parser_accepts_extended_descriptor_stride_without_reinterpreting_padding() {
        let descriptor_size = EFI_DESCRIPTOR_MIN_SIZE + 8;
        let mut buffer = [0u8; (EFI_DESCRIPTOR_MIN_SIZE + 8) * 2];
        buffer[..40].copy_from_slice(&raw_descriptor_bytes(EFI_CONVENTIONAL_MEMORY, 0x1000, 4));
        buffer[descriptor_size..descriptor_size + 40].copy_from_slice(&raw_descriptor_bytes(
            EFI_CONVENTIONAL_MEMORY,
            0x9000,
            2,
        ));
        let mut parsed = parse_memory_map(&buffer, descriptor_size).unwrap();
        let first = parsed.next().unwrap();
        let second = parsed.next().unwrap();
        assert!(parsed.next().is_none());
        assert_eq!(first.physical_start, 0x1000);
        assert_eq!(second.physical_start, 0x9000);
    }
}
