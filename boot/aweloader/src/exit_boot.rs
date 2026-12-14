//! Retry-safe ExitBootServices transaction support for the AWEOS UEFI boot path.
//!
//! ExitBootServices is the point of no return of the boot: afterwards the
//! loader owns nothing but its image and the memory-map buffer, and every
//! allocation or firmware call is invalid. This module owns the parts of
//! that transaction that can be built and tested without firmware:
//!
//! - the ExitBootServices memory-map buffer lives in the loader image
//!   (BSS), never in pool memory, so it survives the loss of Boot
//!   Services and no pool allocation can invalidate it mid-transaction;
//! - the post-loader memory-map recapture is validated fail-closed
//!   (descriptor stride, normalization, coverage of loader-owned ranges)
//!   before the firmware is ever told to exit boot services;
//! - the retry bound is a constant, so a firmware that keeps invalidating
//!   the map can never spin the boot forever.
//!
//! The firmware-facing call sequence itself lives in the platform entry
//! (uefi_main) and consumes exactly this module.

use core::cell::UnsafeCell;

use awe_boot_protocol::MEMORY_REGION_USABLE;

use crate::uefi::{
    EFI_DESCRIPTOR_MAX_SIZE, EFI_DESCRIPTOR_MIN_SIZE, EFI_LOADER_CODE, EFI_LOADER_DATA,
    NormalizedMemoryMap, normalize_memory_map, parse_memory_map,
};

/// Upper bound on the post-loader memory-map buffer used for the
/// ExitBootServices transaction. 64 KiB holds hundreds of descriptors at
/// the maximum accepted stride; anything larger fails closed instead of
/// growing at the point of no return.
pub const EXIT_BOOT_MAP_BYTES: usize = 64 * 1024;

const EXIT_BOOT_MAP_WORDS: usize = EXIT_BOOT_MAP_BYTES / core::mem::size_of::<u64>();

/// The firmware may invalidate the memory map between the final capture
/// and the ExitBootServices call; the transaction retries at most this
/// many times and then fails closed.
pub const MAX_EXIT_BOOT_RETRIES: usize = 8;

// Compile-time invariant: the retry loop must be finite and tightly bounded.
const _: () = {
    assert!(MAX_EXIT_BOOT_RETRIES > 0);
    assert!(MAX_EXIT_BOOT_RETRIES <= 64);
};

/// Bounded, fail-closed failures of the ExitBootServices transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitBootError {
    /// Boot Services do not expose the memory-map or exit services.
    NoExitBootServices,
    /// The firmware-reported descriptor stride is out of bounds.
    DescriptorSizeInvalid,
    /// The fixed transaction buffer cannot hold the firmware map.
    MapBufferTooSmall,
    /// The recaptured map failed normalization or bounds validation.
    MapInvalid,
    /// The recaptured map no longer covers a loader-owned code/data range.
    CoverageLost,
    /// The final memory map could not be converted into a valid BootInfo.
    BootInfoRejected,
    /// The firmware reports an unsupported descriptor ABI version.
    DescriptorVersionUnsupported,
    /// ExitBootServices itself failed with a non-retryable status.
    ExitBootServicesFailed,
    /// The retry bound was exhausted without a successful exit.
    RetryExhausted,
}

impl ExitBootError {
    /// Stable serial marker suffix for each failure, for boot diagnosis.
    pub const fn reason(self) -> &'static str {
        match self {
            ExitBootError::NoExitBootServices => "NO_EBS_SERVICE",
            ExitBootError::DescriptorSizeInvalid => "DESCRIPTOR_STRIDE",
            ExitBootError::MapBufferTooSmall => "MAP_BUFFER_TOO_SMALL",
            ExitBootError::MapInvalid => "MAP_INVALID",
            ExitBootError::CoverageLost => "COVERAGE_LOST",
            ExitBootError::BootInfoRejected => "BOOTINFO_REJECTED",
            ExitBootError::DescriptorVersionUnsupported => "DESCRIPTOR_VERSION",
            ExitBootError::ExitBootServicesFailed => "EBS_STATUS",
            ExitBootError::RetryExhausted => "RETRY_EXHAUSTED",
        }
    }
}

