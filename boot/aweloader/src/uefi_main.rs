#![no_std]
#![no_main]

//! Minimal x86_64 UEFI application entry point.
//!
//! The loader proves that the firmware can locate and execute
//! EFI/BOOT/BOOTX64.EFI, captures and validates the firmware memory map,
//! assembles the kernel BootInfo, and loads the reserved signed kernel
//! image from the EFI System Partition. No production trust root is
//! provisioned yet, so the boot always fails closed before any control
//! transfer; this binary must never boot an unsigned kernel.

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;

use core::alloc::{GlobalAlloc, Layout};
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicUsize, Ordering};

use awe_boot_protocol::{Architecture, BootInfo};
use aweloader::acpi::{self, AcpiError, Rsdp};
use aweloader::boot_info::{BootRegions, build_boot_info_with_reservations};
use aweloader::exit_boot::{self, ExitBootError};
use aweloader::firmware_load::{
    KERNEL_IMAGE_PATH, KernelLoadError, SequentialImageSource, load_kernel_image, utf16_path,
};
use aweloader::handoff::{TrustConfig, secure_handoff};
use aweloader::kernel_image::MAX_LOADABLE_SEGMENTS;
use aweloader::transfer_plan::{StackRegion, plan_verified_transfer};
use aweloader::uefi::{
    EFI_BOOT_SERVICES_SIGNATURE, EFI_DESCRIPTOR_MAX_SIZE, EFI_DESCRIPTOR_MIN_SIZE, EFI_LOADER_DATA,
    EFI_MAX_TABLE_SIZE, EFI_SYSTEM_TABLE_SIGNATURE, NormalizedMemoryMap,
    memory_descriptor_version_supported, normalize_memory_map, validate_efi_table_header,
};
use aweloader::volume_scan::{
    EFI_SUCCESS, VolumeScanStep, file_handle_is_owned_by_caller, parse_handle_count,
    volume_scan_step,
};
const EFI_ERROR_BIT: usize = 1usize << (usize::BITS - 1);
const EFI_INVALID_PARAMETER: usize = EFI_ERROR_BIT | 2;
const EFI_UNSUPPORTED: usize = EFI_ERROR_BIT | 3;
const EFI_OUT_OF_RESOURCES: usize = EFI_ERROR_BIT | 9;
const EFI_SECURITY_VIOLATION: usize = EFI_ERROR_BIT | 26;
const EFI_BUFFER_TOO_SMALL: usize = EFI_ERROR_BIT | 5;

pub type GetMemoryMapFn =
    unsafe extern "efiapi" fn(*mut usize, *mut u8, *mut usize, *mut usize, *mut u32) -> usize;

pub type OutputStringFn =
    unsafe extern "efiapi" fn(*mut EfiSimpleTextOutputProtocol, *const u16) -> usize;
pub type AllocatePoolFn = unsafe extern "efiapi" fn(u32, usize, *mut *mut u8) -> usize;
pub type FreePoolFn = unsafe extern "efiapi" fn(*mut u8) -> usize;

pub type ExitBootServicesFn = unsafe extern "efiapi" fn(usize, usize) -> usize;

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
/// Validated ACPI RSDP physical address from the firmware
/// configuration table; 0 when firmware presents no ACPI table.
static ACPI_RSDP: AtomicUsize = AtomicUsize::new(0);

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

#[repr(C)]
pub struct EfiGuid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

pub const EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_GUID: EfiGuid = EfiGuid {
    data1: 0x964e_5b22,
    data2: 0x6459,
    data3: 0x11d2,
    data4: [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b],
};

const EFI_LOCATE_SEARCH_TYPE_BY_PROTOCOL: usize = 2;
const EFI_FILE_MODE_READ: u64 = 0x0000_0000_0000_0001;
const EFI_FILE_NOT_FOUND: usize = EFI_ERROR_BIT | 14;
const MAX_FILE_SYSTEM_HANDLES: usize = 64;

pub type LocateHandleFn =
    unsafe extern "efiapi" fn(usize, *const EfiGuid, *const u8, *mut usize, *mut usize) -> usize;
