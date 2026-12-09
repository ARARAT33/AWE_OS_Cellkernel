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
        let bytes = valid_table_header(EFI_SYSTEM_TABLE_SIGNATURE, 120);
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
        let valid = valid_table_header(EFI_SYSTEM_TABLE_SIGNATURE, 120);
        assert!(!validate_efi_table_header(
            &valid[..EFI_TABLE_HEADER_SIZE - 1],
            EFI_SYSTEM_TABLE_SIGNATURE,
            EFI_TABLE_HEADER_SIZE
        ));

        let mut undersized = valid.clone();
        undersized[12..16].copy_from_slice(&23u32.to_le_bytes());
        assert!(!validate_efi_table_header(
            &undersized,
            EFI_SYSTEM_TABLE_SIGNATURE,
            EFI_TABLE_HEADER_SIZE
        ));

        let mut beyond_buffer = valid.clone();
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
}
