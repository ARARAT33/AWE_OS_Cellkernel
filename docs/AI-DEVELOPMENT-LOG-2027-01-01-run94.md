# AWE_OS CellKernel — Run 94
Date: 2027-01-01
Repository: https://github.com/ARARAT33/AWE_OS_Cellkernel

## Validated source revision

- Exact source head: `401fe9b3f01e08edeff71360b9ec2eac9da16648` on `main`.
- Repository metadata reports default branch `main` and push/admin permission. The branch list reports `main` as unprotected; the detailed branch-protection endpoint returned HTTP 403 to the connected integration, so detailed rules could not be inspected.
- No branch was created, checked out, pushed, or otherwise used. Existing historical/automation branches were left untouched.
- The container has Git 2.47.3 but no Cargo, rustc, rustfmt or QEMU, and no local repository checkout. Source/build/boot verification therefore comes from exact-head GitHub Actions and source inspection, not local commands.

## Exact-head CI evidence

All seven push-triggered workflow families completed successfully on `401fe9b3f01e08edeff71360b9ec2eac9da16648`:

- [AWEOS CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533441) — PASS.
- [AWEOS Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533493) — PASS.
- [AWEOS Cloud Security Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533266) — PASS.
- [AWEOS VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533276) — PASS.
- [AWEOS Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533355) — PASS.
- [AWEOS Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533434) — PASS.
- [AOSIN Cross-Platform Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533393) — PASS.

The CI workspace log reports 866 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests passing. Formatting, workspace checks, Clippy and the UEFI loader checks passed. The installer workflow built its four Linux/Windows GUI/CLI targets; this is build evidence, not proof of safe disk installation.

## Boot and storage evidence

The exact-head QEMU jobs record:

- Kernel-direct, BIOS stage-1, ISO stage-1, OVMF fail-closed, interactive serial-console and real VirtIO block read/write smoke — PASS.
- The new boot-runtime serial marker is present: `supervisor process 1 Runnable, kernel-core cell Starting`.
- The 128 KiB boot stack's 4 KiB low guard remains intact. The old 64 KiB sentinel is exceeded (`legacy64k=EXCEEDED`); exact high-water is still not measured.
- AWEFS format/write/flush, same-disk reboot/remount/readback, journal-flush crash/replay, data-flush crash/replay and recovery-clear-flush interruption/recovery — PASS.
- The CI-only ephemeral UEFI test trust root boots a signed KERNEL.EWI and rejects a one-byte-tampered image. The ordinary production trust root remains empty and fail-closed. This is not production Secure Boot.
- QEMU results are emulator evidence only; no physical machine, physical USB boot, or physical power-cut test was performed.

## Critical Run 93 correction: registered is not running

The Run 93 report and its first status/roadmap checkpoints overstated the new runtime's state. The initial description said the supervisor had passed `next_dispatch`/`confirm_dispatch` and the kernel-core Cell was Running/Healthy. The current source on `main` does not do that.

Inspection of `kernel/src/boot_runtime.rs` shows that `install_boot_runtime()`:
1. registers process 1 with a prepared kernel context;
2. registers and admits the kernel-core Cell;
3. calls `begin_start`, which queues the process as Runnable;
4. publishes the registry without dispatching the context.

There is no production `next_dispatch` or `confirm_dispatch` call in that installation path. The current tests explicitly assert that the supervisor is Runnable, the Cell is Starting, and current process identity is absent before a real architecture switch. The module comment says the supervisor context is prepared but not dispatched. QEMU's serial marker confirms the same state.

A follow-up commit (`9c1b0418`) corrected the lifecycle to keep an unexecuted supervisor out of Running. Another follow-up (`a9b2bc16`) moved registry installation before the preemptive scheduler starts. The current `kernel/src/entry.rs` installs the registry before `preemptive::start`, not after it. The shell can now read the registry snapshot, but this does not establish a running supervisor process or a service execution plane.

