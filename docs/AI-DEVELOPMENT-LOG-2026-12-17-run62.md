# Run 62 — Runtime virtio-blk SectorDevice and adapter-backed GPT scan

**Date:** 2026-12-17
**Repository:** `ARARAT33/AWE_OS_Cellkernel`
**Source head:** `1791f717fa859fbd6f132d5de7907c1ecdcc2593` (Run 61)
**Branch policy:** main only

## 1. Repository audit

The audit started from main `1791f717` (Run 61 head), inspected the tree, the Run 61 report, `kernel/src/drivers/virtio_blk_real.rs` (boot-time PCI probe, capability parsing, DMA page, block-layer exercise), `kernel/src/drivers/block_layer.rs`, and `kernel/src/storage` (`sector_device.rs`, `sector_block.rs`, `mod.rs` `scan_gpt`). No other branch was created, used or touched, and no PR was opened.

## 2. Gap addressed

Run 61's next objective, steps 1-2: a runtime virtio-blk device implementing `SectorDevice`, and the storage layer's GPT scan running through the 512→4096 adapter against real device sectors.

## 3. Changes committed to main

- `kernel/src/drivers/virtio_blk_real.rs`:
  - New `VirtioBlockRuntime` — the runtime handle over the booted virtio-blk device, owning the DMA page pointer, notify address, queue size, the avail-ring sequence index and the block-layer admission state. Its `request` method reuses the probe's verified single-request path (admission through `BlockLayer`, polled completion, used_id/used_len/status-byte verification).
  - `impl SectorDevice for VirtioBlockRuntime`: capacity, bounded multi-sector reads/writes (one 512-byte sector per hardware request, fail-closed via `validate_sector_range` before any device I/O), read-only refusal, and flush that maps to `VIRTIO_BLK_T_FLUSH` (no-op success on a read-only device, typed `Unsupported` when the device offered no flush feature).
  - The boot probe now constructs the runtime after `DRIVER_OK`, runs the existing non-destructive exercise through it (so the avail-ring sequence carries over), then publishes it into a single-shot `static mut` slot (probe runs pre-scheduler with interrupts masked; honest, single-writer/single-consumer contract documented).
  - New `scan_boot_gpt()`: takes the published device single-shot, wraps it in `SectorBlockAdapter` (512→4096, fail-closed construction), and runs the storage layer's `scan_gpt` against real device sectors, reporting the partition count or the typed `StorageError` on serial. It never panics and never writes to the device.
- `kernel-bin/src/main.rs` — `scan_boot_gpt()` is invoked immediately after `probe_block_device()` in the boot path (same cfg gate).

## 4. Verification boundary

No local Rust toolchain in this environment; CI (Quality Gate, CI Pipeline, VirtIO Runtime, boot smoke) was pending at run end and **no CI pass is claimed**. The new I/O path is exercised only by the existing QEMU/UEFI CI boot runs; the GPT scan reports its real result (OK with partition count, typed error, or skipped line on diskless boots).

## 5. Honest limits

- The runtime device is consumed single-shot by `scan_boot_gpt`; a long-lived shared handle behind storaged needs ownership/sync design (next step).
- The GPT scan is read-only evidence; no mounted volume, no AWEFS superblock, allocation map or durable journal yet.
- Multi-sector operations are sequential single-sector hardware requests; no queueing, merging or async completion.

## 6. Next objective

1. Move the runtime device behind a storaged-owned service with explicit ownership (no single-shot take), keeping the boot probe's publish path.
2. Implement the on-disk AWEFS superblock, versioned metadata and allocation map over `BlockDevice`.
3. Add a durable journal whose commit point is tied to successful device flushes.
4. Prove write → flush → reboot → remount → read in QEMU, then crash-injection and fsck recovery tests.
