# Run 64 — On-disk AWEFS vertical slice: superblock, allocation and journal recovery

**Date:** 2026-12-18  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting main:** `bb762b86bc179df826825dc967cc65426aebf341` (Run 63 repair head)  
**Policy:** `main` only; no branch, PR, force-push or history rewrite.

## 1. Baseline audit

- Verified the default branch is `main`, inspected the latest commit history, the
  storage module sources (`gpt.rs`, `journal.rs`, `ramdisk.rs`, `sector_block.rs`,
  `sector_device.rs`, `vfs.rs`, `mod.rs`), `kernel/src/lib.rs` (no_std, storage
  already wired) and the Run 63 report.
- Run 63's repair commit was already on `main`; its exact-head CI validation is
  the repo's pending question. This run builds the next subsystem without
  touching boot, driver or CI code, so Run 63's validation remains observable.
- Run 63's stated next objective was adopted: replace the volatile-only journal
  policy with the smallest on-disk filesystem vertical slice.

## 2. What was implemented (new `kernel/src/storage/awefs.rs`)

- **Superblock** (block 0): magic `AWE1`, version 1, CRC-protected layout
  fields. `VolumeLayout::compute` derives bitmap/journal/data regions from the
  device size with a fixed-point iteration; volumes below 32 blocks are
  rejected, volumes above 4096 managed data blocks are rejected as out of
  scope. Mount re-derives the layout and fails closed on magic, version, CRC
  or layout disagreement with the actual device size.
- **Bounded bitmap allocator**: one bit per data block, `alloc_block` /
  `free_block` with fail-closed refusal of out-of-range and never-allocated
  blocks.
- **Flush-ordered journal**: a ring of 8 two-block records (header + payload).
  Every journaled data write follows the order journal-payload+header (flush),
  data block (flush), journal-clear (flush). Journal headers carry a sequence
  number, target block and payload CRC.
- **Crash recovery at mount**: any committed-but-uncleared record with a valid
  target and payload CRC is replayed to its data block and cleared; invalid
  records are cleared and counted. `RecoveryReport` reports scanned, replayed
  and cleared-invalid counts. The mounted volume exposes `into_device` for
  ownership handback.

## 3. Tests (unit, in-module)

- `FaultyDisk` test device simulates power loss: writes stage in memory and
  become durable only at flush; `arm_crash(n)` lets the first `n` flushes
  succeed and then discards staged writes, exactly like losing power between
  two flush points.
- Format → write → reboot (fresh mount) → read round trip; allocation counters
  survive reboot.
- Crash after the journal record is durable but before the data write: remount
  replays the record and the new data is present.
- Crash before the journal record is durable: remount replays nothing and the
  old data remains intact.
- Unformatted media fails mount with `BadSuperblock`; tiny volumes are
  rejected; allocation is bounded (fills until `OutOfSpace`), freed blocks are
  reusable, and unallocated reads fail closed.

## 4. Validation state

- No local Rust toolchain or repository checkout was available in this run, as
  in Runs 61–63; no local Cargo/QEMU result is claimed.
- The module is committed to `main` and its fate rests on the exact-head CI
  families (fmt, check, tests, clippy, bare-metal build, QEMU boot smoke).
  Until those pass, this slice is **written and self-reviewed, not
  CI-validated**.

## 5. Remaining architecture limits

- Whole-block data store only: no directories, file names, inodes, or
  variable-size records yet; `vfs.rs` remains a separate contract layer not
  yet backed by this volume.
- The allocation bitmap lives in memory at mount and is not journaled
  separately: allocation metadata durability is implied by journaled data
  writes and is not yet independently recovered.
- Journal capacity is one pending record in practice (sequential slot reuse);
  concurrent transactions are out of scope.
- No integration with `storaged` or the boot-time VirtIO GPT scan yet: the
  next step is to hand the mounted volume from the boot scan to `storaged` as
  an exclusive-ownership service handle and add a QEMU write/reboot/remount
  test over real VirtIO media.

## 6. Next objective

- Wire the AWEFS slice to the boot GPT scan result (AWEOS-type partition) and
  `storaged`, then extend the QEMU smoke to format, write, reboot and remount
  a persistent volume, with a crash-injection variant.


## Run 65 validation correction — 2026-12-19

The exact Run 64 main-head CI results are now available and supersede the pending-validation wording above. Six of seven workflow families failed; only AOSIN installer binary builds passed. The common formatting failures are in `awefs.rs` and `storage/mod.rs`; kernel compilation reports E0425 for undefined `seq` at line 292 and E0596 for the non-mutable `device` binding at line 221.

A further source audit found a superblock serialization defect: the CRC is stored at bytes 60..64, which overlaps the `data_blocks` field at bytes 56..64. The allocation bitmap is not loaded or written to media, and `write_block` does not require the target to be allocated. These issues mean the current source does not prove a working remount or persistent allocation map. Journal header integrity and storaged/GPT integration also remain open.

No local Rust/QEMU toolchain was available in Run 65, so no local tests or boot were run. See [Run 65 engineering report](AI-DEVELOPMENT-LOG-2026-12-19-run65.md) for exact CI links, source findings and acceptance criteria.
