# Run 70 — storaged-owned exclusive device handle over validated GPT partition bounds

**Date:** 2026-12-21
**Repository:** `ARARAT33/AWE_OS_Cellkernel`
**Starting main:** `0ff8891e8626d5a28747a7791f78b6be3a980fdc` (Run 69 docs head)
**Final source-code head:** this run's style commit on `main`
**Policy:** main only; no branch, PR, force-push, history rewrite or ref deletion.

## 1. Baseline audit

- Confirmed the default branch is `main`; audited the exact head, the latest
  commit history, the storage sources (`awefs.rs`, `gpt.rs`, `mod.rs`,
  `sector_block.rs`, `sector_device.rs`), the boot-time virtio-blk runtime
  (`virtio_blk_real.rs`), `services/storaged`, `kernel-bin/src/main.rs`,
  `tests/product-core` and the Run 69 report.
- Run 69's next acceptance criteria 1-2 were adopted: replace the single-shot
  boot storage handoff with an explicit, exclusive, capability-checked device
  handle owned by storaged, carrying validated GPT partition bounds with no
  access outside the partition.

## 2. What was implemented

### New `services/storaged/src/device.rs` (re-exported from the crate root)

- `PartitionBounds::new` / `from_gpt_partition`: fail-closed validated
  contiguous LBA ranges (zero counts, inverted ranges, ranges past capacity
  and checked-add overflow are all refused).
- `DeviceCapabilities` (READ/WRITE/FLUSH bit flags, `read_only` predicate;
  a zero grant denies everything).
- `OwnerToken`: plain ownership identifier, documented as an in-service
  consistency check, not caller authentication.
- `SectorIo`: storaged-side 512-byte-sector device contract mirroring the
  kernel's `SectorDevice` shape so one backend can implement both.
- `ExclusivePartitionDevice<S: SectorIo>`: the single owner of a real block
  device, bounded to `PartitionBounds`. Not `Clone`/`Copy`; every read,
  write and flush checks owner, then capability, then bounds (relative
  addressing translated to absolute LBAs) before touching the backend;
  ownership leaves the handle only through `into_device`.
- Eleven unit tests: bounds validation classes, GPT bounds, relative→absolute
  translation, write containment inside the partition, out-of-partition
  refusal within the disk, wrong-owner denial before any I/O, per-operation
  capability gating, buffer validation, backend I/O error propagation and
  single-owner handback.

### Boot path (`kernel/src/drivers/virtio_blk_real.rs`)

- `VirtioSectorIo`: pure-delegation `SectorIo` backend over the booted
  virtio-blk runtime, with a typed `StorageError` → `DeviceError` mapping.
- `SERVICE_STORAGE` single-shot slot plus `take_service_storage()`: the
  exclusive storaged-owned handle, published once by the boot path before the
  scheduler starts and taken single-shot by the storage service.
- `publish_service_storage()`: derives bounds from the GPT scan summary —
  the first validated partition when one exists, whole-disk bounds only when
  the disk has no partitions — refuses an invalid bounds derivation
  fail-closed (device dropped, nothing published), grants READ always, WRITE
  only when the device is writable, FLUSH only when negotiated, refuses to
  overwrite an occupied slot, and reports start_lba/sectors/read_only/flush/
  owner on serial.
- `GptScanSummary` now carries `first_partition: Option<GptPartition>` from
  the already-validated, LBA-ordered partition set in `scan_gpt`.
- `kernel/Cargo.toml` gains the `awe-storaged` workspace dependency (no_std,
  dependency-free crate, safe for the UEFI target).

### Integration tests (`tests/product-core`)

- `exclusive_partition_device_enforces_owner_capability_and_bounds`: GPT-like
  bounds (LBAs 8..=39 on a 64-sector disk), write/read round trip through the
  handle, out-of-partition refusal, wrong-owner denial, and byte-level proof
  that exactly the partition sectors were touched (absolute 8 written, 7 and
  40 untouched).
- `read_only_capability_grant_refuses_writes_but_reads_and_flushes`.
- `daemon_registers_the_service_partition_volume`: the handle's bounds are
  registered as a `GptPartition` volume in `StorageDaemon` and mounted by
  the owner; a foreign owner's mount is refused.

## 3. Commits made directly to main

- `feat(storage): exclusive capability-checked storaged device handle over
  validated GPT partition bounds (Run 70)`
- `style(storage): rustfmt-canonical formatting, device.rs unit tests,
  dead-field cleanup (Run 70 follow-up)`

Both are fast-forward commits on `main`; no other ref was written.

## 4. Validation state

- The execution container has no `cargo`, `rustc`, `rustfmt` or QEMU; no
  local build, test or emulator run was performed. Formatting was applied
  from the repository's demonstrated rustfmt style, but the exact-head CI
  families (fmt, check, tests, clippy, bare-metal build, QEMU smoke) are the
  authority; **no CI pass is claimed at run end**.
- The boot-time QEMU evidence still does not mount AWEFS or prove
  format/write/reboot/remount/read persistence.

## 5. Honest limits

- The owner token is not authenticated; a trusted IPC/supervisor boundary
  must derive it from kernel-owned caller context.
- Only the first validated partition is granted; multi-partition fan-out and
  AWEOS-type-GUID selection are future work.
- storaged does not yet call `take_service_storage` from a service loop;
  the handle currently has a single boot-side publisher and a documented
  single-shot accessor.
- No QEMU format→write→reboot→remount→read proof yet, and no crash-point
  tests on the real adapter path.

## 6. Next acceptance criteria

1. Read exact-head CI on this run's final source head and fix any
   fmt/clippy/test findings.
2. Wire the storage service loop (or initd bring-up) to consume
   `take_service_storage()` and register the volume, so the handle has a
   real long-lived owner.
3. Mount/format AWEFS through the handle and add the QEMU
   write→flush→reboot→remount→verify-bytes test, then crash-point tests on
   the real adapter path.
4. Only then add durable inode/directory/file operations and replace the
   file manager's fixed entries with real VFS queries.
