# Run 76 — Supervised storage boot integration CI repair and exact-main validation

**Date:** 2026-12-24
**Repository:** `ARARAT33/AWE_OS_Cellkernel`
**Starting main:** `c28bb8096f5bbbe96a13e0045d764291868434ab`
**Validated source head:** `b118a1540457095b6e784a85205ba68a2757d877`
**Policy:** direct `main` only; no branch creation/use/push, no PR, no force-push, no history rewrite, no ref deletion.

## 1. Exact-main baseline

- Resumed from the Run 75 storage-owner implementation. The recursive tree has 589 entries, 30 Rust workspace members plus the root manifest (31 Cargo manifests total), and 11 workflow definitions; the tree response was not truncated.
- `main` was unprotected at the time of the writes. Five fast-forward source commits and subsequent documentation-only fast-forward commits were applied directly to `main`; the documentation commits used `[skip ci]` because they did not change source. No other branch or pull request was used.
- The execution container has Git and Python but no `cargo`, `rustc`, `rustfmt` or QEMU. Local Rust compilation and emulator execution were not available; exact-head GitHub Actions supplied the validation evidence.

## 2. Blockers found on the starting head

- `kernel-bin/src/main.rs` already called `boot_supervised_storage()` after the GPT scan, but `kernel/src/drivers/virtio_blk_real.rs` did not publicly re-export that function (or `take_supervised_storage_service()`), so the kernel build failed.
- The new storaged tests treated `ExclusivePartitionDevice` as the underlying fake backend and accessed backend-only fields/methods without consuming the wrapper through `into_device()`. Error-only assertions used `assert_eq!` on a `Result` whose success type intentionally has no `Debug`/`PartialEq`; one metadata test also borrowed the daemon immutably for mutating mount operations.
- Rustfmt and Clippy then exposed import/line-format drift and one unnecessary `mut` binding. These were repaired from exact GitHub Actions diagnostics rather than guessed.

## 3. Changes committed

- `kernel/src/drivers/virtio_blk_real.rs`: exported `boot_supervised_storage()` and `take_supervised_storage_service()` under the existing x86_64 bare-metal cfg. Corrected the module contract comment: only exactly one partition with the AWEOS data type GUID is accepted; ESP-only, unknown-only, unpartitioned and ambiguous disks are refused, with no whole-disk fallback. The comment now states that the service object is held for a future trusted dispatch loop and that no untrusted IPC exists yet.
- `services/storaged/src/lib.rs`: restored rustfmt import ordering.
- `services/storaged/src/service.rs`: backend-specific assertions now unwrap the exclusive device on teardown; the zero-owner test uses `matches!`; the metadata test takes ownership of the daemon before mutating mounts; formatting and the unnecessary `mut` were corrected.
- `tests/product-core/src/lib.rs`: applied the same backend unwrapping and error-only matching fixes, and made the returned daemon mutable for owner-checked mount tests.

Five direct-main commits:

- [7a378029](https://github.com/ARARAT33/AWE_OS_Cellkernel/commit/7a3780295dabcdc03a60f84849332d3fc0dde6b3) — supervised storage export and test repair.
- [a8b8f482](https://github.com/ARARAT33/AWE_OS_Cellkernel/commit/a8b8f48290dfe79cd19f504899c1d95a0ca26411) — product-core daemon mutability.
- [d7b8cd4](https://github.com/ARARAT33/AWE_OS_Cellkernel/commit/d7b8cd4ca57e4a4aa14d9d239e43e7df4d30bc0f) — storaged backend and owner-test corrections.
- [5512175](https://github.com/ARARAT33/AWE_OS_Cellkernel/commit/5512175be5b5a0feb8bdf0dbda5db92acaaf6b6e) — final rustfmt correction.
- [b118a154](https://github.com/ARARAT33/AWE_OS_Cellkernel/commit/b118a1540457095b6e784a85205ba68a2757d877) — Clippy cleanup.

## 4. Exact-head validation

All seven workflow families passed on source head `b118a1540457095b6e784a85205ba68a2757d877`:

- [Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846432): 1,218 passed / 0 failed across 59 targets; formatting, workspace check/tests, product-core evidence, Clippy and UEFI-loader checks passed.
- [CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846403): 1,201 passed / 0 failed across 57 targets; workspace check/tests, formatting, Clippy and boot-image build/artifact verification passed.
- [Cloud Security Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846446): 1,241 passed / 0 failed across 66 targets; security/storage/network evidence, Clippy, dependency audit and release-blocker gate passed.
- [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846480): 1,201 passed / 0 failed across 30 targets; storage/driver contracts, kernel build, VirtIO transport and QEMU boot/read/write/flush/readback/restore passed.
- [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846345): passed kernel/UEFI build, Multiboot2 and ESP validation, OVMF entry smoke, QEMU ISO boot, direct-kernel/BIOS/ISO paths, interactive serial shell, exception injection and raw VirtIO read/write/flush/restore. The CI-only signed UEFI test reached ExitBootServices and kernel transfer; a tampered KERNEL.EWI was rejected.
- [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846416): image build/artifact passed; this is not ARM64/RISC-V runtime proof.
- [AOSIN Cross-Platform Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846528): all four Linux/Windows GUI/CLI build jobs passed; this is not an end-user disk-installation test.

The signed UEFI run used an ephemeral test key with `production_trust=0`. The ordinary UEFI path remains fail-closed because no production trust root is provisioned. No physical hardware was tested.

## 5. Remaining storage blocker — QEMU has no AWEOS data partition

- `scripts/make_images.py` still emits a GPT image with an EFI System Partition only; it does not create the dedicated AWEOS data type-GUID partition.
- The VirtIO Runtime QEMU test attaches a raw, unpartitioned 64 MiB disk. Its serial log explicitly reports `GPT scan error=invalid-metadata` followed by `supervised service skipped: no service handle`. Therefore the boot-time supervised owner is compile-validated and host-tested, but is not started on that QEMU disk.
- `scripts/qemu-boot-smoke.sh` also uses a small raw patterned disk for the block-driver contract. Its passing sector test is not a GPT or filesystem persistence test.
- The AWEFS remount test remains a host test over an in-memory sentinel backend. No QEMU format/write/flush/VM-restart/remount/read or device-backed crash-recovery result is claimed.
- `take_supervised_storage_service()` still has no runtime dispatcher or authenticated IPC consumer. AWEFS is not mounted from the boot-owned device, and persistent inode/directory/file semantics and file-manager integration are absent.

## 6. Next objective

Extend the image builder and its tests to create a valid GPT disk with the existing ESP plus exactly one dedicated AWEOS data partition using the frozen project type GUID. Validate primary/backup GPT CRCs and partition bounds. Attach that same image as the VirtIO disk in QEMU, prove the boot owner is actually created, then perform an explicitly authorized test-only AWEFS format, write and flush; stop QEMU, reboot with the same image, remount and verify exact readback. Add crash injection at journal flush boundaries. Never auto-format during ordinary boot.

See [Storage Runtime Next Gate](STORAGE_RUNTIME_NEXT_GATE.md).
