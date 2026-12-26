#![no_std]
#![cfg_attr(not(test), no_main)]
#![allow(dead_code)]
#![allow(unused_attributes)]
#![allow(bad_asm_style)]

#[cfg(not(test))]
use awe_boot_protocol::{AWE_BOOT_MAGIC, Architecture, BootInfo, MemoryRegion};
#[cfg(not(test))]
use aweos_kernel::entry::{KernelBootStatus, kernel_entry};
#[cfg(target_arch = "x86_64")]
#[cfg(not(test))]
use aweos_kernel::memory::activate_bootstrap_identity_map;
#[allow(unused_imports)]
use aweos_kernel::memory::x86_64::{BOOTSTRAP_LEAF_FLAGS, BOOTSTRAP_TABLE_FLAGS};

#[cfg(not(test))]
unsafe extern "C" {
    static __kernel_start: u8;
    static __kernel_end: u8;
}

fn checked_kernel_image_range(start: u64, end: u64) -> Option<(u64, u64)> {
    let size = end.checked_sub(start)?;
    if size == 0 {
        return None;
    }
    Some((start, size))
}

#[cfg(not(test))]
fn linked_kernel_image_range() -> Option<(u64, u64)> {
    let start = core::ptr::addr_of!(__kernel_start) as u64;
    let end = core::ptr::addr_of!(__kernel_end) as u64;
    checked_kernel_image_range(start, end)
}

#[cfg(not(test))]
const MULTIBOOT1_BOOTLOADER_MAGIC: u32 = 0x2BAD_B002;
#[cfg(not(test))]
const MULTIBOOT2_BOOTLOADER_MAGIC: u32 = 0x36D7_6289;
/// aweloader UEFI handoff: EAX = this magic ("UEFI"), EBX = physical
/// address of the loader-built BootInfo. Must match UEFI_BOOT_MAGIC in
/// boot/aweloader/src/uefi_main.rs.
#[cfg(not(test))]
const UEFI_BOOT_MAGIC: u32 = 0x5545_4649;
#[cfg(not(test))]
const MAX_MEMORY_REGIONS: usize = awe_boot_protocol::MAX_MEMORY_REGIONS as usize;
#[cfg(not(test))]
const FALLBACK_MEMORY_BASE: u64 = 0x0100_0000;
#[cfg(not(test))]
const FALLBACK_MEMORY_LENGTH: u64 = 0x0200_0000;
#[cfg(not(test))]
const MULTIBOOT2_MIN_SIZE: usize = 16;
#[cfg(not(test))]
const MULTIBOOT2_MAX_SIZE: usize = 1024 * 1024;

// Boot-time storage and image validation can nest several 4 KiB buffers.
// Keep this stack separate from the static VirtIO DMA page and reserve
// canaries to detect both hard overflow and regression past the old budget.
const BOOT_STACK_SIZE: usize = 128 * 1024;
const BOOT_STACK_GUARD_SIZE: usize = 4 * 1024;
const BOOT_STACK_GUARD_BYTE: u8 = 0xA5;
const LEGACY_BOOT_STACK_SIZE: usize = 64 * 1024;
const BOOT_STACK_LEGACY_BOUNDARY_OFFSET: usize = BOOT_STACK_SIZE - LEGACY_BOOT_STACK_SIZE;

// Keep the guard and legacy-boundary probe within the reserved boot stack.
const _: () = assert!(BOOT_STACK_LEGACY_BOUNDARY_OFFSET + BOOT_STACK_GUARD_SIZE < BOOT_STACK_SIZE);

fn multiboot1_mmap_entry_valid(size: usize, remaining: usize) -> bool {
    size >= 20
        && size
            .checked_add(4)
            .is_some_and(|entry_len| entry_len <= remaining)
}

fn normalize_multiboot_memory_kind(kind: u32) -> u32 {
    match kind {
        1 => awe_boot_protocol::MEMORY_REGION_USABLE,
        3 => awe_boot_protocol::MEMORY_REGION_RECLAIMABLE,
        _ => awe_boot_protocol::MEMORY_REGION_RESERVED,
    }
}

#[cfg(not(test))]
static mut MEMORY_REGIONS: [MemoryRegion; MAX_MEMORY_REGIONS] = [MemoryRegion {
    base: 0,
    length: 0,
    kind: 2,
    reserved: 0,
}; MAX_MEMORY_REGIONS];