/// A validated post-loader memory-map capture with its firmware map key.
#[derive(Clone, Copy, Debug)]
pub struct ExitBootMap {
    /// The normalized, validated snapshot of the final firmware map.
    pub map: NormalizedMemoryMap,
    /// The firmware map key that must be passed to ExitBootServices.
    pub map_key: usize,
}

struct ExitBootBufferCell(UnsafeCell<[u64; EXIT_BOOT_MAP_WORDS]>);

// SAFETY: the buffer is accessed only from the single-threaded UEFI boot
// path inside the exit-boot transaction; no concurrent access exists.
unsafe impl Sync for ExitBootBufferCell {}

static EXIT_BOOT_BUFFER: ExitBootBufferCell =
    ExitBootBufferCell(UnsafeCell::new([0; EXIT_BOOT_MAP_WORDS]));

/// The loader-owned ExitBootServices memory-map buffer.
///
/// The buffer lives in the loader image (BSS), not in pool memory, so it
/// remains valid after Boot Services are gone and no pool allocation can
/// invalidate it between the final GetMemoryMap and ExitBootServices.
///
/// # Safety
/// Must only be called from the single-threaded boot path inside the
/// exit-boot transaction; no other code may hold a reference to the
/// buffer at the same time.
pub unsafe fn exit_boot_buffer_bytes() -> &'static mut [u8] {
    let pointer = EXIT_BOOT_BUFFER.0.get().cast::<u8>();
    unsafe { core::slice::from_raw_parts_mut(pointer, EXIT_BOOT_MAP_BYTES) }
}

/// Physical/virtual address and byte length of the loader-owned transaction
/// buffer. This exposes no reference, so callers can include the range in
/// the final BootInfo reservation list without creating an alias to the
/// mutable transaction slice.
pub fn exit_boot_buffer_range() -> (u64, u64) {
    let pointer = EXIT_BOOT_BUFFER.0.get().cast::<u8>();
    (pointer as usize as u64, EXIT_BOOT_MAP_BYTES as u64)
}

/// True when a firmware-reported descriptor stride is within the accepted
/// bounds for the transaction.
pub const fn descriptor_stride_ok(descriptor_size: usize) -> bool {
    descriptor_size >= EFI_DESCRIPTOR_MIN_SIZE && descriptor_size <= EFI_DESCRIPTOR_MAX_SIZE
}

/// True when every required loader-owned range is fully covered by usable
/// (conventional) regions of the given map.
///
/// A required range that lands in reserved, reclaimable, MMIO, or absent
/// memory fails coverage: the loader may never hand the kernel state that
/// the recaptured map says is not usable memory.
pub fn coverage_ok(map: &NormalizedMemoryMap, required: &[(u64, u64)]) -> bool {
    required
        .iter()
        .all(|&(base, length)| range_covered(map, base, length))
}

fn range_covered(map: &NormalizedMemoryMap, base: u64, length: u64) -> bool {
    if length == 0 {
        return true;
    }
    let Some(end) = base.checked_add(length) else {
        return false;
    };
    let mut cursor = base;
    while cursor < end {
        let Some(region) = map.regions().iter().find(|region| {
            region.kind == MEMORY_REGION_USABLE
                && region.base <= cursor
                && cursor < region.base.saturating_add(region.length)
        }) else {
            return false;
        };
        let region_end = region.base.saturating_add(region.length);
        cursor = if region_end > cursor { region_end } else { end };
    }
    true
}

