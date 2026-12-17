# AWEOS Engineering Roadmap

## Evidence update — 2026-12-17

Validated implementation/workflow head `bc3d361738b7267f549f5a85d0f01774094778be`: all seven workflow families passed. The extended QEMU smoke passes direct kernel, BIOS stage1, GRUB/Multiboot2 ISO, production OVMF fail-closed, interactive serial shell/RAMFS and VirtIO block read/write/flush/readback/restore. The signed UEFI test passes under OVMF with a CI-only ephemeral key: valid image verification, ELF64 plan, ExitBootServices, final BootInfo, five segment copies/BSS zeroing, compatibility transfer and kernel-alive marker; a tampered image is rejected before ExitBootServices. The test root reports `production_trust=0`; production trust remains unconfigured. Quality Gate passed 1,144/0 across 59 targets; CI Pipeline 1,133/0 across 57; VirtIO Runtime 1,133/0 across 30 test-result targets.

Immediate engineering priorities:
1. Turn the boot-time VirtIO probe into a general bounded block-device interface and register it with storage services.
2. Implement GPT partition discovery and a persistent AWEFS volume with superblock, durable journal/flush ordering, integrity checks and power-cut/crash-recovery tests.
3. Mount the persistent filesystem through the storage service and expose real file operations to the shell/file manager; prove data survives a QEMU reboot.
4. Expand the general process/service manager, NIC-backed networking, AWOSA, AYUI, packages, installer and recovery as integrated vertical slices.

## Phase 0 — foundation
- [x] `no_std` Rust kernel entry
- [x] versioned BootInfo ABI
- [x] architecture module boundaries
- [x] capability primitives
- [x] syscall ABI draft
- [x] memory-region primitives

## Phase 1 — bootable kernel
- [ ] reproducible BIOS image (QEMU boot passes; reproducibility gate remains open)
- [x] UEFI application loader (OVMF-tested)
- [x] ELF/AWE image loading (test-signed ELF64 KERNEL.EWI)
- [x] signed image verification (CI-only ephemeral trust root; production root empty)
- [x] x86 protected/long mode handoff (OVMF kernel-alive evidence)
- [x] x86_64 GDT/IDT (QEMU runtime evidence)
- [ ] AArch64 exception vectors
- [ ] ARM exception vectors
- [ ] RISC-V trap vectors

### Phase 1 evidence boundary (2026-12-14)

The x86_64 UEFI path now has positive OVMF evidence using a separate CI-only loader build with an ephemeral public key. The valid image passes signature verification and ELF64 planning, reaches `EBS:DONE`, builds final BootInfo, copies five PT_LOAD segments and zeroes BSS, then transfers to CellKernel; the kernel reaches `RUNNING`/alive. A tampered image is rejected before `ExitBootServices`. The production loader remains fail-closed because its trust arrays are empty; the test key is not a production root. The GRUB/Multiboot2 ISO and BIOS stage1 are separately tested by the extended QEMU smoke. No physical UEFI hardware is claimed.

## Phase 2 — memory and CPU
- [ ] physical frame allocator
- [ ] x86_64 4-level/5-level paging
- [ ] ARM MMU/page tables
- [ ] RISC-V Sv32/Sv39/Sv48 support
- [ ] kernel heap
- [ ] timers
- [ ] APIC/GIC/CLINT or platform timer
- [ ] SMP bring-up
- [ ] context switching
- [ ] preemptive scheduler

## Phase 3 — kernel services
- [ ] process/thread objects
- [ ] syscall dispatcher
- [ ] capability table
- [ ] IPC channels
- [ ] shared-memory transport
- [ ] VFS/AWEFS
- [ ] init/service manager
- [ ] logging and crash diagnostics

## Phase 4 — hardware
- [ ] PCI/PCIe
- [ ] USB
- [ ] NVMe
- [ ] AHCI/SATA
- [ ] eMMC/SD
- [ ] HID
- [ ] Ethernet
- [ ] Wi-Fi controller framework
- [ ] framebuffer
- [ ] GPU abstraction
- [ ] audio

## Phase 5 — applications
- [ ] AWOSA executable/package format
- [ ] native SDK
- [ ] terminal
- [ ] shell
- [ ] file manager
- [ ] display server/compositor
- [ ] AYUI
- [ ] package manager

## Phase 6 — compatibility
- [ ] POSIX/Linux syscall compatibility
- [ ] Linux ELF runtime
- [ ] Windows API/runtime compatibility
- [ ] Android runtime/ABI compatibility

Compatibility is implemented progressively and tested per API family. “Supports all applications/drivers” is not considered complete until representative software and hardware test matrices pass.



## Phase 1 evidence note — 2026-12-15

UEFI volume discovery now scans the available Simple File System handles with explicit file-handle ownership rules, and its seven pure contract tests run in the workspace test harness. This does not complete the boot milestone: the current OVMF path still finds no `KERNEL.EWI`, has no production trust root, and does not reach `ExitBootServices` or the kernel entry point.