#[repr(C, packed)]
struct XenElfNote {
    namesz: u32,
    descsz: u32,
    type_: u32,
    name: [u8; 4],
    desc: u32,
}

#[used]
#[unsafe(link_section = ".note.Xen")]
#[unsafe(no_mangle)]
static PVH_NOTE: XenElfNote = XenElfNote {
    namesz: 4,
    descsz: 4,
    type_: 18, // XEN_ELFNOTE_PHYS32_ENTRY
    name: *b"Xen\0",
    desc: 0x0010_0000,
};

#[used]
#[unsafe(link_section = ".multiboot_header")]
#[unsafe(no_mangle)]
static MULTIBOOT1_HEADER: [u32; 3] = [
    0x1BAD_B002,
    0x0000_0003,
    0xE452_4FFF, // 0 - (0x1BADB002 + 0x00000003)
];

#[used]
#[unsafe(link_section = ".multiboot2_header")]
#[unsafe(no_mangle)]
static MULTIBOOT2_HEADER: [u32; 6] = [
    0xE852_50D6, // Magic
    0,           // Architecture (i386/x86_64)
    24,          // Header length
    0x17AD_AF12, // Checksum (0 - (0xE85250D6 + 0 + 24))
    0,           // End tag type (0), flags (0)
    8,           // End tag size (8)
];

#[cfg(not(test))]
#[unsafe(link_section = ".bss.boot")]
#[unsafe(no_mangle)]
static mut BOOT_PML4: [u64; 512] = [0; 512];

#[cfg(not(test))]
#[unsafe(link_section = ".bss.boot")]
#[unsafe(no_mangle)]
static mut BOOT_PDPT: [u64; 512] = [0; 512];

#[cfg(not(test))]
#[unsafe(link_section = ".bss.boot")]
#[unsafe(no_mangle)]
static mut BOOT_PD: [u64; 512] = [0; 512];

#[cfg(not(test))]
#[unsafe(link_section = ".bss.stack")]
#[unsafe(no_mangle)]
static mut BOOT_STACK: [u8; BOOT_STACK_SIZE] = [0; BOOT_STACK_SIZE];

#[cfg(not(test))]
fn initialize_boot_stack_guard() {
    let stack_base = core::ptr::addr_of_mut!(BOOT_STACK).cast::<u8>();
    for offset in 0..BOOT_STACK_GUARD_SIZE {
        unsafe {
            stack_base.add(offset).write_volatile(BOOT_STACK_GUARD_BYTE);
            stack_base
                .add(BOOT_STACK_LEGACY_BOUNDARY_OFFSET + offset)
                .write_volatile(BOOT_STACK_GUARD_BYTE);
        }
    }
}

#[cfg(not(test))]
fn boot_stack_guard_region_intact(offset: usize) -> bool {
    let stack_base = core::ptr::addr_of!(BOOT_STACK).cast::<u8>();
    (0..BOOT_STACK_GUARD_SIZE).all(|index| unsafe {
        stack_base.add(offset + index).read_volatile() == BOOT_STACK_GUARD_BYTE
    })
}

#[cfg(not(test))]
fn boot_stack_guard_intact() -> bool {
    boot_stack_guard_region_intact(0)
}

#[cfg(not(test))]
fn boot_stack_legacy_boundary_intact() -> bool {
    boot_stack_guard_region_intact(BOOT_STACK_LEGACY_BOUNDARY_OFFSET)
}

