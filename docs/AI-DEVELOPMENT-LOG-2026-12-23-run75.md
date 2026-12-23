# Run 75 — Supervised storaged owner: the boot handle gets a real single-owner service

**Date:** 2026-12-23
**Repository:** `ARARAT33/AWE_OS_Cellkernel`
**Starting main:** `703a406004e1633a88f5d6af513419eb2b6034af`
**Policy:** direct `main` only; no branch creation/use/push, no PR, no force-push, no history rewrite, no ref deletion.

## 1. Exact-main baseline

- `main` head at session start: `703a4060` (Run 74 docs commits, [skip ci]).
- Run 74's source head `e1110fe8` was fully CI-validated before this run started:
  Quality Gate 1,209/0 across 59 targets, CI Pipeline 1,194/0 across 57 targets,
  Cloud Security Gate 1,232/0 across 66 targets, Multi-Architecture Images,
  AOSIN Installers, and the exact-head VirtIO Runtime run
  [51369891986](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51369891986)
  (Status Success, 10m23s). All seven workflow families on the Run 74 source head
  are therefore accounted for as passing; the two trailing runs from the Run 74
  report are now confirmed.
- This run implements Run 74's stated next objective step 1: wire the
  single-shot boot storage handle into a supervised storaged owner.

## 2. What was implemented

- New `services/storaged/src/service.rs`: `SupervisedStorageService<S: SectorIo>`
  — the supervised owner of exactly one AWEOS data volume. Construction takes
  the exclusive `ExclusivePartitionDevice` handle once, registers the granted
  partition in the bounded `StorageDaemon` as `VolumeType::GptPartition` with
  the partition's sector count/start LBA and the handle's read-only status, and
  mounts it under `SERVICE_MOUNT_PATH_HASH` (0x5354_4F52_564F_4C31). Every
  read/write/flush is mediated through the handle's owner/capability/bounds
  checks; a zero owner or any daemon registration failure drops the device
  fail-closed. `take_device()` teardown is the only way ownership leaves the
  service. Typed `ServiceError::Device/daemon` errors. The daemon cache and
  snapshot records are deliberately not wired: device I/O stays authoritative
  and unbuffered. Five unit tests (registration, owner/bounds gating incl.
  foreign-owner denial and out-of-bounds refusal, read-only grant behavior,
  zero-owner fail-closed refusal, daemon metadata owner checks).
- `services/storaged/src/lib.rs`: registers `pub mod service` and re-exports
  `ServiceError`, `SupervisedStorageService`, `SERVICE_MOUNT_PATH_HASH`.
- `kernel/src/drivers/virtio_blk_real.rs`: new `boot_supervised_storage()`
  consumes `take_service_storage()` exactly once after the boot GPT scan,
  refuses to overwrite an occupied slot, and stores the started service in a
  single-shot `STORAGE_SERVICE` slot (`take_supervised_storage_service()`).
  Serial evidence lines report volume id, mount id, start_lba, sector count,
  read-only and path hash; every failure path reports its reason and drops the
  device fail-closed. `STORAGE_SERVICE_PATH_HASH` mirrors the service constant.
- `kernel-bin/src/main.rs`: calls `boot_supervised_storage()` immediately after
  `scan_boot_gpt()` in the same boot context (interrupts masked, before the
  scheduler), under the same `x86_64 + target_os = none` gate.
- `tests/product-core/src/lib.rs`: two host integration tests over the same
  fake backend — the supervised service registers the volume/mount, gates all
  I/O by owner and bounds, leaves the sentinel sectors untouched across a
  write/flush/read cycle, hands the device back with data intact on teardown,
  and the daemon records stay bound to the service owner; plus the zero-owner
  fail-closed refusal.
- `docs/STORAGE_RUNTIME_NEXT_GATE.md`: Run 75 section, status and the honest
  remaining-gaps list updated.

## 3. Safety invariants preserved

- The plain `OwnerToken` never leaves the supervised service; there is still no
  IPC surface, so untrusted processes cannot reach the service. This matches
  the standing gate 7 in `docs/STORAGE_RUNTIME_NEXT_GATE.md`.
- No format, write or mount is performed at boot: the supervised owner only
  registers metadata and keeps the device exclusively owned. AWEFS mount and
  any destructive format remain separate, explicitly-triggered operations.
- Fail-closed behavior everywhere: no AWEOS partition, invalid bounds, occupied
  slot or daemon refusal leaves no reachable device.

## 4. Validation limits at commit time

- This execution container has Git only; `cargo`, `rustc`, `rustfmt` and QEMU
  are absent. No local build, test, formatting or emulator result is claimed.
- The change is committed as a fast-forward child of `main` after source and
  log inspection; fresh GitHub Actions results on the exact head are the
  validation authority.

## 5. Next objective

QEMU GPT/VirtIO image reuse across VM restarts: build a GPT test image with an
ESP and an AWEOS data partition, boot, perform the explicit format, write,
flush, stop the VM, boot again on the same image, remount and verify readback,
with a crash-injection variant at journal flush boundaries. Then a supervised
dispatch loop that consumes `take_supervised_storage_service()` and exposes
authenticated (not plain-token) service requests.
