# Run 81 engineering report — 2026-12-26

## Objective

Run 80's next-sequence item (1): close the missing host `FaultyDisk` crash-injection coverage in `kernel/src/storage/awefs.rs` for the third journal flush (journal clear after durable data) and for interruption during recovery's own flushes.

## Starting state

- main head `8e61e5950681f001bbe9e95dd36cb9059194c02e` (Run 80 docs); Run 80 source head `0b14e8541fbd09fd1645d8d2cc0aeccf879eab6e` passed all seven workflow families.
- Existing `FaultyDisk` tests covered a crash before the journal record is durable (old data survives) and a crash after the journal record is durable but before the data write (replay). The post-data/pre-clear flush and interrupted-recovery cases were documented as missing.

## Changes (source commit on main)

Three new tests, no production-code change:

1. `crash_between_data_flush_and_journal_clear_is_replayed` — `arm_crash(2)` crashes the third flush (journal clear). The record stays pending on the media; remount replays it (`replayed == 1`, `cleared_invalid == 0`) and the committed payload is read back exactly.
2. `crash_during_recovery_data_flush_leaves_old_data` — a pending record exists (created via the established crash pattern); remount with `arm_crash(0)` crashes recovery's replay data flush. The mount fails closed with `AwefsError::Io`, the old data survives untouched, and the next mount replays the record to the committed payload.
3. `crash_during_recovery_journal_clear_replays_again` — remount with `arm_crash(1)` crashes recovery's journal-clear flush after the replayed data is already durable. The record remains pending; the next mount re-replays it idempotently and converges on the same payload.

A shared `leave_pending_record` test helper builds the committed-but-uncleared record state.

## Evidence boundary

- These are host unit tests over the `FaultyDisk` staging-flush simulator. They prove the journal's old-or-fully-committed convergence property at the three flush boundaries, not QEMU power loss on real VirtIO hardware.
- No local Rust toolchain: CI (Quality Gate, CI Pipeline, Cloud Security, VirtIO Runtime) is the authority. Exact-head CI was pending at run end; no pass is claimed.
- No change to on-disk layout, journal protocol or boot path. Never auto-format on ordinary boot.

## Next

1. Repeat crash injection on QEMU VirtIO (abrupt power loss between flushes, then remount in a second VM).
2. Measure the boot-stack high-water precisely (old 64 KiB threshold crossed; 128 KiB low guard intact).
3. Trusted authenticated storaged dispatch (no plain owner token as caller auth).
4. Persistent VFS inode/directory/file metadata and bytes, then real File Manager enumeration.
5. NIC-backed networking and hardware-backed AYUI vertical slices.
