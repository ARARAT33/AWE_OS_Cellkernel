#![no_std]

//! Assembly of the version-1 AWEOS BootInfo from the validated UEFI
//! memory-map snapshot.
//!
//! The loader-owned range is rounded outwards to EFI page boundaries and
//! must be fully covered by the firmware map. Usable and reclaimable pages
//! backing loader state are split out as RESERVED; firmware-reserved pages
//! remain reserved. MMIO overlap, holes, overflow and capacity exhaustion
//! fail closed.

use awe_boot_protocol::{
    Architecture, BootInfo, MAX_MEMORY_REGIONS as PROTOCOL_MAX_MEMORY_REGIONS, MEMORY_REGION_MMIO,
    MEMORY_REGION_RECLAIMABLE, MEMORY_REGION_RESERVED, MEMORY_REGION_USABLE, MemoryRegion,
    validate as validate_boot_info,
};

use crate::uefi::NormalizedMemoryMap;

/// UEFI descriptors and kernel frame allocation use 4 KiB pages.
const EFI_PAGE_SIZE: u64 = 4096;

/// Boot-time cap on the number of regions handed to the kernel.
pub const BOOT_REGION_CAPACITY: usize = crate::uefi::MAX_MEMORY_REGIONS;

/// Loader-owned backing storage for the normalized region array.
pub struct BootRegions {
    pub storage: [MemoryRegion; BOOT_REGION_CAPACITY],
    pub count: usize,
}

impl BootRegions {
    pub const fn new() -> Self {
        Self {
            storage: [MemoryRegion {
                base: 0,
                length: 0,
                kind: 0,
                reserved: 0,
            }; BOOT_REGION_CAPACITY],
            count: 0,
        }
    }
}

impl Default for BootRegions {
    fn default() -> Self {
        Self::new()
    }
}

/// Fail-closed BootInfo assembly failures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootInfoBuildError {
    /// The normalized map or the split result does not fit the capacity.
    RegionCapacityExceeded,
    /// The loader-owned range is empty or overflows the address space.
    LoaderRangeInvalid,
    /// The page-rounded loader range is not completely covered by the map.
    LoaderRangeNotCovered,
    /// Loader-owned bytes must never overlap an MMIO region.
    LoaderRangeOverlapsMmio,
    /// The assembled region array contains an invalid range or kind.
    InvariantViolation,
    /// The assembled BootInfo failed protocol validation.
    ValidationFailed,
}

fn push_region(
    storage: &mut [MemoryRegion; BOOT_REGION_CAPACITY],
    count: &mut usize,
    region: MemoryRegion,
) -> Result<(), BootInfoBuildError> {
    if *count >= BOOT_REGION_CAPACITY {
        return Err(BootInfoBuildError::RegionCapacityExceeded);
    }
    storage[*count] = region;
    *count += 1;
    Ok(())
}

/// Return the page-aligned interval that contains the complete byte range.
fn page_cover(base: u64, length: u64) -> Result<(u64, u64), BootInfoBuildError> {
    if length == 0 {
        return Err(BootInfoBuildError::LoaderRangeInvalid);
    }
    let end = base
        .checked_add(length)
        .ok_or(BootInfoBuildError::LoaderRangeInvalid)?;
    let aligned_base = base & !(EFI_PAGE_SIZE - 1);
    let aligned_end = end
        .checked_add(EFI_PAGE_SIZE - 1)
        .ok_or(BootInfoBuildError::LoaderRangeInvalid)?
        & !(EFI_PAGE_SIZE - 1);
    if aligned_end <= aligned_base {
        return Err(BootInfoBuildError::LoaderRangeInvalid);
    }
    Ok((aligned_base, aligned_end))
}

