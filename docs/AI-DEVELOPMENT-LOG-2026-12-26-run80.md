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

The QEMU AWEFS test is feature-gated test code in the kernel. It creates the `SupervisedStorageService`, then the test adapter calls `take_device()` and runs AWEFS directly over the exclusive partition handle. The production boot path stores the service in a single-shot static slot, but there is still no supervised userspace `storaged` process, authenticated IPC dispatcher or user-facing VFS file/inode/directory persistence. This clean-stop/restart QEMU test does not prove abrupt power-loss recovery. Existing host `FaultyDisk` tests simulate selected flush failures (before the first journal flush and after the journal record is durable); they do not yet explicitly cover the third flush (journal clear after durable data) or interruption during recovery's clear flush.

## 5. Other audited product gaps

- `kernel/src/cell.rs` provides bounded lifecycle, capability/quota and IPC-boundary bookkeeping around existing process primitives; its own module documentation explicitly says it does not create an address space.
- The scheduler and Ring 3 implementation remain bounded/single-CPU and limited to fixed process slots, not a general SMP process manager.
- The File Manager currently uses a fixed five-entry list and initializes `awefs_mounted = true`; it is not backed by persistent VFS enumeration.
- The AOSIN GUI seeds fixed scan counts and wizard state; successful Linux/Windows GUI/CLI builds are not proof of a safe disk installer or completed migration.
- Network protocol/service contracts exist, but a real NIC-backed end-to-end network runtime is not demonstrated.
- AYUI has a software UI/compositor library, but no complete hardware-backed desktop/login/session experience is proven.
- Production UEFI trust provisioning, physical hardware, full installer/update/recovery and production readiness remain open.

## 6. Exact-head validation after the source commit

The source commit `0b14e8541fbd09fd1645d8d2cc0aeccf879eab6e` passed all seven push-triggered workflow families:

- [AWEOS CI Pipeline #51968566904](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566904) — passed; workspace build/tests, formatting, Clippy and boot-image artifact checks.
- [AWEOS Quality Gate #51968566844](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566844) — passed; workspace tests, product-core evidence and Clippy.
- [AWEOS Cloud Security Gate #51968566819](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566819) — passed; storage/network evidence, security-focused tests, Clippy, dependency audit and release-blocker checks.
- [AWEOS VirtIO Runtime #51968566833](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566833) — passed; 840 kernel tests, 155 product-core tests, real VirtIO GPT partition boot and the two-VM AWEFS format/write/flush/remount/readback test.
- [AWEOS Bootable Image Pipeline #51968566810](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566810) — passed; BIOS/ISO/UEFI, extended Ring 3/RAMFS/shell/VirtIO smoke, signed test-trust UEFI handoff and tamper rejection.
- [AWEOS Multi-Architecture Images #51968566907](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566907) — passed image-build checks; this is not proof of ARM64/RISC-V runtime support.
- [AOSIN Cross-Platform Installers #51968566940](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566940) — all four Linux/Windows GUI/CLI build jobs passed; this is not proof of safe disk installation or migration.

The three Run 79 Clippy failures are closed. The module-level compile-time assertion passes Clippy in CI. The QEMU AWEFS test again reports `FORMAT_WRITE_FLUSH PASS` in VM 1 and `REMOUNT_READBACK PASS` in VM 2, with the same GPT disk and host-side partition-integrity checks.

The UEFI signed-handoff test uses an ephemeral CI test key only. The production trust root remains empty and fail-closed. No physical hardware or local toolchain validation was available.

## 7. Next objective

1. Complete host simulated crash coverage for the missing post-data/pre-journal-clear flush (`arm_crash(2)`) and interruption during recovery's clear flush; prove idempotent recovery after repeated remounts.
2. Add QEMU VirtIO crash/power-loss injection at those same boundaries; clean VM shutdown/restart is not a power-loss test.
3. Replace the boot-only service slot with a supervised, authenticated storaged dispatcher; the plain owner token is not caller authentication.
4. Connect AWEFS blocks to persistent VFS inode/directory/file metadata and bytes, then replace File Manager's fixed entries with real enumeration.
5. Measure boot-stack high-water more precisely; QEMU crosses the old 64 KiB threshold while the 128 KiB low guard remains intact.
6. Continue NIC-backed networking and hardware-backed AYUI as complete vertical slices.

No physical-hardware test or production-ready claim is made.
