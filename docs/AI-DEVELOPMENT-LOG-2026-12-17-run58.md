# AWEOS CellKernel — Run 58 Engineering Report

**Date:** 2026-12-17  
**Exact validated source head:** 8c6cfab18b5fa2570db56bd05081f76e77e06862  
**Repository:** ARARAT33/AWE_OS_Cellkernel  
**Development line:** main only

## Starting state and audit

The starting main head was 0589570852ccc96824331303440dc6cf9b6589ac. The repository had moved well beyond the previous Run 57 checkpoint. The current source tree contained new Ring 3 execution, syscall, RAMFS, serial shell, direct VirtIO block I/O, GPT validation and UEFI ELF handoff work. Earlier status documents still claimed that Ring 3, per-process CR3 switching and ELF loading did not exist; those statements were no longer current and have been superseded.

## Source changes made in this run

- Fixed the kernel-bin host-test build boundary: the bare-metal VirtIO probe call is gated on x86_64 plus target_os=none, while bootstrap constants remain available to assembly expansion.
- Replaced unit errors in the UEFI physical-memory copy interface with a typed PhysicalMemoryError::AccessFailed; updated the UEFI identity-mapped backend and test memory sink.
- Added the missing InvalidMmioLeaf arm to the live table-arena validation diagnostic mapping.
- Documented DMA, queue, device-state and exclusive-ownership safety requirements for VirtIO block requests; wrapped the unsafe request call in an explicit, justified unsafe block.
- Corrected a borrowed/owned KernelMapping validation mismatch.
- Resolved Clippy findings in PCI/VirtIO fixtures and production-adjacent code: late-bound lifetime turbofish, needless borrow, unnecessary mutability, operator precedence, compile-time invariants and narrowly scoped test-fixture argument-count allowances.
- Corrected rustfmt differences and host-test import/target configuration issues.

These were validation and safety-integration changes. They did not turn the existing prototypes into a complete OS.

## Exact-head validation

All evidence below is tied to 8c6cfab18b5fa2570db56bd05081f76e77e06862.

| Workflow | Run | Result |
|---|---:|---|
| AWEOS CI Pipeline | [50095968121](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50095968121) | Passed |
| AWEOS Quality Gate | [50095968137](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50095968137) | Passed |
| Bootable Image Pipeline | [50095968181](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50095968181) | Passed |
| Cloud Security Gate | [50095968336](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50095968336) | Passed |
| Multi-Architecture Images | [50095968116](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50095968116) | Passed |
| AOSIN cross-platform installers | [50095968128](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50095968128) | Passed |
| VirtIO Runtime | [50095968170](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50095968170) | In progress at QEMU-tool installation; not counted as passed |

Quality Gate executed 1,144 passing tests across 59 test targets, with zero failures. Workspace formatting, workspace check, workspace tests and workspace Clippy all passed. The UEFI loader job passed. The boot pipeline's exception-injection self-test passed.

### What QEMU/OVMF actually proved

- The GRUB/Multiboot2 ISO boot reached AWEOS: kernel is alive.
- The OVMF job validated UEFI entry, allocator and initial memory-map handling, then passed its expected fail-closed check because the production trust root and signed kernel image are not provisioned. The gate intentionally requires that EBS:DONE is absent on this negative path.
- The positive signed UEFI test harness exists at scripts/qemu-uefi-test-boot.sh, but the current Bootable Image workflow does not invoke it.
- The broader scripts/qemu-boot-smoke.sh contains Ring 3, shell, RAMFS and VirtIO read/write/flush/read-back/restore assertions, but the current CI workflows do not invoke it. The current VirtIO workflow checks QEMU device exposure and kernel RUNNING, not the full block-I/O smoke path.

## Current implementation boundary

- **Ring 3:** two fixed process slots have separate CR3 roots, user mappings and kernel syscall stacks. The scheduler can switch between the bootstrap and Ring 3 roots. This is not a general process manager, dynamic process allocator, SMP scheduler or complete virtual-memory subsystem.
- **Syscalls/security:** a bounded syscall entry/dispatcher and per-slot capability authorization exist. The supported syscall set and embedded process images are limited; this is not a stable, complete general-purpose userspace ABI.
- **RAMFS/shell:** the kernel has an embedded read-only base and a bounded writable volatile /tmp overlay, plus a serial shell. This is not persistent storage or a graphical desktop.
- **VirtIO/GPT:** the direct VirtIO block path contains a real request/completion/read/write/flush/read-back/restore sequence; it is not yet integrated as the persistent backing device for the VFS. GPT validation is present, but no production filesystem, journaling, crash recovery or encryption is complete.
- **UEFI:** source now contains signed KERNEL.EWI verification, ELF64 PT_LOAD planning, physical segment copy and BSS zeroing, ExitBootServices handling and x86 compatibility transfer. The production trust root remains unconfigured, and the positive test harness is not yet part of CI.
- **Networking, AWOSA, AYUI, installer:** no proven NIC-backed network stack or multi-node CellNet runtime; no complete service supervisor/package runtime; no complete native desktop; AOSIN build success is not proof of installing AWEOS to a physical disk.
- **Hardware:** no physical-hardware testing. ARM64/RISC-V image or architecture work is not evidence of runtime support.

## Next engineering objective

1. Add scripts/qemu-uefi-test-boot.sh to the Bootable Image workflow. Require a test-only trust root, positive signed image verification, ExitBootServices, segment copy and kernel transfer; also require tampered-image rejection before ExitBootServices.
2. Add scripts/qemu-boot-smoke.sh to the VirtIO Runtime workflow so Ring 3, syscalls, RAMFS, shell and real QEMU block read/write/flush/read-back/restore are actually exercised in CI.
3. Connect the verified VirtIO block path to a bounded block-device interface used by storage services; then implement a persistent filesystem with crash-consistency tests.
4. Continue with general process/address-space management, user-space service supervision, NIC-backed networking, AYUI, package installation, disk installer and recovery.

## Git safety

All changes were made on main. No branch was created or checked out, no pull request was opened, no force-push or history rewrite was used, and no existing ref was deleted.