/// Reserve the page-rounded loader-owned range.
///
/// The complete range must be represented by one or more contiguous firmware
/// descriptors. Usable and reclaimable regions are split around the range;
/// reserved regions are retained unchanged. A hole or MMIO overlap is an
/// error because silently omitting loader-owned pages would let the kernel
/// allocator make an unsafe decision.
fn reserve_loader_range(
    regions: &mut BootRegions,
    base: u64,
    length: u64,
) -> Result<(), BootInfoBuildError> {
    let (range_start, range_end) = page_cover(base, length)?;
    let original_count = regions.count;
    let mut snapshot = [MemoryRegion {
        base: 0,
        length: 0,
        kind: 0,
        reserved: 0,
    }; BOOT_REGION_CAPACITY];
    snapshot[..original_count].copy_from_slice(&regions.storage[..original_count]);

    let mut out = 0usize;
    let mut covered_until = range_start;

    for region in snapshot.iter().take(original_count) {
        let region_end = region
            .base
            .checked_add(region.length)
            .ok_or(BootInfoBuildError::InvariantViolation)?;

        if region_end <= range_start || region.base >= range_end {
            push_region(&mut regions.storage, &mut out, *region)?;
            continue;
        }

        let overlap_start = region.base.max(range_start);
        let overlap_end = region_end.min(range_end);
        if overlap_start != covered_until {
            return Err(BootInfoBuildError::LoaderRangeNotCovered);
        }

        match region.kind {
            MEMORY_REGION_USABLE | MEMORY_REGION_RECLAIMABLE => {
                if region.base < overlap_start {
                    push_region(
                        &mut regions.storage,
                        &mut out,
                        MemoryRegion {
                            base: region.base,
                            length: overlap_start - region.base,
                            kind: region.kind,
                            reserved: 0,
                        },
                    )?;
                }
                push_region(
                    &mut regions.storage,
                    &mut out,
                    MemoryRegion {
                        base: overlap_start,
                        length: overlap_end - overlap_start,
                        kind: MEMORY_REGION_RESERVED,
                        reserved: 0,
                    },
                )?;
                if overlap_end < region_end {
                    push_region(
                        &mut regions.storage,
                        &mut out,
                        MemoryRegion {
                            base: overlap_end,
                            length: region_end - overlap_end,
                            kind: region.kind,
                            reserved: 0,
                        },
                    )?;
                }
            }
            MEMORY_REGION_RESERVED => {
                // Firmware has already excluded this range from allocation.
                push_region(&mut regions.storage, &mut out, *region)?;
            }
            MEMORY_REGION_MMIO => {
                return Err(BootInfoBuildError::LoaderRangeOverlapsMmio);
            }
            _ => return Err(BootInfoBuildError::InvariantViolation),
        }

        covered_until = overlap_end;
    }

    if covered_until != range_end {
        return Err(BootInfoBuildError::LoaderRangeNotCovered);
    }

    regions.count = out;
    Ok(())
}

/// Copy the validated snapshot into loader-owned storage, reserve the
/// loader-owned pages, and assemble a protocol-valid BootInfo pointing at
/// that storage. The returned pointer remains valid only while the region
/// storage remains alive and unmoved.
/// Copy the validated snapshot into loader-owned storage, reserve one optional
/// loader-owned range, and assemble a protocol-valid BootInfo pointing at
/// that storage. The returned pointer remains valid only while the region
/// storage remains alive and unmoved.
pub fn build_boot_info(
    map: &NormalizedMemoryMap,
    loader_owned: Option<(u64, u64)>,
    regions: &mut BootRegions,
) -> Result<BootInfo, BootInfoBuildError> {
    match loader_owned {
        Some(range) => build_boot_info_with_reservations(map, &[range], regions),
        None => build_boot_info_with_reservations(map, &[], regions),
    }
}

