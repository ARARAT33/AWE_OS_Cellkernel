## Run 96 — current execution and product boundaries (2027-01-02)

Validated source head: `f870c3b1709611842941ec1be0549cb2f78c34f8` on `main`. All seven exact-head workflow families passed; CI reports 869 kernel, 155 product-core, 43 storaged and 5 kernel-bin tests. QEMU confirms kernel-direct/BIOS/ISO boot, OVMF fail-closed, interactive serial shell, real VirtIO block I/O, AWEFS same-disk reboot/remount and three controlled crash boundaries. The ephemeral CI-only UEFI test key is not production trust.

Run 95 added a real x86_64 supervisor context switch. The target-stack callback confirms process 1 Running and kernel-core Cell Running/Healthy; one bounded CPU quantum is charged, then the supervisor switches back and is re-enqueued Runnable. This is a one-shot cooperative dispatch, not a general ProcessManager scheduler loop. The supervisor still runs under bootstrap CR3=0; the separate Ring 3 smoke path does not establish general Cell/process address-space integration.

Remaining end-user OS blockers are repeatable process scheduling and per-process CR3/TLB integration; a process-backed initd and storaged; trusted cross-address-space authenticated IPC and teardown revocation; durable VFS metadata/file data; service-backed File Manager operations; NIC-backed networking; hardware display/input and a real AYUI session loop; safe disk installation/update/recovery; production UEFI trust; and physical hardware validation. Keep AWENET optional and local OS operation independent of it.

See [Run 96 report](docs/AI-DEVELOPMENT-LOG-2027-01-02-run96.md) and [Run 95 report](docs/AI-DEVELOPMENT-LOG-2027-01-01-run95.md).

---

## Run 92 — boot and storage integration audit (2026-12-31)

Validated source head: `777d5bf1d459ee888258ed378741daf4e8124164`. QEMU validates x86_64 kernel-direct, BIOS stage-1 and ISO boot; the interactive serial shell and real VirtIO block path pass. AWEFS passes same-image reboot/remount and three controlled crash boundaries. A CI-only ephemeral UEFI test key boots a signed KERNEL.EWI and a one-byte-tampered image is rejected. The production UEFI trust root remains empty/fail-closed.

The process teardown registry added in Run 91 is not yet installed by a production owner. `StorageGateway::new` appears only in tests; `install_process_teardown_hook` has no production call site; and `take_supervised_storage_service()` has no userspace dispatch-loop consumer. `AcRuntime` explicitly remains a contract harness: its UserRange table is metadata and its FIFO IPC is not authenticated cross-address-space transport. The boot path currently starts/holds a supervised storage object, not a separately scheduled storaged process.

The VFS inode/name/journal tables remain in-memory, and File Manager entries/mounted state remain hard-coded. AWEFS block persistence does not imply persistent VFS file semantics. No physical hardware or production Secure Boot trust has been validated.

See [Run 92 report](docs/AI-DEVELOPMENT-LOG-2026-12-31-run92.md).

---

## Run 90 verified storage caller boundary — 2026-12-30

Validated source head: bd1b70775d3db6f77ca09960601d863270e622d4. The kernel storage gateway now reads the current process from ProcessManager's acknowledged scheduler state and matches it to a Running Cell in CellManager. No ProcessId or client identity is accepted by bind, submit or current-process revocation. DeviceGrant is checked at bind and on each request; capability loss revokes the current session. The binding table is capped to the authenticated dispatcher's session capacity.

This is an in-kernel policy boundary, not an IPC endpoint. The authenticated dispatcher remains an in-process library; trusted key provisioning, process-exit revocation integration and a supervised userspace storaged process are not complete. VFS inode/name/checksum metadata remains volatile and file bytes are not persisted through VFS. File Manager still has fixed entries. netd is not NIC-backed; cellnetd remains transport-neutral; initd state transitions do not yet prove process-backed supervision. AYUI has no verified hardware display/input session; AOSIN build artifacts are not safe disk-installation evidence.

The exact-source QEMU VirtIO run passes AWEFS format/write/flush, same-disk reboot/remount/readback and three controlled crash boundaries. This is not physical power-loss testing. The Bootable Image Pipeline was queued at the Run 90 checkpoint and is not counted as passed.

See [Run 90 report](docs/AI-DEVELOPMENT-LOG-2026-12-30-run90.md).

---

## Run 83 verified integration boundaries — 2026-12-27

The exact main head b3139fa passed all seven workflow families. The source includes a bounded local CellManager with real identity, lifecycle, capabilities, quotas, dependencies, versioned interfaces, health and recovery policy, plus bounded local IPC transport primitives. CellManager binds to an existing ProcessManager process; it does not itself create an address space or prove memory isolation. The service IPC transport primitives are not yet wired to an authenticated storaged dispatcher.

