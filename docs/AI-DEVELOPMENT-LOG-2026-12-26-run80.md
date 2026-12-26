# Run 80 — QEMU AWEFS reboot persistence evidence and exact-head Clippy repair

**Date:** 2026-12-26  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting main:** `042240a95c0d82f4f2eba750df68b5ef4cb5dd7a`  
**Policy:** direct `main` only; no branch creation, checkout, PR, force-push, history rewrite or ref deletion.

## 1. Repository audit and starting state

- Re-read the current recursive Git tree: 592 paths, 31 Cargo manifests (30 workspace members plus the root), 11 workflow definitions, 225 kernel paths, 78 service paths, 7 test paths, 115 documentation paths and 10 script paths.
- Rechecked the root workspace, bootloader/UEFI loader, x86 BIOS entry, kernel boot entry and linker/stack layout, memory manager, scheduler, interrupts, syscall and IPC modules, Cell lifecycle, GPT/AWEFS/VirtIO/storage owner, networking, initd, AYUI, File Manager, AOSIN GUI, installer workflows, tests, current status/readiness/roadmap and previous Run 78/79 records.
- GitHub reports `main` unprotected and the connected account has admin/push permission. The container has no local repository clone, Cargo, rustc, rustfmt or QEMU; no local build or emulator result is claimed.

## 2. Run 79 exact-head CI diagnosis

On starting head `042240a95c0d82f4f2eba750df68b5ef4cb5dd7a`:
- [AWEOS CI Pipeline #51842804551](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51842804551) failed in `Run Workspace Clippy`.
- [AWEOS Quality Gate #51842804491](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51842804491) failed in `Workspace Clippy`.
- [AWEOS Cloud Security Gate #51842804512](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51842804512) failed in `Clippy diagnostics`.
- All three report the same error: `clippy::assertions_on_constants` at `kernel-bin/src/main.rs:318`, for the constant-only stack-budget assertion. Formatting and workspace tests had already passed in the affected jobs. The remaining four workflow families (VirtIO Runtime, Bootable Image Pipeline, Multi-Architecture Images and AOSIN installers) passed on that head.
- Run 79's removal of stale `target` cache restoration was useful, but did not fix this independent Clippy source error.

## 3. Source correction

- Moved the stack-layout invariant from a runtime test assertion to a module-level compile-time assertion:
  `const _: () = assert!(BOOT_STACK_LEGACY_BOUNDARY_OFFSET + BOOT_STACK_GUARD_SIZE < BOOT_STACK_SIZE);`
- Removed the redundant runtime assertion from the test. The test still checks the configured 128 KiB stack, 4 KiB guard and 64 KiB legacy boundary.
- This preserves the invariant while avoiding Clippy's constant-assertion lint. Exact-head GitHub Actions after this commit are the required validation; no local Rust compilation is claimed.

## 4. Important new storage milestone — QEMU reboot persistence passes

The exact-main [VirtIO Runtime run #51842804518](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51842804518) passed and its authenticated job log confirms:
- GPT scan found exactly two partitions; the AWEOS data partition was published with bounded start LBA/capacity and the boot owner registered the volume.
- VM 1 printed `FORMAT_WRITE_FLUSH PASS block=18 blocks=4091` after explicit test-only AWEFS format, allocation, deterministic 4096-byte payload write and flush.
- VM 2, launched after VM 1 stopped and using the same GPT disk image, printed `REMOUNT_READBACK PASS used_blocks=1 block=18` and verified the exact payload.
- The host-side workflow then checked primary/backup GPT metadata, the persisted allocation bit, exact 4096-byte payload, and that bytes before and after the AWEOS partition were unchanged.
- The stack log reports `legacy64k=EXCEEDED` while the 128 KiB stack's 4 KiB low guard remains intact. This proves the old 64 KiB threshold was crossed during the tested storage path; it does not provide an exact stack high-water measurement.

This is now valid **QEMU AWEFS block-volume reboot/remount evidence**. It closes the earlier Run 77 second-VM `bitmap-corrupt` failure for this tested path.

### Boundary of that evidence

The QEMU AWEFS test is feature-gated test code in the kernel. It creates the `SupervisedStorageService`, then the test adapter calls `take_device()` and runs AWEFS directly over the exclusive partition handle. The production boot path stores the service in a single-shot static slot, but there is still no supervised userspace `storaged` process, authenticated IPC dispatcher or user-facing VFS file/inode/directory persistence. This test does not prove journal crash/power-loss recovery.

## 5. Other audited product gaps

- `kernel/src/cell.rs` provides bounded lifecycle, capability/quota and IPC-boundary bookkeeping around existing process primitives; its own module documentation explicitly says it does not create an address space.
- The scheduler and Ring 3 implementation remain bounded/single-CPU and limited to fixed process slots, not a general SMP process manager.
- The File Manager currently uses a fixed five-entry list and initializes `awefs_mounted = true`; it is not backed by persistent VFS enumeration.
- The AOSIN GUI seeds fixed scan counts and wizard state; successful Linux/Windows GUI/CLI builds are not proof of a safe disk installer or completed migration.
- Network protocol/service contracts exist, but a real NIC-backed end-to-end network runtime is not demonstrated.
- AYUI has a software UI/compositor library, but no complete hardware-backed desktop/login/session experience is proven.
- Production UEFI trust provisioning, physical hardware, full installer/update/recovery and production readiness remain open.

## 6. Acceptance and next objective

The new source commit must pass the exact-head CI Pipeline, Quality Gate and Cloud Security Gate Clippy steps. The QEMU persistence result remains valid evidence on the starting head; the new head must rerun the same VirtIO Runtime gate.

Next engineering objective:
1. Measure boot-stack high-water more precisely; the test crosses the former 64 KiB threshold, so do not shrink the 128 KiB reservation.
2. Add crash injection at each AWEFS journal write/flush boundary and prove old-or-fully-committed recovery after VM restart.
3. Replace the boot-only service slot with a supervised, authenticated storage service boundary; do not expose the plain owner token as caller authentication.
4. Connect persistent AWEFS metadata/data to VFS inode, directory and file operations, then replace File Manager's fixed entries with real filesystem enumeration.
5. Continue NIC-backed networking and the native desktop as complete vertical slices.

No physical-hardware test or production-ready claim is made.
