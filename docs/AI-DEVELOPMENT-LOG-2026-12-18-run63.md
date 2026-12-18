# Run 63 — Repair Run 62 storage integration regressions

**Date:** 2026-12-18  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting main:** `7225573a5ee11fe79943b430bf989d613f9b6e8a` (Run 62)  
**Policy:** `main` only; no branch, PR, force-push or history rewrite.

## 1. Baseline audit

- Verified the repository default branch is `main`, the branch is not protected, and the connected GitHub identity has push permission.
- Inspected the latest commit history, the recursive repository tree (571 paths), the 30-member Cargo workspace, storage and driver sources, previous Run 62 report, status/readiness/roadmap documents, workflow definitions and exact-head GitHub Actions jobs/logs.
- The workspace already has a 512-byte `SectorDevice`, a 512→4096 `SectorBlockAdapter`, GPT parsing/scanning and a boot-time `VirtioBlockRuntime`. Run 62 explicitly records that the runtime handle is consumed single-shot by the GPT scan and that no filesystem is mounted or persistent yet.

## 2. Critical blockers found on Run 62 main

The seven push-triggered workflow families on `7225573a` did not pass as a group:

- AOSIN installers: passed.
- Quality Gate, CI Pipeline, VirtIO Runtime, Cloud Security Gate, Multi-Architecture Images and Bootable Image Pipeline: failed.

The exact logs showed two independent source defects:

1. `kernel/src/storage/sector_block.rs:1` began with the non-Rust text `successfully downloaded text file (SHA: ...)`, before its module documentation. This made rustfmt and Rust parsing fail, so workspace compilation/tests and downstream gates were skipped.
2. The refactor of `exercise_block_layer` in `kernel/src/drivers/virtio_blk_real.rs` changed its parameter to `&mut VirtioBlockRuntime` but retained references to removed locals `capacity` and `read_only`; the runtime's sector-device implementation also used `SECTOR_SIZE` without importing it. The Bootable Image and Multi-Architecture jobs exposed these unresolved names.

The relevant exact-head runs are linked in the report's evidence list below.

## 3. Changes committed to main

- Removed the accidental tool-status prefix from `sector_block.rs`, restoring valid Rust module syntax.
- Changed the adapter's whole-block capacity check to use checked-width-compatible `u64` modulo rather than truncating the device capacity to `usize`.
- Implemented the required `BlockDevice::block_count` method as `capacity_sectors / SECTORS_PER_BLOCK`; the existing adapter round-trip test checks the 16-sector → 2-block mapping.
- Applied the exact rustfmt changes reported by CI. Wrapped DMA buffer access and runtime requests in explicit unsafe blocks, and changed the one-shot runtime-device take to raw-pointer replacement so it does not create a reference to `static mut`; the take helper is private to the hardware module.
- The formatted workspace test run found a test-only shadowing error in `flush_forwards_and_propagates_device_errors`: the local `adapter` variable hid the `adapter()` fixture factory before its second call. Renamed the first local to `first`; the same flush and failure assertions remain.
- Exact-head Clippy flagged the new `u64` alignment check as a manual `.is_multiple_of()` and one test buffer as unnecessarily mutable. Used `!capacity_sectors.is_multiple_of(SECTORS_PER_BLOCK as u64)` and removed the unused `mut`.
- Added the shared `SECTOR_SIZE` import in the VirtIO runtime module.
- Reworked `exercise_block_layer` to read capacity/read-only/flush properties from `VirtioBlockRuntime` and access the block layer only for the bounded admission check. This removes the stale identifiers and avoids holding a mutable borrow of the block layer across calls that mutably borrow the whole runtime.
- Updated the master development log, project status, product-readiness boundary and roadmap so the failed Run 62 head is not presented as a validated checkpoint.

## 4. Acceptance criteria for this repair

1. `cargo fmt --all -- --check` passes.
2. `cargo check --workspace` and `cargo test --workspace` pass.
3. `cargo clippy --workspace --all-targets` passes under the repository's CI flags.
4. Bare-metal x86_64 kernel build succeeds.
5. QEMU boot/extended smoke and VirtIO runtime checks reach their expected markers.
6. All seven push-triggered workflow families complete successfully on the exact new main commit.

## 5. Validation state

- No local Rust toolchain or repository checkout was available in this run; no local Cargo/QEMU result is claimed.
- The first Run 63 commit's workspace build exposed the missing `block_count` method; the next exact-head run exposed rustfmt differences and a test-only fixture-name shadowing error. The current main commit contains the formatting, explicit-unsafe, and test-name corrections. Its exact-head GitHub Actions validation is still pending, so this repair is **committed but not yet CI-validated**.
- A previous successful CI run on an older source head is not substituted for validation of this commit.

## 6. Remaining architecture limits

- The VirtIO runtime remains a boot-time single-queue, one-outstanding-request path.
- `scan_boot_gpt()` takes and consumes the published device; it is not yet a long-lived storage service handle.
- GPT discovery is read-only. There is no on-disk AWEFS superblock, allocation map, durable journal, mounted persistent volume or reboot-persistence proof.
- `storaged` remains metadata/cache state and is not yet backed by the runtime block device.
- No production UEFI trust root, physical-hardware validation, complete networking, AWOSA supervisor, AYUI desktop or end-user installer is claimed.

## 7. Next objective

After exact-head CI is green, replace the single-shot device transfer with a documented exclusive-ownership/service boundary for `storaged`. Then implement the smallest on-disk AWEFS vertical slice (superblock + bounded metadata/allocation + flush-ordered journal), with QEMU write/flush/reboot/remount/read and crash-injection tests before exposing persistent file operations to the shell and file manager.

## 8. Exact CI evidence at the starting head

- [Quality Gate — 50156250547](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50156250547)
- [CI Pipeline — 50156250558](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50156250558)
- [VirtIO Runtime — 50156250522](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50156250522)
- [Cloud Security Gate — 50156250521](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50156250521)
- [Multi-Architecture Images — 50156250393](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50156250393)
- [Bootable Image Pipeline — 50156250474](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50156250474)
- [AOSIN installers — 50156250701](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50156250701)