#[cfg(not(test))]
core::arch::global_asm!(
    r#"
.intel_syntax noprefix
.code32
.section .text.boot
.global _start
.type _start, @function
_start:
    cli

    # Multiboot2 enters the kernel in 32-bit protected mode with
    # EAX = boot magic and EBX = Multiboot2 information pointer.
    mov dword ptr [boot_magic_saved], eax
    mov dword ptr [boot_info_saved], ebx

    # Build a supervisor-only identity map for the first 1 GiB using 2 MiB pages.
    # PML4[0] -> PDPT[0] -> PD[0..511].
    mov eax, offset BOOT_PDPT
    or eax, {table_flags}
    mov dword ptr [BOOT_PML4], eax
    mov dword ptr [BOOT_PML4 + 4], 0

    mov eax, offset BOOT_PD
    or eax, {table_flags}
    mov dword ptr [BOOT_PDPT], eax
    mov dword ptr [BOOT_PDPT + 4], 0

    xor ecx, ecx
1:
    mov eax, ecx
    shl eax, 21
    or eax, {leaf_flags}
    mov dword ptr [BOOT_PD + ecx * 8], eax
    mov dword ptr [BOOT_PD + ecx * 8 + 4], 0
    inc ecx
    cmp ecx, 512
    jb 1b

    mov eax, offset BOOT_PML4
    mov cr3, eax

    # Enable PAE and long mode.
    mov eax, cr4
    or eax, 0x20
    mov cr4, eax

    mov ecx, 0xC0000080
    rdmsr
    or eax, 0x100
    wrmsr

    mov eax, cr0
    or eax, 0x80000000
    mov cr0, eax

    # Temporary 64-bit GDT: null, 64-bit code, data.
    lgdt [gdt64_descriptor]

    # Encode a 32-bit protected-mode far jump directly. The destination
    # is below 4 GiB because the linker places the image at 1 MiB.
    .byte 0xEA
    .long long_mode_entry
    .word 0x08

.code64
long_mode_entry:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ss, ax

    lea rsp, [rip + BOOT_STACK + {boot_stack_size}]
    and rsp, -16
    xor rbp, rbp

    mov edi, dword ptr [rip + boot_magic_saved]
    mov esi, dword ptr [rip + boot_info_saved]
    call rust_main

.Lhalt:
    hlt
    jmp .Lhalt

.align 8
boot_magic_saved:
    .long 0
boot_info_saved:
    .long 0

.align 8
gdt64:
    .quad 0
    .quad 0x00AF9A000000FFFF
gdt64_data:
    .quad 0x00CF92000000FFFF
gdt64_end:
gdt64_descriptor:
    .word gdt64_end - gdt64 - 1
    .quad gdt64

.size _start, .-_start
.att_syntax prefix
"#,
    table_flags = const BOOTSTRAP_TABLE_FLAGS,
    leaf_flags = const BOOTSTRAP_LEAF_FLAGS,
    boot_stack_size = const BOOT_STACK_SIZE,
);

#[cfg(test)]
fn main() {}

#[cfg(test)]
mod bootstrap_paging_tests {
    use super::{
        BOOT_STACK_GUARD_SIZE, BOOT_STACK_LEGACY_BOUNDARY_OFFSET, BOOT_STACK_SIZE,
        multiboot1_mmap_entry_valid, normalize_multiboot_memory_kind,
    };
    use aweos_kernel::memory::{
        PageFlags,
        x86_64::{BOOTSTRAP_LEAF_FLAGS, BOOTSTRAP_TABLE_FLAGS},
    };

    fn assert_supervisor_only(table_flags: u64, leaf_flags: u64) {
        assert!(table_flags & PageFlags::PRESENT.0 != 0);
        assert!(table_flags & PageFlags::WRITABLE.0 != 0);
        assert_eq!(table_flags & PageFlags::USER.0, 0);
        assert!(leaf_flags & PageFlags::HUGE.0 != 0);
        assert_eq!(leaf_flags & PageFlags::USER.0, 0);
    }

    #[test]
    fn boot_stack_budget_has_a_hard_guard_and_legacy_boundary_probe() {
        assert_eq!(BOOT_STACK_SIZE, 128 * 1024);
        assert_eq!(BOOT_STACK_GUARD_SIZE, 4 * 1024);
        assert_eq!(BOOT_STACK_LEGACY_BOUNDARY_OFFSET, 64 * 1024);
    }

    #[test]
    fn bootstrap_page_table_flags_never_grant_user_access() {
        assert_supervisor_only(BOOTSTRAP_TABLE_FLAGS, BOOTSTRAP_LEAF_FLAGS);
    }

    #[test]
    fn linked_kernel_image_bounds_return_a_checked_nonzero_length() {
        assert_eq!(
            super::checked_kernel_image_range(0x10_0000, 0x12_3000),
            Some((0x10_0000, 0x23_000))
        );
        assert_eq!(
            super::checked_kernel_image_range(0x10_0000, 0x10_0000),
            None
        );
        assert_eq!(
            super::checked_kernel_image_range(0x20_0000, 0x10_0000),
            None
        );
    }