pub type HandleProtocolFn = unsafe extern "efiapi" fn(usize, *const EfiGuid, *mut *mut u8) -> usize;
pub type OpenVolumeFn =
    unsafe extern "efiapi" fn(*mut EfiSimpleFileSystemProtocol, *mut *mut EfiFileProtocol) -> usize;
pub type FileOpenFn = unsafe extern "efiapi" fn(
    *mut EfiFileProtocol,
    *mut *mut EfiFileProtocol,
    *const u16,
    u64,
    u64,
) -> usize;
pub type FileReadFn = unsafe extern "efiapi" fn(*mut EfiFileProtocol, *mut usize, *mut u8) -> usize;
pub type FileCloseFn = unsafe extern "efiapi" fn(*mut EfiFileProtocol) -> usize;

#[repr(C)]
pub struct EfiSimpleFileSystemProtocol {
    pub revision: u64,
    pub open_volume: Option<OpenVolumeFn>,
}

#[repr(C)]
pub struct EfiFileProtocol {
    pub revision: u64,
    pub open: Option<FileOpenFn>,
    pub close: Option<FileCloseFn>,
    pub delete: usize,
    pub read: Option<FileReadFn>,
    pub write: usize,
    pub get_position: usize,
    pub set_position: usize,
    pub get_info: usize,
    pub set_info: usize,
    pub flush: usize,
}

/// Outcome of the firmware kernel-file load attempt.
enum KernelFileOutcome {
    Loaded(Vec<u8>),
    NotFound,
    LoadFailed(&'static str),
}

/// Sequential reader over an open EFI file protocol.
struct FirmwareFileSource {
    file: *mut EfiFileProtocol,
    read: FileReadFn,
    eof: bool,
}

impl SequentialImageSource for FirmwareFileSource {
    fn read_next(&mut self, buf: &mut [u8]) -> Result<usize, KernelLoadError> {
        if self.eof {
            return Ok(0);
        }
        let mut count = buf.len();
        let status = unsafe { (self.read)(self.file, &mut count, buf.as_mut_ptr()) };
        if status != EFI_SUCCESS {
            return Err(KernelLoadError::ReadFailed);
        }
        if count == 0 {
            self.eof = true;
            return Ok(0);
        }
        if count > buf.len() {
            return Err(KernelLoadError::ReadFailed);
        }
        Ok(count)
    }
}

unsafe fn close_file(file: *mut EfiFileProtocol) {
    if file.is_null() {
        return;
    }
    if let Some(close) = unsafe { (*file).close } {
        let _ = unsafe { close(file) };
    }
}

/// Locate an EFI Simple File System volume and open the reserved kernel
/// image path read-only. Absence of the file is a normal, non-fatal
/// outcome; every other firmware failure fails closed with a reason.
fn open_kernel_file(
    services: &EfiBootServices,
) -> Result<(*mut EfiFileProtocol, FileReadFn), &'static str> {
    if services.locate_handle == 0 || services.handle_protocol == 0 {
        return Err("NO_FILE_SERVICES");
    }
    let locate_handle: LocateHandleFn = unsafe { core::mem::transmute(services.locate_handle) };
    let handle_protocol: HandleProtocolFn =
        unsafe { core::mem::transmute(services.handle_protocol) };
    let guid = &EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_GUID;

    // Phase one: how many protocol handles exist?
    let mut size: usize = 0;
    let status = unsafe {
        locate_handle(
            EFI_LOCATE_SEARCH_TYPE_BY_PROTOCOL,
            guid,
            core::ptr::null(),
            &mut size,
            core::ptr::null_mut(),
        )
    };
    if status != EFI_BUFFER_TOO_SMALL {
        return Err("LOCATE_QUERY_FAILED");
    }
    if size == 0 || size > MAX_FILE_SYSTEM_HANDLES * core::mem::size_of::<usize>() {
        return Err("LOCATE_SIZE_INVALID");
    }

