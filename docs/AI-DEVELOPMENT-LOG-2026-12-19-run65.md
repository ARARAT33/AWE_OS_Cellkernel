# Run 65 — Exact-head CI failure triage and AWEFS format audit

**Date:** 2026-12-19  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting main:** `77ad2c12c601a7b46b1190b1117f169920320105`  
**Last source commit:** `feat(storage): on-disk AWEFS slice with journaled crash recovery (Run 64)`  
**Policy:** `main` only; no branch, PR, force-push or history rewrite.

## 1. Baseline and repository state

- Confirmed the repository default branch and active ref are both `main`; the exact starting ref was `77ad2c12c601a7b46b1190b1117f169920320105`.
- The repository tree contains 574 paths (not truncated), the Rust workspace has 30 members, and 11 GitHub Actions workflow files are present.
- The latest source commit is Run 64, parent `bb762b86bc179df826825dc967cc65426aebf341`. Existing side branches were observed but none was created, checked out, modified or pushed.
- The repository integration reports administrator/push permission. No write was attempted against any ref other than `main`.

## 2. Exact-head CI results

The seven push-triggered workflow families were queried for the exact Run 64 commit. Six failed and one passed:

| Workflow | Run | Result | Evidence |
|---|---:|---|---|
| AWEOS Quality Gate | [50379986262](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50379986262) | Failed | Rust workspace job stopped at `cargo fmt --all -- --check`; UEFI loader job passed. |
| AWEOS Cloud Security Gate | [50379986303](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50379986303) | Failed | Formatting step failed; compile, tests, security tests and release gate were skipped. |
| Multi-Architecture Images | [50379986423](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50379986423) | Failed | Bare-metal kernel compilation failed on the two AWEFS Rust errors below. |
| VirtIO Runtime | [50379986382](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50379986382) | Failed | Formatting failed; storage tests and QEMU block runtime steps were skipped. |
| Bootable Image Pipeline | [50379986389](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50379986389) | Failed | Kernel build failed; extended smoke and signed handoff could not complete. The signing-helper unit test passed, but this is not a boot/handoff pass. |
| AWEOS CI Pipeline | [50379986348](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50379986348) | Failed | Workspace compilation failed on the same two Rust errors. |
| AOSIN Installers | [50379986376](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50379986376) | Passed | Four native Windows/Ubuntu GUI/CLI installer build-and-package jobs passed. This does not prove disk installation of AWEOS. |

The compiler failures are reproducible across the workspace, bare-metal image and exception-injection jobs:

- `E0425`: `kernel/src/storage/awefs.rs:292` references `seq`, which is not defined in `AwefsVolume::write_block`.
- `E0596`: `kernel/src/storage/awefs.rs:221` calls mutable `BlockDevice::read_block` through the non-mutable `device: D` binding in `AwefsVolume::mount`.

The formatting check also reports rustfmt differences in `kernel/src/storage/awefs.rs` (including the recovery tests around lines 516, 529 and 561) and the `AweFS` re-export in `kernel/src/storage/mod.rs`.

No workspace test count is available for this head: formatting prevented several jobs from reaching compilation/tests, while the jobs that compiled the kernel stopped at the two errors above.

## 3. Additional AWEFS correctness findings from source review

The Run 64 source is not ready to be integrated into storaged. Beyond the CI blockers, this review found the following issues that need explicit regression tests:

1. **Superblock CRC overlaps a layout field.** `SUPERBLOCK_SIZE` is 64 bytes. The `data_blocks` field is serialized to bytes `56..64`, while the CRC is then written to bytes `60..64`. The CRC overwrites the upper half of `data_blocks`; decoding reads those CRC bytes back as part of the field. The current mount/layout validation therefore cannot reliably round-trip the encoded layout. The encoded header-size field is also not validated on decode. The on-disk format needs a non-overlapping, versioned layout and corruption tests before it can be trusted.
2. **The allocation bitmap is not persistent.** `format` clears the on-disk bitmap, but `mount` initializes the in-memory bitmap to zero without reading it. `alloc_block` and `free_block` modify only RAM and never write/flush bitmap metadata. Allocations are therefore lost on remount; the advertised reboot round-trip test cannot succeed after the superblock issue is fixed.
3. **Writes do not require allocation.** `write_block` validates that a block is in the data region but does not check `is_allocated`, unlike `read_block`. It must reject writes to unallocated blocks.
4. **Journal-header integrity is incomplete.** The header has no magic/version or header CRC. Payload CRC alone does not authenticate the sequence/target/header fields. Add a bounded header validation/checksum and malformed-header tests.
5. **No service integration exists yet.** `AwefsVolume` is not connected to the boot GPT partition result or `services/storaged`; storaged still describes itself as metadata/cache-only and has no durable block I/O path.

These are static source-review findings, not test results. They must be corrected and exercised with fault-injection tests before the filesystem is called persistent or crash-safe.

## 4. Environment and work completed

- The available execution container has Python 3.13.5 and Git 2.47.3, but no `rustc`, `cargo` or `qemu-system-x86_64`.
- No local formatting, compilation, Clippy, unit-test or QEMU command was run. No local test result is claimed.
- No kernel, driver, service or workflow source was changed in this run. This run is a repository/CI diagnosis and documentation correction only; pushing uncompiled storage changes without the Rust toolchain would violate the project's validation rule.
- The Run 64 exact-head CI results above supersede the earlier statement that those checks were merely pending.

## 5. Next run acceptance criteria

Do not integrate AWEFS with storaged until all of these are met:

1. `cargo fmt --all -- --check` passes.
2. The `seq` and mutable-device compiler errors are fixed, and workspace `cargo check` passes for host and `x86_64-unknown-none` targets.
3. Superblock serialization has non-overlapping fields and CRC, validates the stored header length/version, and has encode/decode plus bit-flip regression tests.
4. Mount reads and validates the on-disk allocation bitmap; allocation/free updates are durably ordered and recoverable. Test power loss at every metadata flush boundary.
5. Writes to unallocated blocks fail closed.
6. Journal header fields have integrity validation; invalid/torn records are handled without replaying untrusted targets.
7. The full workspace tests, Clippy, storage crash tests and exact-head CI pass.
8. Only after those gates pass, connect a single-owner block-device handle to storaged and add a QEMU format → write → reboot → remount → read test.

**Current honest status:** Run 64's AWEFS source is present on `main`, but it is not compiled, CI-validated, emulator-booted, or integrated into the end-user OS. No persistent-filesystem or crash-recovery claim is made.
