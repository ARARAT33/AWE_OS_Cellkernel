## Run 97 — bounded, repeatable supervisor dispatch loop (2027-01-02)

Implemented Run 96's first acceptance gate on `main`: `dispatch_supervisor()`
now runs a bounded loop of `SUPERVISOR_DISPATCH_LOOP_ROUNDS` (= 4) real x86_64
dispatch rounds. Each round dequeues one exact pending token, switches with a
fresh completion hook, publishes process 1 Running and the kernel-core Cell
Running/Healthy from the supervisor's own stack, charges one CPU tick, persists
the backend-saved outgoing frame into the authoritative `ProcessContext` via
`persist_outgoing_frame`, and re-enqueues the supervisor Runnable before the
next round. An unconfirmed backend switch cancels the exact pending token via
`cancel_dispatch`, preserving runnable queue state. `supervisor_entry` is a
repeatable quantum loop that resumes from the persisted execution state on
re-entry. QEMU smoke now requires the round-4 prepare/quantum markers and the
`u64::MAX - 4` CPU budget.

This is still boot-owned, single-core, bootstrap-CR3 scheduling of one
supervisor process; per-process CR3 integration remains the next gate.

Exact-head CI evidence: the `bf0c67f` runs were queued behind the serialized
image pipelines of the two intermediate repair commits at the time of writing
(their `AWEOS CI Pipeline` runs #1043/#1044 failed fast on the incomplete
state and were repaired by `ce72fb3`/`bf0c67f`). Results are recorded by the
next run; see [Run 97 report](docs/AI-DEVELOPMENT-LOG-2027-01-02-run97.md).

---

## Run 96 — exact-main full-stack checkpoint (2027-01-02)

Validated `main` head: `f870c3b1709611842941ec1be0549cb2f78c34f8`. All seven push-triggered workflow families passed: [CI](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095993), [Quality](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323096427), [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095971), [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323096130), [Bootable Image](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095956), [Multi-Architecture](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323096028), and [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095959). Exact-head logs report 869 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests passing.

QEMU verifies a real one-shot x86_64 supervisor dispatch: target-stack confirmation publishes process 1 Running and the kernel-core Cell Running/Healthy, one CPU tick is charged, the saved boot frame is validated, and the supervisor yields back to Runnable. The shell snapshot verifies the decremented CPU budget. The process-manager queue is not yet consumed by a repeatable boot scheduler loop; the supervisor remains on bootstrap CR3=0.

QEMU also passes kernel-direct, BIOS, ISO, OVMF fail-closed, interactive serial console, real VirtIO block read/write/restore, AWEFS same-disk reboot/remount/readback, journal/data/recovery-clear-flush crash recovery, and ephemeral test-signed UEFI boot/tamper rejection. Production UEFI trust remains empty/fail-closed. The 128 KiB boot stack's 4 KiB guard is intact; legacy64k remains exceeded and exact high-water is unknown.

**Product status: NOT PRODUCTION-READY.** No production storaged consumer or teardown-hook installer is present; authenticated storage dispatch is not cross-address-space kernel IPC; VFS metadata/file data are not durably integrated; File Manager remains fixed-entry/hard-coded. initd does not prove process-backed supervision; netd is not NIC-backed; cellnetd is transport-neutral; AYUI has no verified hardware display/input path; AOSIN build artifacts do not prove safe disk installation. Physical hardware and physical power-loss behavior remain unvalidated.

See [Run 96 report](docs/AI-DEVELOPMENT-LOG-2027-01-02-run96.md) and [Run 95 report](docs/AI-DEVELOPMENT-LOG-2027-01-01-run95.md).

---

## Run 92 — exact-main CI and emulator boot checkpoint (2026-12-31)

Validated source head: `777d5bf1d459ee888258ed378741daf4e8124164` on `main`. All seven workflow families passed: [CI](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027870), [Quality](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027874), [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027861), [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990028017), [Multi-Architecture](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027941), [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027885), and [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027837).

CI reports 858 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests passing. The formatting regression in `kernel/src/teardown.rs` was corrected without runtime changes. QEMU passed kernel-direct, BIOS stage-1, ISO stage-1, interactive serial shell, real VirtIO read/write/restore, AWEFS reboot/remount and three crash-recovery boundaries. The CI-only ephemeral UEFI test trust root booted a signed KERNEL.EWI and rejected a one-byte-tampered payload. Production UEFI trust remains empty/fail-closed.

