#![no_std]
#![no_main]

//! Minimal x86_64 UEFI application entry point.
//!
//! This first executable milestone deliberately stops before loading a
//! kernel: no production trust root is provisioned yet. It proves that the
//! firmware can locate and execute EFI/BOOT/BOOTX64.EFI, then fails closed.
//! The signed-image loader and secure_handoff integration remain a separate
//! milestone; this binary must never boot an unsigned kernel.

use core::alloc::{GlobalAlloc, Layout};
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicUsize, Ordering};

use aweloader::handoff::TrustConfig;
use aweloader::uefi::{
    validate_efi_table_header, EFI_BOOT_SERVICES_SIGNATURE, EFI_MAX_TABLE_SIZE,
    EFI_SYSTEM_TABLE_SIGNATURE,
};
const EFI_ERROR_BIT: usize = 1usize << (usize::BITS - 1);
const EFI_INVALID_PARAMETER: usize = EFI_ERROR_BIT | 2;
const EFI_UNSUPPORTED: usize = EFI_ERROR_BIT | 3;
const EFI_OUT_OF_RESOURCES: usize = EFI_ERROR_BIT | 9;
const EFI_SECURITY_VIOLATION: usize = EFI_ERROR_BIT | 26;
const EFI_SUCCESS: usize = 0;
const EFI_LOADER_DATA: u32 = 2;

pub type OutputStringFn =
    unsafe extern "efiapi" fn(*mut EfiSimpleTextOutputProtocol, *const u16) -> usize;
pub type AllocatePoolFn = unsafe extern "efiapi" fn(u32, usize, *mut *mut u8) -> usize;
pub type FreePoolFn = unsafe extern "efiapi" fn(*mut u8) -> usize;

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
pub struct EfiBootServices {
    pub header: EfiTableHeader,
    pub raise_tpl: usize,
    pub restore_tpl: usize,
    pub allocate_pages: usize,
    pub free_pages: usize,
    pub get_memory_map: usize,
    pub allocate_pool: Option<AllocatePoolFn>,
    pub free_pool: Option<FreePoolFn>,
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
    pub boot_services: *mut EfiBootServices,
    pub number_of_table_entries: usize,
    pub configuration_table: usize,
}

// UEFI pool allocation is valid only while Boot Services remain active.
// The allocator must be replaced or disabled before ExitBootServices.
static ALLOCATE_POOL: AtomicUsize = AtomicUsize::new(0);
static FREE_POOL: AtomicUsize = AtomicUsize::new(0);

struct UefiAllocator;

#[global_allocator]
static UEFI_ALLOCATOR: UefiAllocator = UefiAllocator;

unsafe impl GlobalAlloc for UefiAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let allocate_address = ALLOCATE_POOL.load(Ordering::Acquire);
        let free_address = FREE_POOL.load(Ordering::Acquire);
        if allocate_address == 0 || free_address == 0 {
            return core::ptr::null_mut();
        }

        let allocate: AllocatePoolFn = unsafe { core::mem::transmute(allocate_address) };
        let free: FreePoolFn = unsafe { core::mem::transmute(free_address) };
        let alignment = layout.align().max(core::mem::align_of::<usize>());
        let payload_size = layout.size().max(1);
        let Some(total_size) = payload_size
            .checked_add(alignment - 1)
            .and_then(|size| size.checked_add(core::mem::size_of::<usize>()))
        else {
            return core::ptr::null_mut();
        };

        let mut base = core::ptr::null_mut();
        let status = unsafe { allocate(EFI_LOADER_DATA, total_size, &mut base) };
        if status != EFI_SUCCESS || base.is_null() {
            return core::ptr::null_mut();
        }

        let base_address = base as usize;
        let Some(start) = base_address.checked_add(core::mem::size_of::<usize>()) else {
            let _ = unsafe { free(base) };
            return core::ptr::null_mut();
        };
        let Some(aligned_start) = start.checked_add(alignment - 1) else {
            let _ = unsafe { free(base) };
            return core::ptr::null_mut();
        };
        let aligned = aligned_start & !(alignment - 1);
        let Some(allocation_end) = aligned.checked_add(payload_size) else {
            let _ = unsafe { free(base) };
            return core::ptr::null_mut();
        };
        let Some(base_end) = base_address.checked_add(total_size) else {
            let _ = unsafe { free(base) };
            return core::ptr::null_mut();
        };
        if allocation_end > base_end {
            let _ = unsafe { free(base) };
            return core::ptr::null_mut();
        }

        let header = (aligned - core::mem::size_of::<usize>()) as *mut usize;
        unsafe { header.write(base_address) };
        aligned as *mut u8
    }

    unsafe fn dealloc(&self, pointer: *mut u8, _layout: Layout) {
        if pointer.is_null() {
            return;
        }
        let free_address = FREE_POOL.load(Ordering::Acquire);
        if free_address == 0 {
            return;
        }
        let free: FreePoolFn = unsafe { core::mem::transmute(free_address) };
        let header = unsafe {
            pointer
                .sub(core::mem::size_of::<usize>())
                .cast::<usize>()
                .read()
        };
        let _ = unsafe { free(header as *mut u8) };
    }
}

