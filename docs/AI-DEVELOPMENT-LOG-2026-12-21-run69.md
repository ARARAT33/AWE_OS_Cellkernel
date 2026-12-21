# Run 69 — AWEFS failed-I/O isolation and exact-head CI validation

**Date:** 2026-12-21  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting main:** `d0e06994cc4fa1dcd899d197854b5e286fb37296`  
**Final source-code head:** `47c2a1d3b12cf4f204d589aa1aec1bd5485f31ad`  
**Documentation-only main head:** `959d5801f131a3015344cc047a8de2a3bcfe1da9`  
**Policy:** main only; no branch, PR, force-push, history rewrite or ref deletion.

## 1. Baseline and previous CI triage

- Confirmed the default branch is `main`, is not protected, and the connected GitHub identity has push permission.
- Inspected the exact main head, latest commits, recursive tree (578 entries), 30-member Cargo workspace, 11 workflow definitions, the previous Run 68 report, current project status/readiness/roadmap, AWEFS, GPT, sector adapter, boot-time VirtIO/GPT scan, storaged, initd, AYUI and file-manager sources.
- On the previous exact head `d0e0699`, the Bootable Image Pipeline, Multi-Architecture Images and AOSIN Installers passed; Quality Gate, CI Pipeline, Cloud Security Gate and VirtIO Runtime stopped at the same rustfmt differences in `kernel/src/storage/awefs.rs`. The failure logs did not show a new compiler or test failure because formatting stopped those jobs first.
- The existing boot image evidence was not confused with filesystem evidence: the boot/QEMU path and raw VirtIO sector probe do not prove that AWEFS is mounted or that its contents survive an emulator reboot.

## 2. Source change: fail closed after uncertain durable I/O

Changed `kernel/src/storage/awefs.rs`:

1. Added `AwefsError::VolumePoisoned` and a per-mounted-volume poison state.
2. Allocation and free operations now restore the previous in-memory bitmap word if the bitmap write/flush fails. Because the device may have partially persisted the attempted metadata, the volume is then poisoned; callers must remount before further I/O rather than continuing with an uncertain in-memory/on-disk view.
3. Journaled data writes poison the volume after any I/O error in the payload/header/data/clear sequence. This prevents later writes from overwriting a possibly durable pending journal record.
4. Reads, allocation, free and explicit sync fail closed on a poisoned volume. The device can still be recovered by consuming the handle and remounting; mount reloads the durable bitmap and performs journal recovery.
5. Journal replay now requires both an in-range data target and an allocated target according to the validated on-disk bitmap. A valid-CRC record aimed at a freed/unallocated block is cleared as invalid rather than replayed into free space.
6. Added three regression tests:
   - `failed_allocation_flush_rolls_back_memory_and_requires_remount`
   - `failed_free_flush_keeps_block_allocated_and_requires_remount`
   - `journal_recovery_refuses_unallocated_targets`

The three new tests were observed as passing in the exact-head Quality Gate logs. The AWEFS source file contains 20 test functions after this change. Rustfmt differences found on the first Run 69 source commit were corrected in the follow-up style commit; the final exact-head formatting checks passed.

## 3. Commits made directly to main

- `49b57c9fecce795bce4bd111505e4353ab507d12` — `fix(storage): poison AWEFS after uncertain durable I/O`.
- `47c2a1d3b12cf4f204d589aa1aec1bd5485f31ad` — `style(storage): apply rustfmt to AWEFS durability changes`.

Both are fast-forward commits on `main`; the second update used an expected-head check. The status/readiness/report updates were also committed on `main` as docs-only follow-ups. No other ref was written.

## 4. Exact-head CI evidence for 47c2a1d

Six of seven workflow families completed successfully; the remaining Bootable Image Pipeline run was cancelled before starting:

| Workflow | Run | Result and evidence |
|---|---:|---|
| Quality Gate | [50834105538](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105538) | Passed: 1,177 tests, 0 failed, 59 targets; formatting, workspace check/tests and Clippy passed. |
| CI Pipeline | [50834105592](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105592) | Passed: 1,166 tests, 0 failed, 57 targets; workspace compilation/tests, formatting and boot-image build/artifact verification passed. |
| Cloud Security Gate | [50834105620](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105620) | Passed: 1,200 tests, 0 failed, 66 targets; format, workspace compile/tests, security-focused checks, Clippy and release-blocker gate passed. |
| VirtIO Runtime | [50834106066](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834106066) | Passed: 1,166 tests, 0 failed, 30 targets; storage/driver contracts, kernel build/ELF validation, QEMU VirtIO device exposure and QEMU boot passed. |
| Multi-Architecture Images | [50834105714](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105714) | Passed its image build and artifact verification job; this is not ARM64/RISC-V runtime proof. |
| AOSIN Installers | [50834105608](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105608) | Passed all four Linux/Windows GUI/CLI build jobs; this is not proof of an end-user disk installation. |
| Bootable Image Pipeline | [50834105686](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105686) | Cancelled before any job ran; not counted as passed. |

The three new AWEFS regression tests were individually logged as `... ok` in the Quality Gate job. The VirtIO QEMU success is still a boot-time raw-device/driver test; it does not mount AWEFS or prove format/write/reboot/remount/read persistence on a QEMU disk.

## 5. Validation limits and current OS truth

- The execution container has no `cargo`, `rustc`, `rustfmt` or `qemu-system-x86_64`; no local Rust build or local emulator run was performed. The passing evidence above is from GitHub Actions on the exact final source head.
- No physical hardware was tested. The production UEFI trust root remains unconfigured; the CI-only signing path is not production Secure Boot.
- `services/storaged` remains a metadata/cache manager and does not own or perform durable block-device I/O.
- The boot-time VirtIO runtime handle is still consumed by the GPT scan rather than handed to a long-lived storage service.
- AWEFS is still a whole-block volume prototype: no inode/directory/file-name layer, no mounted VFS integration, and no QEMU AWEFS reboot/remount test.
- The file manager still uses fixed demo entries; initd has lifecycle tables but not general service process execution; network services do not yet have a complete NIC-backed transport; AYUI does not yet establish a full hardware-backed interactive desktop.

## 6. Next acceptance criteria

1. Replace the single-shot boot storage handoff with an explicit, exclusive, capability-checked device handle owned by storaged; preserve the VirtIO driver's bounded I/O and flush semantics.
2. Carry validated GPT partition bounds into the service without allowing access outside the partition.
3. Mount/format AWEFS through that service and add a QEMU test that writes a known block, flushes, reboots the VM, remounts and verifies the exact bytes.
4. Add crash-point tests for bitmap and journal updates on the real adapter path; do not infer power-loss guarantees from a RAM-only fault device.
5. Only then add durable inode/directory/file operations and replace the file manager's fixed entries with real VFS queries.

