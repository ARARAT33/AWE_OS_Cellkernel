# AWE_OS Product Readiness

**Project status:** Active development / long-term project #2  
**Readiness policy:** evidence-based; no percentage is treated as release certification.

## Latest exact-main CI checkpoint — 2026-12-20 (Run 67)

Source baseline: `54b68d3beab90ea8acb1b309b0a20b750396d719` (Run 66). The seven push-triggered workflow families produced five overall failures and two passes. CI Pipeline failed test compilation on six E0277 `unwrap_err()` assertions; Quality Gate, VirtIO Runtime and Cloud Security failed rustfmt; Bootable Image Pipeline failed its exception-injection Clippy job. Multi-Architecture Images and AOSIN installer build/package jobs passed. The Bootable Image Pipeline's separate image job passed BIOS/GRUB ISO, extended QEMU, OVMF entry and CI-only signed UEFI handoff/tamper-rejection smoke tests. That is not production Secure Boot evidence: the production trust root remains unconfigured. No workspace test totals are available because test compilation did not complete.

The Run 67 source audit identified an additional AWEFS bounds defect. The in-memory allocation bitmap has 64 `u64` words, but each on-disk bitmap block contains 512 words. The current load and sync loops index the in-memory array for all 512 entries; zero padding beyond the supported capacity is not skipped/zero-filled safely. Mount/allocation can therefore panic before the AWEFS tests can establish persistence. This is a source-level finding, not an observed runtime test result.

Persistent-storage readiness remains unchecked. Run 66 added a versioned block-volume superblock, bitmap persistence, journal header integrity and crash-injection tests in source, but those tests did not compile on the exact main head. AWEFS is not connected to storaged or boot-time GPT discovery, does not yet expose file/directory/inode semantics, and has no QEMU reboot/remount/read proof. The image/boot smoke does not establish filesystem durability or a user-installable OS.

A source-level full-stack check also found that storaged is still metadata/cache-only, initd does not execute service processes, netd/cellnetd do not have live NIC/socket transport, AYUI is at framebuffer/compositor primitive level, and the file manager uses static entries rather than a mounted VFS. The generic syscall context fails closed for known calls; only a separate bounded CPL3 path has selected QEMU evidence. These are end-user integration gaps, not merely documentation gaps.

The execution environment had no `cargo`, `rustc`, `rustfmt` or QEMU, so no local format/build/test/boot result is claimed. See [Run 67 report](docs/AI-DEVELOPMENT-LOG-2026-12-20-run67.md) for exact workflow IDs and failure details.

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

