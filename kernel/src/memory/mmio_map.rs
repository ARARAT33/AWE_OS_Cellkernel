#![no_std]

//! Validated mapping plan for one device-MMIO window (a resolved BAR
//! sub-window, e.g. a VirtIO common/notify/device/ISR region).
//!
//! This is the bridge between BAR resolution (`drivers::pci_virtio_probe`,
//! which proves a window lies inside an assigned memory BAR) and the
//! kernel-half page-table builder (`kernel_page_table_build`, which
//! installs supervisor-only leaves into planned regions). Neither side
//! alone could express a device mapping before: the builder had no MMIO
//! region, so a BAR window could only have been placed in the cacheable
//! direct map or rejected as outside every planned region.
//!
//! A plan is pure arithmetic plus policy. It never installs page tables,
//! never writes CR3, and never touches the device: activation still
//! requires a higher-half kernel image and the `cr3_contract` gate, and
//! register access still requires a caller that owns the mapped window.
//! What a plan proves, fail-closed:
//!
//! - the window is a real, non-empty physical extent that does not wrap
//!   and stays inside the representable four-level physical space;
//! - the page-rounded physical extent never includes frame 0;
//! - the virtual extent is page-aligned, lies wholly inside the bounded
//!   `KernelMmio` region, and overlaps no existing plan's virtual extent;
//! - the leaf flags are exactly the device policy the builder and the
//!   root validator enforce (present, writable, no-execute,
//!   cache-disable; no write-through, no global, no user, no huge).
//!
//! Physical aliasing between plans is permitted only because the leaf
//! policy is fixed: two windows sharing a device page (common for
//! VirtIO config structures in one BAR page) get identical uncacheable
//! translations, so no conflicting-cacheability alias can arise. Virtual
//! overlap is always rejected.

use super::kernel_map::{KERNEL_MMIO_BASE, KERNEL_MMIO_SIZE, KernelRegionKind, kernel_region_of};
use super::kernel_page_table_build::{
    KERNEL_PAGE_SIZE, KernelMapping, KernelPageBuildError, validate_kernel_mapping,
};
use super::paging::{PageFlags, PageTableEntry};

/// The only leaf flags a device-MMIO mapping may carry. Kept as one
/// constant so the plan, the builder policy and the root validator
/// cannot drift apart: present + writable (register writes) +
/// no-execute (W^X) + cache-disable (PCD set, PWT clear: UC- under the
/// default PAT). No GLOBAL, so the translation cannot survive a CR3
/// switch into another address space.
pub const MMIO_LEAF_FLAGS: PageFlags = PageFlags::PRESENT
    .union(PageFlags::WRITABLE)
    .union(PageFlags::NO_EXECUTE)
    .union(PageFlags::CACHE_DISABLE);

/// Failure modes of MMIO mapping-plan construction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MmioPlanError {
    /// The window base is zero or its length is zero: no device there.
    EmptyWindow,
    /// Window or extent arithmetic overflowed, or the physical extent
    /// leaves the representable four-level physical address space.
    Overflow,
    /// Page-rounding the window would map frame 0 (legacy IVT/BDA, and
    /// the shared validator's "no frame" sentinel).
    FrameZero,
    /// The virtual base is not page-aligned.
    MisalignedVirtualBase,
    /// The virtual extent is not wholly inside the bounded MMIO region
    /// (user half, another planned region, a gap, or past the region end).
    OutsideMmioRegion,
    /// The virtual extent overlaps an existing plan's virtual extent.
    VirtualOverlap,
    /// The resulting kernel mapping failed builder validation. Carries
    /// the builder's error so the two policies stay visibly in agreement.
    InvalidKernelMapping(KernelPageBuildError),
}

/// One validated device-MMIO mapping plan: a physical window, the
/// page-rounded extent that must be mapped to cover it, and where that
/// extent sits in the kernel MMIO region.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MmioMappingPlan {
    /// Virtual start of the mapped extent (page-aligned, in KernelMmio).
    pub virtual_start: u64,
    /// Physical start of the mapped extent (window base rounded down).
    pub physical_start: u64,
    /// Number of 4 KiB pages in the mapped extent.
    pub page_count: u64,
    /// Offset of the window's first byte inside the mapped extent.
    pub window_offset: u64,
    /// Length of the device window itself, in bytes.
    pub window_length: u64,
}

