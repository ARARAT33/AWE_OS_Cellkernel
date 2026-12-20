# Run 67 — Run 66 CI triage and AWEFS bitmap bounds audit

**Date:** 2026-12-20  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting main:** `54b68d3beab90ea8acb1b309b0a20b750396d719`  
**Policy:** `main` only; no branch, PR, force-push or history rewrite.

## 1. Baseline and repository state

- Confirmed the default branch and active ref are `main`, at Run 66 commit `54b68d3`.
- The recursive source tree contains 576 entries, the Rust workspace declares 30 members, and 11 GitHub Actions workflow files are present.
- Main is currently unprotected and the linked GitHub connection reports push permission. No non-main branch was checked out, updated or used.
- Open PRs #107, #64 and #55 were inspected and left untouched. The repository has numerous historical/experimental refs; none was used or modified.
- Read the Run 66 engineering report, master development log, project status, product readiness, roadmap, workspace manifest, AWEFS source, storage interfaces, image builder and relevant workflow definitions.

## 2. Exact-main CI evidence for Run 66

The seven push-triggered workflow families did not all pass:

| Workflow | Run | Exact result |
|---|---:|---|
| AWEOS CI Pipeline | [50536835565](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50536835565) | Failed while compiling kernel unit tests: six E0277 errors |
| AWEOS Quality Gate | [50536835693](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50536835693) | Rust workspace formatting failed; UEFI loader job passed |
| AWEOS Bootable Image Pipeline | [50536835760](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50536835760) | Overall failed in exception-injection Clippy; the separate image/boot job passed |
| AWEOS VirtIO Runtime | [50536835609](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50536835609) | Formatting failed before storage/QEMU job steps |
| AWEOS Cloud Security Gate | [50536835772](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50536835772) | Formatting failed |
| AWEOS Multi-Architecture Images | [50536835582](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50536835582) | Passed image build/artifact checks; this is not ARM64/RISC-V runtime evidence |
| AOSIN Cross-Platform Installers | [50536835678](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50536835678) | Passed installer binary build/package jobs; this is not an OS disk-install test |

The Bootable Image Pipeline's successful `build-and-smoke-test-image` job passed the BIOS/GRUB ISO smoke, extended QEMU smoke, OVMF entry smoke and CI-only signed UEFI handoff/tamper-rejection smoke. The overall workflow is still failed because the independent exception-injection job failed. The positive signed UEFI test uses an ephemeral test trust root; the production trust root remains unconfigured.

The scheduled safe-branch audit [50637846704](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50637846704) passed. It does not replace the failed source build/test gates.

### Exact failure details

1. `cargo fmt --all -- --check` reports rustfmt differences in `kernel/src/storage/awefs.rs`: import ordering, the `used_blocks` iterator chain, bitmap serialization, and several long test statements.
2. The workspace test compile fails at `awefs.rs` lines 685, 731, 745, 762, 777 and 862. Each use of `Result::unwrap_err()` requires the successful value `(AwefsVolume<FaultyDisk>, RecoveryReport)` to implement `Debug`, which it does not. The tests should extract the error with `.err().expect(...)` or use an explicit match; deriving `Debug` for the device-owning volume solely to satisfy tests is unnecessary.
3. The exception-injection Clippy job reports `clippy::chunks_exact_to_as_chunks` at `awefs.rs:396` and `awefs.rs:423`, both promoted to errors by `-D warnings`. The fixed-size 8-byte bitmap words should use `as_chunks::<8>()` and `as_chunks_mut::<8>()`, or a narrowly justified lint decision.

No workspace test count is available for this head because test compilation stopped before tests ran.

## 3. Additional source-level correctness finding

The Run 66 bitmap code has a bounds defect not exposed by the failed compile jobs:

- The in-memory bitmap is `[u64; 64]`, which represents the configured maximum of 4096 data blocks.
- A 4096-byte on-disk bitmap block contains 512 64-bit words.
- `load_bitmap()` iterates all 512 words and writes each word to `self.bitmap[global]`. Words with `global >= 64` therefore index beyond the in-memory array, even when the on-disk padding word is zero.
- `sync_bitmap()` also iterates all 512 words and directly indexes the 64-word in-memory array. The first allocation can therefore reach an out-of-bounds access while serializing the bitmap.
- The existing 64-block RAM-disk fixture derives a single bitmap block for fewer than 64 data blocks, so normal mount/allocation tests exercise this path once they compile.

