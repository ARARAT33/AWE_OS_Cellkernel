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

use awe_boot_protocol::{Architecture, BootInfo};
use aweloader::boot_info::{BootInfoBuildError, BootRegions, build_boot_info};
use aweloader::handoff::TrustConfig;
use aweloader::uefi::{
    EFI_BOOT_SERVICES_SIGNATURE, EFI_DESCRIPTOR_MAX_SIZE, EFI_DESCRIPTOR_MIN_SIZE,
    EFI_MAX_TABLE_SIZE, EFI_SYSTEM_TABLE_SIGNATURE, NormalizedMemoryMap,
    memory_descriptor_version_supported, normalize_memory_map, validate_efi_table_header,
};
const EFI_ERROR_BIT: usize = 1usize << (usize::BITS - 1);
const EFI_INVALID_PARAMETER: usize = EFI_ERROR_BIT | 2;
const EFI_UNSUPPORTED: usize = EFI_ERROR_BIT | 3;
const EFI_OUT_OF_RESOURCES: usize = EFI_ERROR_BIT | 9;
const EFI_SECURITY_VIOLATION: usize = EFI_ERROR_BIT | 26;
const EFI_SUCCESS: usize = 0;
const EFI_LOADER_DATA: u32 = 2;
const EFI_BUFFER_TOO_SMALL: usize = EFI_ERROR_BIT | 5;

pub type GetMemoryMapFn =
    unsafe extern "efiapi" fn(*mut usize, *mut u8, *mut usize, *mut usize, *mut u32) -> usize;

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
        core::slice::from_raw_parts((header as *const EfiTableHeader).cast::<u8>(), header_size)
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

/// Loader-owned boot state handed to the kernel at a later handoff
/// milestone: the normalized region array plus the assembled BootInfo
/// pointing into it. The whole state is reserved from the kernel
/// allocator by build_boot_info before the kernel ever sees the map.
#[repr(C, align(16))]
struct LoaderBootState {
    regions: BootRegions,
    info: BootInfo,
}

struct LoaderBootStateCell(core::cell::UnsafeCell<LoaderBootState>);

// SAFETY: the boot state is written once on the single-threaded UEFI
// boot path and is never accessed concurrently.
unsafe impl Sync for LoaderBootStateCell {}

static BOOT_STATE: LoaderBootStateCell =
    LoaderBootStateCell(core::cell::UnsafeCell::new(LoaderBootState {
        regions: BootRegions::new(),
        info: BootInfo::empty(Architecture::X86_64),
    }));

/// Loader-owned capture of the validated firmware memory map.
struct MemoryMapCapture {
    map: NormalizedMemoryMap,
}

/// Upper bound on the memory-map buffer the loader is willing to allocate.
const MAX_MEMORY_MAP_BYTES: usize = 1 << 20;
/// The map must be captured before any further allocation; bound the retries.
const MEMORY_MAP_RETRY_LIMIT: usize = 8;

/// Capture the firmware memory map with the bounded two-phase
/// GetMemoryMap contract: a size query, one allocation, and retries while
/// loader allocations invalidate the map. Every unexpected answer fails
/// closed; nothing is silently truncated or assumed.
///
/// The captured map is normalized once, in place: every descriptor is
/// mapped onto an AWEOS region kind, and sort order, overlap, capacity, and
/// overflow are validated fail-closed. The validated snapshot is retained
/// in loader-owned storage on the boot path so a later kernel-allocator
/// handoff consumes exactly these bytes.
fn capture_memory_map(services: &EfiBootServices) -> Result<MemoryMapCapture, ()> {
    if services.get_memory_map == 0 {
        return Err(());
    }
    let get_memory_map: GetMemoryMapFn = unsafe { core::mem::transmute(services.get_memory_map) };

    // Phase one: ask the firmware how large the map buffer must be.
    let mut map_size: usize = 0;
    let mut map_key: usize = 0;
    let mut descriptor_size: usize = 0;
    let mut descriptor_version: u32 = 0;
    let status = unsafe {
        get_memory_map(
            &mut map_size,
            core::ptr::null_mut(),
            &mut map_key,
            &mut descriptor_size,
            &mut descriptor_version,
        )
    };
    if status != EFI_BUFFER_TOO_SMALL {
        return Err(());
    }
    if !(EFI_DESCRIPTOR_MIN_SIZE..=EFI_DESCRIPTOR_MAX_SIZE).contains(&descriptor_size)
        || map_size == 0
        || map_size > MAX_MEMORY_MAP_BYTES
    {
        return Err(());
    }

    // Phase two: allocate and retry while allocations invalidate the map.
    let mut buffer_size = map_size;
    for _ in 0..MEMORY_MAP_RETRY_LIMIT {
        let layout =
            Layout::from_size_align(buffer_size, core::mem::align_of::<u64>()).map_err(|_| ())?;
        let buffer = unsafe { UEFI_ALLOCATOR.alloc(layout) };
        if buffer.is_null() {
            return Err(());
        }
        let mut actual_size: usize = buffer_size;
        let status = unsafe {
            get_memory_map(
                &mut actual_size,
                buffer,
                &mut map_key,
                &mut descriptor_size,
                &mut descriptor_version,
            )
        };
        if status == EFI_BUFFER_TOO_SMALL {
            unsafe { UEFI_ALLOCATOR.dealloc(buffer, layout) };
            buffer_size = buffer_size.saturating_mul(2);
            if buffer_size > MAX_MEMORY_MAP_BYTES {
                return Err(());
            }
            continue;
        }
        if status != EFI_SUCCESS {
            unsafe { UEFI_ALLOCATOR.dealloc(buffer, layout) };
            return Err(());
        }
        if !memory_descriptor_version_supported(descriptor_version) {
            unsafe { UEFI_ALLOCATOR.dealloc(buffer, layout) };
            return Err(());
        }
        if !(EFI_DESCRIPTOR_MIN_SIZE..=EFI_DESCRIPTOR_MAX_SIZE).contains(&descriptor_size)
            || actual_size == 0
            || actual_size > buffer_size
        {
            unsafe { UEFI_ALLOCATOR.dealloc(buffer, layout) };
            return Err(());
        }
        let bytes = unsafe { core::slice::from_raw_parts(buffer, actual_size) };
        let capture = normalize_memory_map(bytes, descriptor_size)
            .map(|map| MemoryMapCapture { map })
            .map_err(|_| ());
        unsafe { UEFI_ALLOCATOR.dealloc(buffer, layout) };
        return capture;
    }
    Err(())
}

