# Run 73 — AWEOS data-partition type selection and the storaged-to-kernel device bridge

**Date:** 2026-12-22
**Repository:** `ARARAT33/AWE_OS_Cellkernel`
**Starting source/main head:** `fac9744ca9320c534c030d1ee8027ff945cf3a19` (Run 72 docs checkpoint)
**Policy:** direct `main` only; no branch creation/use/push, no PR, no force-push, no history rewrite, no ref deletion.

## 1. Scope and audit

This run re-audited the storage path end to end (VirtIO probe -> GPT scan ->
published handle -> storaged contracts -> AWEFS) and implemented Run 72's
acceptance criteria 1-3 and 5:

- the repository tree, workspace members and workflows were re-inventoried;
- all consumers of `GptScanSummary.first_partition` were located (only
  `kernel/src/storage/mod.rs` and `publish_service_storage`);
- the exact-main CI evidence for head `1a07b49a` recorded by Run 72 (seven
  green workflow families) remains the last fully validated source state.

## 2. What was implemented

### 2.1 AWEOS data-partition identity (Run 72 criterion 1)

- `kernel/src/storage/mod.rs` now defines `AWEOS_DATA_PARTITION_TYPE_GUID`
  (canonical UUID `5ea105e0-0000-4ea1-b7d3-9c2f5e3b1d0a`, stored on disk in
  GPT mixed-endian order) and `is_aweos_data_partition` (exact-match only).
- `GptScanSummary.first_partition` (first present partition,
  entry-array order) is replaced by `aweos_partition`: the scan selects
  only the partition whose type GUID is exactly the AWEOS data type.
- `publish_service_storage` no longer has a whole-disk fallback: a disk
  that is unpartitioned, ESP-only, or holds only unknown types publishes
  **nothing**; the device is dropped and stays unreachable. An empty
  partition table never implies permission to use or format the raw disk.
- The GUID is a deliberate, versioned contract; AWEOS installer images
  must stamp data partitions with this type GUID.

### 2.2 GPT selection regression tests (Run 72 criterion 2)

New host tests in `kernel/src/storage/mod.rs` build minimal valid GPTs on
the RAM block device and verify:

- ESP-first + AWEOS-second selects the AWEOS partition (exact GUID, LBAs);
- reversing the entry-array order selects the same partition;
- ESP-only, unknown-type-only and unpartitioned disks select nothing
  (fail closed);
- the GUID comparison is exact (a one-bit mutation is rejected).

### 2.3 Device bridge (Run 72 criterion 3)

New `kernel/src/storage/service_device.rs`:

- `ServiceBlockDevice<S: SectorIo>` wraps the exclusive storaged handle
  and implements the kernel `SectorDevice` contract with
  partition-relative addressing (capacity = granted sector count);
- owner/capability denial maps to the new explicit
  `StorageError::Permission` variant instead of a generic I/O error;
- `StorageError::Permission` was added and both exhaustive matches in
  `virtio_blk_real.rs` (error mapping and serial reporting) updated;
- six host tests: relative addressing with before/after sentinels,
  owner denial, capability denial, out-of-bounds/buffer refusal, and
  backend error propagation.

### 2.4 Storaged ownership and AWEFS persistence test (Run 72 criteria 4-5)

`tests/product-core/src/lib.rs` gained
`awefs_survives_remount_on_partitioned_sentinel_disk`: a sentinel disk with
an ESP and an AWEOS data partition is GPT-scanned, the AWEOS partition is
granted to an `ExclusivePartitionDevice`, bridged through
`ServiceBlockDevice`, explicitly formatted with AWEFS, written, then the
whole stack (volume -> adapter -> bridge -> handle) is torn down and rebuilt
from the same in-memory sentinel-disk backend. The remount replays the journal, re-reads the
persisted allocation bitmap (`used_blocks() == 2`) and verifies both payload
blocks byte-for-byte. Both sentinel sectors and the superblock location
(`AWE1` at the partition start, nowhere else) are asserted.

## 3. Validation status (honest)

- The execution container has **no Rust toolchain, no cargo, no QEMU**;
  nothing was compiled, formatted or executed locally. No pass is claimed.
- rustfmt style was applied by hand from the repository's existing style;
  exact-head CI remains the authority. If CI reports formatting findings,
  the next run must fix them before new features.
- Expected from CI: the 4 new GPT-selection tests, 6 bridge unit tests and
  1 product-core integration test compile and pass; all existing tests keep
  passing (the renamed summary field had exactly two consumers).
- **Not yet done (unchanged from Run 72):** the QEMU reboot-persistence
  test with a real GPT image (criterion 6), crash injection at journal
  flush boundaries on the real adapter path, a running storaged service
  loop consuming `take_service_storage()` (criterion 4 beyond the tested
  ownership contract), and the persistent inode/directory/file layer
  (criterion 7).
- The owner token remains a plain identifier; `ServiceBlockDevice` must not
  be exposed to untrusted processes until a trusted supervisor/IPC boundary
  supplies caller identity.

## 4. Next run

1. Read exact-head CI on this commit and fix any compile/clippy/fmt finding.
2. Criterion 6: QEMU GPT image with ESP + AWEOS data partition, same disk
   across VM restarts, format-on-request -> write -> flush -> reboot ->
   remount -> readback, plus crash injection at journal flush boundaries.
3. Criterion 4: a bounded, supervised storaged owner that consumes
   `take_service_storage()` exactly once at service start.
4. Criterion 7: persistent inode/directory/file semantics on AWEFS, then
   VFS/shell/file-manager wiring.


**Evidence clarification (Run 74):** the Run 73 `SentinelSectorDisk` implements an in-memory host-test backend. Reconstructing the wrapper stack around the same backend object proves AWEFS remount behavior and partition-relative isolation in the host test; it does **not** prove power-loss durability, QEMU device persistence, or a real physical disk reboot. Those remain separate acceptance gates.
