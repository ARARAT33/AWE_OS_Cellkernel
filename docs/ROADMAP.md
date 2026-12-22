# AWEOS Engineering Roadmap

## Latest evidence and next storage gate — 2026-12-22 (Run 72)

Source-code head `1a07b49aae5b6e7173992696aa09b6895c73ba18` has all seven workflow families green: Quality Gate, CI Pipeline, VirtIO Runtime, Bootable Image Pipeline, Cloud Security, Multi-Architecture Images and AOSIN Installers. See [Run 72 evidence](AI-DEVELOPMENT-LOG-2026-12-22-run72.md).

The next storage slice must not write to the current “first GPT partition” selection. The scan chooses the first present GPT entry in entry-array order and the publisher can grant whole-disk bounds when no partitions exist. Before connecting AWEFS, define a stable AWEOS data type GUID, select only that type, remove whole-disk fallback, and test that an ESP/unknown partition remains untouched. The boot-published handle still has no runtime consumer; storaged remains metadata/cache-oriented.

Required sequence:
1. Add AWEOS type-GUID selection and fail-closed no-match behavior; test GPT entry-order permutations and ESP-only/no-partition media.
2. Bridge the exclusive partition handle to the kernel sector/block interface with typed permission-denied mapping.
3. Consume the handle in a supervised storaged owner; do not expose the current plain OwnerToken as caller authentication.
4. Test isolated AWEFS format/write/sync/reconstruct/remount/read with before/after partition sentinels.
5. Add QEMU persistence using the same GPT disk image across VM restarts, then journal crash-injection tests.
6. Add persistent inode/directory/file semantics before wiring the file manager to real storage.

AWEFS formatting remains explicit and destructive; boot must never auto-format. AWEFS mount recovery can write/flush journal records, so a recovery-capable mount requires WRITE and FLUSH. Physical-hardware, production Secure Boot, end-user disk install, general service execution, NIC-backed networking and full AYUI remain separate gates.

---


## Latest evidence update — 2026-12-21 (Run 69)

Final source-code head `47c2a1d3b12cf4f204d589aa1aec1bd5485f31ad` (current docs-only main head `959d5801f131a3015344cc047a8de2a3bcfe1da9`) has six of seven workflow families passed: Quality Gate 1,177/0 across 59 targets; CI Pipeline 1,166/0 across 57; Cloud Security 1,200/0 across 66; VirtIO Runtime 1,166/0 across 30; Multi-Architecture image build passed; and all four AOSIN Linux/Windows GUI/CLI build jobs passed. Bootable Image Pipeline run 50834105686 on the source-code head was cancelled before any job ran; the docs-only follow-up main-head run 50834898449 is pending and not counted as passed. See [Run 69 engineering report](AI-DEVELOPMENT-LOG-2026-12-21-run69.md).

Run 69 made AWEFS fail closed after uncertain durable I/O: allocation/free restore the in-memory bitmap on flush error and poison the volume; journal write I/O failures poison it; recovery refuses journal records whose target block is not allocated. Three new regression tests passed in the exact-head Quality Gate. This is host-level block-volume validation, not mounted filesystem persistence on QEMU.

Next storage sequence:
1. Complete the pending Bootable Image Pipeline on the final main head.
2. Replace the boot-time single-shot VirtIO/GPT scan handoff with an exclusive storaged-owned block-device handle; derive and enforce GPT partition-relative bounds.
3. Mount AWEFS through that service and test format → write → flush → VM reboot → remount → exact readback in QEMU.
4. Add device-backed crash/fault tests for bitmap and journal update boundaries; retain the host fault-injection tests as a separate layer.
5. Add persistent inode/directory/file semantics and connect VFS, shell and file manager to actual storage; remove the file manager's fixed demo entries only when real directory operations are available.

Do not interpret VirtIO QEMU boot as filesystem persistence, Multi-Architecture image build as ARM64/RISC-V runtime support, or installer artifact build as a tested end-user disk installation. Full OS work still includes process-backed service supervision, NIC-backed networking, native AYUI desktop/input, signed package lifecycle, disk installer, updates and recovery.

## Previous evidence update — Run 60 (2026-12-17)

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
