# AWE_OS CellKernel — Project Status

**Project track:** AWE development project #2  
**Status:** Active development / preserved for continued work  
**Date:** 2026-12-15  
**Primary branch:** `main`  
**Preserved snapshot:** `archive/pre-restructure-2026-08-27`

## Purpose

This repository is a long-term development workspace for AWE_OS and its CellKernel foundation. It is intentionally kept as a living project rather than presented as a finished operating system.

The repository should remain buildable, testable, and easy to resume after periods of inactivity. New work should extend the existing architecture instead of replacing the project with an unrelated prototype.

## Current direction

The immediate focus is **engineering the bootable and testable AWE_OS core**, with emphasis on:

1. x86_64 boot and deterministic kernel entry
2. memory, paging, interrupts and CPU execution
3. processes, scheduling, syscalls, IPC and capabilities
4. hardware/service boundaries and VirtIO/QEMU execution
5. storage and networking runtime integration
6. AWOSA native runtime and package trust
7. AYUI and first-party userspace
8. recovery, validation and release evidence

## Latest verified checkpoint (2026-12-16)

- Exact code head validated: d478ef9354929ee96240d31f388ad02d0d93f29b. The recursive tree contains 513 paths and the Rust workspace has 30 members.
- All seven push-triggered workflow families passed on that exact code head: CI Pipeline (49832202967), Quality Gate (49832202872), Bootable Image Pipeline (49832202816), VirtIO Runtime (49832202912), Multi-Architecture Images (49832202845), Cloud Security Gate (49832202910), and AOSIN installers (49832202914). The workspace test logs include 122 aweloader tests and 503 kernel tests, all passing. Formatting, workspace check/tests/Clippy and the x86_64 UEFI target check/Clippy passed.
- The x86_64 UEFI entry now invokes plan_verified_kernel only after secure_handoff returns a VerifiedImage. The planner accepts only x86_64, reads the exact verified payload, validates the ELF64 ET_EXEC/PT_LOAD plan and requires the ELF entry to match the signed manifest. Three integration tests cover a valid signed ELF, a signed malformed ELF and a manifest/ELF entry mismatch. This is planning only: no segment copy, page-table mapping, stack setup or control transfer is implemented.
- OVMF passed the current fail-closed smoke: UEFI entry, allocator and memory-map markers passed (114 descriptors; normalized usable bytes 487,288,832). The ESP has no KERNEL.EWI and the production trust arrays are empty, so the loader reports KERNEL:FILE_NOT_FOUND and BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED. BOOTINFO:FINAL_MAP_DEFERRED is present and EBS:DONE is absent. The new ELF planner is therefore not reached by this OVMF run.
- The separate GRUB/Multiboot2 QEMU ISO reached the kernel-alive marker. VirtIO QEMU exposed a block device and booted the kernel, but did not prove block reads/writes, flush or durable filesystem persistence. Linux/Windows GUI/CLI AOSIN installer artifacts built; no actual disk-install workflow was exercised. The multi-architecture image workflow passing is build evidence, not ARM64/RISC-V runtime support.
- Source audit still finds major end-user OS blockers: every known syscall returns ERR_NOT_IMPLEMENTED; address-space support remains metadata/validation rather than live user isolation; storaged explicitly lacks device I/O and durable writes; netd has bounded interface/socket/firewall state but no NIC packet datapath, while cellnetd is transport-neutral; AYUI/app samples are not wired to real display/input/storage/process execution.
- Existing open PRs #55 and #64 remain untouched. All writes in this run were fast-forward commits to main only; no other branch was checked out or pushed, no PR was created, and no force push or ref deletion occurred. No local repository/toolchain was available; validation used exact-head GitHub Actions.

## Historical implementation evidence (updated 2026-12-03; retained for traceability)