This correction does not invalidate the boot-owned registry or its host tests. It narrows the claim to what the current code and QEMU evidence actually prove: boot-time registration and lifecycle admission, not real supervisor dispatch, current-process identity, or userspace service execution.

## Full-stack source audit

- **Boot:** x86_64 BIOS/ISO and UEFI paths exist and QEMU smoke passes. Production UEFI trust is unprovisioned; ARM64/RISC-V image builds do not establish runtime ports.
- **Process/runtime:** the boot-owned ProcessManager/CellManager is registered, but its supervisor context is not switched to. The preemptive kernel-thread scheduler and Ring 3 smoke path remain separate execution paths; per-process CR3 is not integrated with the boot registry.
- **Syscalls/IPC:** the generic `SyscallContext` deliberately fails closed because it lacks authoritative current-task and validated address-space context. The bounded service transport and selected CPL3 cell ABI are foundations, not a complete authenticated cross-address-space service channel.
- **Storage:** `take_supervised_storage_service()` still has no production consumer; `StorageGateway::new` remains test-only; the process-teardown hook has no production installer. The authenticated storaged dispatcher is an in-process component, not a kernel IPC endpoint. VFS inode/name/journal metadata remains in-memory, and persistent VFS file data is not established.
- **File Manager:** `apps/filemanager` still starts with five fixed entries and `awefs_mounted = true`; it does not enumerate a live mounted filesystem.
- **Networking:** netd has bounded interface/socket/firewall tables, but no verified NIC-backed transmit/receive path. cellnetd is transport-neutral and does not open sockets.
- **Service manager:** initd lifecycle tables and manager registration do not prove executable loading, process spawning, supervision or restart of real service processes.
- **AYUI:** software compositor/framebuffer, window and input primitives exist; a hardware-backed display/input driver, desktop event loop, login/session flow and end-user desktop boot are not proven.
- **Packages/installer:** AWOS package lifecycle contracts and AOSIN GUI/CLI builds exist, but durable package installation, dependency execution, safe partition mutation, rollback and rescue on a physical disk are not proven.

## Work performed this run

No kernel/service source was changed. The local Rust/QEMU toolchain and local checkout are unavailable, so adding a process-switch or storage IPC implementation could not be safely compiled or boot-tested. Instead, this run performed a full recursive tree/workspace/CI/source audit and prepared documentation-only corrections to align Run 93, status, architecture, roadmap and storage gates with current source and exact-head evidence. No test result is invented.

## Acceptance criteria for the next implementation slice

1. Add a real x86_64 process-dispatch completion path that switches to the prepared supervisor context; only after the switch may ProcessManager publish process 1 as Running and CellManager publish the Cell as Running/Healthy.
2. Add QEMU serial assertions for supervisor-entry execution, kernel-derived current identity, scheduler accounting and return/exit behavior. Keep the 4 KiB boot-stack guard and add a measured high-water value.
3. Integrate per-process address spaces and validated user-copy before exposing general service IPC. Do not treat the current ring-0 registry as user/kernel isolation.
4. Launch storaged through the supervisor as a separately isolated Cell, consume the exclusive boot-published partition handle, and enforce a least-privilege DeviceGrant.
5. Provision authenticated session keys only through a trusted security component; connect bounded versioned IPC to the dispatcher and install teardown revocation. Prove stop, fault, restart and stale-session rejection in QEMU.
6. Persist VFS metadata and file bytes on AWEFS with atomic journal transactions and recovery, then connect File Manager list/create/read/write/rename/unlink and prove same-disk reboot persistence.
7. Keep NIC-backed networking, hardware AYUI, safe installation/update/recovery, production UEFI trust and physical-hardware tests as separate evidence gates.

Run 94 status: bootable x86_64 images and substantial kernel/storage test coverage are verified in QEMU/CI, but AWEOS remains an active development project, not a complete or production-ready end-user OS.