fn push_decimal(mut value: usize, out: &mut [u8], length: &mut usize) {
    let mut digits = [0u8; 20];
    let mut count = 0usize;
    if value == 0 {
        digits[0] = b'0';
        count = 1;
    }
    while value > 0 {
        digits[count] = b'0' + (value % 10) as u8;
        value /= 10;
        count += 1;
    }
    while count > 0 {
        count -= 1;
        if *length < out.len() {
            out[*length] = digits[count];
            *length += 1;
        }
    }
}

fn push_str(value: &str, out: &mut [u8], length: &mut usize) {
    for &byte in value.as_bytes() {
        if *length < out.len() {
            out[*length] = byte;
            *length += 1;
        }
    }
}

fn debugcon_write_numbered(prefix: &str, first: usize, middle: &str, second: usize, suffix: &str) {
    let mut line = [0u8; 128];
    let mut length = 0usize;
    push_str(prefix, &mut line, &mut length);
    push_decimal(first, &mut line, &mut length);
    push_str(middle, &mut line, &mut length);
    push_decimal(second, &mut line, &mut length);
    push_str(suffix, &mut line, &mut length);
    if let Ok(text) = core::str::from_utf8(&line[..length]) {
        debugcon_write(text);
    }
}

fn debugcon_write_numbered3(
    prefix: &str,
    first: usize,
    middle: &str,
    second: usize,
    middle2: &str,
    third: usize,
    suffix: &str,
) {
    let mut line = [0u8; 192];
    let mut length = 0usize;
    push_str(prefix, &mut line, &mut length);
    push_decimal(first, &mut line, &mut length);
    push_str(middle, &mut line, &mut length);
    push_decimal(second, &mut line, &mut length);
    push_str(middle2, &mut line, &mut length);
    push_decimal(third, &mut line, &mut length);
    push_str(suffix, &mut line, &mut length);
    if let Ok(text) = core::str::from_utf8(&line[..length]) {
        debugcon_write(text);
    }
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

    let memory_map = match capture_memory_map(boot_services) {
        Ok(capture) => capture,
        Err(()) => {
            debugcon_write("AWEOS:UEFI:BOOT_BLOCKED:MEMMAP_UNAVAILABLE\n");
            let _ = output_ascii(
                table,
                "AWEOS: UEFI memory map capture failed; boot stopped.\r\n",
            );
            return EFI_OUT_OF_RESOURCES;
        }
    };
    debugcon_write_numbered3(
        "AWEOS:UEFI:MEMMAP:PASS descriptors=",
        memory_map.map.descriptor_count(),
        " usable=",
        memory_map.map.usable_region_count(),
        " regions=",
        memory_map.map.regions().len(),
        "\n",
    );
    debugcon_write_numbered(
        "AWEOS:UEFI:MEMMAP:NORMALIZED usable_bytes=",
        memory_map.map.usable_bytes() as usize,
        " loader_owned=1 regions=",
        memory_map.map.regions().len(),
        "\n",
    );

    // Assemble the BootInfo the kernel will later consume. The
    // loader-owned boot-state bytes are reserved so the kernel
    // allocator can never hand them out. Assembly failures fail closed.
    let boot_state =
        unsafe { &mut *core::ptr::addr_of_mut!(BOOT_STATE.0).cast::<LoaderBootState>() };
    let state_base = (boot_state as *const LoaderBootState as usize) as u64;
    let state_len = core::mem::size_of::<LoaderBootState>() as u64;
    match build_boot_info(
        &memory_map.map,
        Some((state_base, state_len)),
        &mut boot_state.regions,
    ) {
        Ok(info) => {
            boot_state.info = info;
            debugcon_write_numbered3(
                "AWEOS:UEFI:BOOTINFO:PASS regions=",
                boot_state.info.memory_region_count as usize,
                " reserved_bytes=",
                state_len as usize,
                " descriptors=",
                memory_map.map.descriptor_count(),
                "\n",
            );
        }
        Err(error) => {
            debugcon_write("AWEOS:UEFI:BOOTINFO:FAIL\n");
            match error {
                BootInfoBuildError::RegionCapacityExceeded => {
                    debugcon_write("AWEOS:UEFI:BOOTINFO:FAIL_REASON:REGION_CAPACITY\n");
                }
                BootInfoBuildError::LoaderRangeInvalid
                | BootInfoBuildError::LoaderRangeNotCovered
                | BootInfoBuildError::LoaderRangeOverlapsMmio => {
                    debugcon_write("AWEOS:UEFI:BOOTINFO:FAIL_REASON:LOADER_RANGE\n");
                }
                BootInfoBuildError::InvariantViolation | BootInfoBuildError::ValidationFailed => {
                    debugcon_write("AWEOS:UEFI:BOOTINFO:FAIL_REASON:VALIDATION\n");
                }
            }
            let _ = output_ascii(
                table,
                "AWEOS: boot information assembly failed; boot stopped.\r\n",
            );
            return EFI_SECURITY_VIOLATION;
        }
    }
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
