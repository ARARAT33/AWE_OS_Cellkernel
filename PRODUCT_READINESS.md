## Run 94 — release-readiness checkpoint (2027-01-01)

Validated source head: `401fe9b3f01e08edeff71360b9ec2eac9da16648` on `main`. All seven workflow families pass. Exact-head logs report 866 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests. QEMU validates x86_64 direct/BIOS/ISO boot, OVMF fail-closed, serial shell, real VirtIO block I/O, AWEFS reboot/remount and three controlled crash boundaries. An ephemeral CI-only UEFI test trust root boots a signed image and rejects a tampered image; production trust remains empty/fail-closed.

**Release status: NOT PRODUCTION-READY.** The boot-owned process/cell registry is present, but process 1 is only Runnable and the kernel-core Cell is Starting; the supervisor context is not dispatched and no current process identity is published. No production storaged service consumer, StorageGateway instance or teardown-hook installer exists. Authenticated storage dispatch is still in-process, VFS metadata/file data are not durably integrated, and File Manager entries/mount state remain hard-coded. netd is not NIC-backed; cellnetd is transport-neutral; initd does not yet prove process-backed service supervision; AYUI has no verified hardware display/input path; AOSIN builds do not prove safe disk installation. Production Secure Boot trust, physical USB installation, physical power-loss behavior and physical-hardware compatibility remain unvalidated. The 128 KiB boot stack guard is intact, but the old 64 KiB sentinel is exceeded and high-water is unmeasured.

The initial Run 93 Running/Healthy statement was incorrect and is superseded by source/tests/QEMU evidence; see [Run 94 engineering report](docs/AI-DEVELOPMENT-LOG-2027-01-01-run94.md).

---

## Latest release-readiness checkpoint — Run 92 (2026-12-31)

Validated source head: `777d5bf1d459ee888258ed378741daf4e8124164` on `main`. All seven workflow families passed. The exact-head CI log reports 858 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests passing. QEMU/OVMF validates x86_64 kernel-direct, BIOS and ISO boot, serial shell, real VirtIO block I/O, AWEFS reboot persistence and three crash boundaries. A CI-only ephemeral UEFI test trust root successfully boots a signed KERNEL.EWI and rejects a tampered payload.

**Release status: NOT PRODUCTION-READY.** The production UEFI trust root remains empty and fails closed. No physical hardware or physical USB installation has been tested. The ProcessManager/CellManager runtime is not yet integrated into the boot-time userspace service lifecycle; the storage teardown hook and StorageGateway have no production installation/construction call sites; storaged is not a separate userspace process; cross-address-space authenticated IPC and trusted key provisioning are absent. VFS inode/directory/file data are not durably persisted through AWEFS, and File Manager still uses fixed entries and a hard-coded mounted flag. NIC-backed networking, hardware display/input, safe end-user installation/update/recovery and physical-hardware validation remain incomplete.

See [Run 92 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-31-run92.md).

---

## Latest release-readiness checkpoint — Run 90 (2026-12-30)

Validated source head: bd1b70775d3db6f77ca09960601d863270e622d4 on main. Six of seven workflow families passed; the Bootable Image Pipeline is still queued and is not counted as passed. Exact workflow links and results are in the [Run 90 report](docs/AI-DEVELOPMENT-LOG-2026-12-30-run90.md).

**Release status: NOT PRODUCTION-READY.** The kernel storage gateway now derives the caller from the acknowledged current ProcessManager context and a matching Running Cell, with capability checks and bounded revocable sessions. Exact-head CI passed 853 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests. QEMU VirtIO passed AWEFS block-volume reboot persistence and three crash boundaries.

This does not yet provide a separate userspace storaged process, cross-address-space authenticated IPC, trusted key provisioning, persistent VFS inode/directory/file metadata, real File Manager operations, NIC-backed networking, a hardware-backed desktop, safe end-user disk installation/update/recovery, production Secure Boot trust or physical-hardware validation. The boot-stack high-water remains unmeasured. See the [Run 90 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-30-run90.md).

---

## Latest release-readiness checkpoint — Run 85 (2026-12-28)

Validated source head: `04f5c526d4e8e94ea24711668ef0c7fd3cca0387` on `main`.

Six of seven workflow families completed successfully on this exact source head: [CI]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926508 ), [Quality Gate]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926448 ), [Cloud Security]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926491 ), [VirtIO Runtime]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926505 ), [Multi-Architecture]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926479 ), and [AOSIN Installers]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926460 ). The [Bootable Image Pipeline]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926410 ) was queued behind an earlier still-running image job at this checkpoint and is not counted as passed.

