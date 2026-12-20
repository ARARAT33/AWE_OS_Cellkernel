# AWEOS Engineering Roadmap

## Latest evidence update — 2026-12-20 (Run 67)

Run 66's source head `54b68d3beab90ea8acb1b309b0a20b750396d719` added an on-disk AWEFS block-volume prototype, but exact-head CI is not green. CI Pipeline test compilation fails on six `unwrap_err()` assertions whose success type does not implement `Debug`; Quality Gate, VirtIO Runtime and Cloud Security fail rustfmt; the Bootable Image Pipeline's exception-injection job fails Clippy on two `chunks_exact` calls. The separate image job did pass BIOS/GRUB ISO, extended QEMU, OVMF entry and CI-only signed UEFI smoke. Multi-Architecture Images and AOSIN installer build/package workflows passed, but neither proves alternate-architecture runtime or disk installation. See [Run 67 report](AI-DEVELOPMENT-LOG-2026-12-20-run67.md).

Run 67's source audit found a further bounds defect: one 4096-byte bitmap block contains 512 64-bit words, while the in-memory bitmap is fixed at 64 words. `load_bitmap()` and `sync_bitmap()` currently index beyond that array for zero-padded words. Fix this before treating the AWEFS code as operational.

Next storage sequence:
1. Make bitmap load bounds-safe: reject nonzero words beyond the supported 4096 data-block capacity and skip zero padding.
2. Make bitmap writes zero-fill disk words not represented in memory.
3. Replace the six test-only `unwrap_err()` calls, apply rustfmt and resolve both Clippy findings.
4. Add regression tests for padding, allocation, free, remount and invalid high bits; pass exact-head workspace tests and Clippy.
5. Integrate a single-owner persistent block handle with storaged and the validated GPT partition path.
6. Prove QEMU format → allocate/write → flush → reboot → remount → read. Do not call this a complete filesystem until file/directory/inode semantics and file-manager integration exist.

## Previous evidence update — Run 60 (2026-12-17)## Previous evidence update — Run 60 (2026-12-17)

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



## Phase 1 evidence note — 2026-12-17 (supersedes the 2026-12-15 note)

The latest prior successful boot evidence on main `82427f4032c0ebdb42786a19ca5301bd04f437af` includes the CI-only signed OVMF path: valid `KERNEL.EWI` verification, ELF64 planning, `ExitBootServices`, final BootInfo, five PT_LOAD copies/BSS zeroing, kernel transfer and a tampered-image rejection before `ExitBootServices`. The production UEFI image remains fail-closed because the production trust arrays are empty; the ephemeral CI test key is not a production trust root. No physical UEFI hardware is claimed.

Run 60's source head `9759eca9788c8e1d4f66c74cd910abefa59b779c` has passed six workflow families. Its Bootable Image Pipeline rerun was still in progress at the time of this note; keep that exact-head gate pending until it completes.


## Phase 3 storage evidence — 2026-12-17 (Run 60)

The current `AweFs` implementation is an in-memory metadata/checksum model only. It does not persist file bytes, inode metadata or journal records to a block device. `JournalTxn` and `Vfs::recovery_action` are volatile policy/state helpers; they do not replay or roll back media. The old `detect_and_self_heal` path has been deprecated and now fails closed on a mismatch because no independent recovery source exists.

The VirtIO Runtime QEMU gate proves a bounded raw-sector read/write/flush/readback/restore path, including an unchanged raw-disk SHA-256 after restoration. It is not evidence of filesystem persistence or reboot recovery.

Next storage milestones:
1. Extract a reusable bounded block-device API from the current boot-time VirtIO probe and test a 512-byte-sector to 4096-byte-block adapter with safe read-modify-write and flush ordering.
2. Implement an on-disk AWEFS superblock, versioned metadata, allocation map and mount/format validation on the real block-device path.
3. Add a durable journal whose commit ordering is tied to successful device flushes; test crash points, remount, fsck and QEMU reboot persistence.
4. Connect the mounted volume through `storaged` and replace the file manager's static entries with real directory/file operations.
