# AWEOS Engineering Roadmap

## Phase 0 — foundation
- [x] `no_std` Rust kernel entry
- [x] versioned BootInfo ABI
- [x] architecture module boundaries
- [x] capability primitives
- [x] syscall ABI draft
- [x] memory-region primitives

## Phase 1 — bootable kernel
- [ ] reproducible BIOS image
- [ ] UEFI application loader
- [ ] ELF/AWE image loading
- [ ] signed image verification
- [ ] x86 protected/long mode handoff
- [ ] x86_64 GDT/IDT
- [ ] AArch64 exception vectors
- [ ] ARM exception vectors
- [ ] RISC-V trap vectors

### Phase 1 evidence boundary (2026-12-14)

The x86_64 UEFI entry, bounded firmware file loader, signed-image verifier call path and retry-safe ExitBootServices transaction now exist in source. OVMF currently validates only entry, allocator and initial memory-map handling, then stops because the ESP contains no `KERNEL.EWI` and the production trust store is empty. The workflow explicitly asserts that ExitBootServices has not succeeded. Do not mark the UEFI boot milestone complete until a CI-only test-signed image reaches `EBS:DONE` under OVMF and a separate, reviewed ELF loader transfers control to CellKernel. The existing GRUB/Multiboot2 QEMU smoke is separate evidence.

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

## Phase 1 evidence note — 2026-12-16

The UEFI entry now calls plan_verified_kernel() after secure_handoff() succeeds. Three host integration tests cover a correctly signed ELF payload, a signed malformed ELF and a signed-manifest/ELF-entry mismatch. The planner validates the ELF64 ET_EXEC/PT_LOAD layout only; it does not copy segments, create page tables, build a stack or transfer control. OVMF still stops before this path because KERNEL.EWI is absent and the production trust root is empty. Keep the UEFI loader and ELF/AWE loading roadmap items unchecked until a CI-only signed image reaches positive verification and ExitBootServices under OVMF, followed by a separately validated segment loader and kernel entry transfer.
