# Run 61 — Sector-device interface and 512→4096 storage adapter

**Date:** 2026-12-17
**Repository:** `ARARAT33/AWE_OS_Cellkernel`
**Source head:** `6352c5e0daf48d8f83849271fa0dde3df816f05c`
**Branch policy:** main only

## 1. Repository audit

The audit started from main `6352c5e0` (Run 60 head), inspected the tree, workspace layout, `kernel/src/storage` (gpt, journal, ramdisk, vfs, mod), `kernel/src/drivers/block_layer.rs`, `virtio_blk_real.rs` signatures, and the Run 60 report. No other branch was created, used or touched, and no PR was opened.

## 2. Gap addressed

Run 60's next objective, steps 1-2: a reusable bounded block-device interface extracted from the boot-time VirtIO path, and a safe adapter between 512-byte sectors and the storage layer's 4096-byte blocks, including read-modify-write and flush ordering.

## 3. Changes committed to main

- `kernel/src/storage/sector_device.rs` — `SectorDevice` trait (fixed `SECTOR_SIZE = 512`, capacity, bounded reads/writes, one flush) plus fail-closed `validate_sector_range` (zero-length, exact-buffer, overflow and past-end refusals). 3 host tests.
- `kernel/src/storage/sector_block.rs` — `SectorBlockAdapter` implementing the existing `BlockDevice` (4096-byte blocks) over any `SectorDevice`: 8 sectors per block, write-through semantics (every write is on the device before the call returns, so flush ordering is total), byte-granular `write_bytes` with explicit read-modify-write only on partially covered sectors, bounded I/O accounting (`AdapterStats`), fail-closed construction (zero capacity or capacity not a whole number of blocks is refused, no silently unusable tail). 8 host tests including an RMW boundary-straddling test, read-only refusal, bad-buffer refusal and flush error propagation.
- `kernel/src/storage/mod.rs` — registered both modules and re-exports; existing contracts and GPT scan untouched.

## 4. Verification boundary

No local Rust toolchain in this environment; CI (Quality Gate, CI Pipeline, VirtIO Runtime) was pending at run end and **no CI pass is claimed**. All new code is pure, no_std, host-testable Rust with 11 new unit tests; it performs no hardware I/O.

## 5. Honest limits

- The VirtIO boot-time driver (`virtio_blk_real`) does not yet implement `SectorDevice`; wiring a runtime VirtIO block instance behind the trait is the next step.
- No on-disk AWEFS superblock, allocation map or durable journal yet; no mounted volume through storaged.
- No write-back cache, queueing or async completion in the adapter, by design.

## 6. Next objective

1. Make a runtime VirtIO block device implement `SectorDevice` and bring it up behind storaged.
2. Run `scan_gpt` through the adapter against real device sectors.
3. Implement the on-disk AWEFS superblock, versioned metadata and allocation map.
4. Add a durable journal whose commit point is tied to successful device flushes.
5. Prove write → flush → reboot → remount → read in QEMU, then crash-injection and fsck recovery tests.