The exact-head workspace logs report 843 kernel tests and 155 product-core tests passing; formatting, workspace check, workspace Clippy, UEFI loader check/Clippy, Cloud Security and all four AOSIN installer jobs passed.

The exact-head QEMU VirtIO run passed AWEFS format/write/flush, same-disk reboot/remount/readback, journal-flush crash/replay, data-flush crash/replay, and interrupted journal-clear-flush recovery. The final clear-flush VM reported `replayed=0 cleared_invalid=0 block=18`: the journal-clear block write was visible to the next VM even though the flush was interrupted. The recovery path verified the exact replacement payload, synced the volume, and the host verified the journal was clean, the allocation bit remained set, the superblock CRC was valid, and bytes outside the AWEOS partition were unchanged. This is a controlled QEMU process-kill test, not a physical power cut.

The 128 KiB boot stack's 4 KiB low guard remains intact, but the legacy 64 KiB sentinel is exceeded; exact high-water is still unknown. Authenticated userspace storaged IPC, persistent VFS inode/directory/file metadata, real File Manager enumeration, production Secure Boot trust, NIC-backed networking, a hardware-backed desktop, safe end-user disk installation and physical-hardware validation remain incomplete.

Local validation was unavailable in this environment: Git 2.47.3 was present, but Cargo, rustc, rustfmt, QEMU, NASM and grub-mkrescue were not. All build/boot evidence above comes from the linked GitHub Actions runs.

Next gate: measure boot-stack high-water; then implement kernel-authenticated caller identity and a real storaged IPC/service path, persistent VFS metadata and file contents, and File Manager enumeration. Do not claim a full desktop OS or production readiness from block-volume tests.


## Latest exact-main readiness checkpoint — Run 83 (2026-12-27)

All seven workflow families passed on main head b3139fa463ac800a4b26a593b3da159c8aeb15fb. The [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079991) proves QEMU AWEFS block-volume reboot persistence and one journal-flush crash/replay boundary; the [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079928) proves the recorded x86_64 BIOS/ISO/OVMF and signed test-trust paths. CI logs report 843 kernel tests and 155 product-core tests passing.

**Release status remains NOT PRODUCTION-READY.** The block-volume test is not a persistent file system. Authenticated userspace storaged dispatch is absent; OwnerToken is not authenticated identity; VFS inode/directory/file metadata and file bytes are not persisted; File Manager still displays fixed entries; network services are not NIC-backed; cellnetd has no socket transport; initd is not yet a process-backed service supervisor; AYUI has no verified hardware display/input session; AOSIN builds do not prove safe disk installation; production Secure Boot trust is unprovisioned; no physical hardware was tested. The 128 KiB boot stack guard is intact but the former 64 KiB sentinel is exceeded and exact high-water remains unknown.

The current run made documentation-only changes because the local Rust/QEMU toolchain and clone path are unavailable. See [Run 83 report](docs/AI-DEVELOPMENT-LOG-2026-12-27-run83.md).

---

---

## Latest exact-main evidence checkpoint — Run 82 (2026-12-27)

Source head `b1be91903d3c6d241a14079d2606aed41598b0d0` passed CI, Quality, Cloud Security, VirtIO Runtime, Multi-Architecture and AOSIN Installer workflows. The Bootable Image Pipeline was still in progress at the checkpoint. Workspace tests include 843 kernel and 155 product-core tests; formatting, workspace compilation and Clippy passed.

The strongest new product evidence is a QEMU VirtIO AWEFS journal-flush crash/replay test. After the real device flush succeeds, the test guest stops; the host SIGKILLs QEMU; a fresh VM replays one journal record from the same GPT disk and verifies exact data. Host checks verify the journal header is cleared, allocation is retained and bytes outside the AWEOS partition are unchanged.

This remains a block-volume test, not production filesystem readiness. Product status remains **not production-ready**: authenticated userspace storaged IPC is absent; VFS file/directory metadata and file bytes are not persistently integrated; File Manager still has fixed entries; networking is not NIC-backed; AYUI is not a complete hardware-backed desktop; AOSIN builds do not prove safe disk installation; production UEFI trust is unprovisioned; and no physical hardware was tested. The 128 KiB boot stack guard is intact but the former 64 KiB boundary is exceeded.