/// Check that a required loader-owned range is covered only by EFI loader
/// code/data descriptors. These descriptors are intentionally normalized as
/// RESERVED in BootInfo; they are not conventional memory and must not be
/// rejected merely because they are unavailable to the kernel allocator.
fn loader_range_covered(bytes: &[u8], descriptor_size: usize, base: u64, length: u64) -> bool {
    if length == 0 {
        return true;
    }
    let Some(end) = base.checked_add(length) else {
        return false;
    };
    let Ok(descriptors) = parse_memory_map(bytes, descriptor_size) else {
        return false;
    };

    let mut cursor = base;
    for descriptor in descriptors {
        if descriptor.number_of_pages == 0 {
            continue;
        }
        let Some(region_length) = descriptor.number_of_pages.checked_mul(4096) else {
            return false;
        };
        let Some(region_end) = descriptor.physical_start.checked_add(region_length) else {
            return false;
        };
        if region_end <= cursor {
            continue;
        }
        if descriptor.physical_start > cursor
            || !matches!(descriptor.typ, EFI_LOADER_CODE | EFI_LOADER_DATA)
        {
            return false;
        }
        cursor = region_end.min(end);
        if cursor == end {
            return true;
        }
    }
    false
}

fn loader_ranges_covered(bytes: &[u8], descriptor_size: usize, required: &[(u64, u64)]) -> bool {
    required
        .iter()
        .all(|&(base, length)| loader_range_covered(bytes, descriptor_size, base, length))
}

/// Validate a post-loader memory-map recapture before ExitBootServices.
///
/// Fails closed on an invalid descriptor stride, a map that fails
/// normalization, or a required loader-owned range that is not fully covered
/// by EFI_LOADER_CODE / EFI_LOADER_DATA descriptors. On success the map key
/// and normalized final snapshot are carried to the caller.
pub fn accept_recapture(
    bytes: &[u8],
    descriptor_size: usize,
    map_key: usize,
    required: &[(u64, u64)],
) -> Result<ExitBootMap, ExitBootError> {
    if !descriptor_stride_ok(descriptor_size) {
        return Err(ExitBootError::DescriptorSizeInvalid);
    }
    let map =
        normalize_memory_map(bytes, descriptor_size).map_err(|_| ExitBootError::MapInvalid)?;
    if !loader_ranges_covered(bytes, descriptor_size, required) {
        return Err(ExitBootError::CoverageLost);
    }
    Ok(ExitBootMap { map, map_key })
}

