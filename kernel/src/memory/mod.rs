#![no_std]

pub mod address;
pub mod address_space;
pub mod allocator;
pub mod boot_direct_map;
pub mod boot_mapper;
pub mod boot_reserve;
pub mod frame;
pub mod kernel_map;
pub mod kernel_page_table_build;
pub mod mapper;
pub mod mmio_map;
pub mod page_table_build;
pub mod paging;
pub mod physical;
pub mod physical_tables;
pub mod region;
pub mod root_validation;
pub mod table_arena;
pub mod table_frames;
pub mod user_copy;
#[cfg(target_arch = "x86_64")]
pub mod x86_64;

pub use address::{PhysicalAddress, VirtualAddress};
pub use address_space::{AddressSpace, UserCopyError, UserMapping, checked_user_range};
pub use allocator::BumpAllocator;
pub use boot_direct_map::{
    DirectMapBootReport, DirectMapGateError, GATE_DIRECT_MAP_LIMIT, validate_boot_direct_map,
};
pub use boot_mapper::{BootMapError, BootMapper};
pub use boot_reserve::{
    BootOwnedRanges, BootReserveError, FrameReserver, MAX_BOOT_OWNED_RANGES, OwnedRange,
    boot_owned_ranges, reserve_boot_owned_ranges,
};
pub use frame::{
    BitmapFrameAllocator, BitmapFrameError, Frame, FrameAllocatorError, PAGE_SIZE,
    PhysicalFrameAllocator, checked_frame_end, frame_at, frame_end,
};
pub use kernel_map::{
    KERNEL_MMIO_BASE, KERNEL_MMIO_SIZE, KernelRegion, KernelRegionKind, LayoutError,
    direct_map_address, is_kernel_half, kernel_region_of, pml4_index, validate_layout,
    validate_region,
};
pub use kernel_page_table_build::{
    DIRECT_MAP_WINDOW_END, DirectMapFitError, KERNEL_PAGE_SIZE, KernelMapping,
    KernelPageBuildError, KernelPageTableBuilder, fits_direct_map_window, validate_kernel_mapping,
    validate_ram_ranges,
};
pub use mapper::{MapError, PageMapper};
pub use mmio_map::{MMIO_LEAF_FLAGS, MmioMappingPlan, MmioPlanError};
pub use page_table_build::{PageBuildError, TableMemory, UserPageTableBuilder};
pub use paging::{
    PageFlags, PageTable, PageTableEntry, indices as page_indices, page_offset, valid_mapping,
};
pub use physical::{FrameBitmap, PhysicalMemoryError};
pub use physical_tables::{
    DEFAULT_PHYSICAL_TABLE_POOL_CAPACITY, DirectMapError, DirectMapWindow, FramePoolSource,
    PhysicalTablePool,
};
pub use region::{Region, RegionKind};
pub use root_validation::{
    DEFAULT_ROOT_VALIDATION_TABLE_BUDGET, MAX_ROOT_VALIDATION_TABLES, RootValidationError,
    RootValidationReport, RootValidator,
};
pub use table_arena::{
    BOOT_TABLE_ARENA_FRAMES, TableArena, TableArenaError, TableArenaReserveError,
    reserve_table_arena,
};
pub use table_frames::{
    BuiltTables, DEFAULT_OWNED_CAPACITY, FrameReleaseError, OwnedTableFrames, TableFramePool,
    build_address_space,
};
pub use user_copy::{
    AccessorFault, CopyUserError, MAX_COPY_BYTES, PhysicalAccess, USER_COPY_PAGE_SIZE,
    copy_user_bytes_in, copy_user_bytes_out,
};
#[cfg(target_arch = "x86_64")]
pub use x86_64::activate_bootstrap_identity_map;
