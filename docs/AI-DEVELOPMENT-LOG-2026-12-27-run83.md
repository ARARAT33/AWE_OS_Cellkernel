# AWE_OS_CELLKERNEL — Run 83 engineering report

**Date:** 2026-12-27  
**Repository:** https://github.com/ARARAT33/AWE_OS_Cellkernel  
**Main at audit start:** b3139fa463ac800a4b26a593b3da159c8aeb15fb  
**Validated source head:** b1be91903d3c6d241a14079d2606aed41598b0d0  
**Run type:** exact-main audit, CI-log verification, and documentation-only checkpoint

## Executive result

All seven GitHub Actions workflow families completed successfully on the exact main head b3139fa. The current source head remains b1be919; b3139fa is a documentation-only commit that records the Run 82 QEMU crash/replay evidence.

The strongest verified runtime result remains the QEMU VirtIO AWEFS block-volume sequence: explicit format/write/flush, a second-VM remount/readback, one controlled crash after a successful journal flush, and a fresh-VM journal replay with exact payload verification.

This run made no kernel, service, driver, UI, installer, or test-code changes. The execution environment has no Cargo, rustc, rustfmt, or QEMU, and outbound GitHub clone/API DNS from the container is unavailable. Pushing uncompiled source would violate the project's safety rule. The only write in this run is this documentation checkpoint, committed directly to main with an expected-head fast-forward update.

## 1. Main-only Git state

- The GitHub main ref was read before the documentation write and matched b3139fa.
- GitHub's branch listing reports main as unprotected; the repository rulesets endpoint returned an empty list.
- The repository has 85 existing branch refs. This run did not inspect out or use another branch, create a branch, create a pull request, or force-push.
- The documentation commit uses b3139fa as its sole parent and updates main with force=false and expected_sha=b3139fa.
- A local working tree was not available, so local uncommitted changes could not be inspected. The remote main tree is the source of truth for this run.

The recursive main tree contains 595 entries, 30 Rust workspace members plus the root manifest (31 Cargo manifests), and 11 GitHub Actions workflow definitions.

## 2. Exact-main GitHub Actions results

All seven push-triggered workflow families on b3139fa completed with success:

| Workflow | Result |
|---|---|
| [AWEOS CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079918) | PASS |
| [AWEOS Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079946) | PASS |
| [AWEOS Cloud Security Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079906) | PASS |
| [AWEOS VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079991) | PASS |
| [AWEOS Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079928) | PASS |
| [AWEOS Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079942) | PASS |
| [AOSIN Cross-Platform Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079919) | PASS |

The CI and Quality logs report 843 kernel tests and 155 product-core tests passing, with zero test failures. Workspace formatting, compilation/checking, and Clippy gates passed. Multi-architecture success is image-build evidence only; it is not ARM64 or RISC-V runtime validation. AOSIN success is installer-build evidence only; it is not a successful disk installation.

## 3. QEMU evidence read from the exact-head job logs

The VirtIO Runtime job on b3139fa confirms:

1. A GPT image with an ESP and one AWEOS data partition is attached through VirtIO.
2. VM 1 prints FORMAT_WRITE_FLUSH PASS for block 18 and a 4091-block AWEFS volume.
3. VM 2 mounts the same image and prints REMOUNT_READBACK PASS with one allocated block.
4. A crash-test VM starts a replacement write. The wrapper delegates the journal payload/header writes and the first flush to the real VirtIO-backed device.
5. Only after that flush succeeds, the guest prints CRASH_BOUNDARY PASS stage=journal-flush and stops.
6. The host sends SIGKILL to QEMU; no guest shutdown or filesystem unmount runs.
7. A fresh VM prints CRASH_RECOVERY PASS replayed=1 and verifies the exact replacement payload.
8. Host checks verify the AWEFS superblock CRC, cleared journal headers, retained allocation bit, exact 4096-byte payload, and unchanged bytes outside the AWEOS partition.

The Bootable Image Pipeline also passed direct-kernel, BIOS/GRUB stage1, ISO, OVMF UEFI fail-closed, interactive serial-console, raw VirtIO read/write/flush/readback/restore, test-signed UEFI handoff, and tampered-image rejection.

The boot-stack marker reports the 128 KiB stack's 4 KiB low guard intact but legacy64k=EXCEEDED. This is not a precise stack high-water measurement; the former 64 KiB budget is crossed and the actual maximum depth remains unknown.

The signed UEFI path uses an ephemeral CI test trust root. It does not provision a production Secure Boot trust root.

## 4. Full-stack source audit

The current tree was checked across boot, memory, interrupts, scheduler, syscalls, cells, IPC, storage, network services, initd, AYUI, File Manager, installer, CI, and the previous development log.

### Boot, memory, and CPU

The kernel entry validates BootInfo, checks the bounded direct-map window, creates the physical frame allocator, and reserves boot-owned ranges. The x86_64 UEFI path has OVMF evidence. BIOS/ISO evidence uses the current GRUB/Multiboot path; the repository's own BIOS stage1 is not yet a complete independent loader. Production Secure Boot remains fail-closed because production trust is not provisioned.

### Processes, syscalls, and cells