**Critical product gap:** process/service execution is not yet integrated into the boot path. `AcRuntime` is explicitly a contract harness, not a production userspace runtime; no production `StorageGateway::new` or `install_process_teardown_hook` call site exists; the boot-created storaged service has no userspace consumer. VFS metadata is in-memory, and File Manager still has fixed entries/hard-coded mounted state. Full OS and production readiness are not established. See [Run 92 report](docs/AI-DEVELOPMENT-LOG-2026-12-31-run92.md).

Next: integrate real boot-time ProcessManager/CellManager dispatch and address spaces; launch storaged as a supervised userspace Cell with authenticated bounded IPC and trusted key provisioning; install/test process-exit revocation; then persist VFS metadata and file bytes on AWEFS and connect File Manager. Measure boot-stack high-water without weakening the 4 KiB guard.

---

## Run 90 — scheduler-derived storage identity (2026-12-30)

Validated source head: bd1b70775d3db6f77ca09960601d863270e622d4 on main.

Six of seven workflow families passed on this exact source head: [CI](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930416), [Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930299), [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930464), [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930261), [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930402), and [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930369). The [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930356) was queued behind an older extended smoke run and is not counted as passed.

The source adds a kernel storage gateway that derives caller identity from ProcessManager's acknowledged current process and the matching Running Cell in CellManager. bind, submit and current-process revocation no longer accept a ProcessId. Capability is checked on every request; capability loss revokes the current session. The gateway session limit matches the authenticated dispatcher. Ten new tests pass. CI reports 853 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests passing.

The exact-source QEMU VirtIO run passed real device read/write/restore, GPT AWEOS partition validation, AWEFS format/write/flush, same-disk reboot/remount/readback, journal-flush replay, data-flush replay and interrupted recovery-clear-flush recovery. The host verified payload, allocation, superblock CRC, journal cleanliness and partition boundaries. This is controlled QEMU crash/reboot evidence, not a physical power cut.

The gateway remains kernel-internal. A supervised userspace storaged daemon, authenticated cross-address-space IPC, trusted key provisioning, persistent VFS file/directory metadata, real File Manager enumeration, NIC-backed networking, hardware-backed AYUI, safe disk installation, production Secure Boot trust and physical-hardware testing remain incomplete. The boot-stack high-water still needs measurement.

See [Run 90 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-30-run90.md). Product status remains NOT PRODUCTION-READY.

---

## Run 85 — verified source checkpoint (2026-12-28)

Validated source head: `04f5c526d4e8e94ea24711668ef0c7fd3cca0387` on `main`.

Six of seven workflow families completed successfully on this exact source head: [CI]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926508 ), [Quality Gate]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926448 ), [Cloud Security]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926491 ), [VirtIO Runtime]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926505 ), [Multi-Architecture]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926479 ), and [AOSIN Installers]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926460 ). The [Bootable Image Pipeline]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926410 ) was queued behind an earlier still-running image job at this checkpoint and is not counted as passed.

The exact-head workspace logs report 843 kernel tests and 155 product-core tests passing; formatting, workspace check, workspace Clippy, UEFI loader check/Clippy, Cloud Security and all four AOSIN installer jobs passed.

The exact-head QEMU VirtIO run passed AWEFS format/write/flush, same-disk reboot/remount/readback, journal-flush crash/replay, data-flush crash/replay, and interrupted journal-clear-flush recovery. The final clear-flush VM reported `replayed=0 cleared_invalid=0 block=18`: the journal-clear block write was visible to the next VM even though the flush was interrupted. The recovery path verified the exact replacement payload, synced the volume, and the host verified the journal was clean, the allocation bit remained set, the superblock CRC was valid, and bytes outside the AWEOS partition were unchanged. This is a controlled QEMU process-kill test, not a physical power cut.

The 128 KiB boot stack's 4 KiB low guard remains intact, but the legacy 64 KiB sentinel is exceeded; exact high-water is still unknown. Authenticated userspace storaged IPC, persistent VFS inode/directory/file metadata, real File Manager enumeration, production Secure Boot trust, NIC-backed networking, a hardware-backed desktop, safe end-user disk installation and physical-hardware validation remain incomplete.