The storage owner remains a boot-time kernel object. Its OwnerToken is an in-service identifier, not authenticated caller identity. AWEFS persists block-volume superblock, bitmap and journal state and has QEMU reboot plus one journal-flush crash/replay evidence path. The VFS inode/name/journal/checksum structures remain in-memory; file bytes are not persisted through that VFS.

The Ring 3 cell ABI provides a limited RAMFS-backed syscall set; the generic SyscallContext remains fail-closed until authoritative process and address-space context is supplied. netd currently manages bounded socket/interface/firewall metadata, while cellnetd is a transport-neutral authenticated protocol layer and does not open sockets. initd service-table state transitions do not yet prove process spawning/supervision. AYUI has software framebuffer/compositor/input primitives but no verified hardware display/input path. File Manager still uses fixed entries; AOSIN build artifacts are not a safe disk-installation proof.

The next end-to-end slice is authenticated storaged IPC → persistent VFS file operations → File Manager enumeration, with QEMU reboot and crash recovery evidence. Do not auto-format on ordinary boot; keep AWENET optional and local operation independent of it.

See [Run 83 report](docs/AI-DEVELOPMENT-LOG-2026-12-27-run83.md).

---

---

# AWE_OS CellKernel Architecture

**Architecture status:** Active development baseline  
**Project track:** AWE development project #2

AWE_OS is designed as a Rust-first, modular, security-oriented operating system. CellKernel is intentionally small and privileged; drivers, storage, networking, UI, compatibility layers, and applications remain separate components where practical.

## Architectural goal

The architecture is a living implementation target. The priority is to move each boundary from specification to executable behavior while preserving stable contracts and keeping the trusted computing base small.

## Principles

1. `no_std` kernel and direct hardware control where required.
2. Strong user/kernel isolation.
3. Capability-oriented permissions and least privilege.
4. Fast, bounded IPC with explicit ownership rules.
5. Drivers and system services isolated from the kernel where practical.
6. Native applications use explicit manifests and capabilities.
7. Compatibility layers are optional modules, never prerequisites for the native runtime.
8. Performance and reliability are measured with reproducible tests and runtime evidence.
9. ABI and security contracts are versioned and validated at boundaries.
10. Experimental features must not silently modify the trusted computing base.

## Layers

```text
Firmware / Boot
      |
AWE Loader
      |
AWE Boot Protocol
      |
CPU + SMP + Memory + Interrupts
      |
CellKernel
      |
Syscalls / IPC / Scheduler / Capabilities
      |
Drivers / Storage / Network / System Services
      |
AWOSA Runtime
      |
AYUI / Compositor / Terminal
      |
Native Applications
```

## Current development priorities

### 1. Executable core

- x86_64 UEFI/QEMU boot
- deterministic kernel entry
- physical/virtual memory and paging
- GDT/IDT, timers and interrupt execution
- process/thread model and scheduler execution
- syscall and capability enforcement

### 2. Hardware and services

- PCI/PCIe and ACPI runtime
- APIC/IOAPIC and VirtIO execution
- storage and filesystem runtime
- input and display paths
- network runtime
- userspace init/service management

### 3. Native platform

- AWOSA runtime integration
- `.asd` driver package lifecycle
- `.awos` application package lifecycle
- cryptographic signing and verification
- sandbox and resource policy enforcement
- A/B update and recovery execution

### 4. Desktop and ecosystem

- AYUI compositor/windowing
- terminal and first-party applications
- file and settings applications
- SDK/App Builder
- optional compatibility layers

## Storage ownership and QEMU crash-recovery checkpoint — 2026-12-27

The x86_64 boot path scans GPT read-only and selects exactly one partition with the frozen AWEOS data type GUID. The generated test disk contains an ESP plus one AWEOS data partition; the QEMU log confirms `GPT scan OK partitions=2` and the supervised owner reports the partition's start LBA and sector count. No whole-disk fallback or automatic format is allowed.

The boot path consumes the single-shot handoff and creates a `SupervisedStorageService` owner object. This remains a boot-time kernel owner, not a running userspace daemon. Its `OwnerToken` is an in-service consistency value, not authenticated caller identity; there is no authenticated IPC dispatcher consuming requests.

The feature-gated VirtIO Runtime path proves AWEFS block-volume format/write/flush and clean VM restart/remount/readback on the same GPT image. A second feature-gated path wraps the real block adapter, counts the journal payload/header writes, delegates the first journal flush to VirtIO, emits a crash marker only after the device flush succeeds, then stops guest execution. The host SIGKILLs QEMU. A fresh VM mounts the same image, replays one record and verifies the exact replacement payload. Host checks verify cleared journal headers, the allocation bit, superblock CRC and unchanged bytes outside the AWEOS partition.