The x86_64 Ring 3 path has a bounded process setup with per-process address-space roots and a limited syscall ABI. The implemented cell syscall path includes selected RAMFS-backed operations; the separate generic SyscallContext deliberately returns NOT_IMPLEMENTED for known calls because it lacks authoritative caller and address-space context.

CellManager has real bounded runtime meaning: cell identity/type, lifecycle, capability sets, quotas, dependencies, versioned interfaces, health, restart policy, and bounded local channels. Its own module documentation is explicit that it binds to an existing ProcessManager process and does not itself create an address space or prove isolation.

### IPC and storage ownership

The kernel has bounded local service handshake/ring/request primitives, but the storage service has no authenticated request dispatcher consuming them. SupervisedStorageService is currently a boot-time owner object. OwnerToken is a plain in-service identifier, not a kernel-authenticated caller identity. The QEMU AWEFS tests consume the exclusive handle directly inside feature-gated kernel test code.

AWEFS has a persistent block-volume superblock, allocation bitmap, journal ordering, and replay. The verified QEMU test covers one crash boundary after the first journal flush. Host FaultyDisk tests cover selected later write/recovery flush failures, but those are not QEMU or physical power-loss tests.

The VFS source remains explicitly in-memory: inode/name/journal/checksum metadata is not persisted to BlockDevice, and its checksum API does not write file bytes. The File Manager still has five fixed entries and initializes awefs_mounted=true rather than querying a live mount.

### Networking, service management, desktop, and installer

- netd currently manages bounded interface/socket/firewall metadata; no NIC-backed Ethernet/IP packet path was verified.
- cellnetd provides authenticated/encrypted distributed-cell protocol state machines, but its own module documentation says it is transport-neutral and does not open sockets.
- initd's core-manager path advances service-table state; it is not yet a general process-spawning and supervising service runtime.
- AYUI has bounded compositor, software framebuffer, window, theme, notification, and input-event primitives. A real hardware display/input event source and a complete interactive desktop session were not verified.
- The File Manager's entries and mounted flag are fixed demo state, not filesystem enumeration.
- AOSIN GUI's VM mode spawns QEMU. Its DualBoot path invokes host boot-configuration commands without validating their results, and FullMigration only changes status text; the code then sets progress to 100%. Installer artifacts must not be presented as a safe end-user disk installer.

## 5. Primary product blocker

The most important blocker remains the missing trusted storage service boundary followed by persistent VFS integration. AWEOS can persist an allocated AWEFS block across QEMU restarts, but ordinary applications cannot yet create, list, read, rename, and delete durable files through an authenticated userspace service.

## 6. Next acceptance gate

### A. Extend QEMU crash coverage

- Add a test-only crash boundary after the second, data-write flush has completed; a fresh VM must replay the pending record and verify the exact committed payload.
- Add a recovery-clear-flush interruption test. The test must account for the fact that a host process kill can leave a device write either durable or pending; either state is acceptable only if a subsequent recovery mount converges to the complete committed payload and a clean journal.
- Keep host FaultyDisk results separate from QEMU evidence. Preserve GPT metadata and all bytes outside the AWEOS partition.

### B. Measure boot-stack high-water

Replace the old 64 KiB sentinel-only inference with a measured high-water scan or equivalent guarded-stack instrumentation. Report the maximum observed depth, keep the low guard intact, and run the heaviest storage/QEMU boot paths. Do not reduce the 128 KiB stack until the measured worst case plus a documented safety margin supports it.

### C. Build the real storaged boundary

- Derive caller identity from kernel-owned process/cell context; never accept a caller-supplied OwnerToken as authentication.
- Use a versioned request envelope, unforgeable and revocable capability, bounded queue and buffer sizes, per-cell quotas, strict partition-relative LBA checks, and typed failures.
- Keep the exclusive device handle inside the service; do not export it to untrusted callers.
- Run storaged as a supervised process with restart/failure behavior, not just a boot-time kernel object.
- Test unauthorized callers, revoked/stale capabilities, malformed requests, out-of-range I/O, read-only grants, missing flush support, queue exhaustion, service failure, and restart.

### D. Persist VFS and connect the File Manager

- Persist inode, directory, name, permissions, size, generation, allocation, and file data records on AWEFS.
- Make metadata/data updates atomic under the on-disk journal and fail closed on uncertain I/O.
- Add create/write/flush/reboot/remount/read/list/rename/unlink integration tests on the same QEMU GPT image.
- Replace fixed File Manager entries and the hard-coded mounted flag with real service-backed directory enumeration and explicit mount errors.

### E. Continue the complete OS

Only after the storage slice is real, continue with NIC-backed networking, hardware display/input and sessions, package lifecycle, safe disk installation, update/rollback, rescue/recovery, and physical-hardware validation. Keep local OS operation independent of AWENET.

## 7. Environment and claims

The container has Git 2.47.3 but no Cargo, rustc, rustfmt, or qemu-system-x86_64. A local git ls-remote attempt failed because github.com could not be resolved from the container. No local build, test, QEMU, or physical-hardware result is claimed. The reported build/test/boot evidence above comes from the exact-main GitHub Actions logs.

**Final status:** AWEOS has validated x86_64 QEMU/UEFI boot paths and QEMU AWEFS block-volume reboot persistence plus one journal-flush crash/replay boundary. It is not yet a complete, installable, secure, production-ready end-user operating system.