Local validation was unavailable in this environment: Git 2.47.3 was present, but Cargo, rustc, rustfmt, QEMU, NASM and grub-mkrescue were not. All build/boot evidence above comes from the linked GitHub Actions runs.

Next gate: measure boot-stack high-water; then implement kernel-authenticated caller identity and a real storaged IPC/service path, persistent VFS metadata and file contents, and File Manager enumeration. Do not claim a full desktop OS or production readiness from block-volume tests.


## Latest exact-main audit checkpoint — Run 83 (2026-12-27)

Current main at audit start: b3139fa463ac800a4b26a593b3da159c8aeb15fb. Validated source head: b1be91903d3c6d241a14079d2606aed41598b0d0. All seven workflow families on the exact main head completed successfully: [CI](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079918), [Quality](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079946), [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079906), [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079991), [Bootable Image](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079928), [Multi-Architecture](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079942), and [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079919).

The exact-head logs report 843 kernel and 155 product-core tests passing. QEMU proves AWEFS block-volume format/write/flush, same-image VM restart/remount/readback, one crash after the real journal flush, and fresh-VM replay/readback. The 128 KiB stack's low guard is intact, but legacy64k=EXCEEDED; exact high-water is not measured. Signed UEFI evidence is ephemeral CI trust only.

The full-stack audit confirms the largest remaining product blocker is authenticated userspace storaged plus persistent VFS file/directory semantics. The current supervised storage owner is a boot-time object, OwnerToken is not authenticated caller identity, VFS inode/name/checksum state is volatile, and File Manager uses fixed entries. netd is not NIC-backed; cellnetd is transport-neutral; initd state transitions do not yet prove process-backed service supervision; AYUI lacks verified hardware display/input integration; AOSIN build success does not prove safe disk installation.

No source change was made in this run: the execution container has no Cargo, rustc, rustfmt or QEMU, and local clone DNS failed. No untested kernel or service code was committed. See [Run 83 report](docs/AI-DEVELOPMENT-LOG-2026-12-27-run83.md).

---

---

## Latest audit checkpoint — Run 82 (2026-12-27)

Validated source head: `b1be91903d3c6d241a14079d2606aed41598b0d0`. QEMU VirtIO Runtime now passes a journal-flush crash/replay scenario: the guest confirms a successful real device flush, stops at that boundary, the host kills QEMU, and a fresh VM replays one record from the same GPT/AWEFS disk. Host checks confirm exact payload, cleared journal headers, retained allocation and unchanged partition boundaries.

Six workflow families passed at this checkpoint: CI, Quality, Cloud Security, VirtIO Runtime, Multi-Architecture and AOSIN Installers. Bootable Image Pipeline was still running; see [Run 82 report](docs/AI-DEVELOPMENT-LOG-2026-12-27-run82.md) for exact run links and pending steps.

Run 81's three host FaultyDisk crash tests also compile and pass on this source head. Workspace tests include 843 kernel and 155 product-core tests; formatting, workspace compilation and Clippy pass.

The product is still not production-ready. The QEMU crash path is feature-gated kernel test code, not a userspace storaged daemon. Authenticated IPC, persistent VFS inode/directory/file semantics, real File Manager enumeration, NIC-backed networking, hardware-backed AYUI, production UEFI trust, safe end-user installation/update/recovery and physical-hardware validation remain open. The 128 KiB boot stack's 4 KiB low guard remains intact, but the old 64 KiB boundary is exceeded and exact high-water measurement is still required.

---

## Latest audit checkpoint — Run 81 (2026-12-26)