impl MmioMappingPlan {
    /// Plan a mapping of the physical window
    /// `[window_base, window_base + window_length)` at `virtual_base`,
    /// rejecting any virtual overlap with `existing` plans.
    ///
    /// `window_base`/`window_length` must come from BAR resolution that
    /// already proved the window lies inside an assigned memory BAR;
    /// this constructor re-checks every property it relies on and does
    /// not trust the caller.
    pub fn new(
        window_base: u64,
        window_length: u64,
        virtual_base: u64,
        existing: &[MmioMappingPlan],
    ) -> Result<Self, MmioPlanError> {
        if window_base == 0 || window_length == 0 {
            return Err(MmioPlanError::EmptyWindow);
        }
        // Reject a wrapping window before any rounding arithmetic.
        window_base
            .checked_add(window_length)
            .ok_or(MmioPlanError::Overflow)?;
        let physical_start = window_base & !(KERNEL_PAGE_SIZE - 1);
        if physical_start == 0 {
            return Err(MmioPlanError::FrameZero);
        }
        let window_offset = window_base - physical_start;
        let extent_bytes = window_offset
            .checked_add(window_length)
            .ok_or(MmioPlanError::Overflow)?;
        let page_count = extent_bytes
            .checked_add(KERNEL_PAGE_SIZE - 1)
            .ok_or(MmioPlanError::Overflow)?
            / KERNEL_PAGE_SIZE;
        let mapped_bytes = page_count
            .checked_mul(KERNEL_PAGE_SIZE)
            .ok_or(MmioPlanError::Overflow)?;
        let physical_end = physical_start
            .checked_add(mapped_bytes)
            .ok_or(MmioPlanError::Overflow)?;
        // The last mapped byte must stay inside the physical field a
        // four-level leaf can name; the window end alone is not enough
        // because page-rounding extends the extent past it.
        if physical_end > PageTableEntry::ADDRESS_MASK + KERNEL_PAGE_SIZE {
            return Err(MmioPlanError::Overflow);
        }
        if virtual_base & (KERNEL_PAGE_SIZE - 1) != 0 {
            return Err(MmioPlanError::MisalignedVirtualBase);
        }
        let virtual_end = virtual_base
            .checked_add(mapped_bytes)
            .ok_or(MmioPlanError::Overflow)?;
        let region_end = KERNEL_MMIO_BASE + KERNEL_MMIO_SIZE;
        if virtual_base < KERNEL_MMIO_BASE
            || virtual_end > region_end
            || kernel_region_of(virtual_base) != Some(KernelRegionKind::KernelMmio)
            || kernel_region_of(virtual_end - 1) != Some(KernelRegionKind::KernelMmio)
        {
            return Err(MmioPlanError::OutsideMmioRegion);
        }
        for other in existing {
            let other_end = other
                .virtual_start
                .checked_add(
                    other
                        .page_count
                        .checked_mul(KERNEL_PAGE_SIZE)
                        .ok_or(MmioPlanError::Overflow)?,
                )
                .ok_or(MmioPlanError::Overflow)?;
            if virtual_base < other_end && other.virtual_start < virtual_end {
                return Err(MmioPlanError::VirtualOverlap);
            }
        }
        let plan = Self {
            virtual_start: virtual_base,
            physical_start,
            page_count,
            window_offset,
            window_length,
        };
        // Final agreement check: the exact mapping the builder would
        // install must pass builder validation unchanged.
        validate_kernel_mapping(&plan.kernel_mapping())
            .map_err(MmioPlanError::InvalidKernelMapping)?;
        Ok(plan)
    }

    /// The kernel-half mapping this plan asks the builder to install.
    pub const fn kernel_mapping(&self) -> KernelMapping {
        KernelMapping {
            virtual_start: self.virtual_start,
            physical_start: self.physical_start,
            page_count: self.page_count,
            flags: MMIO_LEAF_FLAGS,
        }
    }

    /// First virtual address past the mapped extent.
    pub const fn virtual_end(&self) -> u64 {
        self.virtual_start + self.page_count * KERNEL_PAGE_SIZE
    }