/// Build BootInfo from the supplied validated map while reserving every
/// loader-owned byte range before the kernel can allocate from it.
///
/// Multiple reservations are applied in order to the same bounded region
/// array. The function performs no heap allocation, which allows the UEFI
/// loader to rebuild BootInfo after the final memory-map recapture and
/// before calling ExitBootServices.
pub fn build_boot_info_with_reservations(
    map: &NormalizedMemoryMap,
    loader_owned: &[(u64, u64)],
    regions: &mut BootRegions,
) -> Result<BootInfo, BootInfoBuildError> {
    *regions = BootRegions::new();
    let snapshot = map.regions();
    if snapshot.len() > BOOT_REGION_CAPACITY
        || snapshot.len() > PROTOCOL_MAX_MEMORY_REGIONS as usize
    {
        return Err(BootInfoBuildError::RegionCapacityExceeded);
    }
    regions.storage[..snapshot.len()].copy_from_slice(snapshot);
    regions.count = snapshot.len();

    for &(base, length) in loader_owned {
        reserve_loader_range(regions, base, length)?;
    }

    // Defense in depth: the array handed to the kernel must be sorted,
    // non-overlapping, nonempty, overflow-free and use known region kinds.
    let view = &regions.storage[..regions.count];
    let mut previous_end: Option<u64> = None;
    for region in view {
        let region_end = region
            .base
            .checked_add(region.length)
            .ok_or(BootInfoBuildError::InvariantViolation)?;
        if region.length == 0
            || region.reserved != 0
            || !matches!(
                region.kind,
                MEMORY_REGION_USABLE
                    | MEMORY_REGION_RESERVED
                    | MEMORY_REGION_RECLAIMABLE
                    | MEMORY_REGION_MMIO
            )
        {
            return Err(BootInfoBuildError::InvariantViolation);
        }
        if let Some(prev_end) = previous_end
            && region.base < prev_end
        {
            return Err(BootInfoBuildError::InvariantViolation);
        }
        previous_end = Some(region_end);
    }

    let mut info = BootInfo::empty(Architecture::X86_64);
    info.memory_regions = regions.storage.as_ptr();
    info.memory_region_count = regions.count as u32;
    if !validate_boot_info(&info) {
        return Err(BootInfoBuildError::ValidationFailed);
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uefi::{
        EFI_ACPI_RECLAIM_MEMORY, EFI_MEMORY_MAPPED_IO, UefiMemoryDescriptor, normalize_memory_map,
    };

    /// Standard UEFI type for conventional (usable) memory.
    const CONVENTIONAL: u32 = 7;
    const STRIDE: usize = core::mem::size_of::<UefiMemoryDescriptor>();

    fn conventional(physical_start: u64, number_of_pages: u64) -> UefiMemoryDescriptor {
        UefiMemoryDescriptor {
            typ: CONVENTIONAL,
            pad: 0,
            physical_start,
            virtual_start: 0,
            number_of_pages,
            attribute: 0,
        }
    }

    fn map_from(descriptors: &[UefiMemoryDescriptor]) -> NormalizedMemoryMap {
        let bytes = unsafe {
            core::slice::from_raw_parts(
                descriptors.as_ptr().cast::<u8>(),
                STRIDE * descriptors.len(),
            )
        };
        normalize_memory_map(bytes, STRIDE).expect("test descriptors must normalize")
    }

    fn region_at(regions: &BootRegions, index: usize) -> MemoryRegion {
        regions.storage[index]
    }

    #[test]
    fn builds_a_valid_boot_info_from_a_normalized_snapshot() {
        let map = map_from(&[conventional(0x1000, 4), conventional(0x8000, 8)]);
        let mut regions = BootRegions::new();
        let info = build_boot_info(&map, None, &mut regions).expect("assembly must succeed");
        assert!(validate_boot_info(&info));
        assert_eq!(info.memory_region_count, 2);
        assert_eq!(info.memory_regions, regions.storage.as_ptr());
        assert_eq!(region_at(&regions, 0).base, 0x1000);
        assert_eq!(region_at(&regions, 0).kind, MEMORY_REGION_USABLE);
        assert_eq!(region_at(&regions, 1).base, 0x8000);
        assert_eq!(region_at(&regions, 1).kind, MEMORY_REGION_USABLE);
    }

    #[test]
    fn multiple_loader_ranges_are_reserved_in_the_same_boot_map() {
        let map = map_from(&[conventional(0x1000, 0x10)]);
        let mut regions = BootRegions::new();
        let ranges = [(0x3000, 0x1000), (0x9000, 0x1000)];
        let info = build_boot_info_with_reservations(&map, &ranges, &mut regions)
            .expect("both loader-owned ranges must be reserved");
        assert!(validate_boot_info(&info));
        assert_eq!(info.memory_region_count, 5);
        assert_eq!(region_at(&regions, 1).base, 0x3000);
        assert_eq!(region_at(&regions, 1).kind, MEMORY_REGION_RESERVED);
        assert_eq!(region_at(&regions, 3).base, 0x9000);
        assert_eq!(region_at(&regions, 3).kind, MEMORY_REGION_RESERVED);
    }

    #[test]
    fn empty_snapshot_without_loader_range_validates() {
        let map = NormalizedMemoryMap::empty();
        let mut regions = BootRegions::new();
        let info = build_boot_info(&map, None, &mut regions).expect("empty snapshot is valid");
        assert!(validate_boot_info(&info));
        assert_eq!(info.memory_region_count, 0);
        assert_eq!(info.memory_regions, regions.storage.as_ptr());
    }

    #[test]
    fn loader_range_inside_usable_memory_is_split_and_reserved() {
        let map = map_from(&[conventional(0x1000, 0x10)]);
        let mut regions = BootRegions::new();
        let info = build_boot_info(&map, Some((0x5000, 0x1000)), &mut regions)
            .expect("assembly must succeed");
        assert!(validate_boot_info(&info));
        assert_eq!(info.memory_region_count, 3);
        assert_eq!(region_at(&regions, 0).base, 0x1000);
        assert_eq!(region_at(&regions, 0).length, 0x4000);
        assert_eq!(region_at(&regions, 0).kind, MEMORY_REGION_USABLE);
        assert_eq!(region_at(&regions, 1).base, 0x5000);
        assert_eq!(region_at(&regions, 1).length, 0x1000);
        assert_eq!(region_at(&regions, 1).kind, MEMORY_REGION_RESERVED);
        assert_eq!(region_at(&regions, 2).base, 0x6000);
        assert_eq!(region_at(&regions, 2).length, 0xB000);
        assert_eq!(region_at(&regions, 2).kind, MEMORY_REGION_USABLE);
    }

    #[test]
    fn unaligned_loader_bytes_reserve_the_complete_covering_pages() {
        let map = map_from(&[conventional(0x1000, 4)]);
        let mut regions = BootRegions::new();
        let info = build_boot_info(&map, Some((0x2800, 0x100)), &mut regions)
            .expect("page-rounded range must fit");
        assert_eq!(info.memory_region_count, 3);
        assert_eq!(region_at(&regions, 0).base, 0x1000);
        assert_eq!(region_at(&regions, 0).length, 0x1000);
        assert_eq!(region_at(&regions, 1).base, 0x2000);
        assert_eq!(region_at(&regions, 1).length, 0x1000);
        assert_eq!(region_at(&regions, 1).kind, MEMORY_REGION_RESERVED);
        assert_eq!(region_at(&regions, 2).base, 0x3000);
        assert_eq!(region_at(&regions, 2).length, 0x2000);
    }

    #[test]
    fn loader_range_crossing_adjacent_descriptors_is_fully_reserved() {
        let map = map_from(&[conventional(0x1000, 1), conventional(0x2000, 1)]);
        let mut regions = BootRegions::new();
        let info = build_boot_info(&map, Some((0x1800, 0x1000)), &mut regions)
            .expect("adjacent descriptors cover the rounded range");
        assert_eq!(info.memory_region_count, 2);
        assert_eq!(region_at(&regions, 0).kind, MEMORY_REGION_RESERVED);
        assert_eq!(region_at(&regions, 1).kind, MEMORY_REGION_RESERVED);
    }

    #[test]
    fn loader_range_full_containment_converts_the_region_to_reserved() {
        let map = map_from(&[conventional(0x1000, 1)]);
        let mut regions = BootRegions::new();
        let info = build_boot_info(&map, Some((0x1000, 0x1000)), &mut regions)
            .expect("assembly must succeed");
        assert!(validate_boot_info(&info));
        assert_eq!(info.memory_region_count, 1);
        assert_eq!(region_at(&regions, 0).kind, MEMORY_REGION_RESERVED);
        assert_eq!(region_at(&regions, 0).base, 0x1000);
        assert_eq!(region_at(&regions, 0).length, 0x1000);
    }

    #[test]
    fn loader_range_inside_non_usable_memory_is_untouched() {
        let mut reserved = conventional(0x1000, 1);
        reserved.typ = 0;
        let map = map_from(&[reserved]);
        let mut regions = BootRegions::new();
        let info = build_boot_info(&map, Some((0x1000, 0x1000)), &mut regions)
            .expect("firmware-reserved memory is already safe");
        assert!(validate_boot_info(&info));
        assert_eq!(info.memory_region_count, 1);
        assert_eq!(region_at(&regions, 0).kind, MEMORY_REGION_RESERVED);
    }

    #[test]
    fn loader_range_inside_reclaimable_memory_is_made_reserved() {
        let mut reclaimable = conventional(0x1000, 1);
        reclaimable.typ = EFI_ACPI_RECLAIM_MEMORY;
        let map = map_from(&[reclaimable]);
        let mut regions = BootRegions::new();
        let info = build_boot_info(&map, Some((0x1000, 0x1000)), &mut regions)
            .expect("loader pages must not be reclaimed");
        assert_eq!(info.memory_region_count, 1);
        assert_eq!(region_at(&regions, 0).kind, MEMORY_REGION_RESERVED);
    }

    #[test]
    fn loader_range_not_covered_by_firmware_map_fails_closed() {
        let map = NormalizedMemoryMap::empty();
        let mut regions = BootRegions::new();
        assert!(matches!(
            build_boot_info(&map, Some((0x4000, 0x2000)), &mut regions),
            Err(BootInfoBuildError::LoaderRangeNotCovered)
        ));
    }

    #[test]
    fn loader_range_with_a_firmware_map_hole_fails_closed() {
        let map = map_from(&[conventional(0x1000, 1), conventional(0x3000, 1)]);
        let mut regions = BootRegions::new();
        assert!(matches!(
            build_boot_info(&map, Some((0x1800, 0x1000)), &mut regions),
            Err(BootInfoBuildError::LoaderRangeNotCovered)
        ));
    }

    #[test]
    fn loader_range_overlapping_mmio_fails_closed() {
        let mut mmio = conventional(0x1000, 1);
        mmio.typ = EFI_MEMORY_MAPPED_IO;
        let map = map_from(&[mmio]);
        let mut regions = BootRegions::new();
        assert!(matches!(
            build_boot_info(&map, Some((0x1000, 0x1000)), &mut regions),
            Err(BootInfoBuildError::LoaderRangeOverlapsMmio)
        ));
    }

    #[test]
    fn empty_or_overflowing_loader_range_fails_closed() {
        let map = map_from(&[conventional(0x1000, 1)]);
        let mut regions = BootRegions::new();
        assert!(matches!(
            build_boot_info(&map, Some((0x1000, 0)), &mut regions),
            Err(BootInfoBuildError::LoaderRangeInvalid)
        ));
        assert!(matches!(
            build_boot_info(&map, Some((u64::MAX - 0xff, 0x1000)), &mut regions),
            Err(BootInfoBuildError::LoaderRangeInvalid)
        ));
    }

    #[test]
    fn maximum_supported_region_count_is_accepted() {
        let descriptors: [UefiMemoryDescriptor; BOOT_REGION_CAPACITY] =
            core::array::from_fn(|index| conventional(index as u64 * 0x2000, 1));
        let map = map_from(&descriptors);
        let mut regions = BootRegions::new();
        let info = build_boot_info(&map, None, &mut regions)
            .expect("the exact normalized-map capacity must be accepted");
        assert_eq!(info.memory_region_count as usize, BOOT_REGION_CAPACITY);
    }

    #[test]
    fn split_capacity_exhaustion_fails_closed() {
        let descriptors: [UefiMemoryDescriptor; BOOT_REGION_CAPACITY] =
            core::array::from_fn(|index| conventional(0x1000 + index as u64 * 0x2000, 2));
        let map = map_from(&descriptors);
        let mut regions = BootRegions::new();
        assert!(matches!(
            build_boot_info(&map, Some((0x2000, 0x1FE000)), &mut regions),
            Err(BootInfoBuildError::RegionCapacityExceeded)
        ));
    }

    #[test]
    fn repeated_assembly_is_idempotent() {
        let map = map_from(&[conventional(0x1000, 4)]);
        let mut regions = BootRegions::new();
        let first = build_boot_info(&map, Some((0x2000, 0x1000)), &mut regions)
            .expect("first assembly must succeed");
        let second = build_boot_info(&map, Some((0x2000, 0x1000)), &mut regions)
            .expect("second assembly must succeed");
        assert_eq!(first.memory_region_count, 3);
        assert_eq!(second.memory_region_count, first.memory_region_count);
    }
}