unsafe fn table_header_is_valid(
    header: &EfiTableHeader,
    expected_signature: u64,
    minimum_size: usize,
) -> bool {
    let header_size = header.header_size as usize;
    if header_size < minimum_size || header_size > EFI_MAX_TABLE_SIZE {
        return false;
    }
    let bytes = unsafe {
        core::slice::from_raw_parts(
            (header as *const EfiTableHeader).cast::<u8>(),
            header_size,
        )
    };
    validate_efi_table_header(bytes, expected_signature, minimum_size)
}

fn install_uefi_allocator(services: &EfiBootServices) -> bool {
    if !unsafe {
        table_header_is_valid(
            &services.header,
            EFI_BOOT_SERVICES_SIGNATURE,
            core::mem::size_of::<EfiBootServices>(),
        )
    } {
        return false;
    }
    let Some(allocate_pool) = services.allocate_pool else {
        return false;
    };
    let Some(free_pool) = services.free_pool else {
        return false;
    };
    ALLOCATE_POOL.store(allocate_pool as usize, Ordering::Release);
    FREE_POOL.store(free_pool as usize, Ordering::Release);
    true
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

/// UEFI application entry point. The firmware owns the System Table lifetime.
///
/// # Safety
/// The caller must be UEFI firmware passing a valid System Table pointer for
/// the duration of this call and a valid image handle.
#[unsafe(no_mangle)]
pub unsafe extern "efiapi" fn efi_main(
    _image_handle: usize,
    system_table: *mut EfiSystemTable,
) -> usize {
    if system_table.is_null() {
        debugcon_write("AWEOS:UEFI:INVALID_SYSTEM_TABLE\n");
        return EFI_INVALID_PARAMETER;
    }

    let table = unsafe { &mut *system_table };
    if !unsafe {
        table_header_is_valid(
            &table.header,
            EFI_SYSTEM_TABLE_SIGNATURE,
            core::mem::size_of::<EfiSystemTable>(),
        )
    } || table.boot_services.is_null()
    {
        debugcon_write("AWEOS:UEFI:INVALID_SYSTEM_TABLE\n");
        return EFI_INVALID_PARAMETER;
    }

    debugcon_write("AWEOS:UEFI:ENTRY:PASS\n");
    let _ = output_ascii(table, "AWEOS CellKernel: UEFI entry reached.\r\n");
    let boot_services = unsafe { &*table.boot_services };
    if !install_uefi_allocator(boot_services) {
        debugcon_write("AWEOS:UEFI:BOOT_BLOCKED:UEFI_ALLOCATOR_UNAVAILABLE\n");
        let _ = output_ascii(
            table,
            "AWEOS: UEFI memory services unavailable; boot stopped.\r\n",
        );
        return EFI_OUT_OF_RESOURCES;
    }

    let probe_layout = Layout::new::<u128>();
    let probe = unsafe { UEFI_ALLOCATOR.alloc(probe_layout) };
    if probe.is_null() {
        debugcon_write("AWEOS:UEFI:BOOT_BLOCKED:UEFI_ALLOCATOR_FAILED\n");
        return EFI_OUT_OF_RESOURCES;
    }
    unsafe {
        probe.cast::<u128>().write(0xA11C_0CA7_0A11_0CA7);
        UEFI_ALLOCATOR.dealloc(probe, probe_layout);
    }
    debugcon_write("AWEOS:UEFI:ALLOCATOR:PASS\n");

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