    /// Virtual address of the window byte at `offset`, or `None` when
    /// `offset` is outside the window. This is the bounds check a
    /// future register-access caller (e.g. queue notify) must pass
    /// before dereferencing; the plan itself dereferences nothing.
    pub const fn window_address(&self, offset: u64) -> Option<u64> {
        if offset >= self.window_length {
            return None;
        }
        Some(self.virtual_start + self.window_offset + offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::kernel_map::{DIRECT_MAP_BASE, KERNEL_HEAP_BASE, KERNEL_TEXT_BASE};

    #[test]
    fn unaligned_window_is_page_rounded_with_offset_preserved() {
        // Shape of a resolved VirtIO common-config window: capability
        // offset 0x40 inside its BAR, 56-byte structure.
        let plan = MmioMappingPlan::new(0x4040, 56, KERNEL_MMIO_BASE, &[]).unwrap();
        assert_eq!(plan.physical_start, 0x4000);
        assert_eq!(plan.window_offset, 0x40);
        assert_eq!(plan.page_count, 1);
        assert_eq!(plan.virtual_end(), KERNEL_MMIO_BASE + KERNEL_PAGE_SIZE);
        assert_eq!(plan.window_address(0), Some(KERNEL_MMIO_BASE + 0x40));
        assert_eq!(plan.window_address(55), Some(KERNEL_MMIO_BASE + 0x40 + 55));
        // One past the structure is outside the window even though the
        // mapped page continues.
        assert_eq!(plan.window_address(56), None);
        let mapping = plan.kernel_mapping();
        assert_eq!(mapping.flags, MMIO_LEAF_FLAGS);
        assert_eq!(validate_kernel_mapping(&mapping), Ok(()));
    }

    #[test]
    fn window_crossing_a_page_boundary_maps_both_pages() {
        let plan = MmioMappingPlan::new(0x5f00, 0x200, KERNEL_MMIO_BASE, &[]).unwrap();
        assert_eq!(plan.physical_start, 0x5000);
        assert_eq!(plan.page_count, 2);
        assert_eq!(
            plan.window_address(0x1ff),
            Some(KERNEL_MMIO_BASE + 0xf00 + 0x1ff)
        );
        assert_eq!(plan.window_address(0x200), None);
    }

    #[test]
    fn empty_wrapping_and_frame_zero_windows_fail_closed() {
        assert_eq!(
            MmioMappingPlan::new(0, 0x100, KERNEL_MMIO_BASE, &[]),
            Err(MmioPlanError::EmptyWindow)
        );
        assert_eq!(
            MmioMappingPlan::new(0x4000, 0, KERNEL_MMIO_BASE, &[]),
            Err(MmioPlanError::EmptyWindow)
        );
        assert_eq!(
            MmioMappingPlan::new(u64::MAX - 0x100, 0x200, KERNEL_MMIO_BASE, &[]),
            Err(MmioPlanError::Overflow)
        );
        // A window in the first page would round down to frame 0.
        assert_eq!(
            MmioMappingPlan::new(0x40, 56, KERNEL_MMIO_BASE, &[]),
            Err(MmioPlanError::FrameZero)
        );
        // Past the representable four-level physical field.
        assert_eq!(
            MmioMappingPlan::new(1 << 52, 0x100, KERNEL_MMIO_BASE, &[]),
            Err(MmioPlanError::Overflow)
        );
    }

    #[test]
    fn virtual_base_must_be_aligned_and_inside_the_mmio_region() {
        assert_eq!(
            MmioMappingPlan::new(0x4000, 0x100, KERNEL_MMIO_BASE + 0x40, &[]),
            Err(MmioPlanError::MisalignedVirtualBase)
        );
        // User half, direct map, text, heap and the gap after the MMIO
        // region are all refused: device windows get exactly one home.
        for base in [
            0x0000_0000_0040_0000,
            DIRECT_MAP_BASE,
            KERNEL_TEXT_BASE,
            KERNEL_HEAP_BASE,
            KERNEL_MMIO_BASE + KERNEL_MMIO_SIZE,
        ] {
            assert_eq!(
                MmioMappingPlan::new(0x4000, 0x100, base, &[]),
                Err(MmioPlanError::OutsideMmioRegion),
                "base {base:#x} must not accept an MMIO plan"
            );
        }
        // An extent that starts inside the region but crosses its end.
        let last_page = KERNEL_MMIO_BASE + KERNEL_MMIO_SIZE - KERNEL_PAGE_SIZE;
        assert_eq!(
            MmioMappingPlan::new(0x4000, 0x2000, last_page, &[]),
            Err(MmioPlanError::OutsideMmioRegion)
        );
        assert!(MmioMappingPlan::new(0x4000, 0x1000, last_page, &[]).is_ok());
    }

    #[test]
    fn virtual_overlap_with_existing_plans_is_rejected() {
        let first = MmioMappingPlan::new(0x4000, 0x2000, KERNEL_MMIO_BASE, &[]).unwrap();
        // Overlapping the second page of the first plan.
        assert_eq!(
            MmioMappingPlan::new(0x8000, 0x100, KERNEL_MMIO_BASE + KERNEL_PAGE_SIZE, &[first]),
            Err(MmioPlanError::VirtualOverlap)
        );
        // Immediately after it is fine, as is the same physical page at
        // a disjoint virtual address (identical device flags, so the
        // alias cannot create a cacheability conflict).
        let second = MmioMappingPlan::new(
            0x4040,
            56,
            KERNEL_MMIO_BASE + 2 * KERNEL_PAGE_SIZE,
            &[first],
        )
        .unwrap();
        assert_eq!(second.physical_start, first.physical_start);
    }

    #[test]
    fn leaf_flags_are_exactly_the_device_policy() {
        assert!(MMIO_LEAF_FLAGS.contains(PageFlags::PRESENT));
        assert!(MMIO_LEAF_FLAGS.contains(PageFlags::WRITABLE));
        assert!(MMIO_LEAF_FLAGS.contains(PageFlags::NO_EXECUTE));
        assert!(MMIO_LEAF_FLAGS.contains(PageFlags::CACHE_DISABLE));
        assert!(!MMIO_LEAF_FLAGS.contains(PageFlags::WRITE_THROUGH));
        assert!(!MMIO_LEAF_FLAGS.contains(PageFlags::GLOBAL));
        assert!(!MMIO_LEAF_FLAGS.contains(PageFlags::USER));
        assert!(!MMIO_LEAF_FLAGS.contains(PageFlags::HUGE));
    }
}