Required correction: validate that every on-disk word beyond the 64-word in-memory capacity is zero and skip storing it; when writing a bitmap block, serialize missing in-memory words as zero. Add explicit tests for zero-filled padding and rejection of a nonzero word beyond the supported capacity. Keep the existing out-of-data-region bit test as a separate case.

This is a source review finding, not a runtime panic observed in a test; the test suite did not execute on Run 66.

## 4. Full-OS vertical-slice spot-check

A focused read of the user-space crates confirms that the remaining gap is not only the AWEFS compile issue:

- `services/storaged` explicitly describes itself as bounded metadata/cache management and states that it does not perform device I/O, durable filesystem writes or copy-on-write snapshots. Its `mount_volume` records metadata; it is not a VFS mount. This means the new kernel AWEFS block-volume is not yet reachable through a real storage service.
- `services/initd` has bounded service lifecycle tables and restart policy. `start_core_manager` changes table states from Declared to Starting to Running; it does not load or execute a service process. A real executable loader/supervisor/IPC path remains required.
- `services/netd` contains bounded interface, socket and firewall tables, but this source path does not provide NIC-backed packet transmission/reception. `services/cellnetd` explicitly calls itself transport-neutral and says it does not open sockets; authenticated remote cell IPC is therefore a protocol/state-machine foundation, not a live distributed network.
- `services/ayui` contains a software framebuffer, compositor, window and input-event primitives. The inspected code does not establish a hardware-backed display/input driver and desktop event loop.
- `apps/filemanager` initializes a fixed five-entry list, a constant `awefs://system/root` path and `awefs_mounted: true`; it does not call storaged or enumerate a mounted filesystem. This is UI demonstration data, not real file management.
- The generic `kernel::syscall::SyscallContext` explicitly returns `ERR_NOT_IMPLEMENTED` for all known calls. A separate bounded CPL3 cell dispatch path exists and has QEMU smoke evidence for selected process/file operations, but that does not make the full syscall ABI available.

These findings are based on the inspected source, not inferred from product labels. The immediate dependency order is: make the AWEFS block layer safe and tested → give storaged exclusive device ownership and durable I/O → expose real VFS operations to the live syscall/service path → replace static file-manager data → prove the complete path in QEMU. In parallel, initd process execution, NIC-backed netd, AYUI hardware input/display integration and package/update/recovery workflows need their own executable end-to-end tests.

## 5. Work performed in this run

- Completed exact-head repository, workflow and job-log inspection.
- Identified the six test-compilation errors, two Clippy errors and rustfmt differences from GitHub Actions logs.
- Traced the bitmap indexing mismatch against `MAX_DATA_BLOCKS`, the in-memory array length and the 4096-byte on-disk block geometry.
- Updated the project status, product-readiness, roadmap and master development log with the verified Run 66 evidence and this newly identified defect.
- No Rust source was changed. This execution environment has no `cargo`, `rustc`, `rustfmt` or QEMU executable. To avoid pushing uncompiled kernel changes, source remediation is held until a Rust-capable validation environment is available.
- No branch or PR was created; no other ref was updated; no force-push, history rewrite or deletion occurred.

## 6. Next acceptance criteria

1. Make `load_bitmap()` bounds-safe: reject nonzero words beyond the fixed 64-word capacity and never index the array for zero padding.
2. Make `sync_bitmap()` write zero for all on-disk words not represented in the in-memory bitmap.
3. Add regression tests for mount with zero padding, allocation/flush/remount, zero-filled padding after allocation, and rejection of nonzero padding beyond capacity.
4. Replace the six test-only `unwrap_err()` calls without adding unnecessary `Debug` requirements to the volume/device types.
5. Apply rustfmt and remove the two Clippy findings.
6. Run exact-main `cargo fmt`, workspace tests, Clippy, bare-metal kernel build, exception-injection test and the relevant QEMU/UEFI storage smoke. Record test counts only from completed logs.
7. After the block-volume tests pass, design the exclusive long-lived block-device ownership boundary in `storaged`, connect GPT partition selection, and add a QEMU format → allocate/write → flush → reboot → remount → read test. Do not call this a user filesystem until file/directory/inode semantics and end-user file-manager integration exist.

## 7. Readiness boundary

Run 66 added a versioned on-disk AWEFS block-volume prototype with a persistent allocation bitmap, journal-header CRC and crash-injection tests in source. It is not yet validated on this main head, is not integrated with `storaged` or boot-time GPT discovery, and does not provide a complete file/directory filesystem. The end-user OS remains in active development; a kernel/ISO smoke pass does not establish an installable daily-driver OS.