    #[test]
    fn multiboot1_memory_map_entry_size_is_bounded_by_remaining_bytes() {
        assert!(multiboot1_mmap_entry_valid(20, 24));
        assert!(multiboot1_mmap_entry_valid(24, 28));
        assert!(!multiboot1_mmap_entry_valid(19, 23));
        assert!(!multiboot1_mmap_entry_valid(20, 23));
        assert!(!multiboot1_mmap_entry_valid(usize::MAX, usize::MAX));
    }

    #[test]
    fn multiboot_memory_types_are_normalized_fail_closed() {
        assert_eq!(
            normalize_multiboot_memory_kind(1),
            awe_boot_protocol::MEMORY_REGION_USABLE
        );
        assert_eq!(
            normalize_multiboot_memory_kind(3),
            awe_boot_protocol::MEMORY_REGION_RECLAIMABLE
        );
        assert_eq!(
            normalize_multiboot_memory_kind(2),
            awe_boot_protocol::MEMORY_REGION_RESERVED
        );
        assert_eq!(
            normalize_multiboot_memory_kind(4),
            awe_boot_protocol::MEMORY_REGION_RESERVED
        );
        assert_eq!(
            normalize_multiboot_memory_kind(5),
            awe_boot_protocol::MEMORY_REGION_RESERVED
        );
        assert_eq!(
            normalize_multiboot_memory_kind(u32::MAX),
            awe_boot_protocol::MEMORY_REGION_RESERVED
        );
    }
}