- Run 28 candidate (2026-12-03): reconciles the live CPUID discovery/QEMU probe from PR #94 with the 32..=52 MAXPHYADDR floor from PR #96. The detected physical width is passed into the shared CR3 root validator; the QEMU self-test requires a sample-root validation marker and a 52/48 physical/linear regression test. Initial combined head `380a9780533c9679bc45af511dbbe7ce30fab3bc` passed 15/15 checks. The follow-up avoids querying CPUID leaf `0x80000008` unless the extended maximum leaf advertises it; exact code head `b6d408a74c3541d916920034262a5d419d68e783` passed 16/16 checks and 689/0 tests across 57 Rust test binaries, including the QEMU root-check marker. This remains read-only validation: no CR3/CR4/TLB operation, higher-half activation or process isolation.

- Run 27 (2026-12-02): tightened `kernel/src/arch/x86_64/cr3_contract.rs` so the supplied x86_64 MAXPHYADDR must be in the architectural `32..=52` range. The previous lower bound of 12 bits was inconsistent with the x86_64 architectural minimum and with the CPUID discovery parser already developed on PRs #93/#94. Added regression coverage for rejecting 31 and accepting 32. This is a validation-contract correction only; it does not activate CR3, alter CR4, invalidate TLBs, or enable Ring 3. On code head `51be4eca2060673267165b427f723b95ba5a5012`, workspace CI reported 680 passed / 0 failed across 57 test binaries; formatting, Clippy, Quality Gate, CI Pipeline, Cloud Security, bootable-image QEMU, VirtIO QEMU, CI diagnostics and installer workflows passed. The multi-architecture image workflow was still running at the time of this update.

- Run 23 (2026-11-29): addressed both P2 CR3/TLB review findings on PR #92. Root validation now requires CPU MAXPHYADDR from CPUID `0x80000008`, EAX[7:0]; the activation gate rejects PCIDE, no-flush and reserved CR3 encodings. Exact code head `8a940112f3d49266217e6b42c729a6db5d9a292f` passed 16/16 GitHub checks: 493 kernel tests, 4 kernel-bin tests, Clippy/format/workspace checks, UEFI loader, QEMU ISO smoke boot, exception-injection self-test, VirtIO PCI enumeration/RUNNING, multi-architecture images, Cloud Security/Release and all four installers. Both review threads are resolved; PR #92 remains open and unmerged. The readiness document now explicitly distinguishes the precondition contract from an actual CR3 switch. No CR3 write, CR4 mutation, TLB invalidation, Ring 3 or process isolation is enabled.

- Run 22 (2026-11-28): revived the orphaned `kernel/src/arch/x86_64/cr3_contract.rs` CR3/TLB activation contract onto merged `main` through PR #92 (fail-closed activation gate, physical root validation, no-op and identity-image switch rejection, GLOBAL/PGE invalidation obligation, 7 initial unit tests). The exact initial PR head `aa1333384ea788a062ec69bd2e51fb9923977cd4` passed all 10 observed workflow runs (9 substantive workflow families plus rustfmt). Review still identified two P2 gaps—CPU-specific MAXPHYADDR and PCID/no-flush semantics—which Run 23 addresses. No CR3 write, TLB invalidation, Ring 3 or boot-path change was made.

- Run 19 (2026-11-25): added `kernel/src/memory/boot_direct_map.rs`, a no-allocation boot gate that fails closed with the new `KernelBootStatus::DirectMapWindowExceeded` when any `MEMORY_REGION_USABLE` range of the boot memory map exceeds the 64 TiB bounded direct-map window; `kernel_entry` now runs the gate before any allocator or page-table state exists. The `kernel-selftest` boot path gained `boot_kernel_root_probe`, which builds a real supervisor-only kernel-half root through the merged `KernelPageTableBuilder` over `TableArena => PhysicalTablePool` and validates it by readback, never publishing it (no CR3, no TLB, no Ring 3).

