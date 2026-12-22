# Run 71 — exact-main storage integration CI repair

**Date:** 2026-12-22  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting main:** `5b4b296744f811c46b7a6e57c8695b6e56c85cdf` (Run 70 documentation head)  
**Final source-code head:** `e30d435e92e57a4a24ec98af6bd37e58d49daffe`  
**Git policy:** direct `main` updates only; no branch, PR, force-push, history rewrite or ref deletion.

## 1. Repository audit

- Audited the recursive repository tree (581 entries, not truncated), root/workspace manifests (31 Cargo manifests: one root plus 30 workspace members), 11 GitHub Actions workflow files, recent main commits and the previous Run 70 report.
- Read the storage path end-to-end for this checkpoint: GPT scan and summary, sector adapter, VirtIO block runtime, the single-shot `SERVICE_STORAGE` handoff, `services/storaged`, product-core storage tests and the relevant CI job logs.
- Confirmed the starting source head had three distinct validation blockers: Rust formatting drift, a missing read-only error variant plus a mutable handback test compile error, and a `no_std` test macro import issue. The first repair pass then exposed Clippy's `manual_is_multiple_of` lint in the storage crate and its product-core fake backend.

## 2. Changes committed to main

Four source commits were applied with expected-head compare-and-swap updates:

- `2a15fc0` — canonical Rust formatting in the GPT/storage test files; added the explicit `DeviceError::ReadOnly` case used by the kernel's typed VirtIO error mapping; removed an unnecessary mutable binding in the boot scan; corrected the product-core handback test to mutate the returned device before calling `flush`.
- `ab1a4a6` — qualified the test-only allocation macro as `std::vec!` inside the `no_std` storaged crate.
- `6655b0d` — changed the storaged sector-buffer alignment checks to `is_multiple_of`, including its test backend.
- `e30d435` — made the product-core fake block backend use the same `is_multiple_of` contract.

Files changed:

- `kernel/src/storage/mod.rs`
- `kernel/src/drivers/virtio_blk_real.rs`
- `services/storaged/src/device.rs`
- `services/storaged/src/lib.rs`
- `tests/product-core/src/lib.rs`

The edits do not claim a new filesystem or storage-service runtime. They restore formatting, compile correctness and Clippy cleanliness around the Run 70 exclusive-device handoff work.

## 3. Exact-head validation

All results below are for source head `e30d435e92e57a4a24ec98af6bd37e58d49daffe`.

| Workflow | Result | Observed evidence |
|---|---|---|
| [Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115152) | **Passed** | 1,195 passed / 0 failed across 59 test targets; formatting, workspace check/tests and Clippy completed. |
| [CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115359) | **Passed** | 1,181 passed / 0 failed across 57 targets; workspace compilation/tests, formatting and boot-image artifact verification completed. |
| [Cloud Security Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115273) | **Passed** | 1,218 passed / 0 failed across 66 targets; package/recovery, persistent-storage and network evidence steps, security tests, Clippy, dependency audit and release-blocker gate completed. |
| [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115158) | **Passed** | 1,181 passed / 0 failed across 30 targets; storage/driver contracts, kernel build, VirtIO transport checks and QEMU boot completed. |
| [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115234) | **Passed** | Image build/artifact job completed. This is not ARM64/RISC-V runtime evidence. |
| [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115003) | **Passed** | All four Linux/Windows GUI/CLI installer build jobs completed. This is not a disk-installation test. |
| [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115264) | **In progress when recorded** | Kernel and UEFI images were built; OVMF UEFI-entry and ISO-in-QEMU smoke steps passed; exception-injection self-test passed. The extended BIOS/ISO/UEFI/Ring 3/RAMFS/shell/VirtIO smoke step had not completed, so this workflow is not counted as passed. |

The exact-head evidence distinguishes compilation, unit/integration tests, QEMU boot and artifact generation. It does not prove a physical-hardware boot or an end-user disk installation. The local execution container has no `cargo`, `rustc`, `rustfmt` or QEMU; no local toolchain result is claimed.

## 4. Verified remaining storage boundary

The Run 70 handoff is now compiling and passes the existing CI and QEMU VirtIO checks, but it is still not a complete storage service:

- `take_service_storage()` is a single-shot boot-published handle and is not yet consumed by a long-running storaged process.
- `StorageDaemon` still manages metadata/cache records; it does not yet own and serve the real block device through a running service loop.
- `ExclusivePartitionDevice::new` accepts a previously validated `PartitionBounds` value but does not independently compare its end LBA with the actual backend's `capacity_sectors()`. The next change must make construction fail closed on a mismatched/smaller backend and add a regression test.
- AWEFS is not yet mounted through this handle. There is no demonstrated format/write/flush/reboot/remount/read persistence path, inode/directory/file VFS or real file-manager integration.

The kernel boot path currently scans GPT read-only and publishes a bounded handle; this must not be described as a mounted persistent filesystem or as a live userspace service.

## 5. Next engineering objective

1. Make exclusive-device construction validate the partition end against the actual backend capacity and test a handle created with bounds from a larger device.
2. Introduce a bounded storaged service owner that consumes the published handle, registers the selected GPT partition and exposes explicit read/write/flush operations under the existing owner/capability checks.
3. Mount AWEFS through that service-owned handle and add a QEMU test that formats, writes, flushes, reboots, remounts and reads the same data.
4. Only then connect VFS/file APIs and the file manager to actual persistent files.

AWEOS remains an active development project, not a finished installable daily-driver OS.