#[cfg(not(test))]
#[unsafe(no_mangle)]
pub extern "C" fn rust_main(boot_magic: u32, boot_info_addr: u64) -> ! {
    initialize_boot_stack_guard();
    serial_init();
    serial_write(b"============================================================\r\n");
    serial_write(b"  AWEOS Bootloader (AWELoader v1.0)\r\n");
    serial_write(b"============================================================\r\n");
    serial_write(b"AWELoader: Handing boot information to CellKernel...\r\n\r\n");

    // The banner below used to claim paging, allocators, APIC, IPC, VFS and
    // a running scheduler before they existed. Subsystems report their own
    // real status as they are initialized in kernel_entry; this early path
    // only does serial setup and boot-info validation.
    serial_write(b"  AWEOS CellKernel x86_64 (early boot)\r\n");

    serial_write(b"AWEOS CellKernel\r\n");

    let mut info = if boot_magic == MULTIBOOT1_BOOTLOADER_MAGIC {
        serial_write(b"AWEOS boot: x86_64 Multiboot1 entry\r\n");
        if boot_info_addr == 0 {
            serial_write(b"AWEOS: invalid Multiboot handoff\r\n");
            halt_forever();
        }
        parse_multiboot1(boot_info_addr as usize)
    } else if boot_magic == MULTIBOOT2_BOOTLOADER_MAGIC {
        serial_write(b"AWEOS boot: x86_64 Multiboot2 entry\r\n");
        if boot_info_addr == 0 {
            serial_write(b"AWEOS: invalid Multiboot handoff\r\n");
            halt_forever();
        }
        parse_multiboot2(boot_info_addr as usize)
    } else if boot_magic == UEFI_BOOT_MAGIC {
        serial_write(b"AWEOS boot: x86_64 UEFI entry (aweloader)\r\n");
        match parse_uefi_boot_info(boot_info_addr as usize) {
            Some(info) => info,
            None => {
                serial_write(b"AWEOS: invalid UEFI BootInfo handoff\r\n");
                halt_forever();
            }
        }
    } else {
        serial_write(b"AWEOS boot: x86_64 Direct/PVH entry\r\n");
        fallback_boot_info()
    };

    let Some((kernel_base, kernel_size)) = linked_kernel_image_range() else {
        serial_write(b"AWEOS: invalid linker kernel-image bounds\r\n");
        halt_forever();
    };
    info.kernel_base = kernel_base;
    info.kernel_size = kernel_size;
    serial_write(b"AWEOS: kernel image range supplied to memory manager\r\n");

    match kernel_entry(&info) {
        KernelBootStatus::Ready => {
            serial_write(b"AWEOS: boot protocol validated\r\n");
            #[cfg(target_arch = "x86_64")]
            unsafe {
                activate_bootstrap_identity_map();
            }
            serial_write(b"AWEOS: x86_64 bootstrap paging = ACTIVE\r\n");
            // Real virtio-blk device path, now that the bootstrap
            // tables are the active CR3 (the MMIO mapping installs
            // into them; during kernel_entry the boot stub's tables
            // are still live). Interrupts are still masked and the
            // scheduler threads have not run yet, so the polled
            // probe is atomic. Absent device = one skipped line;
            // any failed stage fails closed and boot continues.
            // See aweos_kernel::drivers::virtio_blk_real.
            #[cfg(all(target_arch = "x86_64", target_os = "none"))]
            aweos_kernel::drivers::virtio_blk_real::probe_block_device();
            // Post-probe storage bring-up: 512→4096 sector adapter
            // over the runtime virtio-blk device, then the storage
            // layer's GPT scan against real device sectors.
            #[cfg(all(target_arch = "x86_64", target_os = "none"))]
            aweos_kernel::drivers::virtio_blk_real::scan_boot_gpt();
            // Supervised storaged owner: consume the single-shot
            // exclusive partition handle into the supervised service
            // (volume registration + mount). See
            // awe_storaged::service and docs/STORAGE_RUNTIME_NEXT_GATE.md.
            #[cfg(all(target_arch = "x86_64", target_os = "none"))]
            aweos_kernel::drivers::virtio_blk_real::boot_supervised_storage();
            if !boot_stack_guard_intact() {
                serial_write(b"AWEOS: FATAL: boot stack guard corrupted\r\n");
                halt_forever();
            }
            serial_write(b"AWEOS: [boot-stack] guard intact size=131072 guard=4096 legacy64k=");
            if boot_stack_legacy_boundary_intact() {
                serial_write(b"WITHIN");
            } else {
                serial_write(b"EXCEEDED");
            }
            serial_write(b"\r\n");
            serial_write(b"AWEOS: kernel state = RUNNING\r\n");
        }
        KernelBootStatus::InvalidBootInfo => {
            serial_write(b"AWEOS: invalid boot info\r\n");
            halt_forever();
        }
        KernelBootStatus::UnsupportedArchitecture => {
            serial_write(b"AWEOS: unsupported architecture\r\n");
            halt_forever();
        }
        KernelBootStatus::NoCpu => {
            serial_write(b"AWEOS: no CPU reported\r\n");
            halt_forever();
        }
        KernelBootStatus::NoUsableMemory => {
            serial_write(b"AWEOS: no usable memory reported\r\n");
            halt_forever();
        }
        KernelBootStatus::InvalidMemoryMap => {
            serial_write(b"AWEOS: invalid or unsafe physical memory map\r\n");
            halt_forever();
        }
        KernelBootStatus::BootReservationFailed => {
            serial_write(b"AWEOS: boot-owned physical range reservation failed\r\n");
            halt_forever();
        }
        KernelBootStatus::DirectMapWindowExceeded => {
            serial_write(b"AWEOS: usable RAM exceeds the bounded direct-map window\r\n");
            halt_forever();
        }
    }

    serial_write(b"AWEOS: kernel is alive\r\n");
    idle_forever();
}

/// Idle loop for the boot context. Enabling interrupts arms the PIT, which
/// drives the preemptive kernel-thread scheduler armed in `kernel_entry`.
/// The boot context remains runnable as the system's idle thread, so the
/// CPU always has a valid thread to return to.
#[cfg(not(test))]
fn idle_forever() -> ! {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        core::arch::asm!("sti", options(nomem, nostack));
    }
    loop {
        unsafe {
            core::arch::asm!("hlt", options(nomem, nostack, preserves_flags));
        }
    }
}

#[cfg(not(test))]
fn halt_forever() -> ! {
    loop {
        unsafe {
            core::arch::asm!("hlt", options(nomem, nostack, preserves_flags));
        }
    }
}