    // Phase two: collect the handles.
    let handle_capacity = size / core::mem::size_of::<usize>();
    let mut handles: Vec<usize> = vec![0; handle_capacity];
    let mut actual_size: usize = size;
    let status = unsafe {
        locate_handle(
            EFI_LOCATE_SEARCH_TYPE_BY_PROTOCOL,
            guid,
            core::ptr::null(),
            &mut actual_size,
            handles.as_mut_ptr(),
        )
    };
    if status != EFI_SUCCESS || actual_size > size {
        return Err("LOCATE_FAILED");
    }
    let found = parse_handle_count(actual_size, core::mem::size_of::<usize>())?;

    let Ok(path) = utf16_path(KERNEL_IMAGE_PATH) else {
        return Err("PATH_INVALID");
    };

    for &handle in handles.iter().take(found) {
        let mut interface: *mut u8 = core::ptr::null_mut();
        if unsafe { handle_protocol(handle, guid, &mut interface) } != EFI_SUCCESS
            || interface.is_null()
        {
            continue;
        }
        let file_system = unsafe { &*(interface as *mut EfiSimpleFileSystemProtocol) };
        let Some(open_volume) = file_system.open_volume else {
            continue;
        };
        let mut root: *mut EfiFileProtocol = core::ptr::null_mut();
        if unsafe { open_volume(interface.cast(), &mut root) } != EFI_SUCCESS || root.is_null() {
            continue;
        }
        let root_ref = unsafe { &*root };
        let Some(open) = root_ref.open else {
            unsafe { close_file(root) };
            continue;
        };
        let mut file: *mut EfiFileProtocol = core::ptr::null_mut();
        let status = unsafe { open(root, &mut file, path.as_ptr(), EFI_FILE_MODE_READ, 0) };
        // A volume without the image (EFI_FILE_NOT_FOUND) is not a boot
        // failure: keep scanning the remaining volumes. Fail closed with
        // FILE_NOT_FOUND only after every handle has been checked.
        let handle_opened = file_handle_is_owned_by_caller(status, file);
        if volume_scan_step(status, handle_opened) == VolumeScanStep::KeepScanning {
            // UEFI transfers ownership of the output handle only on success.
            // Never dereference/close a firmware-written pointer after Open()
            // reports an error, even if the output slot is unexpectedly non-null.
            unsafe { close_file(root) };
            continue;
        }
        let file_ref = unsafe { &*file };
        if let Some(read) = file_ref.read {
            unsafe { close_file(root) };
            return Ok((file, read));
        }
        unsafe { close_file(file) };
        unsafe { close_file(root) };
    }
    Err("FILE_NOT_FOUND")
}

/// Load the reserved kernel image bytes from firmware through the shared,
/// host-tested firmware_load module.
fn load_kernel_from_firmware(services: &EfiBootServices) -> KernelFileOutcome {
    let (file, read) = match open_kernel_file(services) {
        Ok(opened) => opened,
        Err("FILE_NOT_FOUND") => return KernelFileOutcome::NotFound,
        Err(reason) => return KernelFileOutcome::LoadFailed(reason),
    };
    let mut source = FirmwareFileSource {
        file,
        read,
        eof: false,
    };
    let outcome = match load_kernel_image(&mut source) {
        Ok(bytes) => KernelFileOutcome::Loaded(bytes),
        Err(KernelLoadError::ReadFailed) => KernelFileOutcome::LoadFailed("FILE_READ_FAILED"),
        Err(KernelLoadError::EmptyImage) => KernelFileOutcome::LoadFailed("FILE_EMPTY"),
        Err(KernelLoadError::TooSmall) => KernelFileOutcome::LoadFailed("IMAGE_TOO_SMALL"),
        Err(KernelLoadError::TooLarge) => KernelFileOutcome::LoadFailed("IMAGE_TOO_LARGE"),
        Err(KernelLoadError::PathTooLong) => KernelFileOutcome::LoadFailed("PATH_INVALID"),
    };
    unsafe { close_file(file) };
    outcome
}