See [Run 82 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-27-run82.md).

---

## Latest exact-main evidence checkpoint — Run 81 (2026-12-26)

Starting head: `8e61e5950681f001bbe9e95dd36cb9059194c02e` (Run 80's validated docs head; source head `0b14e8541fbd09fd1645d8d2cc0aeccf879eab6e` passed all seven workflow families).

Run 81 closes the host-side journal crash-coverage gap: `FaultyDisk` tests now include the third journal-clear flush crash (replay to the committed payload), a crash during recovery's replay data flush (old data survives, mount fails closed, next mount converges) and a crash during recovery's journal-clear flush (idempotent re-replay). Exact-head CI is pending; no pass is claimed. QEMU abrupt power-loss crash injection, the authenticated storaged dispatcher, persistent VFS file operations and File Manager integration remain open.

Product status remains **not production-ready**: File Manager still displays hard-coded entries, AOSIN GUI contains fixed scan counters and does not prove disk installation, networking is not NIC-backed, AYUI is not a complete hardware-backed desktop, production UEFI trust is unprovisioned, and no physical hardware was tested.

See [Run 81 report](docs/AI-DEVELOPMENT-LOG-2026-12-26-run81.md).

---

# AWE_OS Product Readiness

## Latest exact-main evidence checkpoint — 2026-12-25 (Run 78)

Baseline source head: `97dd990f3667302592dc7ddad3f01cbce73c7f67`. The prior Run 77 [VirtIO Runtime run](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51812122810) failed at second-VM AWEFS mount (`bitmap-corrupt`). Artifact inspection found invalid bitmap words containing VirtIO descriptor records; the test ELF places the DMA page adjacent to the 64 KiB boot stack, pointing to stack-scratch/DMA overlap.

Run 78 raises the boot stack to 128 KiB, adds a 4 KiB low-end canary and a former-64-KiB boundary sentinel, prevents QEMU storage-test entrypoint inlining, and requires canary evidence in the QEMU workflow. The fix is **pending exact-head CI**; no QEMU remount/readback pass is claimed yet. AWEFS reboot persistence remains a release blocker until the same GPT disk survives the second VM and exact payload verification.

No local Rust/QEMU toolchain or physical hardware was available in this run. The CI-only UEFI signing key remains ephemeral (`production_trust=0`); production trust provisioning, full native desktop, network services, end-user installation, update and recovery remain incomplete.


## Latest exact-main evidence checkpoint — 2026-12-24 (Run 76)

Validated source head: `b118a1540457095b6e784a85205ba68a2757d877`. All seven exact-head workflow families passed: [Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846432) (1,218/0 across 59 targets), [CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846403) (1,201/0 across 57), [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846446) (1,241/0 across 66), [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846480) (1,201/0 across 30), [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846345), [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846416), and [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846528).

The bootable pipeline passed x86_64 kernel/UEFI builds, OVMF entry, QEMU ISO, BIOS/ISO/UEFI, Ring 3/RAMFS/interactive shell and raw VirtIO smoke. The CI-only signed UEFI test reached ExitBootServices and kernel transfer and rejected a tampered KERNEL.EWI. Its ephemeral key has `production_trust=0`; production Secure Boot trust is not configured. Installer artifacts and multi-architecture images are build evidence, not disk-install or alternate-architecture runtime proof.

Run 76 repaired storage-owner boot exports, storaged tests, product-core integration tests, rustfmt and Clippy. This is build/test validation of the existing supervised owner, not completion of persistent storage.

**Storage remains a release blocker.** The image builder still creates an ESP-only GPT disk; the VirtIO Runtime test uses a raw unpartitioned disk and logs `GPT scan error=invalid-metadata` plus `supervised service skipped: no service handle`. AWEFS has not been mounted from a real QEMU GPT data partition, and format/write/flush/reboot/remount/read plus device-backed crash recovery remain unproven. The service object has no authenticated runtime dispatcher, and the VFS/file manager do not yet provide persistent file/directory/inode operations.

No physical hardware was tested. The local container lacks Cargo/Rust/rustfmt/QEMU; exact-head GitHub Actions supplied the evidence. AWE_OS remains an active development project, not a finished daily-driver OS.
---


**Project status:** Active development / long-term project #2  
**Readiness policy:** evidence-based; no percentage is treated as release certification.

## Latest exact-main CI checkpoint — 2026-12-22 (Run 71)

Final source-code head: `e30d435e92e57a4a24ec98af6bd37e58d49daffe`. All seven workflow families completed successfully: Quality Gate 1,195/0 across 59 targets; CI Pipeline 1,181/0 across 57; Cloud Security 1,218/0 across 66; VirtIO Runtime 1,181/0 across 30; Multi-Architecture image build passed; and AOSIN Installers passed all four Linux/Windows GUI/CLI jobs. The [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115264) also passed: direct kernel, BIOS, ISO, OVMF UEFI fail-closed, interactive shell, real VirtIO block read/write/flush/restore, exception injection, test-signed UEFI handoff through ExitBootServices and tampered-image rejection all completed. The signed test used an ephemeral key with `production_trust=0`; the normal boot path remains fail-closed because the production trust root is not configured. Exact runs and the storage CI repair are in [Run 71](docs/AI-DEVELOPMENT-LOG-2026-12-22-run71.md).

Run 71 repaired the Run 70 storage-handoff validation blockers: Rust formatting, the missing read-only device error, a mutable device handback test, the `no_std` test macro path and Clippy's sector-length checks. The exact source head passed the workspace build/tests, formatting and Clippy gates.

The VirtIO Runtime workflow proves the existing QEMU VirtIO device/driver path and sector contract. It does not prove a mounted AWEFS volume or filesystem reboot-persistence. The Bootable Image Pipeline's QEMU smoke suite passed, including the extended Ring 3/RAMFS/shell/VirtIO sequence. Multi-Architecture image success is not ARM64/RISC-V runtime proof; AOSIN installer artifacts are not proof of installing onto a real disk.

The product remains an active development project, not a finished daily-driver OS. `take_service_storage()` is not yet consumed by a running storaged process; `StorageDaemon` remains metadata/cache-oriented; AWEFS has no mounted VFS/inode/directory/file path through the real device; the file manager still uses fixed demo entries; initd does not generally execute service processes; networking lacks complete NIC-backed transport. No physical hardware was tested.

The local execution container has no Rust toolchain or QEMU; all stated validation is from exact-head GitHub Actions.

## Previous implementation update — 2026-12-19 (Run 66)

Final source-code head: `47c2a1d3b12cf4f204d589aa1aec1bd5485f31ad`; current documentation-only main head: `959d5801f131a3015344cc047a8de2a3bcfe1da9`. Six of seven workflow families passed: Quality Gate 1,177/0 across 59 targets; CI Pipeline 1,166/0 across 57; Cloud Security 1,200/0 across 66; VirtIO Runtime 1,166/0 across 30; Multi-Architecture Images passed its image artifact job; and AOSIN Installers passed all four Linux/Windows GUI/CLI jobs. The Bootable Image Pipeline for the source-code head was cancelled before any job ran; a docs-only follow-up main-head run is pending and is not counted as passed. Exact run links and details are in [Run 69](docs/AI-DEVELOPMENT-LOG-2026-12-21-run69.md).

Run 69 added fail-closed AWEFS behavior after uncertain durable I/O: bitmap state is rolled back in memory on failed allocation/free flushes, the mounted volume is poisoned until remount, journal-write I/O errors poison the volume, and recovery refuses journal targets not marked allocated by the validated bitmap. Three regression tests passed in the exact-head Quality Gate. This validates host-level AWEFS unit behavior and workspace CI, not a mounted QEMU filesystem.

The VirtIO Runtime QEMU job passed its existing device/driver contract and boot checks. It does not prove AWEFS format/write/reboot/remount/read persistence. The Bootable Image Pipeline remains pending. Multi-Architecture image build success is not ARM64/RISC-V runtime proof; AOSIN installer artifact success is not proof of installation onto a real disk.

The product remains an active development project, not a finished daily-driver OS. `storaged` is still metadata/cache-only; the boot-time VirtIO handle is consumed by the GPT scan rather than transferred to a long-lived storage service; AWEFS has no inode/directory/file semantics or mounted VFS integration; the file manager uses fixed entries; initd does not generally execute service processes; networking lacks complete NIC-backed transport; AYUI is not a complete interactive desktop. Production UEFI trust is unconfigured, and no physical hardware was tested.

The local execution container has no Rust toolchain or QEMU; all stated validation is from exact-head GitHub Actions. No local format/build/test/boot claim is made.

## Previous implementation update — 2026-12-19 (Run 66)

Run 66 added an on-disk AWEFS block-volume prototype: a versioned 72-byte superblock with non-overlapping CRC, persistent allocation bitmap, allocation enforcement, and versioned/CRC-protected journal headers. It also added crash-injection/remount tests. The exact-head CI findings and the newly discovered bitmap-array bounds issue mean none of these additions is yet validated as a working persistent filesystem.

## Previous CI checkpoint — 2026-12-18 (Run 63)

Run 62 main head `7225573a5ee11fe79943b430bf989d613f9b6e8a` had six failed push-triggered workflow families and one pass (AOSIN installers). The common formatting/workspace failure was an invalid non-Rust prefix in `kernel/src/storage/sector_block.rs`; the bare-metal boot builds additionally exposed unresolved runtime references and a missing sector-size import in `virtio_blk_real.rs`. Run 63 fixes those defects on main. Exact-head validation for the repair is pending; no new passing test count or boot claim is made until those workflows complete.

Run 62's GPT scan is read-only and consumes the runtime VirtIO handle. It does not mount a filesystem. Durable AWEFS, storaged-backed device ownership, journal replay, reboot persistence and crash recovery remain unimplemented/unverified.

## Previous evidence boundary — Run 60 (2026-12-17)

Validated source/code head: `9759eca9788c8e1d4f66c74cd910abefa59b779c`. Six workflow families have passed on this exact main source head: Quality Gate 1,146/0 across 59 test targets; CI Pipeline 1,135/0 across 57 targets; VirtIO Runtime 1,135/0 across 30 targets; Cloud Security, Multi-Architecture Images and AOSIN installers also passed. The [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736391) was still in progress at the time of this update, so the seven-family gate is not yet fully green on this head.

The previous boot evidence on main `82427f4032c0ebdb42786a19ca5301bd04f437af` separately demonstrated direct kernel, BIOS stage1, GRUB/Multiboot2 ISO, production OVMF fail-closed, interactive serial shell/RAMFS and a CI-only signed UEFI positive handoff/tamper-rejection path. The new Run 60 changes are confined to storage integrity semantics and tests; the current head's Bootable Image Pipeline remains the authoritative rerun.

The VirtIO Runtime workflow on `9759eca` passed a real QEMU `virtio-blk-pci` sector read, scratch-sector write, device flush, readback, restore and post-run raw-disk SHA-256 check. The driver is still a boot-time, single-queue, one-outstanding-request probe; this is not a mounted persistent filesystem.

**Storage truth boundary (Run 60):** `AweFs` is an in-memory metadata/checksum model. It does not write file contents or inode metadata to a `BlockDevice`. The old self-healing path could only change volatile checksum metadata and has been replaced by explicit integrity detection; mismatches fail closed because no independent durable recovery source exists. `RamBlockDevice::flush` only clears a test dirty flag, and the VFS/JournalTxn recovery methods are volatile policy state, not on-disk recovery. Persistent AWEFS, reboot persistence and power-loss recovery remain unchecked.

## Current readiness position

AWE_OS CellKernel is an **active development project**, not a finished daily-driver operating system. The repository contains substantial implementation foundations across boot, kernel execution, hardware contracts, storage, networking, userspace, native package admission, update/recovery, and CI.

The previous **90% implementation checkpoint** is retained as historical context. It must not be interpreted as 90% product completion or release certification. The current project uses executable runtime evidence and milestone gates as the authoritative readiness model.

## Implemented foundations

The current tree contains foundations for:

- AWE loader and versioned boot information contract.
- x86_64 paging and early identity mapping plus per-process CR3 activation for two fixed Ring 3 slots, with separate user mappings and W^X. A general dynamic address-space manager, page-table reclamation and SMP TLB shootdown are not complete.
- x86_64 CPUID MAXPHYADDR discovery and physical-root validation remain part of the bootstrap checks. The current Ring 3 path activates only its two bounded process roots; it does not provide SMP TLB shootdown or a general address-space lifecycle.
- Per-process x86_64 page-table roots for two fixed Ring 3 slots, backed by bounded static table storage and activated by the scheduler; not a general frame-backed process VM allocator.
- A single-core scheduler with Ring 3 threads, syscall entry/dispatch, per-slot capability authorization, limited spawn/wait and fault-reaping paths; not a general-purpose process manager or complete userspace ABI.
- PCI, ACPI, APIC/IOAPIC and VirtIO hardware contracts/execution primitives.
- GPT/VFS/RAMFS foundations and a direct VirtIO block read/write/flush/read-back/restore path; no persistent native filesystem or crash-recovery guarantee.
- IPv4/UDP/TCP transport and bounded socket foundations.
- Versioned userspace service and identity contracts.
- AWOSA runtime contracts and native `.asd` / `.awos` package admission/lifecycle foundations.
- A/B update and recovery state-machine foundations.
- Automated formatting, compilation, tests, Clippy and boot-related CI workflows.

## Validation gates

### Gate A — Boot

- [ ] Production-trusted UEFI image boots from the current `main` tree; the positive OVMF path currently uses only a CI test trust root.
- [x] Boot protocol validation is exercised in QEMU/OVMF runtime.
- [x] CellKernel reaches its deterministic early `RUNNING`/alive state in QEMU/OVMF.
- [x] x86_64 timer/interrupt execution and scheduler heartbeat are demonstrated in QEMU.

### Gate B — Kernel execution

- [x] Bounded per-process CR3/Ring 3 mappings and the kernel-page isolation fault are exercised in QEMU.
- [x] Bounded scheduler/process execution and spawn/wait are demonstrated in QEMU.
- [x] The limited syscall/capability path is exercised end-to-end in QEMU.
- [ ] General IPC behavior is exercised with bounded failure handling.

### Gate C — Hardware and I/O

- [x] VirtIO block execution is demonstrated in QEMU, including read/write/flush/readback/restore.
- [ ] Persistent storage and filesystem recovery are exercised.
- [ ] Network runtime path is exercised.
- [ ] Input/display paths are exercised where supported.

### Gate D — Userspace/native platform

- [ ] Init/service manager starts real services.
- [ ] AWOSA runtime loads a native component.
- [ ] `.asd` admission is exercised end-to-end.
- [ ] `.awos` admission/lifecycle is exercised end-to-end.
- [ ] Cryptographic signing/verification is integrated with trust roots.

### Gate E — Recovery and release

- [ ] A/B update and rollback are exercised in a runtime/recovery path.
- [ ] Crash/recovery behavior is validated.
- [ ] Fuzz/stress testing is established for critical parsers and boundaries.
- [ ] Reproducible release builds are demonstrated.
- [ ] Hardware compatibility matrix is maintained.
- [ ] No high/critical unresolved issue blocks release.

## Historical UEFI boot-chain progress (2026-12-14; superseded by current source boundary)

The source/code baseline for this checkpoint is `1f0b384192dbf08f3c1d10826916dd45c2a74b2a`. A documentation-only evidence reconciliation was committed to `main` as `11d205df34aeb5b94cc9ad7493f094947e3b5a74`; all seven push-triggered workflow families on that exact documentation commit completed successfully: CI Pipeline, Quality Gate, Bootable Image Pipeline, VirtIO Runtime, Multi-Architecture Images, Cloud Security Gate and AOSIN installers. The Quality Gate and UEFI loader jobs succeeded; the Bootable Image Pipeline's OVMF and GRUB/QEMU jobs succeeded. Exact run IDs and scope are recorded in `docs/AI-DEVELOPMENT-LOG-2026-12-14-run53.md`.

The current UEFI source validates firmware tables, captures and normalizes the initial memory map, discovers Simple File System volumes, loads a bounded `KERNEL.EWI` candidate and calls `secure_handoff()` when a trusted key is available. The retry-safe `ExitBootServices` transaction is implemented: it uses a static 64 KiB map buffer, allows at most eight retries, validates loader-owned ranges, reconstructs BootInfo from the final map, and calls the firmware service. However, the production trust arrays are empty and the image builder does not yet package `KERNEL.EWI`. The current OVMF gate therefore expects `KERNEL:FILE_NOT_FOUND` and `BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED`, and explicitly asserts that `EBS:DONE` is absent. It also expects `BOOTINFO:FINAL_MAP_DEFERRED`, because final BootInfo assembly occurs only after image verification.

Accordingly, the current OVMF result proves UEFI entry, allocator and initial memory-map discovery/normalization—not positive signed-image verification, final BootInfo assembly, successful ExitBootServices, or UEFI-to-kernel transfer. The ExitBootServices helper's unit tests are not firmware runtime evidence. The GRUB/Multiboot2 QEMU ISO separately reaches the kernel's `RUNNING`/alive marker; this does not prove UEFI handoff. No ELF `PT_LOAD` segment loader or kernel control transfer exists in the UEFI path yet. Gate A remains unchecked.

## Remaining long-term work

- Real DMA/IOMMU enforcement.
- Full NVMe/AHCI, xHCI/USB, HID, Ethernet/Wi-Fi/Bluetooth, audio and GPU runtime.
- Persistent native filesystem implementation and recovery tooling.
- Full network stack services such as ARP/IPv6/ICMP/DNS/DHCP/TLS/firewall/recovery.
- Userspace loader, device/filesystem/network managers and crash recovery.
- Complete AWOSA SDK, headers and bindings.
- Cryptographic trust integration.
- AYUI desktop and first-party applications.
- Optional Linux/Windows/Android compatibility layers.
- App Builder/SDK and native ecosystem tooling.
- ARM64/RISC-V64 production validation.
- Full security hardening and release certification.

## Definition of done

AWE_OS is fully product-ready only when the required boot, kernel, driver, storage, networking, userspace, security, recovery and release gates are implemented **and backed by reproducible runtime evidence**.

Documentation, architecture diagrams, static compilation, or percentage labels alone do not satisfy a readiness gate.

## Historical records

Dated progress/evidence documents under `docs/` are preserved for traceability. They describe their historical milestone and should not be read as a guarantee about the current `main` tree.

See `PROJECT_STATUS.md` for the current project-state source of truth.


## Per-process virtual-memory status (2026-11-16)

The repository now contains a bounded `AddressSpace` contract and a
four-level PML4 → PDPT → PD → PT builder for validated 4 KiB user mappings.
The builder rejects writable+executable leaves, preserves the kernel half of
the PML4, and is covered by host unit tests. The latest validated PR head
passed 564 tests across 57 test binaries and all nine substantive CI workflows.

Run 23 (2026-11-29) adds a fail-closed x86_64 CR3/TLB precondition contract. It requires the caller to provide the CPU's MAXPHYADDR and rejects PCID-enabled, no-flush and reserved-bit CR3 values. This is validation logic only: no CR3 write, TLB invalidation or process-root activation is wired into boot.

Run 27 (2026-12-02) corrects the CR3 contract's x86_64 physical-address-width floor from 12 to the architectural minimum of 32 bits (maximum remains 52 for the current four-level CR3 mask). Regression cases reject 31 and accept 32. This remains pure validation logic; no CR3 write, TLB invalidation, higher-half transition or process isolation is enabled. Code-head validation on `51be4eca2060673267165b427f723b95ba5a5012` reported 680 passed / 0 failed across 57 test binaries; the remaining multi-architecture image workflow was still running at the time of this update.

This is **not yet process memory isolation**. The current `TableMemory`
implementation is test-only; it is not wired to the physical frame allocator
or a production physical-to-virtual mapping. CR3 switching between process
roots, TLB invalidation/shootdown, page-table teardown/reference counting,
physical checked user-copy, Ring 3 entry, and QEMU user/kernel isolation tests
remain unimplemented. Keep the memory-isolation and userspace execution gates
unchecked until those runtime milestones are proven.


## Checked user-copy and live boot-owned frame reservation update (2026-11-21)

PR #78 merged the checked physical user-copy contract into `main`. It validates the complete user range before calling a page-bounded `PhysicalAccess` backend and rejects requests above 1 MiB. Its host tests cover page-boundary copies, validation-before-access, backend faults and per-page segmentation. This does not yet provide a live physical-access backend or Ring 3 isolation.

PR #79 (reservation-aware bitmap frame allocation) and PR #80 (boot-owned range derivation and all-or-nothing reservation) are merged into `main`.

PR #81 (`feat/live-boot-memory-reservations-2026-11-21`) connects the reservation helper to the monotonic `PhysicalFrameAllocator` used by `kernel_entry`. It adds a bounded reservation ledger, atomic batch preflight/commit, frame skipping for every page intersecting a boot-owned range, and a distinct fatal boot status on reservation failure. The x86_64 Multiboot/PVH image now exports `__kernel_start` and `__kernel_end`; the kernel binary copies those checked bounds into `BootInfo.kernel_base/kernel_size` before entering the kernel.

The exact PR #81 head `17b54cc64eb07bec95aa3922597c4f934808efc0` passed **15/15 GitHub check-runs**. This includes `cargo check --workspace --all-targets`, `cargo test --workspace`, formatting, Clippy, the UEFI loader build, the bootable ISO QEMU smoke test, the exception-injection self-test, the VirtIO runtime workflow, the multi-architecture image workflow, the Cloud Security/Release checks and all four AOSIN installer jobs. The new allocator/reservation regression tests passed. PR #81 remains a draft and is not merged.

The QEMU VirtIO workflow confirms that a VirtIO PCI device is exposed and that the kernel reaches RUNNING. It does **not** demonstrate block request/completion, read-after-write, flush or durable persistence.

This is still not full physical memory management. The live allocator is monotonic, is only probed once during kernel entry, and is not yet retained as a global allocator. The `PhysicalTablePool` implementation can allocate, zero, access and release owned physical table frames through a caller-supplied `DirectMapWindow`, but the boot path does not yet create that window or instantiate the pool. PR #81 does not add CR3 switching, TLB invalidation, Ring 3, QEMU user/kernel isolation or production process isolation.

Until those runtime milestones exist, keep per-process CR3 switching, TLB invalidation, Ring 3, QEMU user/kernel isolation and production process isolation unchecked.



## Superseding memory-path evidence (2026-11-23)

PR #84 is now merged into `main` at merge commit
`a1248b8974919a970f329d6a72ae5cefc228f749`. It adds a bounded
`TableArena` that implements the frame-pool source used by
`PhysicalTablePool`, including release/reuse and zero-before-reuse behavior.
A QEMU self-test build includes a boot-time probe over the bootstrap identity
mapping. PR #85 adds a contiguous unreserved-run preview and makes the QEMU
exception test require the probe's PASS marker plus foreign-frame rejection.
The QEMU exception-injection self-test passed on code head
`d4b65c1341129735516a05910c143e82b6fe0b48` with both assertions satisfied.
This is runtime evidence for the bounded self-test arena only, not for a
persistent production allocator or process address-space isolation.

This does not supersede the remaining isolation gates: the arena is reserved
only for the self-test probe, the allocator/pool is not retained as a
production global memory manager, no per-process CR3 switch or TLB
shootdown is active, Ring 3 remains deferred, and the checked user-copy
backend is not wired to a verified live user-memory mapping. The kernel still
uses a lower-half bootstrap identity map, so user mappings in the same PML4
region require a deliberate kernel higher-half mapping design before process
isolation can be activated.



## UEFI volume discovery update — 2026-12-15

The UEFI loader's multi-volume discovery now has explicit ownership handling: a file handle is accepted only after successful `Open()` with a non-null result; failed-call output pointers are not closed or dereferenced. Handle-count validation uses the standard `is_multiple_of` API. The helpers are in the `aweloader` library so their seven unit tests are actually included in `cargo test --workspace` (the UEFI binary has `test = false`).

Validated source commit `e4cd0e8` passed all seven workflow families. The Quality Gate reported 798 passed tests across 59 targets and zero failures. This is a loader-source and test-harness improvement only; it does not change the boot readiness gate. OVMF still stops at `KERNEL:FILE_NOT_FOUND` and `TRUST_ROOT_NOT_CONFIGURED`, with no `ExitBootServices` completion or kernel handoff. See [Run 55 report](docs/AI-DEVELOPMENT-LOG-2026-12-15-run55.md).



## Run 88 evidence update — 2026-12-29

Source head `0b20c82` passed workspace compilation, tests, formatting and Clippy. The storaged crate's 43 tests passed, including caller/session binding and zero-identity rejection. QEMU VirtIO passed GPT discovery, AWEFS write/flush/remount and journal/data/clear-flush crash recovery.

Readiness remains limited to kernel and emulator-tested block-storage capabilities. The dispatcher is not yet a kernel-authenticated IPC endpoint; VFS metadata and File Manager operations are not persistently backed. AOSIN installer builds are not installation evidence. No physical hardware or production Secure Boot trust root has been validated.

## Run 93 evidence update — 2026-12-31 (corrected by Run 94)

The boot-owned registry and shell snapshot were added. Current source and exact-head QEMU evidence show process 1 as Runnable and the kernel-core Cell as Starting; the supervisor context is not dispatched and no current process identity is published. The initial Running/Healthy statement was incorrect. Exact-head CI subsequently passed on `401fe9b3`; see [Run 94](docs/AI-DEVELOPMENT-LOG-2027-01-01-run94.md).

Readiness boundaries remain: no supervised userspace storaged, no authenticated cross-address-space IPC, no durable VFS, no real File Manager data, no NIC networking, no production Secure Boot, and no physical-hardware validation.