/// Consume the aweloader UEFI BootInfo. The loader's BootInfo and region
/// array live in loader-owned memory that the map itself marks reserved,
/// but the kernel copies both into its own storage anyway so nothing
/// later depends on loader memory staying untouched. Any structural
/// defect fails closed (None); region contents are validated by
/// kernel_entry's allocator construction.
#[cfg(not(test))]
fn parse_uefi_boot_info(addr: usize) -> Option<BootInfo> {
    if addr == 0 {
        return None;
    }
    let info = unsafe { core::ptr::read_unaligned(addr as *const BootInfo) };
    if info.magic != AWE_BOOT_MAGIC
        || info.version != awe_boot_protocol::AWE_BOOT_VERSION
        || (info.size as usize) < core::mem::size_of::<BootInfo>()
        || info.architecture != Architecture::X86_64
        || info.cpu_count == 0
        || info.memory_regions.is_null()
        || info.memory_region_count == 0
        || info.memory_region_count as usize > MAX_MEMORY_REGIONS
    {
        return None;
    }
    let regions_ptr = core::ptr::addr_of_mut!(MEMORY_REGIONS) as *mut MemoryRegion;
    for index in 0..info.memory_region_count as usize {
        let region = unsafe { core::ptr::read_unaligned(info.memory_regions.add(index)) };
        if region.length == 0 {
            return None;
        }
        unsafe {
            core::ptr::write(regions_ptr.add(index), region);
        }
    }
    Some(BootInfo {
        memory_regions: regions_ptr,
        ..info
    })
}