This proves one QEMU journal-flush crash/replay boundary. It is not physical power-loss testing, does not cover every later flush boundary in QEMU, and does not exercise userspace storaged or authenticated IPC. The test adapter directly consumes the exclusive device handle in feature-gated kernel code.

The storage service still provides bounded ownership/metadata rather than a complete persistent filesystem. VFS inode/directory/file records and file bytes are not integrated end-to-end; the File Manager still uses fixed entries. No physical hardware or production Secure Boot trust root was validated.

See [Run 82 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-27-run82.md) and [Storage Runtime Next Gate](docs/STORAGE_RUNTIME_NEXT_GATE.md).

## Completion model

A subsystem has three distinct states:

- **Designed** — architecture and contracts exist.
- **Implemented** — code exists and local tests/build checks pass.
- **Validated** — the subsystem has executable runtime evidence at the relevant integration boundary.

Only the third state should be used for product-release claims.

## Documentation hierarchy

- `PROJECT_STATUS.md` — current project state and development direction.
- `PRODUCT_READINESS.md` — release/readiness gates.
- `docs/AWE_OS_100_PERCENT_MASTER_PLAN.md` — long-term implementation plan.
- Other `docs/*PROGRESS*`, `*EVIDENCE*`, and dated documents — historical or milestone-specific records.

This hierarchy prevents older progress documents from being mistaken for the current state of `main`.

## Long-term target

AWE_OS should evolve into a reproducible, secure, modular operating system whose core can be independently validated on virtual and real hardware. The architecture deliberately favors incremental, testable progress over unsupported completion percentages.


## Boot stack and DMA isolation — 2026-12-25

The x86_64 boot context now reserves a 128 KiB stack with a 4 KiB low-end canary and a second 4 KiB sentinel at the former 64 KiB budget boundary. The long-mode entry derives the stack top from the same Rust constant, avoiding a second hard-coded size. The low-end canary is checked after supervised storage bring-up and a failure halts boot; the legacy-boundary sentinel reports whether the previous stack budget would have been crossed. QEMU storage test entrypoints are kept out-of-line to bound the owner caller's frame.

These sentinels cover the boot context only; they are not a claim that every kernel thread has guarded stacks. The VirtIO DMA page remains a separate statically aligned page and must never be used as spill space for boot-time scratch buffers. The exact-head VirtIO workflow requires the post-storage canary marker on raw, GPT, format and remount boots.


## QEMU AWEFS reboot and journal-crash evidence — 2026-12-27

The exact-head VirtIO Runtime workflow passes the clean two-VM GPT/AWEFS test and a controlled crash scenario. VM 1 formats the AWEOS data partition, allocates one block, writes a deterministic 4096-byte payload and flushes. VM 2 mounts the same disk and verifies exact readback. The crash variant clones that clean image, begins a replacement write, waits for the real VirtIO journal flush to succeed, stops the guest at that boundary, and has the host SIGKILL QEMU. A recovery VM on the same raw image reports one replay and verifies the replacement payload. Host-side checks confirm journal headers are cleared, allocation remains set and partition-boundary bytes are unchanged.

The test is emulator-only and feature-gated. It does not prove a physical power cut, all crash points, authenticated userspace storaged, persistent VFS file semantics, production Secure Boot or physical hardware compatibility.

## QEMU AWEFS crash-boundary coverage — 2026-12-28

The VirtIO Runtime test now distinguishes a crash after a successful device flush from interruption before the recovery journal-clear flush completes. The journal-flush and data-flush cases still require one journal replay. The clear-flush case uses a separate recovery feature because either the clear header may already be visible after reboot or the valid journal record may remain pending.

On exact source head `04f5c526d4e8e94ea24711668ef0c7fd3cca0387`, QEMU reported `CRASH_CLEARFLUSH_RECOVERY PASS replayed=0 cleared_invalid=0 block=18`; host checks then verified exact payload, clean journal, retained allocation, valid superblock CRC and unchanged bytes outside the AWEOS partition. This is emulator process-kill evidence only. It does not imply physical power-loss validation, persistent VFS files, authenticated userspace storaged or production readiness.


## Storage caller binding — 2026-12-29

The authenticated storage dispatcher now records a non-zero client identity per session and requires the same identity on every request. A mismatched identity is rejected before MAC validation and before device I/O. Request tags are verified with RustCrypto's `Mac::verify_slice`; session keys are zeroized when session state is dropped.

This is only an in-process service boundary. The `client_id` parameter is not itself proof of caller identity. A trusted kernel/supervisor adapter must derive it from the active process/cell context, check storage capability, provision the session key, and expose the service through bounded IPC. Until that adapter and userspace service lifecycle exist, this is not authenticated cross-process IPC.
