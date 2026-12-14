# AWEOS CellKernel autonomous development — Run 46 (2026-12-10)

## Baseline and continuation

- Base `main` `91936741cb20538b7c101d3261d1f2685a7f3837` (merge of PR #104, Run 45).
- Run 45's documented next priority: normalize the complete UEFI map
  (usable/reserved/reclaimable/MMIO), validate sort order and overlap,
  and retain it in loader-owned storage before signed kernel loading.
- This run implements exactly that scope. No image loading, handoff, or
  ExitBootServices work was introduced.

## Engineering changes

- `boot/aweloader/src/uefi.rs`:
  - Added the standard UEFI memory-type constants and
    `uefi_type_to_region_kind`: conventional → usable, ACPI reclaimable →
    reclaimable, MMIO / MMIO port space → MMIO, and every other type
    (reserved, loader, boot services, runtime services, ACPI NVS,
    unusable, unknown/OEM) → reserved. Only conventional memory can ever
    back kernel allocations; unknown firmware types fail safe as reserved.
  - Added `descriptor_to_typed_region` normalizing any non-empty
    descriptor with 64-bit overflow rejection.
  - Added `NormalizedMemoryMap`: a bounded, `Copy`, allocation-free
    loader-owned snapshot (≤256 regions) with `regions()`,
    `descriptor_count()`, `usable_region_count()`, and saturating
    `usable_bytes()` accessors.
  - Added `normalize_memory_map(buffer, descriptor_size)`, which fails
    closed on: overflowing physical ranges (`DescriptorOverflow`),
    non-decreasing-order violations (`MapUnsorted`), any overlap between
    adjacent regions (`OverlappingRegions`), and capacity overrun
    (`RegionCapacityExceeded`). Zero-length descriptors are skipped.
    The sorted-order + adjacency checks make overlap detection exact
    without an O(n²) pass.
  - 9 new tests: type-mapping totality, typed normalization, full-map
    retention across all four kinds, zero-length skipping, unsorted
    rejection, overlap rejection, adjacency acceptance, capacity
    fail-closed, and overflow rejection.
- `boot/aweloader/src/uefi_main.rs`:
  - `capture_memory_map` now returns the full normalized map
    (`MemoryMapCapture { map }`) instead of a counts-only summary; the
    validated snapshot is retained in loader-owned storage on the boot
    path for the later allocator handoff.
  - Boot output now reports `descriptors= usable= regions=` and a second
    `AWEOS:UEFI:MEMMAP:NORMALIZED usable_bytes= ... loader_owned=1
    regions=` line, so OVMF serial evidence proves normalization ran.
  - Boot remains fail-closed: no trust root, no image loading, no
    control transfer.

## Changed files

- `boot/aweloader/src/uefi.rs`
- `boot/aweloader/src/uefi_main.rs`

## Validation limits (honest)

- No Rust toolchain exists in the run sandbox; compilation, clippy, and
  the full test suite must be validated by exact-head CI. No pass is
  claimed until all 10 PR workflows are green on the final head.
- `BootInfo.memory_regions` is still not populated and loader-owned
  ranges are not yet reserved for the kernel allocator; that wiring plus
  signed kernel image loading, ExitBootServices, and UEFI-to-kernel
  transfer remain the next milestones.

## Next-run priorities

1. Inspect this PR's exact-head CI; fix any compile/clippy/test findings.
2. Populate `BootInfo.memory_regions` from the retained
   `NormalizedMemoryMap` and reserve every loader-owned range (map
   buffer, loader image, BootInfo) before any allocator handoff.
3. UEFI Simple File System kernel-image reader over the signed-image
   verifier (`verify.rs`/`secure_handoff`) with a provisioned trust root.
4. `ExitBootServices` as a retry-safe final transaction, then
   UEFI-to-kernel control transfer.