- PR #89 (`feat/boot-direct-map-gate-2026-11-25`) remains open against `main`. After correcting the boot-map Clippy regression, code review found that the QEMU integration test asserted the table-pool probe but not the new kernel-half root probe. Commit `07fa2425fc3c5e219bcab37a965681a61f56dcc4` adds a fail-closed assertion requiring `AWEOS: [cell:kernmap] probe result: PASS`; a skipped or failed probe now fails the QEMU self-test. Exact code head `07fa2425fc3c5e219bcab37a965681a61f56dcc4` passed all 9 PR workflow families: Quality Gate, CI Pipeline, Clippy, CI Diagnostics, Bootable Image Pipeline (ISO smoke boot and exception-injection QEMU self-test), VirtIO Runtime, Multi-Architecture Images, Cloud Security/Release Contract, and AOSIN installers. The kernel crate reported 469/469 tests and kernel-bin 4/4. This proves only the unpublished kernel-half root's construction/readback/cleanup path; no CR3 activation, TLB switch, production direct-map installation, or Ring 3 is claimed.

- Run 17 (2026-11-24): added `kernel/src/memory/kernel_page_table_build.rs`, a supervisor-only kernel-half page-table builder over the validated `kernel_map` region contract (kernel-half-only installs, no USER bits, planned-region bounds, W^X), plus direct-map window fit validation. Host tests only; nothing is activated at boot, and no CR3 switch, TLB invalidation, or Ring 3 change is claimed.

- PR #78 (checked physical user-copy contract), PRs #79-#81 (reservation-aware frame allocation and boot-owned range reservation), and PR #84 (reserved `TableArena` backing a real `PhysicalTablePool`) are merged into `main`.
- PR #86 merge commit: `bd47eca67259945c044454dfe31b09212e8a90b5` (the current `main` history also includes the Run 16 status/log documentation commits).
- PR #85 (Run 14) was merged after its head `c1dc74ea4fea706d11fefc71773233adcea03a63` passed **16/16 GitHub check-runs**; PR #84 exact head `4f189c916b491a199ab0edef48d478c3ddbe6df4` also passed **16/16 check-runs** before that. The main-head workspace CI, Quality Gate, Bootable Image Pipeline, VirtIO Runtime, Cloud Security Gate, Multi-Architecture Images, AOSIN installers and scheduled branch-integration audit also completed successfully on 2026-11-22/23.
- The live `PhysicalFrameAllocator` reserves boot-owned ranges before its first allocation. The `kernel-selftest` x86_64 boot path can reserve a 16-frame table arena below the proven 1 GiB bootstrap identity map and exercise a real `PhysicalTablePool` over those pages: allocation, zeroing, table read/write, release, foreign-frame rejection and reuse/rezeroing. PR #85 also adds a non-allocating contiguous-run preview that skips reserved ranges, so the probe does not mistake the first boot-owned page for a usable arena start.
- Runtime evidence added in PR #85: the QEMU exception-injection self-test passed on code head `d4b65c1341129735516a05910c143e82b6fe0b48` with assertions for both `[cell:tables] probe result: PASS` and `foreign-rejected=1`. This validates the bounded self-test arena path only. The latest formatter follow-up `0ea2fbb` is formatting-only; the full CI suite must still pass on the latest PR head before merge.
- PR #86 merged into `main` at `bd47eca67259945c044454dfe31b09212e8a90b5` from exact PR head `32387a44460cab52215d5981a6fd0cd94d178a18` after **9/9 workflow families passed**. `kernel/src/memory/kernel_map.rs` now defines the bounded 64 TiB direct-map window, kernel text, heap and per-CPU virtual regions, canonical-address checks, half-open region lookup, a const pairwise validator, and a compile-time assertion over the shipped layout. It has 14 host tests.
- Run 16 resolved the initial `Option<VirtualAddress>` assertion trait-bound errors, removed a redundant `FrameReserver` test import, hardened `is_kernel_half()` against noncanonical addresses, and added real overlap, unordered, noncanonical, overflow and region-boundary regression tests. A Clippy `identity_op` finding in the overflow-test fixture was fixed without changing production logic.
- Exact-head CI evidence on `32387a44460cab52215d5981a6fd0cd94d178a18`: Quality Gate, CI Pipeline, Clippy, CI Diagnostics, Bootable Image Pipeline, VirtIO Runtime, Multi-Architecture Images, Cloud Security and AOSIN Cross-Platform Installers all concluded success. Diagnostics reported 443 `aweos-kernel` tests and 4 `kernel-bin` tests passing; workspace formatting/checks, QEMU exception-injection self-test, QEMU boot with a VirtIO block device, multi-architecture image builds and all four Linux/Windows GUI/CLI installer builds passed.
- **Scope limit:** the merged higher-half module is a validated layout contract only. It does not install higher-half page tables, write CR3, invalidate TLB entries, establish a production direct map, or prove Ring 3/process isolation. The QEMU VirtIO result proves the existing boot/transport smoke path, not durable block I/O or filesystem persistence.
- QEMU x86_64 evidence from the scheduler milestone remains: PIT/timer interrupts drive a three-kernel-thread preemptive scheduler. These are ring-0 threads sharing the kernel address space, not isolated userspace processes.
- Memory: early x86_64 paging and CR3 bootstrap exist. A bounded `AddressSpace` contract, four-level PML4 -> PDPT -> PD -> PT builder, ownership/rollback primitives, and a physical table pool over real frames exist. The pool's current boot integration is a validation probe, not a retained production allocator.
- The checked user-copy helper validates a complete user range before page-bounded access through a supplied `PhysicalAccess` backend and caps each request at 1 MiB. It is not connected to a verified live user-memory backend.
- Storage: bounded block-device, GPT, VFS, journaling and RAM-disk contracts/tests exist. QEMU VirtIO PCI presence and successful boot do not prove block request/completion, read-after-write, flush or durable persistence.
- Networking: protocol/transport contracts exist; a real NIC-backed network path and multi-node CellNet runtime are not proven.
- Architecture: current boot-image workflows build x86_64 BIOS/Multiboot and UEFI artifacts. ARM64 and RISC-V are not runtime-validated.