/// Retry-safe ExitBootServices transaction: recapture the memory map into
/// the loader-owned BSS buffer after loader allocations (the firmware file
/// load allocated pool memory), validate it still covers every
/// loader-owned range as usable memory, then call ExitBootServices. The
/// firmware may invalidate the map under the loader; each
/// EFI_INVALID_PARAMETER answer retries the bounded transaction.
fn exit_boot_transaction(
    image_handle: usize,
    services: &EfiBootServices,
    required: &[(u64, u64)],
    destinations: &[(u64, u64)],
    boot_state: &mut LoaderBootState,
) -> Result<exit_boot::ExitBootMap, ExitBootError> {
    if services.get_memory_map == 0 || services.exit_boot_services == 0 {
        return Err(ExitBootError::NoExitBootServices);
    }
    let get_memory_map: GetMemoryMapFn = unsafe { core::mem::transmute(services.get_memory_map) };
    let exit_boot_services: ExitBootServicesFn =
        unsafe { core::mem::transmute(services.exit_boot_services) };

    for _ in 0..exit_boot::MAX_EXIT_BOOT_RETRIES {
        // The transaction buffer is static loader storage, not pool
        // memory: no allocation between capture and exit can invalidate it.
        let buffer = unsafe { exit_boot::exit_boot_buffer_bytes() };
        let mut map_size: usize = buffer.len();
        let mut map_key: usize = 0;
        let mut descriptor_size: usize = 0;
        let mut descriptor_version: u32 = 0;
        let status = unsafe {
            get_memory_map(
                &mut map_size,
                buffer.as_mut_ptr(),
                &mut map_key,
                &mut descriptor_size,
                &mut descriptor_version,
            )
        };
        if status == EFI_BUFFER_TOO_SMALL {
            // Fail closed: the fixed transaction buffer is already a
            // generous bound, and growing at the point of no return is
            // not possible without allocations.
            return Err(ExitBootError::MapBufferTooSmall);
        }
        if status != EFI_SUCCESS {
            return Err(ExitBootError::MapInvalid);
        }
        if !memory_descriptor_version_supported(descriptor_version) {
            return Err(ExitBootError::DescriptorVersionUnsupported);
        }
        if map_size == 0 || map_size > buffer.len() {
            return Err(ExitBootError::MapInvalid);
        }

        // The map is normalized and the required image/loader ranges are
        // validated before any irreversible firmware call.
        // Segment destinations are re-proven conventional-memory-covered
        // on every recapture: the map can change between retries, and a
        // destination that was free in an earlier capture may not be in
        // the map firmware finally accepts.
        let captured = exit_boot::accept_recapture_with_destinations(
            &buffer[..map_size],
            descriptor_size,
            map_key,
            required,
            destinations,
        )?;

        // Rebuild BootInfo from this exact post-allocation map. If firmware
        // invalidates the map key, the next iteration recaptures and rebuilds
        // the complete region array before retrying.
        boot_state.info =
            build_boot_info_with_reservations(&captured.map, required, &mut boot_state.regions)
                .map_err(|_| ExitBootError::BootInfoRejected)?;
        // The RSDP address was discovered and validated against the
        // firmware configuration table at entry; 0 means firmware
        // presented no ACPI table. It survives map recapture retries
        // because it is reapplied to every rebuilt BootInfo.
        boot_state.info.acpi_rsdp = ACPI_RSDP.load(Ordering::Acquire) as u64;

        // UEFI ExitBootServices is exactly (ImageHandle, MapKey). No
        // Boot Services call or allocation is permitted after success.
        let status = unsafe { exit_boot_services(image_handle, captured.map_key) };
        if status == EFI_SUCCESS {
            return Ok(captured);
        }
        if status == EFI_INVALID_PARAMETER {
            // The map was invalidated under the loader; recapture and retry.
            continue;
        }
        return Err(ExitBootError::ExitBootServicesFailed);
    }
    Err(ExitBootError::RetryExhausted)
}

