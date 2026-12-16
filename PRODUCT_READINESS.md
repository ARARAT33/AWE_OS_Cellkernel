# AWE_OS Product Readiness

**Project status:** Active development / long-term project #2  
**Readiness policy:** evidence-based; no percentage is treated as release certification.

## Current readiness position

AWE_OS CellKernel is an **active development project**, not a finished daily-driver operating system. The repository contains substantial implementation foundations across boot, kernel execution, hardware contracts, storage, networking, userspace, native package admission, update/recovery, and CI.

The previous **90% implementation checkpoint** is retained as historical context. It must not be interpreted as 90% product completion or release certification. The current project uses executable runtime evidence and milestone gates as the authoritative readiness model.

## Implemented foundations

The current tree contains foundations for:

- AWE loader and versioned boot information contract.
- x86_64 paging and early identity mapping, plus a fail-closed CR3/TLB activation precondition contract. No production CR3 write or TLB invalidation is enabled.
- x86_64 CPUID MAXPHYADDR discovery from the extended-leaf range and leaf `0x80000008`, plus a `kernel-selftest` QEMU probe that passes the detected physical width into the shared CR3 root validator. The combined branch adds a required `root-check=PASS` serial assertion and checks that leaf `0x80000008` is supported before querying it. Exact code head `b6d408a74c3541d916920034262a5d419d68e783` passed 16/16 check-runs and 689/0 tests across 57 Rust test binaries, including the QEMU exception-injection self-test. This is detection/validation only, not CR3 activation.
- Per-process x86_64 address-space metadata and a four-level user page-table builder; currently verified through a test-only `TableMemory` backend, not the live frame allocator.
- Process, scheduler, syscall, IPC, capability and security foundations.
- PCI, ACPI, APIC/IOAPIC and VirtIO hardware contracts/execution primitives.
- Bounded block-device, GPT, VFS, journaling and recovery foundations.
- IPv4/UDP/TCP transport and bounded socket foundations.
- Versioned userspace service and identity contracts.
- AWOSA runtime contracts and native `.asd` / `.awos` package admission/lifecycle foundations.
- A/B update and recovery state-machine foundations.
- Automated formatting, compilation, tests, Clippy and boot-related CI workflows.

## Validation gates

### Gate A — Boot

- [ ] UEFI/QEMU image boots reliably from the current `main` tree.
- [ ] Boot protocol validation is exercised in runtime.
- [ ] CellKernel reaches a deterministic initialized state.
- [ ] Timer/interrupt execution is demonstrated.

### Gate B — Kernel execution

- [ ] Memory/paging operations are exercised beyond static unit tests.
- [ ] Scheduler/process execution is demonstrated.
- [ ] Syscall and capability enforcement are exercised end-to-end.
- [ ] IPC behavior is exercised with bounded failure handling.

### Gate C — Hardware and I/O

- [ ] VirtIO device execution is demonstrated in QEMU.
- [ ] Persistent storage path is exercised.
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

## UEFI boot-chain progress (2026-12-16)

The validated code head is d478ef9354929ee96240d31f388ad02d0d93f29b. The x86_64 UEFI entry loads a bounded KERNEL.EWI candidate, calls secure_handoff(), and then calls plan_verified_kernel() on the returned VerifiedImage. The planner enforces x86_64 ELF64 ET_EXEC/PT_LOAD structure, file and memory bounds, alignment/congruence, W^X, non-overlap and equality between the ELF entry and signed manifest entry. Three host integration tests prove acceptance of a correctly signed ELF payload and rejection of a signed malformed payload or mismatched entry point. The planner performs no segment writes, page-table mapping, stack setup or control transfer.

All seven push-triggered workflow families passed on this exact code head: CI Pipeline 49832202967, Quality Gate 49832202872, Bootable Image Pipeline 49832202816, VirtIO Runtime 49832202912, Multi-Architecture Images 49832202845, Cloud Security Gate 49832202910 and AOSIN installers 49832202914. Quality Gate reported 122 aweloader tests and 503 kernel tests passing, plus formatting, workspace check and Clippy. The x86_64 UEFI target check and Clippy passed.

The OVMF smoke still exercises only the fail-closed path: ENTRY:PASS, ALLOCATOR:PASS and MEMMAP:PASS (114 descriptors, normalized usable bytes 487,288,832), followed by KERNEL:FILE_NOT_FOUND and BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED. The current ESP contains no KERNEL.EWI and the production trust arrays are intentionally empty. The smoke requires BOOTINFO:FINAL_MAP_DEFERRED and absence of EBS:DONE. It therefore does not exercise secure_handoff success, plan_verified_kernel, final-map reconstruction, successful ExitBootServices or UEFI-to-kernel transfer. The separate GRUB/Multiboot2 QEMU ISO reaches the kernel-alive marker; it is not UEFI handoff evidence.

## Verified source-level blockers (2026-12-16)

- The syscall dispatcher explicitly returns ERR_NOT_IMPLEMENTED for all nine known operations (Yield, Exit, Spawn, IpcSend, IpcRecv, Map, Unmap, Read and Write). It deliberately avoids interpreting user arguments as kernel pointers.
- The address-space code provides bounded metadata and user-range validation, but does not yet establish a live user address space through a production page-table switch, CR3 activation and TLB management. Cell lifecycle metadata is not proof of hardware-enforced cell/process isolation.
- storaged source explicitly states that it does not perform device I/O, durable filesystem writes or copy-on-write snapshots. Its volume, mount, snapshot and package records are metadata; the block cache is not a persistent filesystem.
- netd currently maintains bounded interface, socket and firewall tables; the source does not connect those tables to a NIC-backed packet datapath. cellnetd has authenticated discovery/session/remote-IPC protocol state machines but is explicitly transport-neutral and opens no sockets.
- AYUI contains framebuffer/compositor primitives, but the inspected apps are not connected to real display/input and kernel service APIs. The file manager exposes five static sample entries and a preset mounted flag; the terminal returns canned command responses rather than executing filesystem/process/network operations.
- initd/appd provide bounded registries and package/manifest admission contracts, not a demonstrated native executable loader and live service/process supervision path.

Gate A remains unchecked. OVMF does not reach ExitBootServices or CellKernel entry. No physical hardware was tested. The repository is not an installable daily-driver OS yet.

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