### Explicitly not complete

The live monotonic `PhysicalFrameAllocator` derives and batch-reserves the kernel image, BootInfo structure, memory-map descriptors, framebuffer and RSDP page before its first frame probe. PR #84 adds a reserved `TableArena` and a real `PhysicalTablePool` probe under the x86_64 `kernel-selftest` configuration; the probe is not retained as the production allocator. The normal boot path still does not install a permanent verified direct map or keep a reclaiming table-frame pool alive. Per-process CR3 switching, TLB invalidation/shootdown, integrated page-table lifetime/reclamation, Ring 3 entry and QEMU user/kernel isolation are not enabled. The scheduler remains single-core and kernel-thread-only. The checked user-copy helper is a contract over a supplied backend, not proof of live user-memory isolation. VirtIO PCI visibility and successful boot do not prove block I/O or durable storage. Do not describe the OS as having production process isolation, persistent VirtIO storage, a production network stack, or ARM64/RISC-V support.

## Project-state rules

- `main` is the active development line.
- Historical or superseded documentation must not be treated as current implementation evidence.
- Planned features must be labeled as planned, experimental, or pending validation.
- A passing static build is not equivalent to a bootable or production-ready OS.
- Runtime evidence should be attached to the milestone it validates.
- Security boundaries and ABI contracts must remain explicit and versioned.

## Documentation source of truth

Use this file for the high-level project state. Use `PRODUCT_READINESS.md` for release-readiness gates and `docs/AWE_OS_100_PERCENT_MASTER_PLAN.md` for the long-range implementation plan.

Older progress/evidence documents are retained as engineering history. Their dates and scope must be respected; they do not automatically describe the current state of `main`.

## Preservation

Before the documentation/project-state restructuring on 2026-08-27, the `main` tree was preserved as:

`archive/pre-restructure-2026-08-27`

That branch is the recovery point for the previous repository state and should not be deleted while the new development direction is being established.

## Exact-main validation snapshot (2026-12-13)

- Validated code head: `651252ffc53ba9abe7e6d9f998df77e9414ca1ab`.
- All seven substantive workflow families passed: CI Pipeline, Quality Gate, Cloud Security, Multi-Architecture Images, AOSIN installers, VirtIO Runtime and Bootable Image Pipeline.
- Quality Gate: 772 passed / 0 failed across 59 suites; workspace format/check/tests/Clippy, product-core evidence and UEFI-target check/Clippy passed.
- OVMF proves UEFI entry, allocator, memory-map and BootInfo setup, Simple File System lookup and the expected missing-kernel-file outcome. It then correctly refuses boot because the production trust root is empty.
- The image pipeline still does not package a signed `KERNEL.EWI`; `ExitBootServices` and the final kernel transfer remain absent. VirtIO QEMU evidence is device exposure plus kernel boot, not durable block I/O. Multi-Architecture Images still emits x86_64 BIOS/UEFI only. No physical hardware was tested.

## Next development cycle (updated 2026-12-13)

Prioritize the next missing end-to-end boundary and use exact-main CI evidence:

1. Run 51 validation is closed on exact main head `651252f`: all seven substantive workflow families passed, including the strengthened OVMF Simple File System lookup gate. Keep the same evidence boundaries; do not equate this with a complete OS boot.
2. Make the image pipeline emit a reproducible, correctly signed `EFI/AWEOS/KERNEL.EWI` artifact. Use test-only signing material in CI; never silently provision a production trust root.
3. Implement the retry-safe UEFI `ExitBootServices` transaction: finish firmware allocations first, recapture the memory map immediately before exit, retry on stale map keys, and preserve the validated BootInfo/reservation invariants.
4. Define and test the final kernel image placement, entry ABI, stack, page-table and memory-map ownership contract before transferring control from UEFI to CellKernel.
5. Keep process isolation gated on live frame-backed page tables, CR3/TLB activation, user entry, checked user-copy and QEMU isolation tests.
6. Turn VirtIO discovery into real block request/completion, flush, read-after-write and crash/power-loss recovery tests; do not equate PCI visibility with storage readiness.
7. Connect networking contracts to a real NIC-backed transport and validate two-node authentication, reconnect and partition recovery.
8. Continue AWOSA, AYUI, package, installer and recovery work as integrated vertical slices with actual kernel/service APIs; keep AWENET optional.
9. Maintain separate evidence for implemented, compiled, unit-tested, emulator-booted, physical-hardware-tested and production-ready states.

## Long-term objective

Build AWE_OS incrementally into a real, reproducible, security-oriented operating system while keeping CellKernel small, modular, auditable, and suitable for continued development over multiple project cycles.

## Exact-main validation snapshot — 2026-12-15

Validated source commit: `e4cd0e813841cfcfb13b9341e07e3f2652aa3a72`.

All seven GitHub Actions workflow families passed on that exact source commit. The Quality Gate ran 798 tests across 59 Rust test targets with zero failures; formatting, workspace check/Clippy and UEFI application check/Clippy passed. Seven volume-scan tests were confirmed in the executed workspace test log.

The UEFI OVMF test still intentionally fails closed after validating UEFI entry, allocator and memory map: the kernel image is absent from the ESP and the production trust root is not configured. `ExitBootServices` and kernel control transfer are not reached. The separate GRUB/Multiboot2 ISO test reached the kernel alive marker. VirtIO QEMU proved device exposure and kernel boot coexistence, not block I/O or persistence.

The image workflow currently emits x86_64 artifacts only. ARM64/RISC-V, physical hardware, end-user disk installation, durable storage, NIC-backed networking, Ring 3 isolation and a fully operational native desktop remain unvalidated.
