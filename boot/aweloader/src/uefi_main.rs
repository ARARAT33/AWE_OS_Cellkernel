#![no_std]
#![no_main]

//! Minimal x86_64 UEFI application entry point.
//!
//! This first executable milestone deliberately stops before loading a
//! kernel: no production trust root is provisioned yet. It proves that the
//! firmware can locate and execute EFI/BOOT/BOOTX64.EFI, then fails closed.
//! The signed-image loader and secure_handoff integration remain a separate
//! milestone; this binary must never boot an unsigned kernel.

use core::panic::PanicInfo;

use aweloader::handoff::TrustConfig;

const EFI_SYSTEM_TABLE_SIGNATURE: u64 = 0x5453_5953_2049_4249;
const EFI_ERROR_BIT: usize = 1usize << (usize::BITS - 1);
const EFI_INVALID_PARAMETER: usize = EFI_ERROR_BIT | 2;
const EFI_UNSUPPORTED: usize = EFI_ERROR_BIT | 3;
const EFI_SECURITY_VIOLATION: usize = EFI_ERROR_BIT | 26;
const EFI_SUCCESS: usize = 0;

pub type OutputStringFn =
    unsafe extern "efiapi" fn(*mut EfiSimpleTextOutputProtocol, *const u16) -> usize;

#[repr(C)]
pub struct EfiTableHeader {
    pub signature: u64,
    pub revision: u32,
    pub header_size: u32,
    pub crc32: u32,
    pub reserved: u32,
}

#[repr(C)]
pub struct EfiSimpleTextOutputProtocol {
    pub reset: usize,
    pub output_string: Option<OutputStringFn>,
    pub test_string: usize,
    pub query_mode: usize,
    pub set_mode: usize,
    pub set_attribute: usize,
    pub clear_screen: usize,
    pub set_cursor_position: usize,
    pub enable_cursor: usize,
    pub mode: usize,
}

#[repr(C)]
pub struct EfiSystemTable {
    pub header: EfiTableHeader,
    pub firmware_vendor: *const u16,
    pub firmware_revision: u32,
    pub _alignment_pad: u32,
    pub console_in_handle: usize,
    pub con_in: usize,
    pub console_out_handle: usize,
    pub con_out: *mut EfiSimpleTextOutputProtocol,
    pub standard_error_handle: usize,
    pub std_err: usize,
    pub runtime_services: usize,
    pub boot_services: usize,
    pub number_of_table_entries: usize,
    pub configuration_table: usize,
}

// The production trust root is intentionally empty until a public key is
// provisioned through an authenticated release configuration.
static TRUSTED_KEY_IDS: [u32; 0] = [];
static TRUSTED_PUBLIC_KEYS: [[u8; 32]; 0] = [];
static REVOKED_KEY_IDS: [u32; 0] = [];

fn output_ascii(table: &mut EfiSystemTable, message: &str) -> bool {
    if table.con_out.is_null() {
        return false;
    }

    let protocol = unsafe { &mut *table.con_out };
    let Some(output_string) = protocol.output_string else {
        return false;
    };

    let mut utf16 = [0u16; 192];
    let mut length = 0usize;
    for byte in message.bytes().take(utf16.len() - 1) {
        utf16[length] = byte as u16;
        length += 1;
    }
    utf16[length] = 0;

    unsafe { output_string(protocol, utf16.as_ptr()) == EFI_SUCCESS }
}

#[cfg(feature = "qemu-debugcon")]
fn debugcon_write(message: &str) {
    for byte in message.bytes() {
        unsafe {
            core::arch::asm!(
                "out dx, al",
                in("dx") 0x0402u16,
                in("al") byte,
                options(nomem, nostack, preserves_flags)
            );
        }
    }
}

#[cfg(not(feature = "qemu-debugcon"))]
fn debugcon_write(_message: &str) {}

#[unsafe(no_mangle)]
pub extern "efiapi" fn efi_main(_image_handle: usize, system_table: *mut EfiSystemTable) -> usize {
    if system_table.is_null() {
        debugcon_write("AWEOS:UEFI:INVALID_SYSTEM_TABLE\n");
        return EFI_INVALID_PARAMETER;
    }

    let table = unsafe { &mut *system_table };
    if table.header.signature != EFI_SYSTEM_TABLE_SIGNATURE
        || table.header.header_size < core::mem::size_of::<EfiSystemTable>() as u32
        || table.boot_services == 0
    {
        debugcon_write("AWEOS:UEFI:INVALID_SYSTEM_TABLE\n");
        return EFI_INVALID_PARAMETER;
    }

    debugcon_write("AWEOS:UEFI:ENTRY:PASS\n");
    let _ = output_ascii(table, "AWEOS CellKernel: UEFI entry reached.\r\n");

    let trust_config = TrustConfig {
        key_ids: &TRUSTED_KEY_IDS,
        public_keys: &TRUSTED_PUBLIC_KEYS,
        revoked_key_ids: &REVOKED_KEY_IDS,
    };

    let store = match trust_config.build_store() {
        Ok(store) => store,
        Err(_) => {
            debugcon_write("AWEOS:UEFI:BOOT_BLOCKED:INVALID_TRUST_CONFIG\n");
            let _ = output_ascii(
                table,
                "AWEOS: invalid trust configuration; boot stopped.\r\n",
            );
            return EFI_SECURITY_VIOLATION;
        }
    };

    if store.enrolled_count() == 0 {
        debugcon_write("AWEOS:UEFI:BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED\n");
        let _ = output_ascii(
            table,
            "AWEOS: no trusted signing key is provisioned; refusing kernel boot.\r\n",
        );
        return EFI_SECURITY_VIOLATION;
    }

    // Even after key provisioning, this milestone does not claim that the
    // image has been loaded or verified. Do not transfer control until the
    // firmware file-loading path calls secure_handoff() on those exact bytes.
    debugcon_write("AWEOS:UEFI:BOOT_BLOCKED:IMAGE_LOADING_NOT_IMPLEMENTED\n");
    let _ = output_ascii(
        table,
        "AWEOS: signed image loading is not integrated; boot stopped.\r\n",
    );
    EFI_UNSUPPORTED
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    debugcon_write("AWEOS:UEFI:PANIC\n");
    loop {
        unsafe {
            core::arch::asm!("cli; hlt", options(nomem, nostack));
        }
    }
}