/// True when the firmware map key changed between two captures, meaning
/// the map was rewritten under the loader.
pub const fn map_key_changed(previous: usize, current: usize) -> bool {
    previous != current
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::uefi::{
        EFI_CONVENTIONAL_MEMORY, EFI_LOADER_CODE, EFI_LOADER_DATA, EFI_MEMORY_MAPPED_IO,
        UefiMemoryDescriptor,
    };
    use std::vec;
    use std::vec::Vec;

    const STRIDE: usize = core::mem::size_of::<UefiMemoryDescriptor>();

    fn descriptor(typ: u32, physical_start: u64, pages: u64) -> UefiMemoryDescriptor {
        UefiMemoryDescriptor {
            typ,
            pad: 0,
            physical_start,
            virtual_start: 0,
            number_of_pages: pages,
            attribute: 0,
        }
    }

    fn map_bytes(descriptors: &[UefiMemoryDescriptor], stride: usize) -> Vec<u8> {
        let mut out = vec![0u8; descriptors.len() * stride];
        for (index, d) in descriptors.iter().enumerate() {
            let off = index * stride;
            out[off..off + 4].copy_from_slice(&d.typ.to_le_bytes());
            out[off + 4..off + 8].copy_from_slice(&d.pad.to_le_bytes());
            out[off + 8..off + 16].copy_from_slice(&d.physical_start.to_le_bytes());
            out[off + 16..off + 24].copy_from_slice(&d.virtual_start.to_le_bytes());
            out[off + 24..off + 32].copy_from_slice(&d.number_of_pages.to_le_bytes());
            out[off + 32..off + 40].copy_from_slice(&d.attribute.to_le_bytes());
        }
        out
    }

    fn usable_map() -> (Vec<u8>, NormalizedMemoryMap) {
        let descriptors = [
            descriptor(EFI_CONVENTIONAL_MEMORY, 0x0000_1000, 0x10),
            descriptor(2, 0x0002_0000, 0x10), // loader data: reserved
        ];
        let bytes = map_bytes(&descriptors, STRIDE);
        let map = normalize_memory_map(&bytes, STRIDE).expect("usable map normalizes");
        (bytes, map)
    }

    #[test]
    fn descriptor_stride_accepts_bounds() {
        assert!(descriptor_stride_ok(EFI_DESCRIPTOR_MIN_SIZE));
        assert!(descriptor_stride_ok(EFI_DESCRIPTOR_MAX_SIZE));
        assert!(!descriptor_stride_ok(EFI_DESCRIPTOR_MIN_SIZE - 1));
        assert!(!descriptor_stride_ok(EFI_DESCRIPTOR_MAX_SIZE + 1));
        assert!(!descriptor_stride_ok(0));
    }

    #[test]
    fn coverage_accepts_contained_range() {
        let (_, map) = usable_map();
        assert!(coverage_ok(&map, &[(0x0000_1000, 0x100)]));
        assert!(coverage_ok(&map, &[(0x0000_1000, 0x10_000)]));
        assert!(coverage_ok(&map, &[]));
    }

    #[test]
    fn coverage_rejects_range_outside_usable_memory() {
        let (_, map) = usable_map();
        // Entirely inside the reserved loader-data descriptor.
        assert!(!coverage_ok(&map, &[(0x0002_0000, 0x1000)]));
        // Starts at the first byte after the usable region.
        assert!(!coverage_ok(&map, &[(0x0001_1000, 0x1000)]));
        // Overflowing range can never be covered.
        assert!(!coverage_ok(&map, &[(u64::MAX - 0x10, 0x100)]));
    }

    #[test]
    fn coverage_rejects_range_spanning_usable_and_reserved() {
        let (_, map) = usable_map();
        // The usable region ends at 0x11000; the range crosses into
        // unmapped space, so coverage must fail even though its head is
        // usable.
        assert!(!coverage_ok(&map, &[(0x0001_0000, 0x4000)]));
    }

    #[test]
    fn coverage_accepts_empty_range() {
        let (_, map) = usable_map();
        assert!(coverage_ok(&map, &[(0x0000_1000, 0)]));
    }

    #[test]
    fn accept_recapture_succeeds_and_carries_key() {
        let (bytes, _) = usable_map();
        let captured = accept_recapture(&bytes, STRIDE, 0xA11CE, &[(0x0002_0000, 0x1000)])
            .expect("loader-data range must remain covered");
        assert_eq!(captured.map_key, 0xA11CE);
        assert!(captured.map.usable_region_count() >= 1);
    }

    #[test]
    fn accept_recapture_accepts_adjacent_loader_code_and_data() {
        let descriptors = [
            descriptor(EFI_LOADER_CODE, 0x0000_1000, 1),
            descriptor(EFI_LOADER_DATA, 0x0000_2000, 1),
        ];
        let bytes = map_bytes(&descriptors, STRIDE);
        let captured = accept_recapture(&bytes, STRIDE, 7, &[(0x1800, 0x1000)])
            .expect("adjacent loader descriptors cover the range");
        assert_eq!(captured.map_key, 7);
    }

    #[test]
    fn accept_recapture_rejects_conventional_memory_as_loader_owned() {
        let descriptors = [descriptor(EFI_CONVENTIONAL_MEMORY, 0x1000, 1)];
        let bytes = map_bytes(&descriptors, STRIDE);
        assert!(matches!(
            accept_recapture(&bytes, STRIDE, 1, &[(0x1000, 0x1000)]),
            Err(ExitBootError::CoverageLost)
        ));
    }

    #[test]
    fn accept_recapture_rejects_mmio_as_loader_owned() {
        let descriptors = [descriptor(EFI_MEMORY_MAPPED_IO, 0x1000, 1)];
        let bytes = map_bytes(&descriptors, STRIDE);
        assert!(matches!(
            accept_recapture(&bytes, STRIDE, 1, &[(0x1000, 0x1000)]),
            Err(ExitBootError::CoverageLost)
        ));
    }

    #[test]
    fn accept_recapture_rejects_loader_range_with_a_gap() {
        let descriptors = [
            descriptor(EFI_LOADER_CODE, 0x1000, 1),
            descriptor(EFI_LOADER_DATA, 0x3000, 1),
        ];
        let bytes = map_bytes(&descriptors, STRIDE);
        assert!(matches!(
            accept_recapture(&bytes, STRIDE, 1, &[(0x1800, 0x2000)]),
            Err(ExitBootError::CoverageLost)
        ));
    }

    #[test]
    fn accept_recapture_rejects_invalid_stride() {
        let (bytes, _) = usable_map();
        for stride in [0usize, STRIDE - 1, EFI_DESCRIPTOR_MAX_SIZE + 1] {
            assert!(matches!(
                accept_recapture(&bytes, stride, 1, &[]),
                Err(ExitBootError::DescriptorSizeInvalid)
            ));
        }
    }

    #[test]
    fn accept_recapture_rejects_non_multiple_descriptor_buffer() {
        let (bytes, _) = usable_map();
        assert!(matches!(
            accept_recapture(&bytes, STRIDE + 1, 1, &[]),
            Err(ExitBootError::MapInvalid)
        ));
    }

    #[test]
    fn accept_recapture_rejects_unsorted_map() {
        let descriptors = [
            descriptor(EFI_CONVENTIONAL_MEMORY, 0x0002_0000, 1),
            descriptor(EFI_CONVENTIONAL_MEMORY, 0x0000_1000, 1),
        ];
        let bytes = map_bytes(&descriptors, STRIDE);
        assert!(matches!(
            accept_recapture(&bytes, STRIDE, 1, &[]),
            Err(ExitBootError::MapInvalid)
        ));
    }

    #[test]
    fn accept_recapture_rejects_overlapping_map() {
        let descriptors = [
            descriptor(EFI_CONVENTIONAL_MEMORY, 0x0000_1000, 4),
            descriptor(EFI_CONVENTIONAL_MEMORY, 0x0000_2000, 4),
        ];
        let bytes = map_bytes(&descriptors, STRIDE);
        assert!(matches!(
            accept_recapture(&bytes, STRIDE, 1, &[]),
            Err(ExitBootError::MapInvalid)
        ));
    }

    #[test]
    fn accept_recapture_rejects_lost_coverage() {
        // The recaptured map has no usable memory at the loader state
        // range: coverage must fail before the point of no return.
        let (_, map) = usable_map();
        assert!(!coverage_ok(&map, &[(0x0002_0000, 0x1000)]));
        let descriptors = [descriptor(EFI_CONVENTIONAL_MEMORY, 0x0000_1000, 2)];
        let bytes = map_bytes(&descriptors, STRIDE);
        assert!(matches!(
            accept_recapture(&bytes, STRIDE, 1, &[(0x0002_0000, 0x1000)]),
            Err(ExitBootError::CoverageLost)
        ));
        let _ = map;
    }

    #[test]
    fn accept_recapture_rejects_empty_buffer() {
        assert!(matches!(
            accept_recapture(&[], STRIDE, 1, &[]),
            Err(ExitBootError::MapInvalid)
        ));
    }

    #[test]
    fn map_key_change_is_detected() {
        assert!(map_key_changed(1, 2));
        assert!(!map_key_changed(7, 7));
    }

    #[test]
    fn error_reasons_are_stable() {
        assert_eq!(ExitBootError::CoverageLost.reason(), "COVERAGE_LOST");
        assert_eq!(
            ExitBootError::BootInfoRejected.reason(),
            "BOOTINFO_REJECTED"
        );
        assert_eq!(ExitBootError::RetryExhausted.reason(), "RETRY_EXHAUSTED");
    }

}