Starting main: `8e61e5950681f001bbe9e95dd36cb9059194c02e` (Run 80's validated docs head; source head `0b14e8541fbd09fd1645d8d2cc0aeccf879eab6e` passed all seven workflow families).

Run 81 adds three host `FaultyDisk` crash-injection tests covering the previously missing journal flush boundaries: the third journal-clear flush, interruption during recovery's replay data flush and interruption during recovery's journal-clear flush. All three prove old-or-fully-committed convergence on remount. Exact-head CI is pending; no pass is claimed. QEMU abrupt power-loss injection and the boot-stack high-water measurement remain next, followed by the authenticated storaged dispatch and persistent VFS file layer.

Remaining release blockers: QEMU power-loss crash testing; authenticated storaged dispatch; persistent VFS inode/directory/file operations; real File Manager integration; NIC-backed networking; full hardware-backed AYUI desktop; production UEFI trust; end-user install/update/recovery and physical-device validation.

See [Run 81 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-26-run81.md).

---

# AWE_OS CellKernel — Project Status

## Latest audit checkpoint — Run 78 (2026-12-25)

Baseline main head: `97dd990f3667302592dc7ddad3f01cbce73c7f67`. The recursive tree contains 591 paths, the Cargo workspace has 30 members plus the root manifest, and 11 workflow definitions are present.

Run 77's exact-head [VirtIO Runtime workflow](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51812122810) failed on the second QEMU boot with `bitmap-corrupt` after the first VM's explicit format/write/flush passed. The uploaded disk's invalid bitmap words contained the live VirtIO descriptor records and DMA addresses. The test ELF placed the DMA page at `0x187000` and the 64 KiB boot stack at `0x18b000`; this strongly indicates stack-scratch/DMA overlap. Run 78 adds a 128 KiB boot stack, a low-end canary, and a canary at the former 64 KiB budget boundary so the exact QEMU run can confirm whether that budget is exceeded.

The QEMU format/remount test entrypoints are now out-of-line, and the VirtIO Runtime workflow requires post-storage guard evidence on raw, GPT, format and remount boots. AWEFS reboot persistence is **not yet counted as passed**: exact-head CI must prove the second-VM remount and 4096-byte readback.

The execution container has no Cargo, rustc, rustfmt or QEMU, and a local clone failed because outbound GitHub DNS/network access is unavailable. No local build/boot result is claimed. Exact-head GitHub Actions validation is pending. No physical hardware was tested.

Next objective: pass the exact-head QEMU format/write/flush/reboot/remount/read gate with an intact stack canary; then add journal-boundary crash injection, an authenticated bounded storage dispatcher and persistent VFS file/directory/inode operations.


## Latest audit checkpoint — Run 76 (2026-12-24)

Validated source-code head: `b118a1540457095b6e784a85205ba68a2757d877`. The recursive tree contains 589 paths, the Cargo workspace has 30 members plus the root manifest (31 Cargo manifests total), and 11 workflow definitions are present. Five fast-forward source commits were applied directly to `main`; no other branch or PR was used.

All seven workflow families passed on this exact source head:
- [Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846432): 1,218 passed / 0 failed across 59 targets; workspace format/check/tests, product-core evidence and Clippy passed.
- [CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846403): 1,201 passed / 0 failed across 57 targets; workspace check/tests/format/Clippy and boot-image build/artifact verification passed.
- [Cloud Security Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846446): 1,241 passed / 0 failed across 66 targets; security, storage/network evidence, Clippy, dependency audit and release-blocker gate passed.
- [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846480): 1,201 passed / 0 failed across 30 targets; kernel build and real QEMU VirtIO read/write/flush/readback/restore passed.
- [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846345) passed Multiboot2, UEFI/ESP, OVMF entry, QEMU ISO, direct kernel/BIOS/ISO, interactive serial shell, exception injection and raw VirtIO smoke. The ephemeral CI-signed UEFI path reached ExitBootServices and kernel transfer; tampered KERNEL.EWI was rejected.
- [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846416) passed image generation, not alternate-architecture runtime.
- [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846528) passed all four Linux/Windows GUI/CLI build jobs, not end-user disk installation.

Run 76 repaired the supervised storage boot integration build and its host tests: the kernel's `boot_supervised_storage()` and `take_supervised_storage_service()` exports now match the existing boot call; storaged and product-core tests unwrap the exclusive handle before backend-only assertions, test fail-closed errors without requiring service `Debug`/`PartialEq`, and exercise mutable daemon ownership. Formatting and Clippy pass on the exact head.

**Storage is still not a QEMU-mounted persistent filesystem.** The generated GPT image still has only an EFI System Partition, and the VirtIO Runtime test uses a raw unpartitioned 64 MiB disk. Its log explicitly says `GPT scan error=invalid-metadata` and `supervised service skipped: no service handle`. The supervised owner is compiled and host-tested but has not been started against a real GPT AWEOS partition. AWEFS remount is still an in-memory host test; no QEMU filesystem reboot/remount or crash-recovery proof exists. There is no authenticated dispatcher, persistent inode/directory/file layer, or file-manager persistence.

The signed UEFI test uses an ephemeral key with `production_trust=0`; production trust-root provisioning remains outstanding. No physical hardware was tested. The local container has no Cargo, Rust compiler, rustfmt or QEMU; exact-head GitHub Actions supplied the validation.

Next objective: add one dedicated AWEOS data partition to `scripts/make_images.py` alongside the ESP, attach that same GPT image to QEMU VirtIO, then explicitly format/write/flush, restart the VM with the same image, remount/read and inject journal-flush crashes. Never auto-format at boot.

See [Run 76 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-24-run76.md) and [Storage Runtime Next Gate](docs/STORAGE_RUNTIME_NEXT_GATE.md).
---


**Project track:** AWE development project #2  
**Status:** Active development / preserved for continued work  
**Date:** 2026-12-22  
**Primary branch:** `main`  
**Preserved snapshot:** `archive/pre-restructure-2026-08-27`

## Latest main-head checkpoint — Run 71 (2026-12-22)

Final source-code head: `e30d435e92e57a4a24ec98af6bd37e58d49daffe`. The recursive tree contains 581 entries, 31 Cargo manifests (30 workspace members plus the root manifest), and 11 workflow definitions. The source changes were committed directly to `main` with expected-head updates.

All seven push-triggered workflow families completed successfully on this exact source head:

- [Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115152): 1,195 passed / 0 failed across 59 targets; formatting, workspace check/tests and Clippy passed.
- [CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115359): 1,181 passed / 0 failed across 57 targets; workspace compilation/tests, formatting and boot-image artifact verification passed.
- [Cloud Security Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115273): 1,218 passed / 0 failed across 66 targets; security, package/recovery, persistent-storage/network evidence, Clippy, dependency audit and release gate passed.
- [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115158): 1,181 passed / 0 failed across 30 targets; storage/driver contracts, kernel build, VirtIO transport and QEMU boot passed.
- [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115234) passed its image build/artifact job; this is not alternate-architecture runtime evidence.
- [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115003) passed all four Linux/Windows GUI/CLI build jobs; this is not an end-user disk-installation test.

The [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51095115264) also passed. It verified direct kernel, BIOS stage-1, ISO, OVMF UEFI fail-closed, interactive serial-console and real VirtIO block read/write/flush/readback/restore paths. The test-only signed UEFI handoff passed through ExitBootServices and kernel transfer, and the tampered KERNEL.EWI image was rejected. Its ephemeral test key had `production_trust=0`; the normal UEFI path still correctly stops because no production trust root is configured.

Run 71 restored the storage handoff's formatting/build/Clippy validation. It added the missing `DeviceError::ReadOnly` variant, fixed the product-core mutable handback test, qualified the `std::vec!` macro in the `no_std` test module and applied the stable `is_multiple_of` sector-length checks. Details: [Run 71 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-22-run71.md).

The storage handle remains a boot-published single-shot object, not a running userspace storage service. `take_service_storage()` is not yet consumed; `StorageDaemon` is still metadata/cache-oriented; AWEFS is not mounted through the handle and reboot-persistence has not been demonstrated. No physical hardware was tested. The local container has no Rust toolchain or QEMU; all validation stated here comes from exact-head GitHub Actions.

Next priority: validate the actual backend capacity inside `ExclusivePartitionDevice::new`, add a bounded storaged owner that consumes the handoff, then mount AWEFS and prove QEMU write/flush/reboot/remount/read persistence.

## Historical main-head checkpoint — Run 69 (2026-12-21)

Final source-code head: `47c2a1d3b12cf4f204d589aa1aec1bd5485f31ad`; current documentation-only main head: `959d5801f131a3015344cc047a8de2a3bcfe1da9`. The repository tree contains 578 entries, the Cargo workspace has 30 members, and 11 workflow definitions are present. `main` is the default, unprotected branch and the connected identity has push permission.

Run 69 fixed AWEFS's handling of uncertain durable I/O. Failed bitmap allocation/free flushes now roll back the in-memory bitmap word and poison the mounted volume; subsequent I/O is refused until remount. Journal write I/O errors also poison the volume. Journal replay now rejects records aimed at unallocated data blocks. Three regression tests cover these cases and all three passed in the final-head Quality Gate.

Six of seven push-triggered workflow families completed successfully on this exact head:

- [Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105538): 1,177 passed / 0 failed across 59 targets; formatting, workspace checks/tests and Clippy passed.
- [CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105592): 1,166 / 0 across 57 targets; workspace tests, formatting and boot-image artifact verification passed.
- [Cloud Security Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105620): 1,200 / 0 across 66 targets; security tests, Clippy and release-blocker gate passed.
- [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834106066): 1,166 / 0 across 30 targets; storage/driver contracts, kernel build and QEMU VirtIO boot passed.
- [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105714) passed its image build/artifact job; it is not alternate-architecture runtime evidence.
- [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105608) passed all four Linux/Windows GUI/CLI build jobs; this is not an end-user disk-installation test.

The [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834105686) on the source-code head was cancelled before any job ran. A docs-only follow-up main head has a fresh [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50834898449) pending; it is not counted as passed. The VirtIO QEMU job exercises the existing boot-time raw-device path, not a mounted AWEFS volume or filesystem reboot-persistence sequence.

Storage and end-user integration remain incomplete. `storaged` still owns metadata/cache records rather than the runtime block device; the boot-time VirtIO handle is consumed by the read-only GPT scan; AWEFS is still a whole-block volume without inode/directory/file semantics or a mounted VFS; the file manager still renders fixed demo entries. The service manager has lifecycle state but not general process execution, network services lack a complete NIC-backed transport, and AYUI is not yet a full hardware-backed interactive desktop.

The execution container has no `cargo`, `rustc`, `rustfmt` or QEMU, so local build/test/boot results are not claimed. GitHub Actions supplied the exact-head validation above. No physical hardware was tested. Production UEFI trust remains unconfigured; CI-only signed handoff evidence is not production Secure Boot.

Next priority: pass the pending Bootable Image Pipeline, establish an exclusive storaged-owned device handle with GPT partition bounds, mount AWEFS through it, and prove QEMU format/write/flush/reboot/remount/read persistence. See [Run 69 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-21-run69.md).

## Historical verified checkpoint — Run 60 (2026-12-17)

Validated source/code head: `9759eca9788c8e1d4f66c74cd910abefa59b779c` (2026-12-17, Run 60). Six of the seven push-triggered workflow families have completed successfully on this exact source head: Quality Gate, CI Pipeline, VirtIO Runtime, Cloud Security Gate, Multi-Architecture Images and AOSIN installers. Quality Gate: 1,146 passed / 0 failed across 59 test targets; CI Pipeline: 1,135 / 0 across 57 targets; VirtIO Runtime: 1,135 / 0 across 30 targets. Formatting, workspace check, tests, product-core evidence, Clippy and UEFI application check/Clippy passed. Exact runs: [Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736319), [CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736223), [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736452), [Cloud Security Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736117), [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736216) and [AOSIN installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736268). The [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736391) was still running when this checkpoint was written; do not count it as passed yet.

The boot/driver source still contains the limited x86_64 UEFI/BIOS/GRUB paths, two bounded Ring 3 slots, the limited syscall/capability dispatcher, embedded read-only RAMFS plus volatile `/tmp`, serial shell, GPT validation and a boot-time VirtIO block probe. The VirtIO Runtime workflow on this source head passed actual QEMU sector read, scratch-sector write, flush, readback, restore and a raw-disk SHA-256 unchanged check. This remains a one-sector boot-time exercise, not a general block service or filesystem.

Run 60 corrected a false storage claim: `AweFs` is an in-memory metadata/checksum model, not a persistent filesystem. `record_file_data_checksum` does not write file bytes to a `BlockDevice`; `verify_file_data` only reports match/mismatch; the deprecated `detect_and_self_heal` now fails closed on mismatch because no independent recovery source exists. Checksum records are keyed by inode identity rather than modulo slots, and generation overflow is rejected before mutation. The RAM block-device and VFS journal tests are explicitly labelled volatile/policy-only. Durable AWEFS, on-disk journal replay, crash recovery and file-manager integration remain open.

The positive UEFI kernel handoff evidence remains CI-test-only: a separately signed image and ephemeral test trust root reached `ExitBootServices`, copied five PT_LOAD segments, zeroed BSS and transferred to the kernel on the previously validated main head. The production trust arrays remain empty and the production UEFI path must fail closed. No physical hardware was tested.



## Historical checkpoint — Run 63 (2026-12-18; superseded by Run 65)

Starting source head: `7225573a5ee11fe79943b430bf989d613f9b6e8a` (Run 62). The seven push-triggered workflow families on that head had one pass (AOSIN installers) and six failures. CI logs identified an invalid tool-status prefix in `kernel/src/storage/sector_block.rs`, plus unresolved `capacity`/`read_only` references and a missing `SECTOR_SIZE` import in the bare-metal VirtIO runtime path. Run 63 removes these source blockers and corrects the storage-capacity width check. Validation of the new Run 63 main commit is pending; do not mark it buildable, booted or release-ready until its exact-head workflows finish.

Run 62 did add a runtime `SectorDevice` implementation over the QEMU VirtIO block path and a read-only adapter-backed GPT scan. The runtime handle is still taken single-shot and dropped after the scan. This is not a mounted volume or persistent filesystem. No on-disk AWEFS metadata, durable journal, reboot persistence, storaged/device integration or physical-hardware test is claimed.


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

## Historical checkpoint (2026-12-14; superseded by 2026-12-17)

- Source/code baseline for this checkpoint: `1f0b384192dbf08f3c1d10826916dd45c2a74b2a`; its recursive repository tree contained 507 paths. The Rust workspace is split across boot protocol/loader, kernel/kernel-bin, system services, first-party apps, tools and product-core tests.
- A documentation-only evidence reconciliation was committed to `main` as `11d205df34aeb5b94cc9ad7493f094947e3b5a74`. All seven push-triggered workflow families on that exact documentation commit completed successfully: CI Pipeline, Quality Gate, Bootable Image Pipeline, VirtIO Runtime, Multi-Architecture Images, Cloud Security Gate and AOSIN installers. The boot workflow's OVMF UEFI smoke and GRUB/Multiboot2 QEMU smoke jobs both passed. Exact run IDs and job-level evidence are in `docs/AI-DEVELOPMENT-LOG-2026-12-14-run53.md`.
- OVMF currently proves UEFI entry, UEFI allocator operation and initial memory-map discovery/normalization. It then fails closed because the ESP has no `KERNEL.EWI` and the production trust store is empty. The smoke gate explicitly requires that `EBS:DONE` is absent. ExitBootServices is implemented and unit-tested, but not yet reached in OVMF.
- The signed-image verifier is connected to the UEFI source path, but no production trust root is provisioned. The UEFI path still halts after successful ExitBootServices is reached in a future positive test; ELF segment loading and control transfer to the kernel are not implemented.
- Existing open PRs #55 and #64 were left untouched. This run used only the existing `main` ref: no branch creation/checkout, no PR, no force push, and no ref deletion.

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

The kernel now has per-process CR3 switching for two fixed Ring 3 slots, separate user mappings and per-slot syscall kernel stacks. The scheduler can switch between the bootstrap and those Ring 3 roots, but remains single-core and does not provide a general dynamic process/address-space manager, page-table reclamation or SMP TLB shootdown. The syscall entry/dispatcher and capability checks cover a limited set of operations and embedded user images; they are not a complete stable userspace ABI.

RAMFS is volatile: an embedded read-only base and bounded writable /tmp overlay do not provide durable files, journaling, crash recovery or encryption. The direct VirtIO block path contains a bounded QEMU read/write/flush/read-back/restore sequence, but it is not yet the persistent backing store for VFS or a production storage service.

The UEFI source path now has positive OVMF runtime evidence under a CI-only ephemeral trust root: signed image verification, ELF64 PT_LOAD planning, retry-safe `ExitBootServices`, final BootInfo map, segment copy/BSS zeroing and x86 compatibility transfer all pass, and the kernel reaches its early `RUNNING`/alive state. The tampered-image test rejects the payload before `ExitBootServices`. This does not provision a production trust root, enable firmware Secure Boot, or prove physical UEFI hardware compatibility.

The extended `qemu-boot-smoke.sh` is wired into CI and passes direct kernel, BIOS stage1, GRUB ISO, production UEFI fail-closed, interactive serial shell/RAMFS and VirtIO block read/write/flush/readback/restore checks. The VirtIO Runtime workflow also verifies that the raw disk image hash is unchanged after the write/flush/restore sequence. This is real QEMU block I/O, not a persistent filesystem. Networking is not NIC-backed; CellNet is not a proven multi-node runtime; AWOSA is not a complete service supervisor; AYUI is not a complete native desktop; AOSIN build success is not end-user disk installation. ARM64/RISC-V runtime and physical hardware remain unvalidated.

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

## Historical exact-main validation snapshot (2026-12-13)

- Validated code head: `651252ffc53ba9abe7e6d9f998df77e9414ca1ab`.
- All seven substantive workflow families passed: CI Pipeline, Quality Gate, Cloud Security, Multi-Architecture Images, AOSIN installers, VirtIO Runtime and Bootable Image Pipeline.
- Quality Gate: 772 passed / 0 failed across 59 suites; workspace format/check/tests/Clippy, product-core evidence and UEFI-target check/Clippy passed.
- OVMF proves UEFI entry, allocator, memory-map and BootInfo setup, Simple File System lookup and the expected missing-kernel-file outcome. It then correctly refuses boot because the production trust root is empty.
- The image pipeline still does not package a signed `KERNEL.EWI`; `ExitBootServices` and the final kernel transfer remain absent. VirtIO QEMU evidence is device exposure plus kernel boot, not durable block I/O. Multi-Architecture Images still emits x86_64 BIOS/UEFI only. No physical hardware was tested.

## Historical next development cycle (updated 2026-12-13)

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

## Historical exact-main validation snapshot — 2026-12-15

Validated source commit: `e4cd0e813841cfcfb13b9341e07e3f2652aa3a72`.

All seven GitHub Actions workflow families passed on that exact source commit. The Quality Gate ran 798 tests across 59 Rust test targets with zero failures; formatting, workspace check/Clippy and UEFI application check/Clippy passed. Seven volume-scan tests were confirmed in the executed workspace test log.

The UEFI OVMF test still intentionally fails closed after validating UEFI entry, allocator and memory map: the kernel image is absent from the ESP and the production trust root is not configured. `ExitBootServices` and kernel control transfer are not reached. The separate GRUB/Multiboot2 ISO test reached the kernel alive marker. VirtIO QEMU proved device exposure and kernel boot coexistence, not block I/O or persistence.

The image workflow currently emits x86_64 artifacts only. ARM64/RISC-V, physical hardware, end-user disk installation, durable storage, NIC-backed networking, Ring 3 isolation and a fully operational native desktop remain unvalidated.


## Run 88 checkpoint — 2026-12-29

Validated source head: `0b20c82f192d6cf218e23ab61870fec5db788799`. The storaged authenticated dispatcher now binds sessions to a non-zero caller ID, rejects mismatches before storage I/O, and uses RustCrypto `verify_slice` for MAC verification. New identity tests pass.

Exact-source CI, Quality, Cloud Security, Multi-Architecture, AOSIN and VirtIO workflows passed. The VirtIO QEMU run passed AWEFS format/write/flush, same-disk reboot/remount/readback and three crash boundaries (journal flush, data flush and recovery journal-clear flush). The Bootable Image Pipeline was queued behind a prior run at this checkpoint.

This does not yet provide a kernel-derived caller identity adapter, userspace storaged process, authenticated IPC, persistent VFS metadata/files, real File Manager enumeration, NIC-backed networking, complete hardware-backed AYUI, safe end-user disk installation, production Secure Boot or physical-hardware validation. See [Run 88](docs/AI-DEVELOPMENT-LOG-2026-12-29-run88.md).

## Run 93 checkpoint — 2026-12-31 (corrected by Run 94)

The boot registry was added and the shell snapshot was connected, but current source registers process 1 as Runnable and the kernel-core Cell as Starting. It does not dispatch the supervisor or publish current-process identity. The earlier Running/Healthy wording was incorrect. Exact-head QEMU evidence and all seven CI workflow results are recorded in [Run 94](docs/AI-DEVELOPMENT-LOG-2027-01-01-run94.md).
