## Run 90 — scheduler-derived storage caller identity (2026-12-30)

Validated source head: bd1b70775d3db6f77ca09960601d863270e622d4 on main. The repository tree contains 603 entries, 31 Cargo manifests and 11 GitHub Actions workflow files. The full tree and the boot, kernel, memory/scheduler, syscall, local Cell IPC, storage, network, user-space, AYUI, File Manager, installer, CI and previous development-log areas were reviewed.

### Main-only Git state

The run started from main at 6780f8b6fcdc814788ec475615168caa15ae79e0. Only main was updated. Existing other refs were inspected but not checked out, changed, merged, deleted or pushed. No PR, force-push or history rewrite was used. The first implementation commit was 49099893998d671fee80b072c460fd2d6fa430ee; CI exposed no_std test macro and rustfmt errors. Those were corrected in bd1b70775d3db6f77ca09960601d863270e622d4 before accepting the source checkpoint.

### Kernel storage caller boundary

The previous adapter still accepted a ProcessId argument on bind and submit. Although the ID was not read from the request payload, the API did not itself prove that the supplied process was the one executing. The adapter now derives the caller from ProcessManager::current_process_id(), which is published only after the scheduler's dispatch acknowledgement, and matches that process to its Running Cell in CellManager.

Changes in kernel/src/storage/caller.rs and kernel/src/storage/mod.rs:

- StorageGateway no longer owns a caller-supplied authority object and no longer accepts a ProcessId on bind, submit or current-process revocation.
- Every bind and submit resolves the current process from ProcessManager and its matching Running Cell from CellManager.
- DeviceGrant is checked when binding and on every request. If the current Cell loses the storage capability, the current binding is revoked before returning MissingStorageCapability.
- A changed Cell identity fails closed, closes the old dispatcher session and releases the binding slot before any storage request reaches the dispatcher.
- The current process can revoke its own session. A crate-internal supervisor teardown hook can revoke a known process session on exit/restart.
- The gateway's maximum binding count now matches awe_storaged's MAX_SESSIONS value instead of advertising more sessions than the dispatcher can accept.
- Ten tests cover scheduler-derived identity, no current process, a running process without a Cell, missing capability, session-required behavior, rebind revocation, current-process revocation, bounded capacity and slot reuse, identity mismatch cleanup, and a scheduler switch that cannot use another process's session.

This is still a kernel-internal adapter. It is not yet an authenticated cross-address-space IPC endpoint, does not itself create a userspace storaged process, and does not yet receive session keys from a completed supervisor/security service. The process-exit hook is available to the supervisor but is not yet wired into a full service lifecycle.

### Exact-source validation — bd1b707

Six of seven workflow families completed successfully on this exact source head:

- [AWEOS CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930416) — PASS. Workspace compilation, workspace tests, formatting, Clippy and boot-image build/artifact checks passed.
- [AWEOS Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930299) — PASS. Workspace check, tests, formatting, Clippy and UEFI loader check/Clippy passed.
- [Cloud Security Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930464) — PASS. Formatting, workspace compilation/tests, security-focused tests, Clippy, dependency audit and release-blocker gate passed.
- [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930261) — PASS. Storage/driver contracts, kernel build, QEMU VirtIO read/write/restore, GPT/AWEOS partition checks, AWEFS reboot persistence and crash recovery passed.
- [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930402) — PASS for image build/artifact validation only; this is not ARM64 or RISC-V runtime validation.
- [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930369) — PASS for Linux/Windows GUI/CLI builds only; this is not safe disk-installation evidence.
- [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930356) — pending at this checkpoint, queued behind an older image smoke run. It is not counted as passed.

The exact-source CI logs report 853 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests passing. The kernel test count increased by ten for the new caller-boundary tests. Local compilation was unavailable: rustc, cargo, rustfmt and QEMU are not installed in the execution container, and cloning GitHub failed because the container could not resolve github.com. No local build or boot result is claimed.

### QEMU storage evidence

The exact-source [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930261) ran QEMU against a GPT disk with the AWEOS data partition and reported:

- Real VirtIO device read and read/write/readback/restore passed; the host verified the disk image hash and restored contents.
- AWEFS format, 4096-byte write and flush: FORMAT_WRITE_FLUSH PASS, block 18, 4091 data blocks.
- Same-disk reboot/remount/readback: REMOUNT_READBACK PASS, one allocated block at block 18.
- Journal-flush interruption and fresh-VM replay: CRASH_RECOVERY PASS, replayed=1.
- Data-flush interruption and fresh-VM replay: CRASH_RECOVERY PASS, replayed=1.
- Recovery journal-clear-flush interruption and fresh-VM recovery: CRASH_CLEARFLUSH_RECOVERY PASS, replayed=0, cleared_invalid=0.
- Host checks verified the superblock CRC, final journal state, allocation bit, exact payload and unchanged bytes outside the AWEOS partition.

This is controlled QEMU process-kill/reboot evidence, not physical power-cut testing or physical-hardware validation.

### Verified full-OS limitations

- The storage gateway is not yet wired to a separate supervised userspace storaged process or a cross-address-space authenticated IPC endpoint.
- AWEFS persists the block-volume superblock, allocation bitmap and journal, but VFS inode, directory, name, permission and file-content records are still not durable through VFS.
- The File Manager still has fixed demonstration entries rather than real filesystem enumeration and file operations.
- The syscall dispatcher remains fail-closed for general file operations; the limited Ring 3/RAMFS smoke is not a general process/filesystem API.
- netd has bounded interface/socket/firewall state but no verified NIC-backed data path. cellnetd provides authenticated protocol state machines but does not open sockets.
- initd has bounded service lifecycle contracts, not proof of general process-backed supervision.
- AYUI has software compositor/framebuffer/input primitives but no verified physical display/input session.
- AOSIN build success does not prove safe device discovery, destructive-operation confirmation, partition installation or recovery.
- Production Secure Boot trust provisioning and physical-hardware testing remain absent.
- The 128 KiB boot stack's 4 KiB guard remains preserved, but the previous 64 KiB sentinel was exceeded; exact high-water measurement remains open.

### Next acceptance gate

1. Wire the gateway into the kernel supervisor's actual process/cell lifecycle and invoke process revocation on exit, failure and restart. Provision session keys only through a trusted security service.
2. Move storaged execution into a supervised userspace process. Add a versioned, bounded, authenticated kernel IPC endpoint and keep the exclusive partition handle inside the service.
3. Persist VFS inode, directory, filename, permissions, size, generation and file bytes on AWEFS with atomic journal transactions and crash recovery.
4. Replace File Manager demo entries with service-backed enumeration and create/read/write/rename/unlink operations.
5. Add a same-GPT-image QEMU end-to-end test that creates a file through File Manager, reboots, mounts it again and reads the exact file.
6. Measure boot-stack high-water without reducing the 4 KiB guard.
7. Continue with NIC-backed networking, hardware display/input, package lifecycle, safe installation/update/rollback/rescue and physical-hardware validation.

Do not describe AWEOS as a complete or production-ready desktop OS based on the kernel storage adapter and block-volume tests alone.