#[cfg(not(test))]
fn fallback_boot_info() -> BootInfo {
    let regions_ptr = core::ptr::addr_of_mut!(MEMORY_REGIONS) as *mut MemoryRegion;
    unsafe {
        core::ptr::write(
            regions_ptr,
            MemoryRegion {
                base: FALLBACK_MEMORY_BASE,
                length: FALLBACK_MEMORY_LENGTH,
                kind: 1,
                reserved: 0,
            },
        );
    }
    BootInfo {
        magic: AWE_BOOT_MAGIC,
        version: awe_boot_protocol::AWE_BOOT_VERSION,
        size: core::mem::size_of::<BootInfo>() as u32,
        architecture: Architecture::X86_64,
        cpu_count: 1,
        memory_regions: regions_ptr,
        memory_region_count: 1,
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

#[cfg(not(test))]
fn parse_multiboot1(addr: usize) -> BootInfo {
    if addr == 0 {
        return BootInfo::empty(Architecture::X86_64);
    }

    if addr.checked_add(52).is_none() {
        return BootInfo::empty(Architecture::X86_64);
    }
    let flags = unsafe { core::ptr::read_unaligned(addr as *const u32) };
    let regions_ptr = core::ptr::addr_of_mut!(MEMORY_REGIONS) as *mut MemoryRegion;
    let mut region_count = 0u32;

    if (flags & (1 << 6)) != 0 {
        let Some(mmap_length_ptr) = addr.checked_add(44) else {
            return BootInfo::empty(Architecture::X86_64);
        };
        let Some(mmap_addr_ptr) = addr.checked_add(48) else {
            return BootInfo::empty(Architecture::X86_64);
        };
        let mmap_length =
            unsafe { core::ptr::read_unaligned(mmap_length_ptr as *const u32) } as usize;
        let mmap_addr = unsafe { core::ptr::read_unaligned(mmap_addr_ptr as *const u32) } as usize;
        if mmap_length == 0 || mmap_addr == 0 || mmap_addr.checked_add(mmap_length).is_none() {
            return BootInfo::empty(Architecture::X86_64);
        }

        let mut offset = 0usize;
        while offset < mmap_length {
            if region_count as usize >= MAX_MEMORY_REGIONS {
                return BootInfo::empty(Architecture::X86_64);
            }
            let remaining = mmap_length - offset;
            if remaining < 4 {
                return BootInfo::empty(Architecture::X86_64);
            }
            let Some(entry_ptr) = mmap_addr.checked_add(offset) else {
                return BootInfo::empty(Architecture::X86_64);
            };
            let size = unsafe { core::ptr::read_unaligned(entry_ptr as *const u32) } as usize;
            if !multiboot1_mmap_entry_valid(size, remaining) {
                return BootInfo::empty(Architecture::X86_64);
            }
            let Some(base_ptr) = entry_ptr.checked_add(4) else {
                return BootInfo::empty(Architecture::X86_64);
            };
            let Some(length_ptr) = entry_ptr.checked_add(12) else {
                return BootInfo::empty(Architecture::X86_64);
            };
            let Some(kind_ptr) = entry_ptr.checked_add(20) else {
                return BootInfo::empty(Architecture::X86_64);
            };
            let base = unsafe { core::ptr::read_unaligned(base_ptr as *const u64) };
            let length = unsafe { core::ptr::read_unaligned(length_ptr as *const u64) };
            let raw_kind = unsafe { core::ptr::read_unaligned(kind_ptr as *const u32) };
            let kind = normalize_multiboot_memory_kind(raw_kind);

            unsafe {
                core::ptr::write(
                    regions_ptr.add(region_count as usize),
                    MemoryRegion {
                        base,
                        length,
                        kind,
                        reserved: 0,
                    },
                );
            }
            region_count += 1;
            offset += size + 4;
        }
    }

    if region_count == 0 {
        let mem_upper = if (flags & (1 << 0)) != 0 {
            let Some(mem_upper_ptr) = addr.checked_add(8) else {
                return BootInfo::empty(Architecture::X86_64);
            };
            unsafe { core::ptr::read_unaligned(mem_upper_ptr as *const u32) as u64 }
        } else {
            0
        };
        let length = if mem_upper > 0 {
            mem_upper * 1024
        } else {
            FALLBACK_MEMORY_LENGTH
        };
        unsafe {
            core::ptr::write(
                regions_ptr,
                MemoryRegion {
                    base: FALLBACK_MEMORY_BASE,
                    length,
                    kind: 1,
                    reserved: 0,
                },
            );
        }
        region_count = 1;
    }

    BootInfo {
        magic: AWE_BOOT_MAGIC,
        version: awe_boot_protocol::AWE_BOOT_VERSION,
        size: core::mem::size_of::<BootInfo>() as u32,
        architecture: Architecture::X86_64,
        cpu_count: 1,
        memory_regions: regions_ptr,
        memory_region_count: region_count,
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

#[cfg(not(test))]
fn parse_multiboot2(addr: usize) -> BootInfo {
    if addr == 0 {
        return BootInfo::empty(Architecture::X86_64);
    }

    let total_size = unsafe { core::ptr::read_unaligned(addr as *const u32) } as usize;
    if !(MULTIBOOT2_MIN_SIZE..=MULTIBOOT2_MAX_SIZE).contains(&total_size)
        || addr.checked_add(total_size).is_none()
    {
        return BootInfo::empty(Architecture::X86_64);
    }

    let regions_ptr = core::ptr::addr_of_mut!(MEMORY_REGIONS) as *mut MemoryRegion;
    let mut region_count = 0u32;
    let mut basic_mem_upper_kb = 0u64;
    let (
        mut framebuffer_address,
        mut framebuffer_size,
        mut framebuffer_width,
        mut framebuffer_height,
        mut framebuffer_pitch,
        mut acpi_rsdp,
    ) = (0u64, 0u64, 0u32, 0u32, 0u32, 0u64);
    let mut saw_end_tag = false;

    let mut offset = 8usize;
    while offset + 8 <= total_size {
        let tag = unsafe { core::ptr::read_unaligned((addr + offset) as *const u32) };
        let size = unsafe { core::ptr::read_unaligned((addr + offset + 4) as *const u32) } as usize;

        if tag == 0 {
            if size == 8 {
                saw_end_tag = true;
            }
            break;
        }
        if size < 8 || offset.saturating_add(size) > total_size {
            return BootInfo::empty(Architecture::X86_64);
        }

        match tag {
            4 if size >= 16 => {
                basic_mem_upper_kb =
                    unsafe { core::ptr::read_unaligned((addr + offset + 12) as *const u32) } as u64;
            }
            6 if size >= 16 => {
                let entry_size =
                    unsafe { core::ptr::read_unaligned((addr + offset + 8) as *const u32) }
                        as usize;
                if entry_size < 24 || !(size - 16).is_multiple_of(entry_size) {
                    return BootInfo::empty(Architecture::X86_64);
                }
                let mut entry = offset + 16;
                let entry_end = offset + size;
                while entry < entry_end {
                    if region_count as usize >= MAX_MEMORY_REGIONS {
                        return BootInfo::empty(Architecture::X86_64);
                    }
                    let base = unsafe { core::ptr::read_unaligned((addr + entry) as *const u64) };
                    let length =
                        unsafe { core::ptr::read_unaligned((addr + entry + 8) as *const u64) };
                    let raw_kind =
                        unsafe { core::ptr::read_unaligned((addr + entry + 16) as *const u32) };
                    let kind = normalize_multiboot_memory_kind(raw_kind);
                    unsafe {
                        core::ptr::write(
                            regions_ptr.add(region_count as usize),
                            MemoryRegion {
                                base,
                                length,
                                kind,
                                reserved: 0,
                            },
                        );
                    }
                    region_count += 1;
                    entry += entry_size;
                }
            }
            8 if size >= 32 => {
                framebuffer_address =
                    unsafe { core::ptr::read_unaligned((addr + offset + 8) as *const u64) };
                framebuffer_pitch =
                    unsafe { core::ptr::read_unaligned((addr + offset + 16) as *const u32) };
                framebuffer_width =
                    unsafe { core::ptr::read_unaligned((addr + offset + 20) as *const u32) };
                framebuffer_height =
                    unsafe { core::ptr::read_unaligned((addr + offset + 24) as *const u32) };
                framebuffer_size =
                    (framebuffer_pitch as u64).saturating_mul(framebuffer_height as u64);
            }
            14 | 15 if size >= 16 => {
                acpi_rsdp = (addr + offset + 8) as u64;
            }
            _ => {}
        }

        offset = offset.saturating_add(size + 7) & !7;
    }

    if !saw_end_tag {
        return BootInfo::empty(Architecture::X86_64);
    }

    let mut has_usable = false;
    for index in 0..region_count as usize {
        let region = unsafe { core::ptr::read(regions_ptr.add(index)) };
        if region.kind == 1 && region.length >= 4096 {
            has_usable = true;
            break;
        }
    }

    if !has_usable {
        let length = basic_mem_upper_kb.saturating_mul(1024);
        unsafe {
            core::ptr::write(
                regions_ptr,
                MemoryRegion {
                    base: if length >= 4096 {
                        0x0010_0000
                    } else {
                        FALLBACK_MEMORY_BASE
                    },
                    length: if length >= 4096 {
                        length
                    } else {
                        FALLBACK_MEMORY_LENGTH
                    },
                    kind: 1,
                    reserved: 0,
                },
            );
        }
        region_count = 1;
    }

    BootInfo {
        magic: AWE_BOOT_MAGIC,
        version: awe_boot_protocol::AWE_BOOT_VERSION,
        size: core::mem::size_of::<BootInfo>() as u32,
        architecture: Architecture::X86_64,
        cpu_count: 1,
        memory_regions: regions_ptr,
        memory_region_count: region_count,
        framebuffer_address,
        framebuffer_size,
        framebuffer_width,
        framebuffer_height,
        framebuffer_pitch,
        acpi_rsdp,
        device_tree: 0,
        kernel_base: 0,
        kernel_size: 0,
    }
}

#[cfg(not(test))]
fn serial_init() {
    unsafe {
        core::arch::asm!(
            "mov dx, 0x3F9", "xor al, al", "out dx, al",
            "mov dx, 0x3FB", "mov al, 0x80", "out dx, al",
            "mov dx, 0x3F8", "mov al, 3", "out dx, al",
            "mov dx, 0x3FB", "mov al, 3", "out dx, al",
            "mov dx, 0x3FA", "mov al, 0xC7", "out dx, al",
            "mov dx, 0x3FC", "mov al, 0x0B", "out dx, al",
            out("al") _, out("dx") _, options(nostack, preserves_flags)
        );
    }
}

#[cfg(not(test))]
fn serial_write(bytes: &[u8]) {
    for &byte in bytes {
        unsafe {
            while (in8(0x3FD) & 0x20) == 0 {}
            out8(0x3F8, byte);
        }
    }
}

#[cfg(not(test))]
#[inline(always)]
unsafe fn out8(port: u16, val: u8) {
    unsafe {
        core::arch::asm!("out dx, al", in("dx") port, in("al") val, options(nomem, nostack, preserves_flags));
    }
}

#[cfg(not(test))]
#[inline(always)]
unsafe fn in8(port: u16) -> u8 {
    let val: u8;
    unsafe {
        core::arch::asm!("in al, dx", in("dx") port, out("al") val, options(nomem, nostack, preserves_flags));
    }
    val
}

#[cfg(not(test))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    serial_write(b"AWEOS: KERNEL PANIC\r\n");
    halt_forever();
}
