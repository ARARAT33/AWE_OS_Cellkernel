#![no_std]

//! Assembly of the version-1 AWEOS BootInfo from the validated UEFI
//! memory-map snapshot.
//!
//! This module is host-testable on purpose: it depends only on the boot
//! protocol and the already-validated NormalizedMemoryMap, never on
//! firmware services. The loader-owned reservation is explicit: any usable
//! firmware region that contains loader-owned boot-state bytes is split and
//! the covered span is marked RESERVED, so the kernel physical allocator
//! can never hand out memory that still backs the loader boot structures.
//! Every failure mode fails closed.

use awe_boot_protocol::{
    Architecture, BootInfo, MAX_MEMORY_REGIONS, MEMORY_REGION_RESERVED, MEMORY_REGION_USABLE,
    MemoryRegion, validate as validate_boot_info,
};

use crate::uefi::NormalizedMemoryMap;

/// Boot-time cap on the number of regions handed to the kernel.
pub const BOOT_REGION_CAPACITY: usize = 256;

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

/// Fail-closed BootInfo assembly failures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootInfoBuildError {
    /// The normalized map or the split result does not fit the capacity.
    RegionCapacityExceeded,
    /// The loader-owned range is empty or overflows the address space.
    LoaderRangeInvalid,
    /// The assembled region array is not sorted and non-overlapping.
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

/// Mark the loader-owned byte range RESERVED inside the region array:
/// usable regions overlapping the range are split around it, and ranges
/// that the firmware already reports as non-usable are left untouched.
fn reserve_loader_range(
    regions: &mut BootRegions,
    base: u64,
    length: u64,
) -> Result<(), BootInfoBuildError> {
    if length == 0 {
        return Err(BootInfoBuildError::LoaderRangeInvalid);
    }
    let end = match base.checked_add(length) {
        Some(end) => end,
        None => return Err(BootInfoBuildError::LoaderRangeInvalid),
    };
    let original_count = regions.count;
    let mut snapshot = [MemoryRegion {
        base: 0,
        length: 0,
        kind: 0,
        reserved: 0,
    }; BOOT_REGION_CAPACITY];
    snapshot[..original_count].copy_from_slice(&regions.storage[..original_count]);
    let mut out = 0usize;
    for index in 0..original_count {
        let region = snapshot[index];
        let region_end = match region.base.checked_add(region.length) {
            Some(end) => end,
            None => return Err(BootInfoBuildError::InvariantViolation),
        };
        if region.kind != MEMORY_REGION_USABLE || region_end <= base || region.base >= end {
            push_region(&mut regions.storage, &mut out, region)?;
            continue;
        }
        // Usable memory that backs the loader: emit the untouched part
        // before the loader range, the reserved loader span itself, then
        // the untouched part after it.
        if region.base < base {
            push_region(
                &mut regions.storage,
                &mut out,
                MemoryRegion {
                    base: region.base,
                    length: base - region.base,
                    kind: region.kind,
                    reserved: 0,
                },
            )?;
        }
        let reserved_start = region.base.max(base);
        let reserved_end = region_end.min(end);
        push_region(
            &mut regions.storage,
            &mut out,
            MemoryRegion {
                base: reserved_start,
                length: reserved_end - reserved_start,
                kind: MEMORY_REGION_RESERVED,
                reserved: 0,
            },
        )?;
        if region_end > end {
            push_region(
                &mut regions.storage,
                &mut out,
                MemoryRegion {
                    base: end,
                    length: region_end - end,
                    kind: region.kind,
                    reserved: 0,
                },
            )?;
        }
    }
    regions.count = out;
    Ok(())
}

/// Copy the validated snapshot into loader-owned storage, reserve the
/// loader-owned byte range inside the map, and assemble a protocol-valid
/// BootInfo pointing at that storage.
pub fn build_boot_info(
    map: &NormalizedMemoryMap,
    loader_owned: Option<(u64, u64)>,
    regions: &mut BootRegions,
) -> Result<BootInfo, BootInfoBuildError> {
    *regions = BootRegions::new();
    let snapshot = map.regions();
    if snapshot.len() > BOOT_REGION_CAPACITY || snapshot.len() > MAX_MEMORY_REGIONS as usize {
        return Err(BootInfoBuildError::RegionCapacityExceeded);
    }
    regions.storage[..snapshot.len()].copy_from_slice(snapshot);
    regions.count = snapshot.len();

    if let Some((base, length)) = loader_owned {
        reserve_loader_range(regions, base, length)?;
    }

    // Defense in depth: the array handed to the kernel must be sorted by
    // ascending base, free of overlaps, and overflow-free.
    let view = &regions.storage[..regions.count];
    let mut previous_end: Option<u64> = None;
    for region in view {
        let region_end = match region.base.checked_add(region.length) {
            Some(end) => end,
            None => return Err(BootInfoBuildError::InvariantViolation),
        };
        if let Some(prev_end) = previous_end {
            if region.base < prev_end {
                return Err(BootInfoBuildError::InvariantViolation);
            }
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
    use crate::uefi::{UefiMemoryDescriptor, normalize_memory_map};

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
        // UEFI type 0 is reserved memory, not usable memory, so the loader
        // span inside it must not grow the region count.
        let mut reserved = conventional(0x1000, 1);
        reserved.typ = 0;
        let map = map_from(&[reserved]);
        let mut regions = BootRegions::new();
        let info = build_boot_info(&map, Some((0x1000, 0x1000)), &mut regions)
            .expect("assembly must succeed");
        assert!(validate_boot_info(&info));
        assert_eq!(info.memory_region_count, 1);
        assert_eq!(region_at(&regions, 0).kind, MEMORY_REGION_RESERVED);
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
    fn capacity_exceeded_fails_closed() {
        let descriptors: [UefiMemoryDescriptor; 257] =
            core::array::from_fn(|index| conventional(index as u64 * 0x1000, 1));
        let map = map_from(&descriptors);
        let mut regions = BootRegions::new();
        assert!(matches!(
            build_boot_info(&map, None, &mut regions),
            Err(BootInfoBuildError::RegionCapacityExceeded)
        ));
    }

    #[test]
    fn split_capacity_exhaustion_fails_closed() {
        let descriptors: [UefiMemoryDescriptor; 256] =
            core::array::from_fn(|index| conventional(index as u64 * 0x1000, 1));
        let map = map_from(&descriptors);
        let mut regions = BootRegions::new();
        assert!(matches!(
            build_boot_info(&map, Some((0x800, 0x7F000)), &mut regions),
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

    #[test]
    fn empty_snapshot_with_only_the_loader_range_validates() {
        let map = map_from(&[]);
        let mut regions = BootRegions::new();
        let info = build_boot_info(&map, Some((0x4000, 0x2000)), &mut regions)
            .expect("assembly must succeed");
        assert!(validate_boot_info(&info));
        assert_eq!(info.memory_region_count, 1);
        assert_eq!(region_at(&regions, 0).kind, MEMORY_REGION_RESERVED);
    }
}