/// Halt the CPU with interrupts disabled. Used after a successful
/// ExitBootServices, where firmware services no longer exist and the
/// kernel-entry transfer is the next milestone.
fn halt_after_exit_boot_services() -> ! {
    loop {
        unsafe {
            core::arch::asm!("cli; hlt", options(nomem, nostack));
        }
    }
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

/// Loader-owned initial kernel stack storage. The usable region (guard
/// page plus stack) is selected by StackRegion::from_loader_buffer and
/// included in the ExitBootServices required ranges; no stack switch or
/// control transfer happens yet, so this memory is reserved and
/// validated, not yet executed on.
#[repr(C, align(4096))]
struct KernelStackBuffer([u8; 64 * 1024]);

struct KernelStackCell(core::cell::UnsafeCell<KernelStackBuffer>);

// SAFETY: written by nobody yet; the address/length are read once on the
// single-threaded UEFI boot path for plan validation.
unsafe impl Sync for KernelStackCell {}

static KERNEL_STACK: KernelStackCell = KernelStackCell(core::cell::UnsafeCell::new(
    KernelStackBuffer([0; 64 * 1024]),
));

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
/// Bound on configuration-table entries scanned for ACPI. Firmware
/// presents a handful; more is treated as corrupt.
const MAX_CONFIG_TABLE_ENTRIES: usize = 512;
/// EFI_CONFIGURATION_TABLE entry size: 16-byte GUID + vendor pointer.
const CONFIG_TABLE_ENTRY_BYTES: usize = 24;

/// Discover and validate the ACPI RSDP from the firmware configuration
/// table. Absence is Ok(None); a present but corrupt table (bad entry
/// array, conflicting GUIDs, invalid RSDP) fails closed. Only the
/// RSDP structure itself is read, first the 20-byte ACPI 1.0 prefix
/// and, for revision >= 2, the full 36-byte structure.
fn discover_acpi_rsdp(table: &EfiSystemTable) -> Result<Option<(u64, Rsdp)>, AcpiError> {
    let count = table.number_of_table_entries;
    if count > MAX_CONFIG_TABLE_ENTRIES {
        return Err(AcpiError::BadLength);
    }
    if count == 0 {
        return Ok(None);
    }
    let base = table.configuration_table;
    if base == 0 || base & 0x7 != 0 {
        return Err(AcpiError::BadRootAddress);
    }
    // Collect only ACPI entries; selection logic is pure and tested.
    let mut candidates = [([0u8; 16], 0u64); 4];
    let mut found = 0usize;
    for index in 0..count {
        let entry = base + index * CONFIG_TABLE_ENTRY_BYTES;
        let mut guid = [0u8; 16];
        for (offset, byte) in guid.iter_mut().enumerate() {
            *byte = unsafe { core::ptr::read_unaligned((entry + offset) as *const u8) };
        }
        if guid != acpi::ACPI_20_TABLE_GUID && guid != acpi::ACPI_10_TABLE_GUID {
            continue;
        }
        if found >= candidates.len() {
            return Err(AcpiError::DuplicateTable);
        }
        let address = unsafe { core::ptr::read_unaligned((entry + 16) as *const u64) };
        candidates[found] = (guid, address);
        found += 1;
    }
    let Some(address) = acpi::select_rsdp_address(&candidates[..found])? else {
        return Ok(None);
    };
    let prefix =
        unsafe { core::slice::from_raw_parts(address as usize as *const u8, acpi::RSDP_V1_BYTES) };
    match acpi::validate_rsdp(prefix) {
        Ok(rsdp) => Ok(Some((address, rsdp))),
        Err(AcpiError::Truncated) => {
            // Revision >= 2: the extended fields must also validate.
            let full = unsafe {
                core::slice::from_raw_parts(address as usize as *const u8, acpi::RSDP_V2_BYTES)
            };
            Ok(Some((address, acpi::validate_rsdp(full)?)))
        }
        Err(error) => Err(error),
    }
}

pub unsafe extern "efiapi" fn efi_main(
    image_handle: usize,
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

    // ACPI discovery: validate the firmware RSDP now and record its
    // address for BootInfo. Absence is fine (acpi_rsdp stays 0);
    // a present but corrupt table stops the boot fail-closed.
    match discover_acpi_rsdp(table) {
        Ok(Some((address, rsdp))) => {
            ACPI_RSDP.store(address as usize, Ordering::Release);
            debugcon_write_numbered(
                "AWEOS:UEFI:ACPI:PASS revision=",
                rsdp.revision as usize,
                " rsdp=",
                address as usize,
                "\n",
            );
        }
        Ok(None) => debugcon_write("AWEOS:UEFI:ACPI:NONE\n"),
        Err(_) => {
            debugcon_write("AWEOS:UEFI:BOOT_BLOCKED:ACPI_RSDP_INVALID\n");
            let _ = output_ascii(
                table,
                "AWEOS: firmware ACPI table failed validation; boot stopped.\r\n",
            );
            return EFI_UNSUPPORTED;
        }
    }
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

    // Keep the loader-owned state range now, but defer BootInfo assembly
    // until the final post-allocation memory map is captured immediately
    // before ExitBootServices.
    let state_base = BOOT_STATE.0.get() as usize as u64;
    let state_len = core::mem::size_of::<LoaderBootState>() as u64;
    debugcon_write("AWEOS:UEFI:BOOTINFO:FINAL_MAP_DEFERRED\n");
    // Firmware file-loading path: read the signed kernel image bytes from
    // the EFI System Partition. Loading bytes executes nothing; the
    // fail-closed trust gate below still stops the boot before any
    // verification or transfer, so an absent or malformed image cannot
    // bypass trust-root provisioning.
    let kernel_image = match load_kernel_from_firmware(boot_services) {
        KernelFileOutcome::Loaded(bytes) => {
            debugcon_write_numbered(
                "AWEOS:UEFI:KERNEL:LOADED bytes=",
                bytes.len(),
                " cap=",
                aweloader::firmware_load::MAX_KERNEL_IMAGE_BYTES,
                "\n",
            );
            Some(bytes)
        }
        KernelFileOutcome::NotFound => {
            debugcon_write("AWEOS:UEFI:KERNEL:FILE_NOT_FOUND\n");
            None
        }
        KernelFileOutcome::LoadFailed(reason) => {
            debugcon_write("AWEOS:UEFI:KERNEL:LOAD_FAILED:");
            debugcon_write(reason);
            debugcon_write("\n");
            None
        }
    };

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

    // With a provisioned trust root, the loaded bytes must verify through
    // the secure_handoff contract before any further milestone.
    if let Some(image) = kernel_image.as_deref() {
        match secure_handoff(image, Architecture::X86_64, &store) {
            Ok(verified) => {
                debugcon_write_numbered(
                    "AWEOS:UEFI:KERNEL:VERIFIED payload_bytes=",
                    verified.image_size() as usize,
                    " image_bytes=",
                    image.len(),
                    "\n",
                );

                // Select the initial kernel stack inside loader-owned
                // storage (guard page + usable stack). Selection failure
                // stops the boot before ExitBootServices.
                let stack_buffer_base = KERNEL_STACK.0.get() as usize as u64;
                let stack_buffer_len = core::mem::size_of::<KernelStackBuffer>() as u64;
                let stack =
                    match StackRegion::from_loader_buffer(stack_buffer_base, stack_buffer_len) {
                        Ok(stack) => stack,
                        Err(error) => {
                            debugcon_write("AWEOS:UEFI:KERNEL:STACK:REJECTED:");
                            debugcon_write(error.reason());
                            debugcon_write("\n");
                            return EFI_UNSUPPORTED;
                        }
                    };

                // Every range that must survive the transition is checked
                // against loader-owned EFI descriptors and reserved in the
                // BootInfo built from the exact map accepted by firmware.
                // The stack buffer is included so coverage proves the
                // validated stack region survives ExitBootServices.
                let required = [
                    (state_base, state_len),
                    (image.as_ptr() as usize as u64, image.len() as u64),
                    exit_boot::exit_boot_buffer_range(),
                    (stack_buffer_base, stack_buffer_len),
                ];

                // Behind the verifier: the signed payload must also be a
                // plannable ELF whose entry matches the manifest and
                // whose physical placement cannot overwrite loader-owned
                // memory or the initial stack. The plan's reserved set
                // excludes the stack buffer itself (the stack lives in
                // it and is checked separately); the EBS required set
                // above includes it. ExitBootServices is not reached on
                // any plan failure; no stack switch or jump is claimed.
                let plan = match plan_verified_transfer(&verified, &required[..3], Some(stack)) {
                    Ok(plan) => {
                        debugcon_write_numbered3(
                            "AWEOS:UEFI:KERNEL:PLAN:PASS segments=",
                            plan.load_plan().segments().len(),
                            " entry_physical=",
                            plan.entry_physical() as usize,
                            " stack_top=",
                            plan.stack_top().unwrap_or(0) as usize,
                            "\n",
                        );
                        plan
                    }
                    Err(error) => {
                        debugcon_write("AWEOS:UEFI:KERNEL:PLAN:REJECTED:");
                        debugcon_write(error.reason());
                        debugcon_write("\n");
                        let _ = output_ascii(
                            table,
                            "AWEOS: verified kernel image has no safe load plan; boot stopped.\r\n",
                        );
                        return EFI_UNSUPPORTED;
                    }
                };

                // Destination ranges (copy + BSS) for the final-map gate
                // inside the ExitBootServices transaction. A checked-add
                // failure becomes a zero length, which the gate rejects.
                let (steps, step_count) = match plan.copy_steps(verified.image_size()) {
                    Ok(derived) => derived,
                    Err(error) => {
                        debugcon_write("AWEOS:UEFI:KERNEL:COPY_STEPS:REJECTED:");
                        debugcon_write(error.reason());
                        debugcon_write("\n");
                        return EFI_UNSUPPORTED;
                    }
                };
                let mut destinations = [(0u64, 0u64); MAX_LOADABLE_SEGMENTS];
                for (slot, step) in destinations.iter_mut().zip(steps[..step_count].iter()) {
                    *slot = (
                        step.destination_physical,
                        step.copy_bytes.checked_add(step.zero_bytes).unwrap_or(0),
                    );
                }

                let boot_state = unsafe { &mut *BOOT_STATE.0.get() };

                match exit_boot_transaction(
                    image_handle,
                    boot_services,
                    &required,
                    &destinations[..step_count],
                    boot_state,
                ) {
                    Ok(captured) => {
                        debugcon_write("AWEOS:UEFI:EBS:DONE\n");
                        debugcon_write_numbered3(
                            "AWEOS:UEFI:BOOTINFO:FINAL:PASS regions=",
                            boot_state.info.memory_region_count as usize,
                            " descriptors=",
                            captured.map.descriptor_count(),
                            " state_bytes=",
                            state_len as usize,
                            "\n",
                        );
                        debugcon_write("AWEOS:UEFI:EBS:KERNEL_ENTRY_PENDING\n");
                        // No UEFI console or Boot Services call is legal here.
                        halt_after_exit_boot_services();
                    }
                    Err(error) => {
                        debugcon_write("AWEOS:UEFI:EBS:FAILED:");
                        debugcon_write(error.reason());
                        debugcon_write("\n");
                        let _ = output_ascii(
                            table,
                            "AWEOS: ExitBootServices transaction failed; boot stopped.\r\n",
                        );
                        return EFI_UNSUPPORTED;
                    }
                }
            }
            Err(_) => {
                debugcon_write("AWEOS:UEFI:KERNEL:VERIFY:REJECTED\n");
                let _ = output_ascii(
                    table,
                    "AWEOS: the kernel image failed verification; boot stopped.\r\n",
                );
                return EFI_SECURITY_VIOLATION;
            }
        }
    }

    // No verified image was presented this boot. Never fall through to a
    // control transfer: fail closed.
    debugcon_write("AWEOS:UEFI:BOOT_BLOCKED:NO_VERIFIED_IMAGE\n");
    let _ = output_ascii(
        table,
        "AWEOS: no verified kernel image was presented; boot stopped.\r\n",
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
