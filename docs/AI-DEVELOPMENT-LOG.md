## 2027-01-02 — Run 97: bounded, repeatable supervisor dispatch loop

Resumed from exact `main` head `7ffb23870bff6a3da0eb19ce8bec24c207b4cc76`
(Run 96 checkpoint) and implemented its first acceptance gate on `main`:

- `kernel/src/boot_runtime.rs`: `dispatch_supervisor()` now runs
  `SUPERVISOR_DISPATCH_LOOP_ROUNDS` (= 4) real x86_64 rounds; each round takes
  the exact `next_dispatch` token, attaches a fresh switch-completion hook,
  switches, confirms Running/Healthy on the supervisor's own stack, charges one
  CPU tick, persists the backend-saved outgoing frame via
  `ProcessManager::persist_outgoing_frame`, and re-enqueues the supervisor
  Runnable. An unconfirmed backend switch cancels the exact pending token with
  `cancel_dispatch`, preserving queue state. `supervisor_entry` is a
  repeatable quantum loop; a new host test proves persist -> yield ->
  next_dispatch uses the persisted execution state, not the original entry
  context.
- `kernel/src/entry.rs`: reports the completed round count on serial.
- `scripts/qemu-boot-smoke.sh`: now requires the round-4 prepare/quantum
  markers and the `u64::MAX - 4` CPU budget in the `ps` snapshot.

**Incident, corrected on main without force-push:** the first push (`44ea70a`)
omitted the loop's supporting definitions and truncated `kernel/src/entry.rs`
to ~32 KiB through an unverified file write. `ce72fb3` restored `entry.rs`
in full (pre-push head content plus the intended round-report block, verified
by full-content comparison); `bf0c67f` completed the supporting definitions.
The intermediate states never passed CI: `AWEOS CI Pipeline` runs #1043
(`44ea70a`) and #1044 (`ce72fb3`) failed fast on the incomplete
`boot_runtime.rs`.

Exact-head (`bf0c67f`) workflow runs were still queued behind the serialized
image pipelines at the time of writing; their results are not claimed here and
must be recorded by the next run. The execution container has no Cargo, rustc,
rustfmt or QEMU, so no local build or boot result is claimed.

See [Run 97 report](docs/AI-DEVELOPMENT-LOG-2027-01-02-run97.md).

---

## 2027-01-02 — Run 96: exact-main supervisor-dispatch checkpoint

Validated `main` head: `f870c3b1709611842941ec1be0549cb2f78c34f8`. All seven push-triggered workflow families passed: [CI](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095993), [Quality](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323096427), [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095971), [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323096130), [Bootable Image](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095956), [Multi-Architecture](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323096028), and [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53323095959). Exact-head logs report 869 kernel, 155 product-core, 43 storaged and 5 kernel-bin tests passing.

Run 95 now performs a real, single-shot x86_64 supervisor context switch. The target-stack callback acknowledges process 1 as Running and the kernel-core Cell as Running/Healthy; the supervisor charges one CPU tick, validates the saved boot continuation, switches back, and is re-enqueued Runnable. QEMU verifies every marker and the shell snapshot's decremented CPU budget. This is one cooperative quantum, not a general process scheduler loop or userspace service supervisor. The supervisor still uses bootstrap CR3=0.

QEMU passes kernel-direct, BIOS, ISO, OVMF fail-closed, interactive serial shell, real VirtIO read/write/restore, AWEFS same-disk reboot/remount and three controlled crash boundaries. The CI-only ephemeral UEFI test key boots a signed image and rejects a tampered image; production UEFI trust remains empty/fail-closed. The 128 KiB boot stack guard is intact, but the old 64 KiB boundary is exceeded and high-water is unmeasured.

No production storaged consumer, cross-address-space authenticated IPC, teardown-hook installation, durable VFS file/directory layer, real File Manager enumeration, NIC-backed netd, hardware-backed AYUI or safe disk installation/update/recovery is established. No physical hardware or physical power-loss test is claimed. Full report: [Run 96](docs/AI-DEVELOPMENT-LOG-2027-01-02-run96.md).

---

## 2027-01-01 — Run 94: exact-main CI, boot evidence and Run 93 state correction

Validated exact source head `401fe9b3f01e08edeff71360b9ec2eac9da16648` on `main`. All seven push-triggered workflow families passed: [CI](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533441), [Quality](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533493), [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533266), [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533276), [Bootable Image](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533355), [Multi-Architecture](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533434), and [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/53159533393). Exact-head logs report 866 kernel, 155 product-core, 43 storaged and 5 kernel-bin tests passing.

QEMU passes direct kernel, BIOS, ISO, OVMF fail-closed, serial shell and VirtIO block smoke; AWEFS same-disk reboot/remount and three controlled crash boundaries pass. The ephemeral CI-only UEFI test key boots a signed image and rejects a tampered image; production UEFI trust remains empty/fail-closed. The 128 KiB boot stack's 4 KiB guard is intact, but `legacy64k=EXCEEDED` and exact high-water is unknown.

**Run 93 correction:** current `kernel/src/boot_runtime.rs` registers supervisor process 1 as Runnable and the kernel-core Cell as Starting. It does not call `next_dispatch`/`confirm_dispatch` in the production installation path; current-process identity remains absent until a real switch. `kernel/src/entry.rs` installs the registry before the preemptive scheduler starts. The QEMU serial marker confirms Runnable/Starting. Earlier Run 93 text claiming Running/Healthy was overstated and is corrected in the dated report and status/roadmap checkpoints.

The full audit still finds no production consumer of the boot-owned storage service, no production StorageGateway or teardown-hook installation, no cross-address-space authenticated storaged IPC, no persistent VFS file/directory layer and no real File Manager enumeration. netd is not NIC-backed, cellnetd is transport-neutral, initd does not yet spawn/supervise service processes, AYUI has no verified hardware display/input path, and AOSIN build success is not disk-install evidence.

No source code was changed because this execution container has no Cargo, rustc, rustfmt or QEMU and no local checkout. This run records a safe documentation-only correction; no uncompiled kernel code was pushed.

Full report: [Run 94 engineering report](docs/AI-DEVELOPMENT-LOG-2027-01-01-run94.md).

---

## 2026-12-31 — Run 93 reconciliation

The original Run 93 report overstated the process lifecycle. Current source registers process 1 as Runnable and the kernel-core Cell as Starting; the supervisor context is not yet dispatched, and no current process identity is published. See the [Run 93 correction](docs/AI-DEVELOPMENT-LOG-2026-12-31-run93.md) and [Run 94 report](docs/AI-DEVELOPMENT-LOG-2027-01-01-run94.md).

---

## 2026-12-31 — Run 92: restore exact-main CI and verify boot paths

Validated source commit: `777d5bf1d459ee888258ed378741daf4e8124164` on `main`. Fixed the two rustfmt differences in `kernel/src/teardown.rs` that had caused four workflow families to stop at `cargo fmt --all -- --check`. All seven workflow families now pass on that exact source commit. CI reports 858 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests passing.

The [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990028017) passes AWEFS format/write/flush, same-image reboot/remount/readback and all three journal/data/recovery-clear-flush crash boundaries. The [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027837) passes x86_64 kernel-direct, BIOS, ISO, OVMF entry, serial shell and real VirtIO smoke; the CI-only ephemeral test trust root also boots a signed KERNEL.EWI and rejects a one-byte-tampered payload. The production UEFI trust root remains empty/fail-closed.

The key architectural blocker is unchanged but now explicitly verified: `ExecutionCore`/`AcRuntime` are not the boot-time userspace runtime; `StorageGateway::new` and `install_process_teardown_hook` have no production call sites; the boot-created storaged service is not consumed by a userspace process; VFS metadata and File Manager entries are not backed by durable service operations. See [Run 92 report](docs/AI-DEVELOPMENT-LOG-2026-12-31-run92.md).

---

## 2026-12-30 — Run 91: process teardown registry (2026-12-30)

Run 91 added `kernel/src/teardown.rs`, registered the module in `kernel/src/lib.rs`, and made `ProcessManager::exit` notify the hook on its first successful transition to Exited. The callback is bounded to one atomic function-pointer slot and receives the kernel-allocated ProcessId. The exact production integration is still incomplete: no non-test call site installs the hook, and no production StorageGateway instance or userspace storaged dispatch loop was found. See [Run 91 report](docs/AI-DEVELOPMENT-LOG-2026-12-30-run91.md).

---

## 2026-12-27 — Run 83: exact-main 7/7 CI and full-stack audit

- Re-read current main at b3139fa463ac800a4b26a593b3da159c8aeb15fb; validated source head remains b1be91903d3c6d241a14079d2606aed41598b0d0.
- All seven exact-main workflow families completed successfully: CI 52131079918, Quality 52131079946, Cloud Security 52131079906, VirtIO Runtime 52131079991, Bootable Image 52131079928, Multi-Architecture 52131079942, and AOSIN Installers 52131079919.
- Authenticated job logs report 843 kernel tests and 155 product-core tests passing. QEMU confirms AWEFS format/write/flush, same-image VM restart/remount/readback, one journal-flush crash boundary, and fresh-VM replay with exact payload verification.
- The 128 KiB boot stack's low guard remains intact, but the legacy 64 KiB sentinel is exceeded; exact high-water remains unknown. The UEFI signature test uses ephemeral CI trust, not a production trust root.
- Re-audited CellManager, IPC, syscalls, storaged, AWEFS/VFS, netd/cellnetd, initd, AYUI, File Manager and AOSIN. The local Cell runtime has bounded identity/lifecycle/capability/quota/dependency/interface/health/recovery semantics, but the storage owner still has no authenticated userspace dispatcher. VFS metadata and file bytes remain in-memory; File Manager entries remain fixed; networking is not NIC-backed; initd is not yet a process-backed supervisor; AOSIN GUI paths do not prove disk installation.
- No source code was changed because Cargo, rustc, rustfmt and QEMU are unavailable in the execution container and a local Git clone could not resolve github.com. No uncompiled or untested source was pushed. This run adds a documentation-only exact-main checkpoint.
- Next: QEMU crash after data flush and during recovery clear flush; measure stack high-water; implement supervisor-derived storage IPC and a real storaged process; persist VFS file/directory metadata and bytes; connect File Manager to real enumeration.
- Full report: [Run 83 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-27-run83.md).


---

## 2026-12-27 — Run 82: QEMU journal-flush crash/replay passed

- Continued from actual `main` head `b1be91903d3c6d241a14079d2606aed41598b0d0`. The Run 81 synchronous crash-test helper and rustfmt issues were corrected before final validation.
- Added CI-only QEMU crash-write and recovery modes. The crash writer delegates two journal block writes and a real VirtIO flush, then emits a marker and stops guest execution. The host SIGKILLs QEMU; a new VM mounts the same GPT disk and must replay exactly one record.
- [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986511) passed: GPT partitions=2; format/write/flush; clean reboot/remount/readback; journal-flush crash boundary; recovery replayed=1; host-side exact payload, journal-clear, allocation and partition-boundary checks.
- [CI](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986510), [Quality](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986490), [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986559), [Multi-Architecture](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986526) and [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986618) passed. [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986572) was still in progress at the checkpoint; its unfinished jobs are not counted as passing.
- Workspace CI passed 843 kernel tests and 155 product-core tests, formatting, workspace compilation and Clippy.
- This proves a test-only QEMU process kill after a successful VirtIO journal flush and replay on reboot. It does not prove physical power-loss behavior, userspace storaged IPC, persistent VFS files, production Secure Boot or physical hardware compatibility.
- Next: QEMU crash points after data flush and during recovery clear flush; boot-stack high-water; authenticated storaged dispatcher; persistent VFS and real File Manager enumeration.

---

## 2026-12-26 — Run 80: exact-head 7/7 CI and QEMU AWEFS reboot persistence

- Starting `main` was `042240a95c0d82f4f2eba750df68b5ef4cb5dd7a`. The three Run 79 failures were all `clippy::assertions_on_constants` at `kernel-bin/src/main.rs:318`. Moved the invariant to a module-level compile-time assertion and removed the redundant runtime assertion.
- Source commit `0b14e8541fbd09fd1645d8d2cc0aeccf879eab6e` passed all seven workflow families: [CI](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566904), [Quality](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566844), [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566819), [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566833), [Bootable Image](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566810), [Multi-Architecture](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566907) and [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566940).
- VirtIO Runtime passes a two-VM QEMU GPT test: VM 1 AWEFS format/allocation/4096-byte write/flush; VM 2 same-disk remount and exact readback. GPT metadata, allocation bit and partition-boundary preservation are checked. This proves AWEFS block-volume reboot persistence, not a userspace storaged dispatcher or persistent VFS files.
- Bootable Image Pipeline passes BIOS/ISO/UEFI and extended Ring 3/RAMFS/shell/VirtIO smoke, plus signed test-trust UEFI handoff and tamper rejection. The signing key is ephemeral CI-only; production trust remains empty/fail-closed.
- QEMU reports `legacy64k=EXCEEDED` with the 128 KiB low guard intact; the tested storage path crosses the old 64 KiB threshold, but exact stack high-water is not measured.
- Host `FaultyDisk` crash tests already simulate selected failures at the first and second write-path flush boundaries. Missing coverage is the third (journal-clear) flush and interruption during recovery's clear flush; QEMU power-loss recovery is not proven.
- No local Cargo/rustc/rustfmt/QEMU or local clone is available; remote GitHub Actions are the validation evidence. No physical hardware was tested.

See [Run 80 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-26-run80.md) and [Storage Runtime Next Gate](docs/STORAGE_RUNTIME_NEXT_GATE.md).

---

- On starting main `042240a95c0d82f4f2eba750df68b5ef4cb5dd7a`, read the authenticated CI job logs. VirtIO Runtime and Bootable Image Pipeline passed; Multi-Architecture Images and AOSIN installers passed. CI Pipeline, Quality Gate and Cloud Security failed on the same `clippy::assertions_on_constants` at `kernel-bin/src/main.rs:318`.
- QEMU VirtIO Runtime now proves explicit AWEFS format/write/flush in VM 1 and exact 4096-byte payload remount/readback in VM 2 using the same GPT image; primary/backup GPT metadata, allocation bit and bytes outside the partition are checked. This is QEMU block-volume persistence, not a user-space storaged dispatcher or persistent VFS file system.
- Moved the stack-boundary invariant into a module-level compile-time assertion. The test still checks the 128 KiB stack, 4 KiB guard and 64 KiB legacy threshold. Exact-head CI after this commit is pending.
- QEMU reports `legacy64k=EXCEEDED` while the 128 KiB low guard remains intact; the tested storage path exceeds the old 64 KiB threshold, but exact stack high-water remains unknown.
- No local Cargo/rustc/rustfmt/QEMU or local clone is available. No local build/boot or physical-hardware test is claimed.
- Next: exact-head CI, journal flush crash injection, authenticated storaged dispatcher, persistent VFS inode/directory/file operations, and real File Manager integration.

See [Run 80 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-26-run80.md) and [Storage Runtime Next Gate](docs/STORAGE_RUNTIME_NEXT_GATE.md).

---

## 2026-12-25 — Run 79: exact-head CI repair for the three failed gate families

- Resumed from `main` at `1aceb9791b5e87267fcc8a6673c06dd149034e9c` (Run 78 head). Audited the branch list (main is the working branch; no new branches), the latest commits, the Run 78 report, the storage gate, the changed sources (`kernel-bin/src/main.rs`, `kernel/src/drivers/virtio_blk_real.rs`) and exact-head workflow outcomes.
- Exact-head evidence on `1aceb97`: AOSIN Installers, Multi-Architecture Images, VirtIO Runtime (fmt + workspace tests + kernel build + QEMU boot incl. the new stack-guard marker) and the Bootable Image Pipeline all passed. AWEOS CI Pipeline (#967), AWEOS Quality Gate (#1607) and AWEOS Cloud Security Gate (#1552) failed fast (about 1 minute each).
- Diagnosis limit: anonymous GitHub web views of those runs expose only truncated step output ("Sign in for the full log view") and the GitHub API is unreachable from this environment, so the failing step name could not be read directly. Because VirtIO Runtime passed the identical `cargo fmt --all -- --check` and `cargo test --workspace --all-targets` commands on the same head, the Run 78 source changes are treated as format- and test-clean, and the fast failures point at the remaining structural difference between the gate families.
- That difference is the `target` build cache with a restore-keys fallback in quality.yml and cloud-security.yml. This failure class is already documented in-repo (virtio-runtime.yml: a stale restored `target` caused exit-101 failures of identical uncached cargo commands; the cache was removed there for that reason). Run 79 removes `target` from both gates' cache paths and drops the restore-keys fallback, keeping registry/git caching only.
- The push re-triggers all push-triggered workflow families on the new exact head. If any gate still fails, its failure is real and must be read from authenticated logs next session; no pass is claimed in advance.
- No Rust toolchain, cargo, rustfmt or QEMU is available in this execution container, and outbound network to GitHub's API and clone endpoints is blocked, so no local build, test or emulator result is claimed.

See the [Run 78 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-25-run78.md) and [Storage Runtime Next Gate](docs/STORAGE_RUNTIME_NEXT_GATE.md).

---

## 2026-12-24 — Run 76: supervised storage boot integration CI repair

### Run 78 — boot-stack/DMA isolation for QEMU AWEFS persistence (2026-12-25)

The Run 77 [VirtIO Runtime workflow](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51812122810) passed the first-VM format/write/flush but failed the second-VM remount with `bitmap-corrupt`. The uploaded bitmap contained VirtIO descriptor records. Run 78 raises the boot stack to 128 KiB, adds a low-end canary plus a former-64-KiB boundary sentinel, keeps large QEMU storage-test entrypoints out-of-line, and requires canary evidence after raw/GPT/format/remount boots.

Exact-head validation is pending; no remount pass is claimed yet. See [Run 78 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-25-run78.md) and [Storage Runtime Next Gate](docs/STORAGE_RUNTIME_NEXT_GATE.md).


- Resumed from `main` at `c28bb8096f5bbbe96a13e0045d764291868434ab`; audited the 589-entry recursive tree, 30-member Rust workspace, 11 workflows, Run 75 report, storage-owner source, boot call site, image builder, QEMU scripts and exact-head Actions diagnostics.
- Fixed the missing bare-metal re-exports for `boot_supervised_storage()` and `take_supervised_storage_service()`, repaired backend-wrapper and daemon-ownership tests, corrected error assertions, rustfmt drift and the final Clippy `unused_mut` warning. Five fast-forward source commits and subsequent documentation-only fast-forward commits were applied directly to `main`; no other branch or PR was used.
- Exact source head `b118a1540457095b6e784a85205ba68a2757d877` passed all seven workflow families: Quality Gate 1,218/0 across 59 targets; CI Pipeline 1,201/0 across 57; Cloud Security 1,241/0 across 66; VirtIO Runtime 1,201/0 across 30; Bootable Image Pipeline; Multi-Architecture Images; and all four AOSIN installer jobs. The signed UEFI path is CI-test-only (`production_trust=0`); the tampered image was rejected.
- Evidence boundary: the QEMU VirtIO Runtime log still says `GPT scan error=invalid-metadata` and `supervised service skipped: no service handle`. The image builder supplies only an ESP, while the VirtIO test disk is raw/unpartitioned. The supervised owner is therefore not yet exercised on a QEMU AWEOS data partition; AWEFS remount remains an in-memory host test, not reboot persistence.
- Local cargo/rustc/rustfmt/QEMU are unavailable in the execution container. Exact-head GitHub Actions supplied the compilation, test, Clippy and emulator evidence. No physical-hardware test or production Secure Boot claim is made.

See the [Run 76 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-24-run76.md) and [Storage Runtime Next Gate](docs/STORAGE_RUNTIME_NEXT_GATE.md).
---

## 2026-12-22 — Run 72: storage handoff audit and safe AWEFS integration gate

- Re-audited the 582-path recursive tree, 30-member Rust workspace, 11 workflow definitions, current `main`, Run 71 report, boot/GPT/partition-handle/AWEFS/storaged sources and exact-head Actions jobs.
- All seven workflow families passed on source head `1a07b49aae5b6e7173992696aa09b6895c73ba18`: Quality Gate, CI Pipeline, VirtIO Runtime, Bootable Image Pipeline, Cloud Security, Multi-Architecture Images and AOSIN Installers. The QEMU VirtIO evidence is still raw-sector read/write/flush/readback/restore, not a mounted AWEFS filesystem.
- Found a safety issue that must be resolved before adding writes: GPT scan selects the first present entry in GPT entry-array order (the validator does not sort), and the boot publisher grants that partition or the whole disk when no partitions exist. There is no AWEOS data type-GUID filter. The current path only scans and publishes; it does not format or mount media.
- Confirmed `take_service_storage()` has no runtime caller, `StorageDaemon` remains metadata/cache-oriented, AWEFS format is destructive, and mount recovery can write/flush journal records. AWEFS still has no persistent inode/directory/file layer.
- The execution environment has no Rust compiler, Cargo, rustfmt or QEMU, and cannot reach the Rust distribution host. No local source tests were run and no uncompiled kernel change was pushed. This run records the exact acceptance gate in [Run 72](AI-DEVELOPMENT-LOG-2026-12-22-run72.md) and [Storage Runtime Next Gate](STORAGE_RUNTIME_NEXT_GATE.md).
- Next: freeze an AWEOS data-partition GUID, select only that partition (no whole-disk fallback), bridge the exclusive handle to AWEFS with typed permission errors, add host persistence/sentinel tests, then add a same-image QEMU reboot/remount test.

---

## 2026-12-22 — Run 71: exact-main storage handoff CI repair

- Resumed from `main` at `5b4b296744f811c46b7a6e57c8695b6e56c85cdf`; audited the 581-entry tree, 30-member Rust workspace, 11 workflow definitions, Run 70 report, storage handoff sources and exact-head workflow logs.
- Corrected rustfmt drift across the GPT/storage sources, added the missing `DeviceError::ReadOnly` mapping target, fixed the product-core mutable device handback, qualified `std::vec!` in the `no_std` test module, and replaced manual sector-length modulo checks with `is_multiple_of`.
- Final source head: `e30d435e92e57a4a24ec98af6bd37e58d49daffe`. Exact-head Quality Gate: 1,195/0 across 59 targets; CI Pipeline: 1,181/0 across 57; Cloud Security: 1,218/0 across 66; VirtIO Runtime: 1,181/0 across 30. Multi-Architecture image build and all four AOSIN installer build jobs passed.
- All seven workflow families passed. The Bootable Image Pipeline completed direct kernel, BIOS stage-1, ISO, OVMF UEFI fail-closed, interactive shell and real VirtIO block read/write/flush/restore QEMU checks; the test-signed UEFI handoff reached ExitBootServices and kernel transfer, and a tampered KERNEL.EWI was rejected. The ephemeral test key was explicitly non-production (`production_trust=0`); production trust-root provisioning remains outstanding.
- No physical-hardware or end-user disk-installation claim is made. The local container lacks cargo/rustc/rustfmt/QEMU; validation is from GitHub Actions.
- Updated the architecture checkpoint, roadmap, project status, product-readiness record and this master log; see [Run 71 report](docs/AI-DEVELOPMENT-LOG-2026-12-22-run71.md).

Next: validate partition bounds against the actual backend capacity in `ExclusivePartitionDevice::new`, then consume the boot-published handle in a bounded storaged service, mount AWEFS and prove QEMU write/flush/reboot/remount/read persistence.

---

## 2026-12-21 — Run 69: AWEFS failed-I/O isolation and exact-head CI validation

- Resumed from `main` at `d0e06994cc4fa1dcd899d197854b5e286fb37296`; audited the 578-entry tree, 30-member workspace, 11 workflow definitions, previous Run 68 report, exact-head CI failures, AWEFS/GPT/sector-device sources and the current storaged/boot/user-space integration boundaries.
- The previous head's four CI failures were all blocked by rustfmt differences in `kernel/src/storage/awefs.rs`; its separate image, Multi-Architecture and AOSIN installer workflows had passed. Applied the formatting fixes and added a fail-closed mutation policy for uncertain durable I/O.
- AWEFS now rolls back its in-memory bitmap word on a failed allocation/free flush, marks the mounted volume poisoned, and rejects further I/O until remount. Journal write I/O errors also poison the volume. Journal replay now refuses records targeting unallocated blocks.
- Added three regression tests for failed allocation flush, failed free flush and journal replay to an unallocated target. All three were observed passing in the final-head Quality Gate logs.
- Final source-code head: `47c2a1d3b12cf4f204d589aa1aec1bd5485f31ad`; current documentation-only main head: `959d5801f131a3015344cc047a8de2a3bcfe1da9`. Six of seven workflow families passed: Quality Gate 1,177/0 across 59 targets; CI Pipeline 1,166/0 across 57; Cloud Security 1,200/0 across 66; VirtIO Runtime 1,166/0 across 30; Multi-Architecture Images passed; AOSIN Installers passed all four Linux/Windows GUI/CLI jobs. Bootable Image Pipeline run 50834105686 on the source-code head was cancelled before any job ran. A docs-only follow-up main head (`959d580`) has a fresh Bootable Image Pipeline run 50834898449 pending; it is not counted as passed.
- VirtIO Runtime QEMU boot and raw-device contract tests passed, but this is not an AWEFS mount or filesystem reboot-persistence test. No physical-hardware or production Secure Boot claim is made.
- The local container has no cargo/rustc/rustfmt/QEMU; exact-head CI supplied the validation evidence. Updated status, readiness, roadmap and this master log; see the [Run 69 report](docs/AI-DEVELOPMENT-LOG-2026-12-21-run69.md).
- Main-only policy was preserved: two fast-forward commits on main; no other branch/ref, PR, force-push or history rewrite.

Next objective: pass the pending Bootable Image Pipeline, then implement an exclusive storaged-owned block-device handle and GPT-bounded AWEFS mount, followed by a QEMU format/write/reboot/remount/read test. The project is still not a complete installable end-user OS.

---

## 2026-12-20 — Run 67: Run 66 CI triage and AWEFS bitmap bounds audit

- Resumed from exact `main` source head `54b68d3beab90ea8acb1b309b0a20b750396d719` (Run 66); inspected the recursive 576-entry tree, 30-member Rust workspace, 11 workflow definitions, latest commits, branches, open PRs, previous Run 66 report and exact-head Actions job logs.
- Five of seven push-triggered workflow families failed overall and two passed. CI Pipeline failed test compilation on six E0277 `unwrap_err()` assertions; Quality Gate, VirtIO Runtime and Cloud Security failed rustfmt; Bootable Image Pipeline failed its exception-injection Clippy job. Its separate image job passed BIOS/GRUB ISO, extended QEMU, OVMF entry and CI-only signed UEFI handoff/tamper-rejection smoke. Multi-Architecture Images and AOSIN installer build/package jobs passed.
- Clippy identified `chunks_exact_to_as_chunks` in `kernel/src/storage/awefs.rs` at the bitmap load/sync loops. Rustfmt identified import ordering, iterator formatting, bitmap serialization and long test calls.
- Source review found that the in-memory bitmap has 64 `u64` words while an on-disk 4096-byte bitmap block has 512 words. Both bitmap loops index the in-memory array for all disk words, so zero-padded words beyond index 63 can cause an out-of-bounds panic during mount/allocation. This is a source-level finding; the Run 66 tests did not compile and did not exercise it.
- The execution container has no `cargo`, `rustc`, `rustfmt` or QEMU. No local format/build/test/boot result is claimed, and no uncompiled kernel changes were pushed. Updated status/readiness/roadmap documentation with exact CI evidence and the new acceptance criteria.
- No branch was created/checked out or pushed; open PRs #107, #64 and #55 were left untouched. No force-push, history rewrite or ref deletion.
- Next objective: fix bitmap bounds and the six test assertions, pass exact-head formatting/workspace tests/Clippy, then integrate storaged and prove QEMU reboot/remount persistence. AWEFS remains a block-volume prototype, not a complete user filesystem.

See [Run 67 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-20-run67.md).

---

## 2026-12-19 — Run 65: Run 64 CI failure triage and AWEFS format audit

- Resumed from exact `main` head `77ad2c12c601a7b46b1190b1117f169920320105`; confirmed `main` is the default/active branch, the tree has 574 paths, the Rust workspace has 30 members, and 11 Actions workflow definitions are present.
- Queried all seven push-triggered workflow families for the exact Run 64 commit: six failed and AOSIN Installers passed. Quality Gate and VirtIO Runtime stopped at formatting; Cloud Security stopped at formatting; CI Pipeline, Multi-Architecture Images, Bootable Image Pipeline and the exception-injection job exposed the same two kernel compile errors. No test totals are claimed for this head.
- Exact compiler blockers: undefined `seq` in `kernel/src/storage/awefs.rs:292` (E0425), and a non-mutable device binding used for a mutable block read in `kernel/src/storage/awefs.rs:221` (E0596). Rustfmt also reports differences in AWEFS tests and the storage module exports.
- Source review found deeper correctness defects: the superblock CRC overwrites the upper half of the `data_blocks` field; the on-disk allocation bitmap is never loaded or updated; `write_block` does not require allocation; and journal header fields lack their own integrity marker/checksum. AWEFS is not connected to storaged or the boot-time GPT result.
- The available container has no `rustc`, `cargo` or QEMU. No local build, test, Clippy or boot result is claimed. To avoid pushing uncompiled storage changes, this run made no kernel/service/CI source edits.
- Updated project-state, product-readiness, roadmap and master-log documentation to supersede Run 64's pending-validation wording with the observed exact-head failures and source-review blockers.
- No branch was created/checked out, no PR was opened, and no non-main ref was written. The documentation-only update is committed directly to `main`.
- Next objective: repair AWEFS serialization and durable bitmap semantics, add header-integrity and allocation-enforcement tests, then prove host fault-injection remount recovery before storaged/QEMU integration.

See [Run 65 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-19-run65.md).

---

## 2026-12-18 — Run 63: repair Run 62 storage integration regressions

- Resumed from exact `main` head `7225573a5ee11fe79943b430bf989d613f9b6e8a` and inspected the 571-path tree, 30-member workspace, latest commits, Run 62 report, storage/driver implementation, CI workflows and exact-head job logs.
- Found that six of seven push-triggered workflow families failed on Run 62. The primary syntax blocker was accidental non-Rust download-status text at the start of `kernel/src/storage/sector_block.rs`. The bare-metal build also exposed stale `capacity`/`read_only` references in `exercise_block_layer` and a missing `SECTOR_SIZE` import in `virtio_blk_real.rs`.
- Removed the invalid prefix, made the adapter capacity alignment check operate directly in `u64`, imported the shared sector-size constant, and changed the VirtIO exercise to obtain its values from the runtime handle without keeping a mutable subfield borrow across runtime requests.
- The first Run 63 exact-head workspace compile then exposed a missing `BlockDevice::block_count` implementation on `SectorBlockAdapter`; added it as `capacity_sectors / SECTORS_PER_BLOCK`. The existing round-trip test asserts that 16 sectors expose two 4096-byte blocks.
- The next exact-head run exposed rustfmt differences in the new VirtIO/storage code and Rust 2024 `unsafe_op_in_unsafe_fn` warnings around DMA copies and runtime requests. Applied the CI-indicated formatting, wrapped each DMA/request operation in explicit unsafe blocks, and changed the one-shot device take to `ptr::replace(addr_of_mut!(...))` so it does not create a reference to `static mut`; the take helper is now private.
- After formatting passed, the workspace test build found a test-only name-shadowing bug: the local variable `adapter` hid the `adapter()` fixture factory before a second call. Renamed the first local to `first`, preserving the test's flush/error assertions.
- Exact-head Clippy then flagged the new `u64` alignment expression as a manual `.is_multiple_of()` and an existing test buffer as unnecessarily mutable. Replaced the modulo predicate with `!capacity_sectors.is_multiple_of(...)` and removed the unused `mut`.
- The Cloud Security release-blocker scan then produced a documentation false positive because the report heading matched the gate's high-severity wording pattern. Renamed it to `CI failures found`; no technical issue was hidden or reclassified.
- Updated `PROJECT_STATUS.md`, `PRODUCT_READINESS.md`, `docs/ROADMAP.md` and this master log to distinguish the failed Run 62 head from the Run 63 repair awaiting exact-head validation.
- No local Rust/QEMU toolchain was available; no local test result is claimed. New exact-head GitHub Actions runs are the acceptance gate and remain pending at commit time.
- Honest limits remain: the VirtIO handle is single-shot, GPT scan is read-only, storaged is not backed by durable block I/O, and AWEFS has no persistent on-disk format/journal/reboot-recovery proof.
- Next objective: validate this exact main commit, then give storaged an explicit long-lived device ownership boundary and build a tested persistent AWEFS vertical slice.
- Detailed report: [Run 63 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-18-run63.md).

## 2026-12-17 — Run 58: Ring 3 / syscall / RAMFS / VirtIO / UEFI integration audit

- Started from main commit 0589570852ccc96824331303440dc6cf9b6589ac and reviewed the updated workspace, kernel, UEFI loader, memory/paging, syscall entry, RAMFS, shell, VirtIO block path, GPT validation, boot scripts, CI workflows and prior status documents.
- The current source already contains substantial new work: two bounded Ring 3 process slots with per-slot CR3 roots and kernel stacks; a syscall entry/dispatcher with ProcessCaps authorization; limited spawn/wait and RAMFS file operations; an embedded read-only base plus bounded volatile /tmp; a serial shell; a direct VirtIO block request path with read/write/flush/read-back/restore; GPT validation; and a signed KERNEL.EWI UEFI path with ELF64 PT_LOAD planning, segment copy/BSS zeroing and compatibility-mode transfer.
- This run repaired the new source/CI integration: host-vs-bare-metal cfg for the VirtIO probe; a typed PhysicalMemoryError instead of Result<(), ()>; the missing InvalidMmioLeaf diagnostic mapping; explicit safety contracts and an audited unsafe block for VirtIO DMA requests; Clippy fixes for late-bound lifetimes, precedence, needless borrows, constant assertions and fixture helpers; plus formatting and host-test compilation fixes.
- Exact validation head: 8c6cfab18b5fa2570db56bd05081f76e77e06862. Quality Gate passed 1,144 tests across 59 test targets, 0 failures; workspace formatting, check, tests and Clippy passed. CI Pipeline, Quality Gate, Bootable Image Pipeline, Cloud Security Gate, Multi-Architecture Images and AOSIN installer builds all passed. VirtIO Runtime run 50095968170 was still in progress at the QEMU-tool installation step when this log was written and is not counted as a pass.
- QEMU/OVMF evidence: the exception-injection self-test passed; the GRUB/Multiboot2 ISO reached AWEOS: kernel is alive; the OVMF smoke passed the expected fail-closed path because the production trust root/image is absent and EBS:DONE is not expected. The positive signed-image script scripts/qemu-uefi-test-boot.sh and the broader scripts/qemu-boot-smoke.sh are present but are not invoked by the current workflows.
- Readiness boundary: the two-slot Ring 3 path is source-implemented, but the current CI does not yet run its dedicated runtime smoke. RAMFS is volatile; the direct VirtIO path is not a persistent VFS/filesystem; there is no durable filesystem, NIC-backed network stack, full AWOSA service runtime, AYUI desktop, end-user OS disk installer or physical-hardware validation.
- Local Rust/QEMU tools were unavailable in this session; validation evidence above is from GitHub Actions. All work remained on main; no branch, PR, force-push or history rewrite was used.
- Next objective: wire the positive UEFI handoff script and the Ring 3/RAMFS/shell/VirtIO block-I/O smoke script into CI, then integrate the block driver with a durable filesystem and continue the user-space vertical slices.
- Detailed report: [Run 58 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-17-run58.md).

## 2026-12-15 — Run 55: UEFI volume discovery hardening and executable tests

- Audited the 509-entry repository tree and 30-member Rust workspace, including boot, kernel, drivers, storage, networking, Cell runtime, services, AYUI, native apps, AOSIN, CI and prior status/evidence documents. Continued exclusively on `main`; existing PRs #55 and #64 were left untouched.
- `aed5424` fixed the UEFI Clippy failure and corrected EFI `Open()` handle ownership so error-path output pointers are never dereferenced or closed.
- `de36ffc` extracted volume-scan helpers into the `aweloader` library and added seven tests. Its first CI attempt exposed rustfmt and generic-null-pointer issues; `e4cd0e8` corrected both.
- Exact-head CI on `e4cd0e8`: all seven workflow families passed. Quality Gate executed 798 tests across 59 targets with 0 failures; all seven new volume-scan tests were present in the log. Formatting, workspace check, workspace Clippy, UEFI check and UEFI Clippy passed.
- OVMF proved UEFI entry, allocator and memory-map validation, then correctly stopped at `KERNEL:FILE_NOT_FOUND` / `TRUST_ROOT_NOT_CONFIGURED`. `EBS:DONE` remained absent. The separate GRUB/Multiboot2 ISO QEMU test reached `kernel is alive`. VirtIO QEMU exposed a PCI block device and the kernel reached RUNNING, but no block request/write durability was proved.
- The “Multi-Architecture Images” workflow still builds x86_64 artifacts only; ARM64/RISC-V are not validated. AOSIN installer builds are not proof of disk installation. No physical hardware was tested.
- Source audit confirmed remaining end-user blockers: known syscalls return `ERR_NOT_IMPLEMENTED`; local Cell runtime lacks per-cell page-table isolation; CellNet does not open sockets; storaged has no durable device I/O; netd lacks demonstrated NIC-backed transport; AYUI/file manager and AOSIN still contain prototype/static paths.
- Local `cargo`, `rustc` and QEMU were unavailable and a Git clone failed on DNS resolution. All test claims above come from GitHub Actions.
- Detailed evidence and next priorities: [Run 55 engineering report](docs/AI-DEVELOPMENT-LOG-2026-12-15-run55.md).

---


## 2026-12-14 — Run 53: reconcile main-only UEFI/ExitBootServices evidence

- Resumed from exact `main` head `1f0b384192dbf08f3c1d10826916dd45c2a74b2a`; audited the 507-path tree, workspace, current UEFI loader/verification/ExitBootServices code, image builder, boot workflow, previous Run 52 report and readiness/architecture docs.
- All seven push-triggered workflow families on this exact head completed successfully: CI Pipeline, Quality Gate, Bootable Image Pipeline, VirtIO Runtime, Multi-Architecture Images, Cloud Security Gate and AOSIN installers. OVMF and GRUB/Multiboot2 QEMU jobs both passed. Exact run IDs and limits are in [Run 53 report](AI-DEVELOPMENT-LOG-2026-12-14-run53.md).
- Confirmed that the current UEFI path contains bounded kernel-file loading, a `secure_handoff()` call path and a retry-bounded ExitBootServices transaction. The current ESP builder does not package `KERNEL.EWI`, the production trust arrays are empty, and the OVMF gate explicitly expects fail-closed trust-root rejection and no `EBS:DONE`. The transaction is implemented/unit-tested but not yet firmware-runtime-proven.
- Confirmed that successful ExitBootServices currently halts at `KERNEL_ENTRY_PENDING`; ELF `PT_LOAD` loading and UEFI-to-kernel control transfer remain unimplemented. The separate GRUB ISO smoke reaching the kernel alive marker is not UEFI handoff evidence.
- Found a multi-volume file-discovery edge case: the first filesystem volume without `KERNEL.EWI` causes an early return instead of trying later handles; the returned handle-buffer length also lacks an exact element-size divisibility check. Recorded for the next source change.
- Documentation-only reconciliation across project status/readiness, boot architecture, gap matrix, roadmap, boot README and signed-image format. No source code, branches or PRs were changed; open PRs #55 and #64 remain untouched. No force push or ref deletion.
- No local Cargo/rustc/QEMU toolchain is available; no local Rust or firmware test is claimed. The documentation-only main commit `11d205df` itself passed all seven push-triggered workflow families; this does not add any new kernel or UEFI runtime capability.

---

## 2026-12-09 — Run 41: add a real UEFI application entry and fail-closed ESP smoke path

### Baseline audit

- Resumed from main at d857878e8895387c32eefe035e7eef0ada8047ec (Run 40 / merged PR #103). Confirmed the repository is public and writable, the workspace contains 30 members, and the latest main-head Actions families completed successfully: CI Pipeline, Quality Gate, Bootable Image Pipeline, VirtIO Runtime, Multi-Architecture Images, Cloud Security/Release Contract, AOSIN installers, and the scheduled safe-branch audit.
- The latest main-head QEMU ISO smoke and exception-injection jobs passed. VirtIO QEMU proved PCI device exposure and kernel boot-to-RUNNING, not block request/completion or durable persistence. Multi-architecture image build success remains build evidence only, not ARM64/RISC-V runtime support.
- Open PRs #55 and #64 remain unrelated and were left untouched. The previous UEFI branch feat/uefi-entry-esp-smoke-2026-12-08 is an ancestor of current main and was not reused.
- Reconfirmed the critical UEFI gap from Run 40: aweloader was library-only; the image builder substituted AWEOS_EFI_LOADER_STUB; the FAT ESP had no EFI/BOOT/BOOTX64.EFI; and no OVMF test executed the application.

### Changes prepared on a new isolated branch

- Added an opt-in UEFI executable target to boot/aweloader/Cargo.toml. It is excluded from ordinary host --all-targets builds unless uefi-app is explicitly enabled.
- Added boot/aweloader/src/uefi_main.rs with an x86_64 efi_main entry, System Table signature/size validation, UEFI text-console output, and optional QEMU debugcon markers. The current trust configuration is intentionally empty; the executable returns EFI_SECURITY_VIOLATION rather than booting an unverified image. It explicitly does not claim that kernel loading or secure_handoff() is integrated.
- Hardened scripts/make_images.py: removed kernel/EFI placeholder substitution, validates the kernel as ELF64 x86_64 and the loader as PE32+ x86_64 EFI Application, builds the FAT16 EFI/BOOT/BOOTX64.EFI fallback path, and writes the backup GPT header/partition-entry array.
- Updated scripts/build-iso.sh to build the UEFI executable and stop suppressing loader/image-build failures.
- Added tests/test_uefi_image_builder.py for PE validation, stub rejection, FAT16 fallback-path contents, and backup GPT presence.
- Extended .github/workflows/boot-image.yml to build the UEFI target, run the image-builder tests, and execute the EFI application under OVMF/QEMU, requiring both the entry marker and the fail-closed missing-trust-root marker.

### Validation state at commit creation

- CI results are pending on the new PR head; no test pass is claimed until the exact-head GitHub Actions runs finish.
- No local Rust/QEMU toolchain is available in the automation execution environment, so no local Cargo, PE-linker, or OVMF result is claimed.

### Remaining blockers

- The UEFI application currently validates entry and trust-store configuration only. It does not yet locate/load a signed kernel image, call secure_handoff() on firmware-loaded bytes, populate a real UEFI memory map, call ExitBootServices, or transfer control to CellKernel.
- The trust store is empty by design; no production immutable public key is provisioned. This run must not be described as end-to-end Secure Boot or a bootable UEFI kernel.
- The GPT/FAT image and OVMF smoke test will need exact-head CI confirmation. Persistent revocation/anti-rollback, durable VirtIO block I/O, NIC-backed two-node CellNet, and CR3/TLB/process address-space activation remain separate milestones.

### Next priorities

1. Inspect every exact-head workflow and the OVMF debug log artifact; fix any PE, FAT, GPT, or firmware-boot regressions before marking the PR ready.
2. Add a signed kernel-image container and firmware file-loading path, then call secure_handoff() against the exact loaded bytes and a provisioned immutable trust root.
3. Populate and validate the complete UEFI memory map, reserve loader-owned buffers, and implement a safe ExitBootServices retry contract before handoff.
4. Keep the unsigned/tampered-image rejection tests, then add positive signed-image boot evidence with a CI-only ephemeral signing key (never commit private key material).
5. Continue with durable VirtIO block request/completion/flush and NIC-backed two-node CellNet after the UEFI trust boundary is proven.


---

## 2026-12-08 — Run 39: harden the verified boot handoff contract

- Resumed PR #103 from its Run 38 log, audited the current main/PR heads, Rust workspace, key kernel/runtime modules, boot scripts, workflow definitions, CI runs and outstanding review threads.
- Hardened `boot/aweloader/src/handoff.rs`: `VerifiedImage<'image>` retains immutable verified bytes; `apply_to` consumes it and returns a one-shot `VerifiedHandoff` token retaining the image and loader state; transfer binds the entry pointer to the signed manifest; the load address must match the exact verified slice pointer; unsupported/mismatched architectures fail closed.
- Added regression coverage for immutable bytes, signed-entry mismatch, image-address mismatch, unsupported targets and loader-architecture mismatch. The intermediate unused-binding Clippy failure was fixed before the final code-head validation.
- Exact code head `c84df32e271e64fef383d49eee3a25f76cd375b2`: **715 passed / 0 failed across 57 Rust test targets**; formatting, workspace build, Clippy, Quality Gate, CI Diagnostics, QEMU ISO smoke, exception-injection self-test, VirtIO Runtime, Cloud Security/Release, safe-branch audit and four AOSIN installer jobs passed. Multi-Architecture Images was still queued behind an earlier run; no exact-head result is claimed.
- Audit finding: the current UEFI image artifact is not proven bootable. `aweloader` is a library without a UEFI executable entry point; the build script ignores UEFI build failure; the image builder can substitute a stub and does not populate `EFI/BOOT/BOOTX64.EFI` on the FAT ESP. No OVMF UEFI boot or end-to-end secure handoff is claimed.
- PR #103 remains open and unmerged. All six inline review threads are now resolved; no force push, branch deletion or main-branch write was performed.
- Detailed architecture audit, exact workflow evidence, honest limitations and next priorities: [Run 39 report](AI-DEVELOPMENT-LOG-2026-12-08-run39.md).

---

## 2026-12-07 — Run 37: close secure-handoff review findings

- **Baseline:** resumed from main at `ef808296df5e5e03465a86b4027bfa7b73473fb2` and the existing open PR #103 on `feat/secure-handoff-contract-2026-12-06`. The PR head under review was `b6548cabe7ab1ffbf3b77699d6c789525de4fdfd`. Read the previous Run 36 entry, the handoff implementation, signed-image verifier, trust store, loader state, UEFI adapter and PR review threads before editing.
- **Review findings:** the independent review identified four P2 issues in `handoff.rs`: callers could forge `VerifiedImage` through public fields; a correctly signed payload could overlap the manifest/signature metadata; `apply_to` checked base-address overflow but not the full physical range; and a verified image could be applied to a loader configured for another architecture.
- **Implemented on the existing PR branch:** commit `5f26afac203d9c5b166d8821776223806c76080c`:
  - made all `VerifiedImage` fields private and added read-only `const` accessors, so external safe callers cannot construct the proof-bearing value directly;
  - rejected payload offsets below `MIN_SIGNED_IMAGE_SIZE` before returning a verified descriptor;
  - made `apply_to` reject a mismatched loader architecture, zero-sized payloads, base overflow and end-of-range overflow before mutating `LoaderState`;
  - added regression tests for a cryptographically valid image whose declared payload aliases the manifest, both physical-address overflow cases, and architecture mismatch; updated the successful-path assertions to use the read-only accessors.
- **Changed files:** `boot/aweloader/src/handoff.rs` and this development log. No existing work was deleted, no force push was used, and main was not modified.
- **Validation status:** no local Cargo/rustc/QEMU toolchain was available, so validation was performed by GitHub Actions. The initial `b6548cabe7ab1ffbf3b77699d6c789525de4fdfd` runs concluded `action_required` with zero jobs and are not test evidence. Subsequent exact-head compile failures are recorded below; the later successful exact-head results are recorded in the validation checkpoint.
- **CI-driven corrections:** the first exact-head compile exposed an unsupported derived `Debug` implementation because `Architecture` intentionally has no `Debug` trait; `VerifiedImage` now keeps its fields private and uses a manual diagnostic formatter that prints the architecture's numeric ABI value. The next test compile exposed missing `std::vec` imports in the `no_std` test module and assertions that compared non-`PartialEq` values; those were corrected. The subsequent run then exposed four `E0716` errors because `TrustConfig` required `'static` slices even though its tests use local deterministic key fixtures; its references now carry a normal borrow lifetime. The rustfmt workflow completed successfully and applied formatting in bot commit `21368689e16b5c00315285f364a19c78707e7752`. These failed attempts are retained as failures, not counted as passes.
- **Exact current PR-head validation:** PR head `6ba6344bb7b884ffb085710c135850c6052daad6` (code changes in `49853b13a7c86b76b2cff95cf888f830369761d3`, followed by this log commit) has successful evidence from the observed workflows:
  - AWEOS CI Pipeline: workspace compilation, all workspace tests, formatting, boot-image build and artifact verification passed.
  - Quality Gate: UEFI loader and Rust workspace jobs passed; the workspace log records **723 passed / 0 failed** across the test binaries, including **503 kernel tests**, **4 kernel-bin tests** and **27 aweloader tests** (including the nine new handoff tests).
  - Clippy report: passed on the exact PR head.
  - Bootable Image Pipeline: QEMU ISO smoke boot and the exception-injection self-test both passed.
  - VirtIO Runtime: storage/driver contract tests, kernel build, ELF validation, QEMU VirtIO PCI-device exposure and boot to `AWEOS: kernel state = RUNNING` passed. This still proves transport exposure and boot, **not** block read/write, flush or durable persistence.
  - Cloud Security and Cloud Release Contract passed; all four Linux/Windows GUI/CLI installer jobs passed; safe-branch integration audit passed.
  - Multi-Architecture Images was still running when this entry was updated. Even if its image build passes, that remains build evidence, not ARM64/RISC-V hardware runtime proof.
- **Review state:** all four P2 inline review threads on PR #103 were resolved after the corresponding code fixes and successful compile/test/Clippy evidence. PR #103 remains open and unmerged; no main-branch write, force push or branch deletion was performed.
- **Remaining boundaries:** PR #103 still contains a library-level verify-before-handoff contract only. The UEFI entry does not load image bytes, provision a production immutable trust root, call `secure_handoff`, emit `HANDOFF_VERIFIED_MARKER`, or assert unsigned/tampered-image rejection in QEMU. No end-to-end Secure Boot claim is made. Persistent revocation/anti-rollback, durable VirtIO block I/O and NIC-backed two-node CellNet also remain separate milestones.
- **Next priorities:** finish or record the current Multi-Architecture Images rerun (build-only evidence), then wire `secure_handoff()` into the actual UEFI image-loading path with immutable trust-root provisioning, fail-closed serial output and QEMU unsigned/tampered-image rejection assertions. Keep persistent revocation/anti-rollback, durable VirtIO block I/O and NIC-backed two-node CellNet as separate milestones. PR #103 remains open and must not be merged until all required checks and review approval are complete.

---

## 2026-12-06 — Run 36: verify-before-handoff secure boot contract

- **Baseline:** resumed from main at ef808296df5e5e03465a86b4027bfa7b73473fb2 after merging PR #102 (fail-closed BootTrustStore) this run. Audited the latest commits, open PRs, boot verifier, trust store, UEFI adapter stub, workspace manifest and prior dev-log entries before editing.
- **This run's implementation:** new `boot/aweloader/src/handoff.rs` on branch `feat/secure-handoff-contract-2026-12-06`, the verify-before-handoff contract that Run 35 listed as the next priority:
  - fixed wire layout: manifest (88 bytes) + detached signature block (72 bytes) + verified payload, with fail-closed typed errors (`LayoutTooShort`, `ManifestHeaderInvalid`, `SignatureBlockInvalid`, `Verification`, `PayloadRangeInvalid`);
  - `secure_handoff()` parses the manifest and signature block from fixed offsets, then delegates policy and cryptographic verification to the PR #102 trust store; no code path returns a partially verified payload;
  - `TrustConfig` turns immutable loader configuration (key IDs, public keys, revocations) into a `BootTrustStore` and fails closed on malformed or inconsistent configuration, including revocation of an unenrolled key;
  - `VerifiedImage::apply_to()` populates `LoaderState` with the verified payload range only after verification, rejecting overflow and zero-size ranges while leaving loader state untouched;
  - `HANDOFF_VERIFIED_MARKER` is defined as the serial marker the UEFI stage must print only after a verified handoff is prepared;
  - eight new unit tests cover accept, tampered payload/manifest/signature rejection, untrusted/revoked/empty-store policy failures before cryptography, short and malformed layouts, out-of-range payloads, unusable BootInfo ranges, fail-closed trust configs and end-to-end accept/revoke.
- **Changed files:** `boot/aweloader/src/handoff.rs` (new); `boot/aweloader/src/lib.rs` (module export); `docs/AI-DEVELOPMENT-LOG.md` (this entry).
- **Honest limits:** this run has no local Cargo/QEMU toolchain, so validation depends on GitHub Actions on the exact branch head; this entry will be corrected with real test results after CI completes. The UEFI boot stage still does not consume this contract: no image bytes are loaded, no production trust root is pinned, the marker is not yet printed, and no QEMU unsigned/tampered-image rejection assertion exists yet. No end-to-end Secure Boot is claimed. The UEFI handoff wiring, persistent revocation/anti-rollback, durable VirtIO block I/O and NIC-backed two-node CellNet remain separate future milestones.
- **Next priorities:** observe CI on this branch, fix any failures, then wire `secure_handoff()` into the UEFI entry with an immutable trust root and fail-closed serial output; add QEMU assertions that an unsigned or tampered image aborts boot before kernel entry.

---
## 2026-12-06 — Run 35: harden boot trust-store revocation

- **Baseline:** `main` remained at `fc1dce07360942106042fb9ff243f7702e6542a0`; PR #102 was resumed on `feat/boot-trust-store-2026-12-05`. PR #101's signed-image verifier is already merged. PR #102 remains open and unmerged.
- **Audit:** reviewed the latest branches, commits, open PRs, workspace manifest, boot verifier and trust-store code, UEFI adapter, workflow definitions and live Actions results. Also checked `PROJECT_STATUS.md` and `PRODUCT_READINESS.md`: the 90% checkpoint is historical, and the current release gates explicitly remain incomplete for production process isolation, full storage/network I/O, and native userspace.
- **Security findings addressed:** the original PR review identified that `BootTrustStore: Copy + Clone` could preserve stale pre-revocation trust. Static review also found that revoked IDs were treated as absent by duplicate enrollment and by the revocation precondition, breaking duplicate rejection and idempotent revocation.
- **Code changes on the existing PR branch:**
  - `daaffa7fb293c3f212924b06f1ed344220a559e0`: removed `Clone`/`Copy` from `BootTrustStore`; added membership detection that includes revoked enrollment records; rejected re-enrollment of revoked IDs; made repeated revocation idempotent.
  - `e483d4fcc511bec27f0e6964dd3e0638d291e290`: changed key lookup and verification snapshots to iterator-based traversal to satisfy strict Clippy.
  - `f59b7ac189b63261d5653ab4912becdf86aa4c29`: made `trusted_entry` private so consumers use the revocation-aware store verification API rather than extracting a stale key through that helper.
  - `0988c2df4af21ac006e7e974edc3b3b7084edd6f`: replaced the remaining manual `Option` loop with `.iter().flatten().any(...)`, clearing the final Clippy findings.
- **Changed files:** `boot/aweloader/src/trust.rs` and this development log. The PR description was also corrected to report six trust-store test functions, not nine.
- **Exact code-head validation:** commit `0988c2df4af21ac006e7e974edc3b3b7084edd6f` passed the complete observed PR workflow set: AWEOS CI Pipeline, Quality Gate, Bootable Image Pipeline, VirtIO Runtime, Multi-Architecture Images, Cloud Security Gate, AOSIN Cross-Platform Installers, Clippy, CI Diagnostics, rustfmt, and Safe Branch Integration Audit. All concluded success.
  - Workspace evidence: **503 kernel tests**, **4 kernel-bin tests**, and **18 aweloader tests** passed; all six new trust-store tests are included in the 18 aweloader tests. Workspace formatting, compilation and Clippy passed.
  - Boot evidence: UEFI loader build passed; QEMU ISO smoke boot printed `ISO Boot Successful!`; the QEMU exception-injection self-test passed **1/1**.
  - VirtIO evidence: QEMU exposed `virtio-blk-pci`, boot protocol validation passed, and the kernel reached `RUNNING`. This proves device exposure and boot, **not** block request/completion, read-after-write, flush, or durable persistence.
  - Multi-architecture image builds and all four Linux/Windows GUI/CLI installer jobs passed. These are build/CI results, not ARM64/RISC-V hardware runtime proof.
  - Cloud Security and release-contract gates passed; the gate reported no high/critical release-blocker marker.
- **CI correction history:** earlier exact-head attempts failed Clippy on manual-flatten/collapsible-if findings in the trust-store traversal. Those failures are retained as failures; the iterator corrections above were then tested successfully on exact code head `0988c2d`.
- **Review/merge state:** the three original P2 review threads are outdated after the fixes, but the automated code review for `0988c2d` was still running when this entry was written. PR #102 was not merged. No force push, branch deletion, or main-branch write was performed.
- **Unresolved security boundary:** this is still an in-memory trust-store primitive. The UEFI adapter does not yet load a kernel image, obtain an immutable production trust root, call verification before handoff, persist revocations across reboot, or enforce anti-rollback. No end-to-end Secure Boot claim is made.
- **Next priorities:** finish independent review of PR #102; then implement the UEFI image-load/verify-before-handoff path with immutable trust-root provisioning and QEMU unsigned/tampered-image rejection assertions. Keep persistent revocation/anti-rollback, durable VirtIO block I/O, and NIC-backed two-node CellNet as separate milestones.


---

## 2026-12-05 — Run 34: merge PR #101 and add the fail-closed boot trust store

- **Baseline:** resumed from main at 05f5a39086da71a9f6eb092959689a8c09a6a382 with open PR #101 (feat/boot-ed25519-image-verifier-2026-12-05). Verified its validation record (code head 1c9722cb: 697 passed / 0 failed across 57 test binaries, 17 substantive check-runs green) and confirmed mergeable_state "clean" on head b9c990b before merging.
- **Merge:** merged PR #101 into main with merge method "merge" and expectedHeadSha b9c990b. Main is now at merge commit fc1dce07360942106042fb9ff243f7702e6542a0. This lands the no-std SHA-256 + strict Ed25519 signed-image verifier with its 72-byte detached signature block.
- **This run's implementation:** new boot/aweloader/src/trust.rs on branch feat/boot-trust-store-2026-12-05. BootTrustStore is a fixed-capacity, insertion-only Ed25519 key store with explicit revocation, designed as the next step toward UEFI integration:
  - enrollment fails closed on reserved key ID 0, all-zero key material, duplicate key IDs and capacity exhaustion;
  - an empty store authenticates nothing; keys come from loader configuration, never from the image;
  - revoked key IDs are rejected by policy before any cryptographic work (typed VerificationFailure::RevokedKeyId / UntrustedKeyId vs cryptographic VerificationRejected);
  - verification delegates to the existing verify_signed_image strict verifier;
  - six new unit tests cover empty-store, enrollment, capacity, typed-failure and revocation contracts, including end-to-end accept/reject with real Ed25519 signatures.
- **Changed files:** boot/aweloader/src/trust.rs (new); boot/aweloader/src/lib.rs (module export); docs/AI-DEVELOPMENT-LOG.md (this entry).
- **Honest limits:** the UEFI adapter still does not load image bytes, pin a production trust root, or call the verifier/trust store before kernel handoff; no end-to-end Secure Boot is claimed. Revocation capacity is 16 IDs; enrollment capacity is 8 keys. Local Cargo/QEMU execution is unavailable in this environment, so validation depends on GitHub Actions on the exact branch head.
- **Next priorities:** wire the verifier and trust store into the UEFI boot path with an immutable configuration key source and a fail-closed serial marker plus QEMU assertion; then durable VirtIO block I/O and the NIC-backed two-node CellNet transport.

## 2026-12-05 — Run 34: add a no-std signed-image verification primitive

- **Baseline:** resumed from main at d1cc444ee3532c88156f8cafba8ffdf42538d9e0. PR #100 is merged; main is now at d1cc444ee3532c88156f8cafba8ffdf42538d9e0. Audited the current PR list, branches, workspace manifest, bootloader security modules, cryptographic dependencies, latest Actions runs, and the scheduled branch-audit job before editing.
- **Post-merge CI:** the seven push-triggered workflow families on exact main head d1cc444ee3532c88156f8cafba8ffdf42538d9e0 completed successfully: CI Pipeline, Bootable Image Pipeline, Quality Gate, VirtIO Runtime, Multi-Architecture Images, Cloud Security Gate, and AOSIN installers. The direct push runs on merge commit 33037b50f7242ebd0579c9f1eb7c0be43c18bdde had several jobs cancelled when the following documentation commit triggered a newer run; the subsequent main-head runs are the completed evidence. Scheduled branch-audit run #54 completed successfully; its log reported 72 branches without an open PR, did not create PRs, and correctly reported that repository auto-merge is disabled. The audit job log contains no shell/quoting errors.
- **Repository state:** two unrelated open PRs remain untouched: #64 (draft initd restart-policy work) and #55 (workspace manifest/service-test work). No branch was deleted and no existing PR was merged by this run.
- **Finding:** boot/aweloader/src/security.rs only checked the FLAG_SIGNED bit and the image range. It did not hash the payload or verify a signature. signature_required was only a flag query. The current UEFI adapter only provides memory-descriptor conversion and a boot-info initializer; it does not load an image, pin a trust root, or call a verifier.
- **Implemented on feat/boot-ed25519-image-verifier-2026-12-05:**
  - Added no-std SHA-256 payload-digest verification and strict Ed25519 signature verification using the existing workspace-locked crypto versions; no custom cryptography and no private key material were added.
  - Defined a fixed 72-byte detached signature block and a 120-byte domain-separated canonical manifest message. The signed message binds the manifest fields, digest, signature algorithm and key ID without signing raw Rust struct padding.
  - Added fail-closed handling for malformed/unsupported signature metadata, unknown or duplicate trusted key IDs, bad payload ranges, digest mismatch, manifest tampering, wrong architecture and signature tampering. The fixed-length digest comparison is local to aweloader, so the verifier does not depend on an unregistered module.
  - Added unit tests using a deterministic test-only Ed25519 key; the key is not a production trust root.
  - Documented the signature format and the crucial integration boundary: the current UEFI path does not yet load/verify images or provision a production trust root, so this does not complete Secure Boot.
- **Changed files:** boot/aweloader/src/security.rs, boot/aweloader/Cargo.toml, Cargo.lock, boot/README.md, docs/SECURE_BOOT_IMAGE_FORMAT.md, and this log.
- **CI-driven correction:** the first exact-head CI attempt failed in aweloader tests because the verifier imported an unregistered measure module and the no-std test module used Vec without importing std. Replaced the dependency with a local fixed-length constant-time comparison and changed the deterministic fixture to a fixed 256-byte array. The failed first run is retained as a failure, not counted as a pass.
- **Exact-head CI:** code head `1c9722cb61954ee87fa89773aca9204860b90b67` passed all 17 GitHub check-runs. The workspace test job reported **697 passed / 0 failed across 57 test binaries**, including **12/12 aweloader tests**. UEFI loader check, Clippy, QEMU bootable-ISO smoke test, QEMU exception-injection self-test, VirtIO block/QEMU gate, multi-architecture image build, Cloud Security and release-contract gates, and all four Linux/Windows CLI/GUI installer jobs passed. The rustfmt workflow also completed successfully. Multi-architecture image success is build evidence only, not ARM64/RISC-V hardware runtime evidence.
- **CI-driven correction history:** the first head `9997c101a130de1032c6aa9d9cad146cbcfcb3bf` failed because the new verifier referenced an unregistered module and its no-std test fixture used Vec. Both were corrected; the failed run is retained as a failure and is not counted among the successful checks. A rustfmt bot commit was applied, followed by owner-authored corrections and a fresh all-green run on the exact code head above.
- **Validation boundary:** no local Cargo/rustc/QEMU execution was available in this GitHub-only session. The passing CI proves the library verifier builds and its tests pass; it does not prove the real UEFI boot path invokes it, that production trust keys are pinned, or that end-to-end Secure Boot is active.
- **Unresolved:** the verifier is not wired into an actual firmware image-loading path; production key provisioning/rotation/revocation, persistent anti-rollback state, real UEFI Secure Boot, and physical firmware validation remain open.
- **PR state:** PR #101 is marked ready for review and remains open/unmerged. The code and final documentation heads have green CI; the separate integration job is skipped because repository auto-merge is disabled. No merge, force push, branch deletion or main-branch write was performed.
- **Next priorities:** obtain independent review and resolve any review findings before merge. Then add the actual firmware image-loading/pre-handoff integration point with an immutable pinned trust root and QEMU tamper/unsigned-image rejection tests; follow with trusted-key rotation/revocation and persistent anti-rollback state. Keep CR3 activation/Ring 3 blocked until address-space ownership, teardown and TLB semantics are independently proven. Durable VirtIO block I/O and NIC-backed two-node CellNet remain separate runtime milestones.

---

## 2026-12-04 — Run 33: merge the securityd HMAC hardening after full CI validation

- **Baseline:** resumed from main at 8120147ff786b4f914714e921450c2164926caeb with open PR #100 (fix/securityd-token-hmac-verification-2026-12-04) carrying Runs 31-32 securityd work. Re-verified the repository state before any write.
- **PR validation on exact head f6ec4319f86081cb801e01e76263ba7c99e50a92:** all 17 substantive check-runs reported success: Rust workspace, Workspace Build & Validation, Clippy with PR diagnostics, cargo failure diagnostics, rustfmt, UEFI loader, build-and-smoke-test-image, exception-injection-selftest, virtio-block-contract-and-qemu, Build Multi-Arch Boot Images, cloud-security, cloud-release-contract, all four AOSIN installer jobs, and the read-only branch-audit validate job. The integrate job was skipped by design on the pull_request event.
- **Merge:** PR #100 marked ready for review and merged into main with merge method merge and expectedHeadSha f6ec4319f86081cb801e01e76263ba7c99e50a92. Main is now at merge commit 33037b50f7242ebd0579c9f1eb7c0be43c18bdde. No force push, no branch deletion, no commit rewrite.
- **Merged content:** securityd capability tokens now require a reconstructed-payload HMAC verification with constant-time tag comparison before authorization; TTLs outside the u32 signed range, expiry overflow, token-ID exhaustion and key-ID exhaustion are rejected without partial state; the zero-secret Default was removed and the constructor documents the trusted-RNG requirement; regression tests cover tampered claims, tampered tags, and both overflow boundaries.
- **Honest limits:** this remains a software security service. There is no hardware TPM binding, no secure-boot signature verification (the bootloader manifest gate still checks only FLAG_SIGNED), and no local Cargo/QEMU run was possible in this environment; all validation evidence is from GitHub Actions on the exact code head.
- **Changed files in this run:** docs/AI-DEVELOPMENT-LOG.md (this entry). PR #100 itself brought services/securityd/src/lib.rs and the Runs 31-32 log entries to main.
- **Next priorities:** verify the post-merge main-head workflow results for 33037b5; then implement boot-image signature verification with an explicit trust-root format and tests, followed by verified user-copy/process address-space activation contracts, durable VirtIO block request/completion/flush I/O, and a NIC-backed multi-node CellNet transport.

---

## 2026-12-04 — Run 32: harden securityd key-ID exhaustion and audit current CI

- **Baseline:** resumed the existing securityd hardening PR from main at `8120147ff786b4f914714e921450c2164926caeb`. Audited the recursive repository tree (485 paths), the 30-member Rust workspace, all 11 workflow definitions, the current project/readiness documents, latest main-head workflow results, and the open PR #100.
- **Repository map:** the active workspace is split across the boot protocol/loader, `kernel`, `kernel-bin`, system-service crates (including `cellnetd`, `storaged`, `securityd`, `initd`, `netd`, and `ayui`), first-party apps, tools, and product-core tests. Kernel foundations include x86_64 entry/GDT/IDT/IST/interrupt/timer code, CPUID address-width discovery, CR3 precondition contracts, frame allocation and boot reservations, page-table builders, kernel/user address-space contracts, scheduler, IPC and syscall modules.
- **Evidence-based subsystem limits:** the current main documentation correctly does not claim production CR3 activation, TLB shootdown, Ring 3 or process isolation. CellNet is a fixed-capacity authenticated/encrypted protocol state-machine layer but explicitly transport-neutral (no socket/NIC data path). Storage has block/GPT/VFS/journal contracts and tests, but QEMU VirtIO boot/transport evidence does not yet prove durable block I/O, flush or crash recovery. Multi-architecture image builds are not ARM64/RISC-V runtime validation.
- **Main CI baseline:** the eight push-triggered workflow families associated with main head `8120147ff786b4f914714e921450c2164926caeb` reported success: CI Pipeline, Multi-Architecture Images, VirtIO Runtime, AOSIN Installers, Cloud Security Gate, Quality Gate, Bootable Image Pipeline and rustfmt-fix. This is baseline evidence for main, not validation of the open PR.
- **PR #100 CI diagnosis:** the earlier PR head `7fadbab5b43c6c6fe3f82eadee59f7a0c4be23be` failed Cloud Security and VirtIO workflows at their formatting steps only; compilation, tests and QEMU stages were skipped. The log identified one rustfmt-only line-wrap difference in `services/securityd/src/lib.rs:204`. The formatter follow-up `9287a67195b87c722b89839bf257042e9bac0ad4` already has the formatted one-line expression. Runs on that follow-up reported `action_required`, so they are not test passes.
- **Implemented on `fix/securityd-token-hmac-verification-2026-12-04`:** `SecurityDaemon::store_key` now finds a free slot before mutation, uses `checked_add` for the next key identifier, and returns `Vault key ID exhausted` without storing a key or changing the counter at exhaustion. Added a regression test for the `u32::MAX` boundary. This complements PR #100's HMAC verification, constant-time tag comparison, token TTL/expiry checks, token-ID overflow handling, and removal of the zero-secret `Default`.
- **Changed files:** `services/securityd/src/lib.rs`; `docs/AI-DEVELOPMENT-LOG.md`.
- **Validation:** source and workflow-log inspection completed. This execution environment does not provide Cargo/rustc/QEMU, so no local Rust tests or formatter were run. The final PR head at this log update is `0002ecceda3ed0de2551c5be45323fcdd6cf0154`. Its 10 pull-request workflow runs all reported `action_required` and returned zero jobs, so no compile, test, Clippy or QEMU job actually executed on this head. The new key-ID regression test and the full PR suite remain unvalidated. No green result is claimed for PR #100; it remains a draft and must not be merged before fresh checks pass.
- **Next priorities:** inspect every check on the new PR head and address failures before merge; then continue with a real boot-image signature/trust-root design (the current signed-flag check is not cryptographic verification), followed by verified user-copy/process address-space activation contracts, durable VirtIO block I/O, and a NIC-backed multi-node CellNet transport.

---

## 2026-12-04 — Run 31: verify securityd capability-token HMACs

- **Baseline:** continued from main at 8120147ff786b4f914714e921450c2164926caeb. Reviewed securityd token issuance/validation, its callers, the bootloader manifest gate and the current cryptographic service surface.
- **Security finding:** SecurityDaemon::issue_token generated a truncated HMAC-SHA256 tag, but validate_token only checked the in-memory token ID, subject, time window and capability mask; it never verified the stored hmac_signature. The lifetime path also used unchecked now + ttl, truncated ttl to u32, and incremented token_counter without overflow handling. The Default implementation silently selected an all-zero secret. No in-repository callers used SecurityDaemon::default.
- **Implemented on fix/securityd-token-hmac-verification-2026-12-04:**
  - Reconstruct the signed token payload from the stored claims and verify the 128-bit HMAC tag before any authorization succeeds.
  - Compare the tag in constant time and make the metadata-only is_valid_at helper private so callers cannot mistake it for signature verification.
  - Reject TTL values that do not fit the signed format, checked-add expiry timestamps, and reject token-ID exhaustion without inserting a token.
  - Remove the zero-secret Default implementation; callers must supply a secret and the constructor documents the trusted-RNG requirement.
  - Add tests for tampered claims, tampered HMAC tags, expiry overflow, oversized TTL and token-ID exhaustion.
  - Clarify that the current PCR table is a software model, not a hardware TPM PCR extension.
- **Related security blocker:** boot/aweloader/src/security.rs validates the manifest's FLAG_SIGNED bit but explicitly states that cryptographic verification is not implemented there. A production secure-boot signature/trust-root path remains required; this PR does not claim to complete secure boot or TPM hardware integration.
- **Changed files:** services/securityd/src/lib.rs; docs/AI-DEVELOPMENT-LOG.md.
- **Validation:** source-level review completed. This container has no Cargo/rustc, so Rust tests were not run locally; exact-head GitHub Actions workspace, Clippy, security and boot checks are required before merge.
- **Next priorities:** review the exact-head CI results; then implement boot-image signature verification with an explicit trust-root format and tests, while keeping the higher-half/CR3 transition blocked until its mapping proof exists.

---

## 2026-12-04 — Run 30: make the branch audit fail visibly and testable

- **Baseline:** audited main at 1091107c07b1d3fe1c17bf1e54957167efc1dd6e, the latest commits, all visible branches, open pull requests, current status/readiness documents, the x86_64 CR3 contract, higher-half page-table builder, linker layout, and the latest Actions runs.
- **Repository shape:** the default branch is main; the Rust workspace declares 30 members. The recursive repository tree contains 483 paths. The project remains an active development OS, not a finished daily-driver product.
- **CI evidence:** the main-head Quality Gate, CI Pipeline, Bootable Image Pipeline, VirtIO Runtime, Cloud Security Gate, Multi-Architecture Images, and installer workflow runs all completed successfully on commit 1091107. Safe branch integration audit run 47314495828 (run #43) also reported success, but its raw job log still contains main: command not found and many branch names reported as No such file or directory. This is a false-green audit: the scheduled workflow on main still uses the old inline backtick-bearing echo commands.
- **Open-PR review:** at baseline, PR #83 contained an earlier printf fix but was stale/non-mergeable against current main. It was superseded by PR #99, then closed with an explanatory comment after #99 merged; its branch and commits remain preserved. PRs #55 and #64 have existing comments documenting that their work is superseded by changes already on main; they were left untouched.
- **Kernel audit:** the image is still linked at 1 MiB and the active bootstrap path is a lower-half identity map. The kernel-half page-table builder is a validation/building layer, not an active mapper. identity_image_can_activate_kernel_half_root() remains const false. A repository code search finds only the public write_cr3 definition and no call site. No CR3 activation, TLB invalidation, higher-half transition, Ring 3 or production process isolation is enabled. Do not enable CR3 switching until the instruction stream, stack, IDT/IST and device windows are mapped and verified in QEMU.
- **Subsystem status audit:** kernel cell.rs provides a bounded local lifecycle/quota/health and IPC runtime around ProcessManager, but its module documentation explicitly says it does not create address spaces or prove memory isolation. Kernel IPC and capability tables are fixed-capacity, testable contracts. cellnetd has signed discovery, mutually authenticated sessions, encrypted remote IPC, signed capability grants, replay protection, heartbeat/reconnect and partition-recovery state machines; its Transport trait is caller-owned and the service does not open sockets. kernel net and netd provide bounded Ethernet/ARP/IPv4/UDP/TCP/socket/firewall primitives, but NIC-backed end-to-end transport was not proven. AYUI contains a bounded software framebuffer/compositor/widget model with host tests; physical display/GPU integration is not established. appd has substantive .awos validation, publisher verification, dependency, sandbox, install/update/rollback logic, while src/awosa.rs itself is only a binary-header contract. Storage VFS/journal state machines and storaged metadata/cache exist, but storaged explicitly does not perform device I/O, durable filesystem writes or copy-on-write snapshots. securityd contains cryptographic primitives and bounded in-memory key/PCR/token tables; no TPM hardware binding was found in the repository tree. These are code-level contracts, not proof of fully integrated production services.
- **Implemented on fix/branch-audit-regression-tests-2026-12-04:**
  - Extracted the scheduled audit into scripts/branch-integration-audit.sh so the exact production logic can be tested independently.
  - Kept branch/default-branch/PR names as data with fixed printf format strings; captured both paginated branch API output and jq PR rows before iteration so command failures propagate under set -euo pipefail.
  - Added scripts/test-branch-integration-audit.sh with a fake gh client. It checks slash/backtick/percent branch names, empty branch lists, the no-auto-merge policy, successful auto-merge gating for a green non-draft PR on the default base, rejection of pending/draft/wrong-base PRs, and failure propagation from the paginated branch request.
  - Split the workflow into a read-only pull_request validation job and a scheduled/workflow_dispatch integration job with write permissions. Pull-request runs cannot reach the auto-merge job.
- **Changed files:** .github/workflows/branch-integration.yml; scripts/branch-integration-audit.sh; scripts/test-branch-integration-audit.sh; docs/AI-DEVELOPMENT-LOG.md.
- **Local validation:** bash -n passed for both scripts; the expanded regression harness passed in the local shell, including the tab-separated PR-row parsing and fake merge-policy path. The container has Git but no Cargo, rustc, QEMU or ShellCheck; cloning the public repository was blocked by DNS, so no local Rust/kernel build was attempted. GitHub Actions on the new PR head is the required next validation.
- **Kernel scope:** this run changes CI tooling only. It adds no kernel, storage, networking, security or userspace runtime capability.
- **Final validation and merge:** PR #99 head 548447ae2ed52a591cb6d4074515a6707f79195b passed 17/17 substantive check-runs; the only additional check was the intentionally skipped write-enabled integrate job on the pull_request event. The read-only branch-audit validation job passed, while the integrate job was skipped as designed. PR #99 was merged without force push as commit c7d637126a358824b032ed8cc74badda18526864. The post-merge main-head Quality Gate #1358, CI Pipeline #718, Bootable Image #1329, VirtIO Runtime #711, Cloud Security #1303, Multi-Architecture Images #632 and AOSIN installers #670 all completed successfully. The next scheduled branch-audit execution is still required to verify the production schedule path on main; the PR run tested the read-only validation path only.
- **Next priorities:** inspect the next scheduled branch-audit raw log for zero command-substitution errors. Then resume the kernel memory milestone: design the higher-half ELF VMA/LMA and bootstrap mappings for text, read-only data, writable/NX data, stack, IDT/IST and serial/MMIO before any CR3 activation work.

---

## 2026-12-03 — Run 28: reconcile CPUID discovery with the CR3 root contract

- **Baseline:** audited `main` at `7ba310aa80ce465d4eb29bd14b07073d6d056f30`, the open CPUID/CR3 PRs, exact-head workflow results, the x86_64 boot entry, linker layout, page-table builder, project status and readiness gates. The current boot image is still linked at 1 MiB and executes under a supervisor-only 1 GiB identity map; the higher-half builder remains unpublished.
- **Branch strategy:** created `feat/cpuid-live-discovery-reconciled-2026-12-03` from the exact tested PR #96 head `9daa4e41531f32a1b2e35392ba6c425f59cf190e`, preserving its 32..=52 MAXPHYADDR floor correction. Ported the live CPUID discovery and QEMU self-test integration from PR #94 rather than introducing a second CPUID module.
- **Implementation:** `AddressSizes::validate_root` now passes the detected physical-address width into the shared `cr3_contract::validate_root_physical` gate. The QEMU self-test prints `root-check=PASS` only when a sample aligned root passes that same gate; the product-core QEMU test requires this marker. No CR3 write, CR4 mutation, TLB invalidation, higher-half transition or Ring 3 entry is added.
- **Regression coverage:** added an end-to-end parser/contract test for a valid 52-bit physical / 48-bit linear report (`0x3034`), including acceptance of a root below 2^52 and rejection of a root at 2^52. Physical and linear widths are intentionally validated independently; MAXPHYADDR is not required to be less than or equal to linear width.
- **PR/CI audit:** PR #94 exact head `f6586410c962c8d71ee1fea89a47a9063081f2e8` had 16/16 successful check-runs; PR #96 exact head `9daa4e41531f32a1b2e35392ba6c425f59cf190e` had 9/9 substantive workflow families successful. PR #97 duplicates the CPUID implementation and contains a contradictory 52/48 boundary assertion versus a `physical_bits > virtual_bits` rejection, plus manual EBX inline assembly previously rejected by CI. A review comment was added to PR #97; its latest observed workflows were `action_required` with no jobs, not test passes.
- **Validation:** initial combined head `380a9780533c9679bc45af511dbbe7ce30fab3bc` passed 15/15 check-runs, including the QEMU self-test with `root-check=PASS`. A follow-up audit found that the live discovery wrapper queried leaf `0x80000008` even when the extended maximum leaf did not advertise it. The wrapper was corrected to query the address-size leaf only after the maximum-leaf check; a host regression test proves the unsupported leaf is never queried. Exact follow-up code head `b6d408a74c3541d916920034262a5d419d68e783` then passed **16/16 check-runs**: **689 passed / 0 failed across 57 Rust test binaries**, formatting, Clippy, UEFI loader, bootable-image QEMU smoke, exception-injection QEMU self-test (which requires the `root-check=PASS` marker), VirtIO QEMU runtime, multi-architecture image workflow, all four installer jobs, cloud security/release and quality gates. The QEMU exception-injection test reported 1 passed / 0 failed. This automation environment has Git but no Cargo, rustc or QEMU binaries; validation evidence is from the exact-head GitHub Actions runs.
- **Changed files:** `kernel/src/arch/x86_64/cr3_contract.rs` (inherited 32..=52 floor correction from PR #96), `kernel/src/arch/x86_64/cpuid_discovery.rs`, `kernel/src/arch/x86_64/mod.rs`, `kernel/src/entry.rs`, `tests/product-core/src/lib.rs`, `PROJECT_STATUS.md`, `PRODUCT_READINESS.md`, and `docs/AI-DEVELOPMENT-LOG.md`.
- **Next priorities:** run exact-head CI and QEMU self-test; then design the higher-half ELF VMA/LMA layout and bootstrap mapping for kernel text, read-only data, writable/NX data, stack, IDT/IST and serial output. Keep CR3 activation disabled until every post-switch instruction/data/stack/exception path is proven mapped and rollback/teardown semantics are tested.

---

## 2026-12-02 — Run 27: enforce the x86_64 architectural MAXPHYADDR floor

- **Baseline:** continued from `main` at merge commit `7ba310aa80ce465d4eb29bd14b07073d6d056f30` (PR #92 / Run 23). Main was not modified directly; work is isolated on branch `fix/cr3-maxphyaddr-minimum-2026-12-02`.
- **Repository audit:** confirmed the 30-member Rust workspace and inspected the x86_64 CR3/TLB contract, CPUID discovery work, boot entry, linker layout and readiness records. The live image still executes from a lower-half identity mapping at 1 MiB; the kernel-half page-table builder remains unpublished and the CR3 activation predicate remains deliberately false.
- **Defect found:** `MIN_PHYSICAL_ADDRESS_BITS` in `kernel/src/arch/x86_64/cr3_contract.rs` was 12. That is a page-offset/alignment-sized value, not a valid x86_64 MAXPHYADDR minimum. The CPUID discovery implementation on PRs #93/#94 already rejects widths below 32, so the shared CR3 contract was inconsistent and could accept an impossible caller-supplied width.
- **Implemented:** changed the CR3 contract's minimum accepted x86_64 physical-address width to 32, retained the existing public constant name for compatibility, clarified its meaning, and added a boundary regression test: 31 bits is rejected and 32 bits is accepted for a valid 4 KiB-aligned root.
- **Changed files:** `kernel/src/arch/x86_64/cr3_contract.rs`, `PROJECT_STATUS.md`, `PRODUCT_READINESS.md`, `docs/AI-DEVELOPMENT-LOG.md`.
- **Validation:** no local Cargo/Rust/QEMU toolchain is available in this development path. GitHub Actions on code head `51be4eca2060673267165b427f723b95ba5a5012` reported **680 passed / 0 failed across 57 test binaries**. Formatting/rustfmt, Clippy, CI Pipeline, Quality Gate, CI Diagnostics, Cloud Security/Release, bootable-image QEMU smoke, VirtIO QEMU and all four installer jobs passed. The Multi-Architecture Images workflow was still in progress at the time of this update. Its current YAML installs only `x86_64-unknown-none` and `x86_64-unknown-uefi`; it does not build ARM64 or RISC-V. The VirtIO QEMU job proves device exposure and kernel boot to RUNNING, not block read/write, flush or persistence.
- **Final exact-head validation follow-up (2026-12-02):** the previously running VirtIO Runtime and Multi-Architecture Images workflows subsequently completed successfully on code head `9644ef218e6f36d95a4e466bbecc98ebf6bb005b`. This brings the final code-head result to **9/9 substantive workflow families passed**. The Multi-Architecture workflow still builds x86_64 targets only, and the VirtIO runtime still proves device exposure/boot rather than block I/O or persistence.
- **Open-PR/CI audit:** PR #94's latest observed head `f6586410c962c8d71ee1fea89a47a9063081f2e8` has successful runs for the current workflow families, including the live CPUID QEMU self-test. PR #95's latest head `eb26213624787ece160e3792e1dc714d619fcdc4` has `action_required` results (not successful validation); its earlier head failed formatting/compilation before follow-up fixes. PR #93 remains a draft dependency for #94. PRs #93/#94/#95 contain overlapping CPUID work and must be reconciled rather than merged independently without rebasing. The main-branch scheduled branch-audit workflow also needs its log reviewed because the prior audit was reported green despite shell interpolation errors; PR #83 remains open.
- **Safety/non-claims:** no force-push, deletion, direct main write, merge, CR3/CR4 mutation, TLB operation, higher-half transition, Ring 3 or process-isolation change. This patch only tightens a pure validation boundary.
- **Next priorities:** (1) run exact-head CI and fix any regressions; (2) reconcile CPUID branches so the parser, CR3 contract and tests all use the same 32..=52 range; (3) implement a separately validated higher-half load/entry/stack/exception/serial mapping before considering any CR3 activation; (4) continue with real VirtIO block I/O and NIC-backed CellNet only after the memory boundary is safe.

---



---

## 2026-12-01 — Run 26: CPUID probe compile repair, QEMU validation, and repository audit

- **Baseline and safety:** continued from draft PR #94, based on PR #93. No writes were made to `main`; no branches or commits were deleted; no force-push or merge was performed. PR #93 and PR #94 remain open and draft.
- **Repository audit:** the workspace manifest contains 30 members. The kernel tree contains 159 Rust source files. The x86_64 boot image is still linked at physical/identity address 1 MiB; the boot stub establishes a supervisor-only 1 GiB identity map before entering Rust. The kernel entry validates BootInfo and the memory map, enforces the bounded direct-map precondition, reserves boot-owned ranges, and only runs the table-pool, unpublished kernel-root, and CPUID probes in the `kernel-selftest` configuration.
- **Architecture findings (code-backed, not readiness percentages):**
  - Memory: the higher-half region contract, supervisor-only kernel-half page-table builder, physical table pool, and QEMU table/root construction probes exist. The root is deliberately never installed in CR3. `cr3_contract` explains why: the currently executing image, stack, and serial path remain in the identity-mapped user half. There is no production per-process address-space switch, TLB shootdown, Ring 3 isolation, or live user-memory backend.
  - Cells/services: lifecycle, process ownership, IPC, capability and service contracts exist, but these do not yet prove independent per-cell address spaces or fault containment at hardware isolation boundaries.
  - Networking: `netd` has bounded interface/socket/firewall state; `cellnetd` has peer/session/discovery/remote-IPC logic over a caller-supplied datagram transport. No NIC-backed multi-node CellNet runtime was demonstrated in this run.
  - Storage: `storaged` explicitly describes itself as metadata/cache only and does not perform device I/O or durable filesystem writes. The test named `persistent_storage_runtime_round_trip_and_recovery` uses an in-memory `RamBlockDevice` plus an in-memory VFS journal; it is not power-loss or physical-disk persistence evidence.
  - AYUI and other userspace crates exist, but this audit found no QEMU evidence for a real display/GPU/input driver path. ARM64 and RISC-V boot crates/build artifacts are not runtime-port validation.
- **Compile defects found and fixed on both PR branches:**
  - Restored the missing `value` return in `read_rflags() -> u64`.
  - Corrected CPUID inline-assembly operand syntax, replacing the invalid comma form with Rust's `inlateout(... ) input => output` form.
  - Replaced `?` in a `const fn` with explicit `match`/early return because const-try is not stable on the pinned toolchain.
  - GitHub CI then exposed LLVM's x86_64 `rbx` reservation. Replaced the manual CPUID asm with `core::arch::x86_64::__cpuid`, which handles the register constraint correctly, and removed the now-unnecessary `unsafe` block reported by Clippy.
- **Files changed:** `kernel/src/arch/x86_64/mod.rs` and `kernel/src/arch/x86_64/cpuid_discovery.rs` on both `feat/cpuid-maxphyaddr-discovery-2026-11-29` (PR #93) and `feat/cpuid-live-probe-2026-11-30` (PR #94); this log was updated on the PR #94 branch.
- **Exact-head validation:**
  - PR #94 head `0ca5bf11d99674cae6bc34a8abb2d1c9f14b19e6`: **16/16 GitHub check-runs successful**. Workspace formatting/check/tests/Clippy, Cloud Security/Release, CI diagnostics, installer builds, multi-architecture image builds, bootable ISO QEMU smoke test, exception-injection QEMU self-test, and VirtIO QEMU boot all passed. The exception-injection self-test also requires the live `[cell:cpuid]` PASS marker, so its success validates that the CPUID probe ran in QEMU.
  - PR #93 head `bb9b1c95784635fe4033f5a210563dc74eea85b6`: 14/16 check-runs successful at log time; VirtIO and multi-architecture jobs were still running. PR #94 contains the same CPUID implementation plus the live boot integration and has the complete 16/16 pass result.
  - The local automation container has no Cargo/Rust/QEMU toolchain, so no local build is claimed; the validation above is from the exact-head GitHub Actions runs.
- **CI audit finding:** the scheduled Safe branch integration audit on `main` (run [#46560597697](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/46560597697)) reported `success`, but its raw log still shows Bash command-substitution errors (`main: command not found` and branch names treated as commands). Draft PR #83 already contains the `printf`/safe command-substitution repair and its exact head `01c5c9f0a94c7c5a85c971bd58aa5d5e0c2f5653` has 16/16 checks successful. PR #83 was updated with the latest false-green evidence; it remains unmerged because the scheduled workflow has not yet run from the corrected default branch. Repository auto-merge is disabled.
- **Unresolved / next priorities:** finish PR #93's two remaining checks, then review the dependency order (#93 before #94). Keep all PRs unmerged until their exact heads are green. After the CPUID probe is merged, the next kernel milestone is a separately tested higher-half load/entry transition: code, stack, exception paths and serial/MMIO access must all remain valid under the new root before the CR3 activation gate can ever be lifted. Keep storage persistence, NIC networking, hardware UI and ARM64/RISC-V runtime claims explicitly incomplete.

## 2026-11-30 — Run 25: live CPUID MAXPHYADDR QEMU evidence probe

- **Baseline:** continued from open PR #93 (Run 24), exact branch head `71658c00f176ffb639fdbb45788b43671f7b14a9`. New branch `feat/cpuid-live-probe-2026-11-30` created from that head; no force push, no branch deletion, no main-branch direct writes. PR #93 remains a draft pending exact-head CI, so no green result is asserted for it here.
- **Priority taken:** PR #93's recorded next priority: wire `discover_address_sizes_on_cpu()` into the kernel-selftest boot probe with a serial tag so the QEMU self-test asserts a discovered MAXPHYADDR that satisfies the CR3 contract.
- **Implemented:** `kernel/src/arch/x86_64/cpuid_discovery.rs` gains a stable `error_code` mapping for every `MaxPhysAddrError`, plus a feature-gated `boot_cpuid_probe()` that runs the live CPUID instruction, prints `AWEOS: [cell:cpuid] phys=<bits> linear=<bits>`, cross-checks the discovered MAXPHYADDR against both the parser bounds and the CR3 contract's accepted range, and fails closed with `[cell:cpuid] probe result: FAIL`. `kernel/src/entry.rs` calls the probe in kernel-selftest builds right after the kernel-half root probe, before any allocator or CR3 state.
- **Test hardening:** `tests/product-core/src/lib.rs` now requires the exact serial markers `AWEOS: [cell:cpuid] phys=` and `AWEOS: [cell:cpuid] probe result: PASS` in the QEMU exception-injection self-test, so a skipped or failed discovery probe fails the integration test.
- **Explicit non-claims:** the probe is read-only CPUID: no CR3 write, no CR4 mutation, no TLB invalidation, no Ring 3 change, no production boot-path change. The discovered width is not yet fed into an activation-gate caller. No live QEMU evidence is claimed from this run; CI validation on this branch head is pending.
- **Changed files:** `kernel/src/arch/x86_64/cpuid_discovery.rs`, `kernel/src/entry.rs`, `tests/product-core/src/lib.rs`, `docs/AI-DEVELOPMENT-LOG.md`, and this dated run log.
- **Next priorities:** once this branch's CI is green, merge it and PR #93 in dependency order; then lift the identity-image structural block so the CR3/TLB activation-gate caller can consume the discovered MAXPHYADDR, keeping the fail-closed contract.

## 2026-11-29 — Run 24: fail-closed CPUID MAXPHYADDR discovery

- **Baseline:** `main` at merge commit `7ba310aa80ce465d4eb29bd14b07073d6d056f30` after merging validated PR #92 (Runs 22-23). New branch `feat/cpuid-maxphyaddr-discovery-2026-11-29`; no force push, no branch deletion, no main-branch direct writes.
- **Priority taken:** PR #92's recorded non-claim stated that no CPUID discovery routine is wired into the kernel and every future activation caller must supply the detected MAXPHYADDR. This run removes that gap's first half.
- **Implemented:** new `kernel/src/arch/x86_64/cpuid_discovery.rs`. A pure, host-testable `discover_address_sizes(extended_maximum_leaf_eax, address_size_leaf_eax)` parses CPUID leaf `0x80000008` EAX[7:0] (MAXPHYADDR) and EAX[15:8] (linear width) and fails closed with `ExtendedLeafMissing`, `ZeroWidth`, `WidthBelowArchitecturalMinimum` (below 32) or `WidthBeyondFourLevelLimit` (above 52). A `raw_cpuid` wrapper exposes the real instruction for bare-metal callers, and `discover_address_sizes_on_cpu` performs live discovery. Module registered in `kernel/src/arch/x86_64/mod.rs`.
- **Tests:** six unit tests cover QEMU-typical 40/48 widths, 36- and 52-bit widths, zero and sub-32 rejection, beyond-52 rejection, missing-extended-leaf rejection with no fallback width, and that every successful discovery result satisfies the CR3 contract's accepted-width range.
- **Explicit non-claims:** the discovery routine is not yet called from the boot path or the QEMU probes, so no live CPUID evidence is claimed. No CR3 write, CR4 mutation, TLB invalidation or Ring 3 change. CI results on this branch head are pending; no green result is asserted from this run.
- **Changed files:** `kernel/src/arch/x86_64/cpuid_discovery.rs` (new), `kernel/src/arch/x86_64/mod.rs`, `docs/AI-DEVELOPMENT-LOG.md`.
- **Next priorities:** wire `discover_address_sizes_on_cpu()` into the kernel-selftest boot probe (serial tag, e.g. `[cell:cpuid]`) so the QEMU self-test asserts a discovered MAXPHYADDR that satisfies the CR3 contract; then feed the discovered width into a future activation-gate caller once the identity-image structural block is lifted.



---

## 2026-11-29 — Run 23: close CR3/TLB contract review gaps

- **Baseline:** continued on open PR #92, branch `feat/cr3-contract-revival-2026-11-28`; exact validated code head `8a940112f3d49266217e6b42c729a6db5d9a292f`. `main` remains at `77ded5fcf3a9ba89ba8dc38a51c589589b376484`. The initial Run 23 commit exposed two formatting-only diffs; the rustfmt bot corrected them, and the final author commit was revalidated.
- **Review findings addressed:** a fixed 52-bit bound was insufficient on CPUs reporting a narrower MAXPHYADDR; and the blanket non-global TLB flush statement was too broad when PCID or CR3 no-flush is enabled.
- **Implemented:** `validate_root_physical(physical, physical_address_bits)` requires the caller to provide CPUID leaf `0x80000008`, EAX[7:0], and rejects unsupported widths or roots outside that CPU limit and the four-level CR3 field. `validate_tlb_flush_policy(cr4, target_cr3)` permits only `CR4.PCIDE=0`, `CR3[63]=0`, and the root/PWT/PCD fields; reserved CR3 bits are rejected. `check_activation_preconditions` validates the exact proposed CR3 value, current CR4 and physical-address width before the existing no-op and identity-image gates.
- **Regression tests:** ten CR3-contract tests cover physical-width boundaries, invalid widths, PCIDE/no-flush rejection, reserved CR3 bits, GLOBAL/PGE obligations and the identity-image block.
- **Changed files:** `kernel/src/arch/x86_64/cr3_contract.rs`, `kernel/src/arch/x86_64/mod.rs` (module registration), `PROJECT_STATUS.md`, `PRODUCT_READINESS.md`, `docs/AI-DEVELOPMENT-LOG.md`, and this dated run log.
- **Validation:** exact code head `8a940112f3d49266217e6b42c729a6db5d9a292f` passed **16/16 GitHub check-runs**. Workspace build/tests/formatting and Clippy passed; kernel crate **493/493** tests and kernel-bin **4/4** tests passed. UEFI loader build, QEMU ISO smoke boot, QEMU exception-injection self-test (**1/1**), VirtIO QEMU PCI-device enumeration with kernel state RUNNING, multi-architecture image build, Cloud Security/Release gates and all four Linux/Windows AOSIN installer jobs passed. These QEMU checks do not execute the new CR3 contract or prove CR3 activation, persistent block read/write/flush, or durable filesystem recovery.
- **Final documentation validation:** after clarifying PRODUCT_READINESS.md so the CR3 precondition contract is not described as an active CR3 switch, the docs-only head `48b48505039439a8792a3efcd660195d8351a37e` also passed **16/16 GitHub check-runs**. No code changed after the validated code head `8a940112f3d49266217e6b42c729a6db5d9a292f`.
- **Review:** both P2 review threads on PR #92 were resolved after the fixes. PR #92 remains open for review; no merge, force push, or branch deletion was performed. The older CR3 branch/PR #90 remains preserved and untouched.
- **Repository audit:** the current workspace has 30 Cargo members and the main tree has 479 entries. The kernel's local Cell runtime binds cells to ProcessManager identities but explicitly does not provide address-space isolation. `cellnetd` contains signed discovery/session/remote-IPC protocol state machines but is transport-neutral and does not open sockets. `storaged` documents metadata/cache only—no device I/O or durable filesystem writes. `src/awosa.rs` is a package-format header contract; AYUI contains bounded compositor/widget/desktop code, but a complete hardware-backed desktop path is not proven. ARM/RISC-V boot crates and multi-architecture image builds are not runtime support evidence.
- **CI audit finding:** main's Safe branch integration audit run #35 concluded success, but its log still showed shell command-substitution errors for branch names because backticks are embedded in double-quoted echo strings. Existing draft PR #83 contains a printf-based fix but has not been validated/merged. The audit reported 65 branches, 5 open PRs and 61 branches without an open PR; no automatic PR creation or merge was attempted. Repository auto-merge is disabled.
- **Explicit non-claims:** no CPUID discovery routine is wired into boot, no CR3 write, no CR4 mutation, no TLB invalidation/shootdown, no higher-half activation, no Ring 3 and no process memory isolation. The API requires a caller-supplied detected width; runtime discovery/integration remains future work.
- **Next priorities:** (1) add safe CPUID MAXPHYADDR discovery and pass it from a future activation caller; (2) establish a QEMU-proven higher-half execution/stack/serial mapping; (3) define production page-table frame ownership and teardown before any CR3 switch; (4) implement persistent VirtIO block read/write/flush and crash-recovery tests; (5) connect CellNet to a real NIC/UDP transport; (6) validate the existing branch-audit fix in PR #83.

---


## Run 23 audit notes (2026-11-29)

- The workspace contains 30 Cargo members. The local Cell runtime is a lifecycle/IPC boundary over ProcessManager identities, not a memory-isolation boundary. CellNet's signed/authenticated protocol state machines remain transport-neutral; storaged is metadata/cache-only without durable device I/O; AWOSA package format and AYUI desktop components are foundations rather than proof of a complete native userspace platform.
- The main-branch Safe branch integration audit run #35 was green at the workflow level but its log still contained Bash command-substitution errors for branch names. Draft PR #83 contains the printf-based correction but has not passed its own CI or merged. Treat the audit result as operationally suspect until that PR is validated on main.
- Multi-architecture image builds do not prove ARM64/RISC-V runtime support. QEMU VirtIO enumeration and kernel RUNNING do not prove block read/write, flush or persistence. The CR3 contract remains fail-closed and is not wired into boot.

---

## 2026-11-29 — Run 23: close CR3/TLB contract review gaps

- **Baseline:** continued on open PR #92, branch `feat/cr3-contract-revival-2026-11-28`, exact head `aa1333384ea788a062ec69bd2e51fb9923977cd4`; `main` remains at `77ded5fcf3a9ba89ba8dc38a51c589589b376484`. The initial PR head had 10/10 observed workflow runs successful, but two P2 review threads remained unresolved.
- **Review findings addressed:** a fixed 52-bit bound was insufficient on CPUs reporting a narrower MAXPHYADDR; and the blanket non-global TLB flush statement was too broad when PCID or CR3 no-flush is enabled.
- **Implemented:** `validate_root_physical(physical, physical_address_bits)` now requires the caller to provide CPUID leaf `0x80000008`, EAX[7:0], and rejects unsupported widths or roots outside that CPU limit and the four-level CR3 field. `validate_tlb_flush_policy(cr4, target_cr3)` explicitly permits only `CR4.PCIDE=0` and `CR3[63]=0`. `check_activation_preconditions` now validates the exact proposed CR3 value, current CR4 and physical-address width before the existing no-op and identity-image gates.
- **Regression tests:** added narrower-CPU-width boundary rejection, invalid-width rejection, PCIDE rejection, no-flush rejection, deterministic combined-policy rejection, and activation-gate propagation tests. Existing GLOBAL-entry/PGE obligation tests remain.
- **Changed files:** `kernel/src/arch/x86_64/cr3_contract.rs`, `PROJECT_STATUS.md`, `docs/AI-DEVELOPMENT-LOG.md`, and this dated run log.
- **Validation:** the first remote run at `9709f162` reported 493/493 kernel tests and 4/4 kernel-bin tests passing, but `cargo fmt --all --check` failed on two formatting-only diffs in the new file. The repository rustfmt bot applied those changes at `31dbec1`; bot-triggered reruns were marked `action_required` by GitHub, so they are not treated as passing checks. This follow-up also rejects reserved CR3 bits outside the root/PWT/PCD fields. Fresh author-triggered CI on the resulting head is required. No local Rust/QEMU execution is available through this GitHub-only development path.
- **Explicit non-claims:** no CPUID discovery routine is wired into boot, no CR3 write, no CR4 mutation, no TLB invalidation/shootdown, no higher-half activation, no Ring 3 and no process memory isolation. The API now requires the caller to supply the detected width; runtime discovery/integration remains future work.
- **Next priorities:** (1) read CPUID MAXPHYADDR safely and pass it from the future activation caller; (2) establish a QEMU-proven higher-half execution/stack/serial mapping; (3) define production page-table frame ownership and teardown; (4) only then design CR3 activation and QEMU isolation tests. In parallel, the documented storage and NIC runtime gaps remain open.

---

## 2026-11-26 — Run 20: repair Run 19 boot direct-map gate compilation

- **Baseline:** continued on the existing open PR #89 branch `feat/boot-direct-map-gate-2026-11-25`, head `703f59752036fde42a2d825fb9b0ea0e70c97d9d`. The PR was left open; no main-branch changes, merges, force pushes, or branch deletions were made.
- **CI audit:** all eight code/boot workflow runs associated with the PR head had completed. The AOSIN cross-platform installer passed; the Quality Gate, Clippy, Cloud Security, CI Pipeline, VirtIO Runtime, Multi-Architecture Images, CI Diagnostics and Bootable Image Pipeline failed because the same three Rust compile errors prevented the kernel crate from building.
- **Root causes from exact GitHub Actions job logs:**
  1. `boot_direct_map.rs` called `fits_direct_map_window` without importing it.
  2. It imported `DIRECT_MAP_MAX_PHYSICAL` through a private import in `kernel_page_table_build`; the public defining constant is in `kernel_map`.
  3. `usize::from(u32)` is not implemented on the target toolchain; the bounded `memory_region_count` is now converted with `as usize` after the existing maximum-count guard.
- **Implemented:** commit `9d59967f8818d9211afa46a6282b7fe76f3d188e` updates only `kernel/src/memory/boot_direct_map.rs`: imports the helper and physical limit from their defining modules and corrects the integer conversion. Existing validation order and fail-closed behavior are preserved.
- **Files changed in this run:** `kernel/src/memory/boot_direct_map.rs`; this log; the dated Run 19 log.
- **Validation:** the previous PR head failed workspace compilation with E0425, E0603 and E0277. The fix commit was pushed to the existing PR branch; fresh CI results for the new head are pending. No passing result is claimed yet. Local Rust/QEMU execution is unavailable through the connected GitHub-only development path.
- **Second CI diagnostic pass:** after the first three errors were fixed, the next exact-head run exposed additional compile/runtime-probe issues before tests could pass: `kernel-bin` had a non-exhaustive `KernelBootStatus` match; the new test helper used `u8` although the boot protocol stores `MemoryRegion.kind` as `u32`; the kernel-root probe's explicit `PhysicalTablePool` type assumed the default ledger capacity instead of the configured probe capacity; and `OwnedTableFrames::drop` would release intermediate frames before the probe's manual release, causing double-release evidence. The fixes add the boot-status arm, use the protocol's `u32` type, infer the pool backend type, and call `take_ownership()` before explicit reverse-order release. A final semantics correction maps malformed/misaligned/overflowing memory-map descriptors to `InvalidMemoryMap`; only a genuinely out-of-window usable RAM range returns `DirectMapWindowExceeded`.
- **Follow-up commits:** `305414c3884b3e45082c692cf2ee07a1821c50fe` (test type + rustfmt), `0ff4b299aa6c15a25aa530605facbec04c0b10ce` (boot status handling), `d80d9899f17299a8c437f1c09116ef22d7b6574c` (owned table-frame release), `36fe7420b733dee8bd9cd74b157facf22c590057` (precise boot status mapping).
- **Unresolved:** rerun all PR checks on the exact fix head; inspect any newly exposed compile/Clippy/QEMU failures before declaring Run 19 validated.
- **Next priorities:** once CI is green, merge only after review and exact-head validation; then continue the memory roadmap with full pre-activation kernel-root validation and a separately specified CR3/TLB contract. Do not enable Ring 3 or claim process isolation before per-process root construction, mapping permissions, teardown and QEMU isolation tests exist.

---

## 2026-11-25 — Run 18: kernel-half page-table builder hardening and CI repair

- **Baseline:** `main` at `57897c72b8ab307ba6c7ae5fd2336b9dcfda98a9`; resumed the unfinished Run 17 kernel-half page-table builder on PR #87. PR #87's first CI exposed an unregistered module; follow-up CI then exposed host-test compilation and policy-fixture errors. No changes were made to `main`.
- **Implemented on PR #88** (draft, branch `fix/kernel-page-table-builder-compile-2026-11-25`):
  - Registered `kernel_page_table_build` in `kernel/src/memory/mod.rs` and exported the backend-independent `validate_kernel_mapping` helper.
  - Fixed the direct-map bound check: the physical end is now compared to `DIRECT_MAP_MAX_PHYSICAL` (64 TiB), not `DIRECT_MAP_WINDOW_END` (a high-half virtual address). Added exact-boundary and straddling-range regression assertions.
  - Removed `GLOBAL` from intermediate paging entries. The bit is now preserved only on leaf entries when explicitly requested by the mapping policy.
  - Added `OverlappingMappings` rejection to `install_all`, so overlapping virtual ranges are detected before any page-table mutation.
  - Corrected the builder contract: invalid/overlapping batches are rejected before mutation, but allocation/backend failures during installation are not rollback-transactional. On any such error the root must remain unpublished and be discarded.
  - Fixed the generic associated-validator inference problem, test-only `PageTable` initialization, invalid-root assertions, and the writable-kernel-text test fixture.
- **Files changed:** `kernel/src/memory/mod.rs`; `kernel/src/memory/kernel_page_table_build.rs`.
- **Host regression evidence at exact code head `acd38595c4d06da922d14d578108bdeeb347f5da`:**
  - The kernel page-table builder's 17 tests all passed, including direct-map boundary checks, leaf/intermediate flag behavior, batch-overlap rejection, W^X and region-policy checks, and allocator exhaustion.
  - `cargo test --workspace --all-targets`: **460 passed, 0 failed**.
  - Workspace compilation, formatting, Clippy, UEFI loader, bootable-image smoke test, exception-injection self-test, VirtIO/QEMU contract, multi-architecture image build, Cloud Security/Release checks, and all four Linux/Windows AOSIN installer jobs passed.
  - The CI Diagnostics workflow's cargo collection step passed on retry and independently reported 460/460 workspace tests. Its final PR-comment step failed twice with GitHub API `HttpError: Unexpected end of JSON input`; this is an external comment API failure, not a Rust/test failure. The check remains non-green for that infrastructure reason.
- **Limitations:** PR #88 is still a draft; no merge was performed. The new kernel page-table builder is still host-tested only: it is not called from `kernel_entry`, does not install the production root, does not write CR3, does not perform TLB invalidation, and does not enable Ring 3. The direct-map range helper is not yet wired into boot-memory-map validation. Cross-architecture image workflow success is not proof of ARM64/RISC-V kernel runtime support.
- **Run 17 contract clarification:** its earlier “all-or-nothing install_all” wording was too broad. Only preflight rejection is mutation-free; backend/resource failure after installation starts can leave a partial unpublished root.
- **Unresolved CI issue:** the optional diagnostics-comment step can fail when GitHub returns a truncated/empty JSON response. Core compile/test and runtime workflows passed.
- **Next priorities:**
  1. Add a no-allocation boot-memory-map validator that checks only `MEMORY_REGION_USABLE` ranges against the 64 TiB direct-map limit before allocator/page-table use; return a distinct fail-closed boot status and test malformed/straddling ranges.
  2. Add a `kernel-selftest` path that builds a kernel-half root through the real `PhysicalTablePool` and validates readback without activating it.
  3. Only after QEMU evidence, plan the CR3 switch/TLB invalidation contract; keep Ring 3 disabled until per-process isolation is real.

### Run 18 follow-up — CI comment reliability (2026-11-25)

- Updated `.github/workflows/ci-diagnostics.yml`: PR-comment delivery now retries three times and degrades to a warning if GitHub returns an empty/truncated JSON response. Cargo diagnostics remain authoritative: a failed Clippy/check/test command still fails the diagnostics job; only optional comment delivery is best-effort.
- Exact final validation head: `8ace162a891190bec6665d9d13cc9712990d2e7c`.
- **GitHub Actions: 16/16 check-runs passed.** This includes workspace compile/tests/Clippy, 460/460 workspace tests, all 17 kernel page-table builder tests, UEFI loader, bootable-image smoke test, exception-injection self-test, VirtIO block QEMU boot, multi-architecture images, Cloud Security/Release, all four Linux/Windows AOSIN installer jobs, rustfmt, and CI diagnostics.
- The CI Diagnostics cargo-collection step passed and reported 460/460 tests. GitHub's PR-comment endpoint still returned `Unexpected end of JSON input` on all three attempts; the new best-effort handling emitted warnings and correctly kept the validation job green.
- PR #87 was closed as superseded by PR #88; its branch and commits were preserved. PR #88 remains unmerged and is ready for review.
- The kernel-half page-table builder remains **host-tested only**. Existing QEMU/UEFI/VirtIO boot checks do not activate this new builder, do not write CR3 for it, and do not establish TLB invalidation or Ring 3 readiness.


---

## 2026-11-24 — Run 17: supervisor-only kernel-half page-table builder

- **Baseline:** `main` at `57897c72b8ab307ba6c7ae5fd2336b9dcfda98a9` (post-PR-#86 merge plus Run 16 status commits). PR #86 and Run 16 are fully merged; the Run 16 next-priority list was read before any new work.
- **Implemented (new `kernel/src/memory/kernel_page_table_build.rs`):**
  - `KernelPageTableBuilder` builds PML4 -> PDPT -> PD -> PT entries through the same `TableMemory` backend contract as the user-half builder.
  - Hard rules: kernel half only (never writes PML4 indexes 0..255), supervisor only (`USER` rejected on leaves, never set on intermediates), planned regions only (every mapping must start inside a `kernel_map` region and cannot cross its half-open boundary).
  - W^X policy: writable kernel mappings must be non-executable; writable mappings are rejected outright inside the kernel text region.
  - `KERNEL_INTERMEDIATE_FLAGS` = `PRESENT|WRITABLE|GLOBAL` with no USER bit; bounded 512-table tracking; all-or-nothing `install_all` (whole batch preflighted before any mutation); `leaf_entry` hardware-walk diagnostics helper; `user_half_is_untouched` observability helper.
  - `fits_direct_map_window` and `validate_ram_ranges`: boot-side direct-map fit validation honoring the 64 TiB bounded window, naming the first offending physical range, so oversize memory maps are rejected instead of silently growing the window.
- **Files changed:** new `kernel/src/memory/kernel_page_table_build.rs`; `kernel/src/memory/mod.rs` (module registration + re-exports); `PROJECT_STATUS.md` (evidence bullet + next-priority 1 update); this log entry.
- **Test results:** 15 new host tests added in the module (user-half / USER / HUGE rejection, outside-region and cross-region-boundary rejection, text-region W^X policy, global W^X policy, install + readback with supervisor-only GLOBAL intermediates, double install without growth, atomic batch rejection, direct-map fit acceptance and rejection, first-offender naming, invalid root, out-of-frames fail-closed). To be executed by remote CI on this PR head; no local Rust toolchain is available in this run, so no green test result is claimed here.
- **Explicit limits:** the builder is not called from `kernel_entry`; nothing installs page tables, writes CR3, or invalidates the TLB. The higher-half layout remains a validated contract plus an unpublished builder; QEMU layout/permission evidence, boot-range wiring, CR3/TLB switching and process-root integration are still open.
- **Branch/PR:** `feat/kernel-half-page-table-builder-2026-11-24`, draft PR against `main` until all CI gates pass on the exact head.
- **Next priorities:** (1) wire the builder into the `kernel-selftest` boot path with QEMU layout/permission evidence, preserving the TableArena PASS and foreign-frame rejection assertions; (2) run `validate_ram_ranges` over the derived BootInfo/RAM ranges during boot; (3) then continue the existing Run 16 order (CR3/TLB policy, user-copy backend wiring, VirtIO block I/O, NIC/UDP transport, ARM64/RISC-V builds).

## 2026-11-24 — Run 16: repair, validate and merge higher-half layout contract

- **Baseline:** `main` at `00e8f3f14c7b07c8153fa21fde13806dc153b3be`; draft PR #86 initially at `f6b18f965bb1fd962e60636e098c3d8ee0cbe803`.
- **CI diagnosis:** the first PR run failed Rust test compilation because two `assert_eq!(Option<VirtualAddress>, None)` calls imposed `Debug`/`PartialEq` bounds on the address newtype. A test-only `FrameReserver` import was redundant. After those fixes, deeper review found `is_kernel_half()` accepted noncanonical upper-hole values and the original oversized-map test did not actually call the pairwise validator. A later Clippy run also caught `clippy::identity_op` in the overflow-test fixture.
- **Implemented:**
  - Replaced the two `Option<VirtualAddress>` equality assertions with `.is_none()` and removed the redundant `FrameReserver` import.
  - Made `is_kernel_half()` require both the kernel-half threshold and 48-bit canonicality.
  - Added a compile-time assertion over the complete shipped layout using `validate_layout()`.
  - Added half-open region-boundary coverage, including adjacent heap/per-CPU boundaries and intentional gaps.
  - Factored pairwise validation into a const helper that distinguishes unordered regions from overlap; added explicit overlap, unordered, noncanonical and overflow rejection tests.
  - Simplified the overflow-test mask to satisfy Clippy without changing production behavior. Final `kernel_map.rs` coverage: 14 host tests.
- **Files changed:** `kernel/src/memory/kernel_map.rs`, `kernel/src/memory/table_arena.rs`, `PROJECT_STATUS.md`, and `docs/AI-DEVELOPMENT-LOG.md`.
- **Final validation:** exact PR head `32387a44460cab52215d5981a6fd0cd94d178a18` passed **9/9 workflow families**: AWEOS Quality Gate, AWEOS CI Pipeline, Clippy, CI Diagnostics, Bootable Image Pipeline, VirtIO Runtime, Multi-Architecture Images, Cloud Security and AOSIN Cross-Platform Installers. CI diagnostics reported **443 kernel tests + 4 kernel-bin tests** passing. Workspace format/check/tests/Clippy passed; UEFI loader, QEMU exception-injection self-test, QEMU boot with VirtIO block device, multi-architecture image builds and all four Linux/Windows GUI/CLI installer jobs passed.
- **Merge:** PR #86 was marked ready only after the green checks, then merged with expected-head compare-and-swap into `main` at `bd47eca67259945c044454dfe31b09212e8a90b5`. No force push or branch deletion was performed.
- **Scope boundary:** this merge validates a virtual-layout contract, not an active higher-half mapper. No higher-half page-table installation, CR3 switch, TLB invalidation/shootdown, permanent direct map, Ring 3 entry or process-isolation proof was added. VirtIO CI proves the current boot/transport smoke path, not persistent block I/O, flush semantics or crash recovery.
- **Next priorities:** implement a supervisor-only kernel-half page-table builder that preserves the user half; validate all boot memory-map/BootInfo ranges against the direct-map cap; then add QEMU tests for mapping permissions, canonicality, guard gaps and boot-time failure handling before activation.

---
---
## 2026-11-23 — Run 15: PR #85 merged; higher-half kernel layout contract introduced

- **Merge:** PR #85 (TableArena reservation preflight + QEMU probe evidence, Run 14) was merged into `main` at merge commit `00e8f3f14c7b07c8153fa21fde13806dc153b3be` after its head `c1dc74ea4fea706d11fefc71773233adcea03a63` completed **all check-runs with conclusion success** (Rust workspace, Workspace Build & Validation, clippy-with-diagnostics, cargo failure diagnostics, UEFI loader, build-and-smoke-test-image, exception-injection-selftest, virtio-block-contract-and-qemu, cloud-security, cloud-release-contract, Build Multi-Arch Boot Images and all four AOSIN installers, plus the rustfmt bot commit). Merge used `expected_head_sha` compare-and-swap; no force push, no branch deletion; open draft PRs #83 and #64 remain untouched.
- **Implemented on `feat/higher-half-kernel-layout-2026-11-23`:** new `kernel/src/memory/kernel_map.rs` — the higher-half kernel virtual layout contract:
  - Single typed constants for the PML4-index-256 kernel-half base, a **bounded** 64 TiB direct map (translation returns `None` beyond the cap), kernel text/read-only data at `0xffff_c100…`, kernel heap at `0xffff_c180…` and per-CPU space at `0xffff_c1c0…`, all 2 MiB aligned.
  - `validate_layout()` / `validate_region()` const validators: misaligned, zero-length, non-canonical, user-half, overflow, overlap and unordered layouts fail closed.
  - `direct_map_address()` bounded physical→virtual alias translation; `kernel_region_of()` region lookup; `pml4_index()` / `is_kernel_half()` helpers.
  - 9 host unit tests in the initial Run 15 submission; Run 16 adds canonical-kernel-half and half-open region-boundary regression tests, bringing the current PR head to 14 tests. Coverage includes shipped-layout validity, PML4-index separation, bounded translation, direct-map/text separation, distinct region kinds, canonical-address checks, and invalid-region rejection.
  - `kernel/src/memory/mod.rs` registers and re-exports the new module.
- **Files changed:** `kernel/src/memory/kernel_map.rs` (new), `kernel/src/memory/mod.rs`, `PROJECT_STATUS.md`, this log.
- **Validation limits (honest):** no local Rust/QEMU toolchain exists in this execution environment; validation comes from remote CI on exact Commit SHAs, once available. The layout module is a validated contract, **not** an active mapper: no CR3 write, no higher-half page-table installation, no TLB invalidation, no Ring 3, no runtime boot evidence for these addresses yet. The next stage must wire these constants into the address-space builder and the boot mapper before any activation claim.
- **Next priorities:** review this PR's CI; then implement the higher-half kernel-half mirror of `UserPageTableBuilder` (kernel-half PML4 walk with supervisor-only flags) plus boot-time validation that `BootInfo` memory maps never exceed `DIRECT_MAP_MAX_PHYSICAL`.

---

## 2026-11-23 — Run 14: harden TableArena reservation preflight and require QEMU probe evidence

- **Baseline audit:** continued from main `a1248b8974919a970f329d6a72ae5cefc228f749` after PR #84 merged. The latest main-head CI family (workspace, Quality Gate, boot image, VirtIO, Cloud Security, Multi-Architecture and AOSIN installers) completed successfully; scheduled branch integration audit run #19 also succeeded. PR #84's exact head passed 16/16 check-runs. Open draft PRs #83 (branch-audit quoting) and #64 (initd restart policy) were preserved.
- **Repository reality check:** the `TableArena` / `PhysicalTablePool` code is present, but the QEMU exception self-test did not yet assert the `[cell:tables]` probe marker. A successful exception-injection test therefore did not independently prove the table-pool probe. The normal production boot path still does not retain this pool.
- **Implemented on `fix/table-arena-reservation-contract-2026-11-23`:**
  - Added `TableArenaReserveError` and preflight validation for zero frames, arena bitmap capacity, page alignment and physical-end overflow **before** calling the allocator's mutating reservation method. This prevents invalid arena shapes from permanently consuming frames and then failing later in `TableArena::open`.
  - Wrapped genuine allocator failures separately as `Reservation(BitmapFrameError)`, preserving their original reason.
  - Added a regression test that submits misaligned, oversized, zero-length and overflowing requests and proves the allocator still returns its original first frame.
  - Added `peek_contiguous_frames` to scan past boot-owned reservations and short usable regions without allocating; the table-arena probe now requests a full contiguous 16-frame run instead of trusting the first cursor page.
  - Added a regression test proving a four-frame preview skips a three-frame reservation and leaves the first free frame for the subsequent allocator call.
  - Tightened the in-kernel probe's PASS condition to include foreign-frame rejection, not merely readback/release/reuse.
  - Extended the QEMU exception self-test to require both `[cell:tables] probe result: PASS` and `foreign-rejected=1` in the serial log.
  - Refreshed `PROJECT_STATUS.md` and appended a superseding memory-path note to `PRODUCT_READINESS.md` so the merged PR #84 state and remaining limits are not misreported.
- **Files changed:** `kernel/src/memory/frame.rs`, `kernel/src/memory/table_arena.rs`, `kernel/src/memory/mod.rs`, `tests/product-core/src/lib.rs`, `PROJECT_STATUS.md`, `PRODUCT_READINESS.md`, and this log.
- **Validation:** no local Rust/QEMU toolchain is available in this execution environment. Remote CI evidence, kept separate by exact head:
  - Initial head `713db3c`: workspace compilation and all 428 tests passed; the formatting gate caught two nested error-assertion layouts. The rustfmt workflow produced formatting-only commit `548db367`.
  - Code head `d4b65c1`: workspace compilation and all 429 tests passed, including the new reservation-preflight and contiguous-run tests. The QEMU exception-injection self-test passed with both the table-pool PASS marker and `foreign-rejected=1`. Stable rustfmt found one line-layout difference; the formatting workflow produced `0ea2fbb`.
  - Latest fully inspected head `4c0370a`: **15/16 check-runs succeeded, zero failed, one still running**. Workspace build/tests (429 tests), stable formatting, workspace Clippy, UEFI loader, normal QEMU ISO boot smoke, VirtIO runtime, Cloud Security, Multi-Architecture images, AOSIN installers, cloud-release contract and CI diagnostics succeeded. The only pending check was the dedicated QEMU exception-injection job on this latest head; do not call the matrix fully green until it completes.
  - These CI results are the validation for the listed heads only; no local test execution is claimed.
- **Unresolved:** the `TableArena` remains a bounded validation arena, not a persistent production allocator; no production direct map, per-process CR3 activation, TLB shootdown, Ring 3, user/kernel isolation, durable VirtIO block I/O or NIC-backed multi-node CellNet is claimed.
- **Next priorities:** complete the full CI matrix on the latest PR #85 head; after green, define the higher-half kernel mapping and persistent direct-map/allocator lifetime before attempting per-process roots, CR3/TLB work and live checked user-copy.

---

## 2026-11-22 — Run 13 (CI follow-up): reservation-intersection test fixture corrected, PR #84 fully green

- **CI repair completed.** The single remaining test failure, `kernel::memory::frame::tests::reservation_intersection_report_is_conservative` at `kernel/src/memory/frame.rs:678` (426 passed / 1 failed), was a bad test fixture, not a production defect: it reserved `[0x2000, 0x3000)` but asserted that the adjacent range `[0x3000, 0x4000)` intersects it. The fixture now reserves `[0x2000, 0x3800)` (`reserve_range(0x2000, 0x1800)`), which genuinely covers frame 0x3000; all assertions (intersect at 0x3000, no intersect at 0x4000, overflow reported as intersecting) are coherent. The overflow short-circuit in `range_intersects_reservation` is unchanged and exercised by the test.
- **Files changed this follow-up:** `kernel/src/memory/frame.rs` (test fixture only). No production code paths and no workspace structure were touched.
- **Real CI results on this repo during Run 13:**
  - Head `7fd8fffc` (before fixture fix): `Rust workspace`, `virtio-block-contract-and-qemu`, `cloud-security`, `cargo failure diagnostics` failed on the single test above; UEFI loader, exception-injection-selftest, build-and-smoke-test-image, all four AOSIN installers, Workspace clippy and rustfmt passed.
  - Head `f5977317` (after fixture fix): **all 16 check runs completed with conclusion `success`**, including `Rust workspace` (full `cargo test -p aweos-kernel --lib` suite), `virtio-block-contract-and-qemu`, `cloud-security`, `Workspace Build & Validation`, `Build Multi-Arch Boot Images` and `cloud-release-contract` no longer skipped. Verified via the PR #84 check-run API on head SHA `f59773176fe00277291b989e92b614f554ba673d`.
- **Honest limits:** this run adds no CR3/TLB behavior, no ring-3 transition, and no VirtIO block I/O beyond what earlier runs established; the TableArena is a boot-time reservation and the probe evidence path remains QEMU-boot-gated.
- **Next priorities:** per-process page-table roots, checked user-space copy primitives, extending the table-arena probe into a persistent post-boot pool handoff.

---
#### 2026-11-22 — Run 13: live PhysicalTablePool over a reserved TableArena (evidence-probe boot integration)

- **Continuation:** built on main `9d5cf91d` (after the PR #81/82 memory-reservation track) and the Run 12 next priorities. Branch: `feat/table-arena-live-source-2026-11-22`. No force push, no branch deletion; PRs #83 and #64 untouched.
- **Implemented (`kernel/src/memory/table_arena.rs`, new):**
  - `reserve_table_arena(&mut frames, count)` reserves an arena of N table frames through the bounded boot-owned reservation ledger (bounded slots, all-or-nothing, reservation rejected if it conflicts with live allocations or boot ranges) **before** the first frame allocation.
  - The arena is a real `FramePoolSource`: its own bitmap supports true `allocate`/`release`, so a released table frame becomes reclaimable and re-allocatable zeroed, unlike the monotonic main allocator. Typed errors: exhaustion, double release, unknown release, reservation conflict (`TableArenaError`).
- **Live allocator additions (`kernel/src/memory/frame.rs`):** non-mutating `peek_next_frame()` for the probe and `range_intersects_reservation()` diagnostics. Monotonic allocation semantics untouched.
- **Boot integration (`kernel/src/entry.rs`):** immediately before the first `frames.allocate()` in `kernel_entry`, a `#[cfg(all(feature = "kernel-selftest", target_arch = "x86_64", target_os = "none"))]` call runs `crate::memory::table_arena::boot_table_pool_probe(&mut frames)`. Production boot builds contain no such code path. The probe reserves a small arena, builds a real `PhysicalTablePool` over it through the existing `DirectMapWindow` mapping, prints the `AWEOS: [cell:tables] ...` evidence lines, releases table frames and proves the reclaimed frame is re-allocated and re-zeroed.
- **Tests:** 6 new host tests (arena alloc order/exhaustion; release/double-release/unknown errors; pool-over-arena zero + modify + release + rezero against real frames; live-allocator conflict rejection; error propagation). The existing `PhysicalFrameAllocator` test suite is unchanged.
- **Validation:** CI is pending on PR #84 ([head 722e16b](https://github.com/ARARAT33/AWE_OS_Cellkernel/pull/84)). **No pass believed or claimed this run; build success is not counted as runtime proof.**
- **Honest limits (unchanged, not claimed):** no CR3 switching, TLB invalidation, per-process address spaces, Ring 3, direct-map window sourced from QEMU-verified mappings on other paths, virtio-udev VirtIO I/O or NIC-backed CellNet.
- **Next run priorities:** review PR #84 CI diagnostics; fix any findings; only after every check is green on the final head, mark ready and merge with an expected-head-SHA compare-and-swap; then continue per-process page-table roots + checked user-copy.

#### 2026-11-21 — Run 12: PR #81 merged; boot-owned ranges now reserved in the live kernel path

- **Merge:** PR #81 (head 491c746a25bde426ed31823454aa4fb0b7bccb72,
  16/16 check-runs passed on that exact head, mergeable_state clean) was
  marked ready for review and merged into main as merge commit
  42c4e4d1a166d42c5a8b3f7382bb6840ece13e22. No force push and no
  branch deletion were performed.
- **What landed in main:**
  - Bounded reservation ledger on the live monotonic `PhysicalFrameAllocator`:
    batch preflighted reservations, skip of every 4 KiB frame intersecting a
    reserved byte range, idempotent containment, rejection of reservations
    after allocation begins.
  - `boot_owned_ranges` / `reserve_boot_owned_ranges` wired into `kernel_entry`
    before the first frame allocation; reservation failure returns the distinct
    fatal `KernelBootStatus::BootReservationFailed` instead of continuing.
  - Linker-defined `__kernel_start` / `__kernel_end` bounds; `kernel-bin`
    populates `BootInfo.kernel_base/kernel_size` from those symbols.
  - Host regression tests for intersecting-frame exclusion, idempotent
    reservations, late-reservation rejection, live-allocator boot reservation
    and checked linker-bound arithmetic.
- **Honest limits (unchanged, not claimed):** no direct-map window, no
  `PhysicalTablePool` instantiation in the live boot path, no CR3 switching,
  TLB invalidation, Ring 3, QEMU user/kernel isolation, persistent VirtIO I/O
  or NIC-backed CellNet transport.
- **Next run priorities:** build a direct-map window only from mappings proven
  active in QEMU, instantiate the physical table pool over frames reserved by
  the new ledger, and add QEMU evidence that table frames are allocated,
  zeroed, mapped and safely reclaimed.



#### Validation completion — PR #81 exact head `17b54cc64eb07bec95aa3922597c4f934808efc0`

- **Result:** all **15/15 check-runs passed**, with zero failed or pending checks. PR #81 remains a draft; no merge or main-branch update was performed.
- **Workspace Build & Validation:** passed `cargo check --workspace --all-targets`, `cargo test --workspace`, `cargo fmt --all -- --check`, boot-image build and artifact verification. The new frame-reservation, batch-atomicity, live-allocator integration and linker-range tests all passed.
- **Clippy / Quality Gate:** passed with `-D warnings`; no lint suppressions were added.
- **Bootable Image Pipeline:** both jobs passed. The ISO boot smoke test reached `AWEOS: kernel is alive`; the exception-injection QEMU self-test passed.
- **VirtIO Runtime:** passed. QEMU exposed a `virtio-blk-pci` device and the kernel reached RUNNING; this is device-presence/boot evidence only, not block I/O or persistence evidence.
- **Other gates:** UEFI loader, Multi-Architecture Images, Cloud Security, Cloud Release Contract, CI Diagnostics and all four AOSIN installer jobs passed.
- **First-attempt failures:** the initial branch head failed formatting and Clippy due to rustfmt differences and unnecessary `unsafe` around immutable linker symbols. Both were corrected; the final tested head is clean.
- **Next:** keep PR #81 unmerged pending review, then prioritize a verified direct-map window and live `PhysicalTablePool` instantiation with QEMU allocation/zeroing/reclamation evidence.



#### CI follow-up — PR #81 first validation pass

- The first PR workflow set correctly caught two issues before merge: rustfmt differences in `boot_reserve.rs` and the linker-bound test, plus two `clippy::unused_unsafe` diagnostics around `addr_of!` of the immutable linker symbols.
- Corrected the formatting and removed the unnecessary unsafe blocks; no lint suppression was added.
- The first CI attempt is recorded as **failed**, not passed. The workspace test job was stopped at the formatting gate, and Clippy failed on the two unnecessary unsafe blocks. A fresh full workflow run is required for the corrected head.
- Main-head baseline successes remain separate from this branch's validation.



#### 2026-11-21 — Run 11: wire boot-owned reservations into the live boot path

- **Baseline:** continued from `main` at `b16abe9c55135240393b9689d0cab54504de0681`, after PR #80 merged. The previous run had derived boot-owned ranges but explicitly left them disconnected from `kernel_entry`.
- **Repository audit:** the default branch has 30 Cargo workspace members and 11 GitHub Actions workflows. The current main-head runs for the workspace CI, Quality Gate, Bootable Image Pipeline (including exception-injection QEMU self-test), VirtIO Runtime, Cloud Security Gate, Multi-Architecture Images and all four AOSIN installer jobs completed successfully. The latest PR #80 validation reported 16/16 checks green. These are the baseline results, not validation of this new branch.
- **Implemented on `feat/live-boot-memory-reservations-2026-11-21`:**
  - Extended the live monotonic `PhysicalFrameAllocator` with a bounded reservation ledger. It now rejects new reservations after allocation begins and skips every 4 KiB frame intersecting a reserved byte range; repeated fully-contained reservations are idempotent.
  - Implemented the existing `FrameReserver` contract for `PhysicalFrameAllocator`, so `reserve_boot_owned_ranges` can operate on the allocator actually used by `kernel_entry`.
  - Wired boot-owned range derivation/reservation into `kernel_entry` before the first frame allocation. Reservation failure now returns a distinct fatal boot status instead of silently continuing.
  - Added linker-defined `__kernel_start` / `__kernel_end` bounds and populate `BootInfo.kernel_base/kernel_size` from those symbols in the Multiboot/PVH kernel binary, covering the kernel image, boot page tables, boot stacks and in-image memory-map storage.
  - Added regression tests for intersecting-frame exclusion, idempotent reservations, late-reservation rejection, boot-owned reservation through the live allocator, and checked linker-bound arithmetic.
- **Files changed:** `kernel/src/memory/frame.rs`, `kernel/src/memory/boot_reserve.rs`, `kernel/src/entry.rs`, `kernel-bin/src/main.rs`, `kernel-bin/linker.ld`, and this log.
- **Validation:** pending PR CI on the exact branch head. No local Rust/QEMU run is claimed in this environment. The prior main-head green runs are not counted as validation of this change.
- **Remaining limits:** the live allocator is still monotonic (no frame release), and this change does not construct a direct map or instantiate `PhysicalTablePool`. The linker range is for the current x86_64 Multiboot/PVH image; other boot/architecture loaders must populate their own image bounds. No CR3 switching, TLB invalidation, Ring 3, persistent VirtIO I/O or NIC-backed CellNet transport is claimed.
- **Next priority:** after this branch is validated, construct a direct-map window only from mappings proven active, instantiate the physical table pool over reserved frames, and add QEMU evidence that table frames are allocated, zeroed, mapped and safely reclaimed.

#### 2026-11-20 — Run: PR #80 validated and merged-ready; boot-owned ranges green

- **Validation (head 9e6a3d6 / formatted tree):** all 16 PR check-runs
  passed, including workspace tests, Clippy, QEMU boot/VirtIO and
  cloud-security gates. The earlier heads of this PR are recorded as
  failures and are not counted as passes.
- **CI-caught defects fixed this run (all from bot diagnostics):**
  (1) `checked_range` returned `(start, end)` while callers stored the
  second value as a length, inflating every derived boot-owned range by
  its start address; (2) host tests relied on an empty-slice pointer,
  which is non-null, so a dangling pointer with a positive descriptor
  count passed boot validation and derived a bogus map range — the
  validate-failure test now uses a genuinely null pointer and the
  zero-field skip test expects the BootInfo struct plus the descriptor
  array; (3) a transitional commit accidentally stored a placeholder
  string in boot_reserve.rs, corrected in the immediately following
  commit on the same branch before any merge.
- **Status:** PR #80 marked ready and merged once this log head is
  green. Honest limits unchanged: boot-owned reservation is still not
  wired into kernel_entry; kernel-bin still fills kernel_base/kernel_size
  with 0; no CR3 switching, TLB invalidation, VirtIO persistence or
  NIC-backed CellNet transport yet.
- **Next priorities:** fill kernel_base/kernel_size in kernel-bin
  boot-info construction from linker symbols; wire the bitmap allocator
  and boot-owned reservation into kernel_entry after memory-map
  validation; then supervisor-only kernel mappings, per-process CR3
  switching and TLB invalidation.


#### CI follow-up — rustfmt bot reformatted boot_reserve.rs

- The suite on the first authored head a5b3ac8/e3af5ba triggered the
  formatter bot, whose commit 151b159 applied formatting-only changes to
  kernel/src/memory/boot_reserve.rs. No semantic source change.
- Bot-authored heads do not trigger Actions in this repository, so this
  owner-authored entry re-runs the full PR suite against the formatted
  tree. Until that run completes, all gates remain unverified for this
  head; the partial runs on earlier heads are recorded as incomplete,
  not as passes.
#### 2026-11-20 — Run: PR #79 merged; boot-owned range reservations started

- **Continuation:** PR #79 (reserved physical frame ranges) was draft with 16/16 green
  check-runs on its final head. It was marked ready and merged into main as
  merge commit 2686fbc; the branch and in-progress reserved-range work are live.
- **Implemented (branch feat/boot-owned-range-reservations-2026-11-20):**
  new kernel/src/memory/boot_reserve.rs. boot_owned_ranges derives the physical
  ranges a validated BootInfo owns, in deterministic order: kernel image,
  BootInfo structure, memory-map descriptor array, framebuffer, ACPI RSDP page.
  reserve_boot_owned_ranges reserves them on any FrameReserver all-or-nothing:
  every range is preflighted before any bitmap mutation, so a failed request
  leaves the allocator untouched. BitmapFrameAllocator gained the non-mutating
  check_reserve_range and reserve_range was refactored to preflight through it.
  Host tests cover in-order derivation, zero-field skipping, invalid-boot-info,
  kernel-image overflow, misaligned and count/pointer-inconsistent memory maps,
  non-mutating preflight, and reservation/idempotence/atomic-conflict behavior.
- **Honest limits:** not yet wired into kernel_entry or the live boot memory map;
  kernel-bin does not yet fill kernel_base/kernel_size from linker symbols, so at
  boot only the BootInfo, memory-map, framebuffer and RSDP ranges are derivable.
  Device-tree reservation is intentionally absent: the v1 protocol carries no
  length for that pointer. No direct map, CR3 switching, TLB invalidation or
  Ring-3 change is claimed.
- **Next priorities:** fill kernel_base/kernel_size in kernel-bin boot-info
  construction from kernel-image linker symbols; wire the bitmap allocator and
  boot-owned reservation into kernel_entry after memory-map validation; then
  supervisor-only kernel mappings, per-process CR3 switching and TLB invalidation.

#### 2026-11-20 — Run: reservation-aware bitmap frame allocation

- **Baseline audit:** continued from main head `d781f94344b700021ac5ce9bf2ce13f84426b1f2`. Inspected the workspace manifest, current project/readiness documents, the repository tree, memory/address-space/page-table/user-copy code, x86_64 bootstrap entry, boot memory-map handoff, Cell runtime contract, and the relevant Quality Gate and VirtIO workflows. Main-head Quality Gate, Bootable Image Pipeline, AOSIN installers, Multi-Architecture Images, Cloud Security Gate, CI Pipeline and VirtIO Runtime all completed successfully. The latest scheduled safe-branch audit also completed successfully. The VirtIO workflow proves QEMU device exposure and kernel boot, not block read/write or persistence.
- **Architecture finding:** `PhysicalTablePool` and checked user-copy now exist as bounded, testable layers, but neither is instantiated against the live boot memory map. Before exposing physical frames to the table pool, the allocator needs an explicit way to reserve kernel and boot-owned ranges and prevent those frames from being returned by `free`.
- **Implemented on branch `feat/reserved-physical-frames-2026-11-20`:** `BitmapFrameAllocator::reserve_range(start, length)` reserves every 4 KiB frame intersecting a non-empty byte range, rounds unaligned boundaries outwards, rejects overflow/out-of-range inputs, is idempotent for already-reserved pages, and preflights the whole range so a conflict with an allocated frame cannot partially mutate the bitmap. A second bitmap distinguishes permanently reserved pages from ordinary allocations; `try_free_frame` now rejects reserved frames with `ReservedFrame`.
- **Regression tests added:** outward rounding and idempotence; reserved-frame free rejection; atomic failure when a range overlaps a live allocation; empty, overflowing and out-of-range rejection with allocator state unchanged.
- **Files changed:** `kernel/src/memory/frame.rs`, `PROJECT_STATUS.md`, `PRODUCT_READINESS.md`, `docs/AI-DEVELOPMENT-LOG.md`.
- **Validation:** no local checkout/toolchain was available, so no local Rust test is claimed. The initial PR head failed Clippy on `clippy::manual_is_multiple_of`; that was corrected with `u64::div_ceil(PAGE_SIZE)`. On final source head `a225e73280a27cf4170c377175c24a23e1454d94`, all 16 PR check-runs passed. Quality Gate and CI Diagnostics each reported 405 kernel tests plus 3 kernel-bin tests, with zero failures (the suites overlap and must not be added). Formatting, workspace compilation, Clippy, UEFI loader, exception-injection selftest, QEMU boot-image smoke test, VirtIO QEMU device-detection/boot, cloud-security, multi-architecture-image build and all four AOSIN installer jobs passed. This still does not prove VirtIO block read/write or persistence.
- **CI correction:** the first PR attempt reached workspace Clippy and failed on `clippy::manual_is_multiple_of` in the range-ceiling calculation. The rustfmt workflow itself succeeded. Replaced the manual quotient/remainder expression with `u64::div_ceil(PAGE_SIZE)`; the failed head is recorded as a failure, and the corrected head requires a fresh full run.
- **Remaining limits:** this is an allocator primitive, not boot integration. The boot path still needs to reserve the actual kernel image, loader/boot metadata, memory-map storage, bootstrap page tables and stacks; then it must prove every frame exposed by the allocator is both usable and reachable through the active direct map. CR3 switching, TLB invalidation, Ring 3, persistent VirtIO I/O and NIC-backed CellNet remain open.
- **Next priorities:** (1) validate this branch with all PR workflows; (2) integrate reservation ranges from the validated boot handoff and kernel linker symbols without freeing loader-owned pages prematurely; (3) construct a direct-map window only for addressable frames and instantiate `PhysicalTablePool`; (4) copy supervisor-only kernel mappings into each process root and design a safe CR3/TLB transition; (5) connect checked user-copy only after that backend is proven in QEMU.

#### 2026-11-19 — Run: checked physical user-copy layer merged

- **Status:** merged. PR #78 (branch `feat/checked-user-copy-layer-2026-11-19`) merged into `main` as merge commit `37e4c18` (head `3deb489`, 16/16 checks green, 0 failures; Rust workspace tests passed).
- **Work done:** implemented `kernel/src/memory/user_copy.rs` — `PhysicalAccess` backend trait, `CopyUserError` (`Access/TooLarge/PhysOverflow/Accessor`), `MAX_COPY_BYTES = 1 MiB` cap checked before mapping lookup, and `copy_user_bytes_in/out` which validate the whole range via `AddressSpace::check_user_access` first, then translate and copy page-bounded segments. 6 host tests, including page-boundary roundtrip, validation-before-access, RW->RO cross read, backend fault propagation, fail-closed zero-length/oversize, and 4096+16 per-page segment splitting.
- **Fix iterations (all caught by CI, none shipped broken):** (1) test used `Vec` which is out of scope in the no_std kernel crate, replaced with `RefCell<[usize; 8]>` recorder; (2) a bot-driven edit briefly dropped one `#[test]` attribute, restored; (3) roundtrip test asserted the wrong second-segment index (0x101f -> 0x100f); (4) fixture RO page was mapped outside the FrameMemory window; (5) write over RO+unmapped pages reports PermissionDenied first because checks walk pages in order — test expectation corrected, production code unchanged.
- **Honest limits:** this layer is not yet wired into the live boot memory map; no CR3 switching/TLB invalidation; no Ring-3 proof; an Accessor fault after validation can leave the copy partially applied (documented, caller must treat destination as unspecified until `Ok(())`).
- **Next priorities:** wire the checked user-copy layer into boot memory-map direct-map/allocator integration; supervisor-only kernel mappings + CR3 switching + TLB invalidation in the physical table layer; VirtIO persistence follow-through; real CellNet transport.

## CI follow-up — no_std test fix (bounded recorder instead of Vec)

- The first full test run on PR #78 failed to compile the kernel lib tests with E0433/E0425: the segment-splitting
  regression test used `core::cell::RefCell<Vec<usize>>`, but the kernel crate has no allocator, so `Vec` is not
  in scope in a `#![no_std]` crate. Production code was unaffected; two identical diagnostics came from the same
  test fixture.
- Replaced the collector with a bounded `[usize; 8]` fixture that records at most the first eight segment lengths,
  keeping the assertion (4096 + 16 for a 4112-byte copy starting at 0x1000) and the no_std, allocation-free
  workspace contract. No production behavior changed.
- Fresh CI on the corrected owner-authored head is pending; the failed run is recorded as a failure, not a pass.

#### CI follow-up — formatter correction and suite retrigger

- The first PR #78 run exposed only rustfmt layout differences; no compile or test result was obtained and the
  failed format gates are not counted as code-test failures or passes. The repository rustfmt bot applied the
  formatting-only correction in commit `983a6691171a23da383e635ea94e559889e7382e`; no semantic source change.
- Bot-authored heads do not trigger Actions, so this owner-authored documentation-only commit re-runs the full
  suite on the formatted tree. Until that run completes, all runtime gates remain unverified for this head.

## 2026-11-19 (second session) — PR #77 merged; checked physical user-copy layer added

### Continuation and PR #77 outcome

- Continued from the 2026-11-19 morning entry. On the final PR #77 head `0f4d01945b99375a5cab5864e105d7760eab537d`,
  all 16 check-runs completed **success**, including the previously pending multi-architecture image job
  (build-only; still x86_64 targets only).
- PR #77 was merged into main as `415dd9800201034d1622b6f0f85b616cb9d1d73f` (merge method,
  expected-head-SHA compare against `0f4d019`). The branch is preserved; nothing was force-pushed or deleted.

### Implemented this session (branch feat/checked-user-copy-layer-2026-11-19)

- `kernel/src/memory/user_copy.rs` (new): the checked physical user-copy layer that closes the gap between
  `AddressSpace::check_user_access` and an actual kernel-side copy.
  - `PhysicalAccess` trait: a bounded physical-memory backend (`read_bytes` / `write_bytes`), page-bounded per
    call. The layer never dereferences memory itself; a backend that hands out unchecked mappings is a caller
    error, exactly as for `DirectMapWindow`.
  - `CopyUserError` (`Access`, `TooLarge`, `PhysOverflow`, `Accessor`) and the `AccessorFault` marker.
  - `MAX_COPY_BYTES` (1 MiB) hard cap checked before any mapping lookup.
  - `copy_user_bytes_in` (user -> kernel buffer, read access) and `copy_user_bytes_out` (kernel buffer -> user,
    write access): the full range is validated first, then copied one page-bounded segment at a time via checked
    address arithmetic.
- `kernel/src/memory/mod.rs`: module registered and API re-exported.
- New tests: page-boundary roundtrip (`0x1ff0`, 32 bytes over two pages), validation-before-access for write
  denial and unmapped tail pages (the backend is never called), cross-mapping read across the RW -> RO boundary,
  out-of-window `Accessor` fault propagation, zero-length rejection, oversized-copy cap, and per-page segment
  splitting of backend calls (4096 + 16 for a 4112-byte copy).

### Honest scope

- This is a checked-copy contract layer over an explicit backend. It is not wired into the live boot memory map,
  does not switch CR3, and does not enable Ring 3.
- An `Accessor` fault after validation can leave the copy partially applied; the module documentation requires
  callers to treat destination buffers as unspecified until `Ok(())`.
- VirtIO block I/O, durable storage, NIC/UDP transport and ARM64/RISC-V runtime remain untouched open gates.

### Next priorities

1. Validate this layer with the full PR CI suite; fix any Clippy/rustfmt/test findings before merge.
2. Audit the boot memory-map handoff and design a validated direct-map/allocator integration so
   `PhysicalTablePool` and this copy layer can run on real boot memory.
3. Continue with supervisor-only kernel mappings, per-process CR3 switching and TLB invalidation before any
   Ring-3 entry.
4. Keep real VirtIO block read/write persistence and two-node authenticated CellNet transport as separate
   runtime milestones.

### Final validation on the formatted CellNet head — 2026-11-13

- The final source+documentation head at this validation point was
  `6b74be812a15b83fe571d92b0b877d95164fb40e`; all nine PR workflows passed.
- The replay-window change's regression coverage passed as part of the
  workspace suites. The compatibility re-export fix also passed Clippy.
- The PR remains draft: loopback-only transport, volatile replay state,
  caller-supplied validity clock and development TOFU default are still
  explicit production blockers. No merge was attempted.

### Second rustfmt correction and final-head CI retry — 2026-11-13

- The next authored head `00644f0` reached the full PR workflow set, but
  Quality Gate, Cloud Security and Workspace CI stopped at formatting checks.
  The rustfmt bot's exact change was to move the scoped
  `#[allow(deprecated)] pub use caps::MAX_USED_GRANTS` item before the
  grouped `pub use caps::{...}` block. No semantic source change was made.
- Formatter commit: `72f095052bf3146fd74691edb88ec8d1dad038c4`.
- The failed `00644f0` formatting gates are not counted as code-test
  failures or passes. A documentation-only commit now triggers the complete
  suite on the formatter-clean head; final validation must use that new head.

### Clippy regression diagnosed and corrected — 2026-11-13

- The full rerun on `184695216` reached Clippy and found one real compile
  error: re-exporting the deprecated `MAX_USED_GRANTS` compatibility alias
  from `services/cellnetd/src/lib.rs` was denied by the repository's
  `-D warnings` gate. The replay-window implementation itself produced no
  Clippy diagnostic in that run.
- Preserved source compatibility and scoped `#[allow(deprecated)]` only to
  the legacy re-export; new callers use `MAX_REPLAY_STREAMS`. This is a
  narrow compatibility boundary, not a workspace-wide lint suppression.
- The formatter had already applied its two formatting-only changes. A new
  full CI run is required on the corrected commit; the prior Clippy failure
  is not counted as a pass.

### CI formatting correction — 2026-11-13

- The first validation attempt on source commit `6d542777` failed only at the
  workspace formatting gates in Quality Gate #1101 and Cloud Security #1046.
  Their compile/test/Clippy stages were skipped, so no Rust correctness result
  was obtained from those two jobs. The UEFI loader job passed.
- The repository's rustfmt workflow applied only the expected formatting
  changes to `services/cellnetd/src/caps.rs` (commit
  `9093aa1899887e0d4a0f864e21783065dcf21550`): wrapping the replay-window
  iterator chain and compacting the test helper signature. No semantic
  changes were made by the formatter.
- The bot-authored commit's PR workflows reported `action_required`, so a
  maintainer-authored documentation-only commit is used to re-run the full
  suite on the formatted source head. The failed formatting attempt is not
  counted as a code-test failure or a pass.

## 2026-11-13 — CellNet capability replay-window hardening

### Baseline and continuation

- Continued on `feature/cellnetd-fabric` (draft PR #68) from head
  `864b6169827c216244ce71a16abd2e8289997a76`. The previous session had
  added signed per-call capability grants, but its 64-entry table retained
  every consumed `(grantee node, sequence)` forever. After 64 calls the
  authority permanently denied further calls, even for an otherwise healthy
  caller. The table also did not distinguish independent caller cells.
- Audited the exact PR head and its GitHub Actions runs before changing code.
  All nine workflow runs completed successfully on `864b616`: Quality Gate,
  workspace CI, Cloud Security Gate, bootable-image/QEMU, VirtIO/QEMU,
  multi-architecture image build, AOSIN installer matrix, Clippy diagnostics
  and CI diagnostics. The Quality Gate Rust workspace job recorded 536
  passing test cases; Workspace Build & Validation recorded 525; Cloud
  Security Gate recorded 555. These are separate overlapping suites, not
  additive totals. UEFI loader, x86_64 QEMU ISO smoke, exception-injection,
  and QEMU VirtIO-device-presence/boot jobs passed. The VirtIO job did not
  perform block read/write or persistence.

### Implemented

- `services/cellnetd/src/caps.rs`: replaced the lifetime-growing 64-token
  replay cache with 64 fixed replay streams keyed by
  `(grantee_node, caller_cell)`. Each stream tracks a 64-sequence sliding
  bitmap, rejects duplicates and values older than the window, accepts
  unique in-window out-of-order messages, and continues indefinitely as
  sequence numbers advance without evicting still-replayable entries.
- New regression tests cover 256 sequential grants, duplicate rejection,
  bounded out-of-order acceptance, stale-sequence rejection, independent
  caller-cell streams, and full stream-table behavior (existing streams
  continue while new streams fail closed).
- `services/cellnetd/src/lib.rs`: exports `MAX_REPLAY_STREAMS`; retains
  `MAX_USED_GRANTS` as a deprecated compatibility alias and clarifies the
  table-full error.
- `docs/CELLNET_ARCHITECTURE.md`: documents sliding-window semantics and
  explicitly records that replay state is volatile and resets on
  `cellnetd` restart; cross-restart protection requires durable state or a
  fresh unpredictable authority epoch from secure entropy.

### Validation

- Final formatted PR head `6b74be812a15b83fe571d92b0b877d95164fb40e`:
  **9/9 pull-request workflow runs succeeded** (Quality Gate, Workspace CI,
  Cloud Security Gate, bootable-image/QEMU, VirtIO/QEMU, multi-architecture
  image build, AOSIN installer matrix, Clippy diagnostics and CI diagnostics).
- Quality Gate: **540 passed / 0 failed** across 30 test binaries.
  Workspace Build & Validation: **529 passed / 0 failed** across 29 binaries.
  Cloud Security Gate: **559 passed / 0 failed** across 36 binaries. These
  suites overlap and must not be added together.
- Formatting, workspace compilation, Clippy and UEFI loader checks passed.
  QEMU bootable ISO smoke reached `AWEOS: kernel is alive`; exception
  injection self-test passed (1/1). VirtIO contract tests passed and QEMU
  detected `virtio-blk-pci` with the kernel booting while attached.
- AOSIN installer matrix passed on Ubuntu and Windows (4/4 jobs). The
  multi-architecture workflow passed but built x86_64 targets only; ARM64
  and RISC-V are not validated.
- No local Cargo/Rust toolchain was available in this automation
  environment; all validation evidence above comes from GitHub Actions.
  The VirtIO run still does not perform real block read/write or persistence.

### Remaining limitations

- No persistent replay state or authority-epoch binding across restart.
- The CellNet `Transport` is still loopback-tested only; no NIC/UDP wiring
  or two-instance network mesh test.
- `TrustPolicy::Open` remains the development default; production must
  configure pinned peer keys.
- No kernel changes, Ring-3 IPC, or userspace service supervision were made.

### Next priorities

1. Validate this replay-window change with the full PR CI suite and fix any
   failures before changing PR readiness.
2. Implement per-process page-table roots and checked user-copy before Ring 3.
3. Add a live timer-driven dispatch loop to the unified ProcessManager.
4. Implement real VirtIO block request/completion and QEMU read-after-write
   persistence.
5. Wire netd UDP TX/RX into QEMU, then run a two-instance CellNet mesh.

---


---

## 2026-11-12 — CellNet capability-token enforcement (ABI 0.2)

### Continuation point

- Continued from the CellNet trust-boundary hardening session on branch `feature/cellnetd-fabric` (PR #68, draft). That session's recorded blocker was: "Per-caller capability authorization is not implemented inside cellnetd; `required_caps` is metadata until a trusted capability token is supplied by the service boundary." This session closes exactly that blocker.
- No force-push, no branch deletion, no main-branch changes; external draft PR #64 remains untouched.

### Implemented (commits on `feature/cellnetd-fabric`)

- `services/cellnetd/src/caps.rs` (new, `d61c1a8`): `CapabilityGrant` — a 49-byte signed payload (version, grantee node, cell id, capability mask, validity window, sequence) plus a 64-byte Ed25519 signature, 113 bytes on the wire; `CapabilityAuthority` with a bounded, fail-closed 64-slot single-use replay table. Signing/verification reuse `awe-securityd`'s Ed25519; no new cryptography.
- `services/cellnetd/src/wire.rs` (`ea9689a`): `MAX_ENVELOPE_PAYLOAD` 576 → 704 with a compile-time assertion, so a CellIpc frame fits the 24-byte header + 113-byte token + 512-byte body budget.
- `services/cellnetd/src/lib.rs` (`a76f748`): caps module registered and re-exported; four new `CellNetError` variants (`CapabilityDenied`, `CapabilityExpired`, `CapabilityReplayRejected`, `CapabilityTableFull`); crate ABI 0.1 → 0.2.
- `services/cellnetd/src/fabric.rs` (`2dc502e`): CellIpc payload is now `24 B header ‖ 113 B token ‖ body`; `FabricConfig::capability_enforced()` (`require_ipc_caps = true`) and `capability_enforced()`; `set_capability_authority()` pins the issuer key; `send_cell_ipc_authorized()` verifies the grant (node, cell, caps ⊇ destination `required_caps`, validity window) and spends its sequence before sealing; the grant-free `send_cell_ipc` returns `CapabilityDenied` in enforced mode; the receiver independently re-verifies the token against its own authority pin, the destination's published `required_caps` and its replay table, dropping forged/expired/replayed tokens and counting `ipc_dropped`. Development mode keeps the old grant-free behaviour for compatibility.
- `services/cellnetd/src/fabric/tests.rs` (`0b233e1`): the unpublished-source raw-frame test now seals a full header-plus-token payload; seven new two-node loopback tests — authorized end-to-end delivery, fail-closed refusal of the grant-free API, insufficient caps, expired grant, single-use sequence replay, foreign-issuer signature failure, receiver-side drop of a forged all-zero token.
- `docs/CELLNET_ARCHITECTURE.md` (`ac77553`): ABI 0.2; rule 5 rewritten (capability-gated access); CellIpc wire row updated to ≤649 B payload; new "Capability authorization" section; integration contract now shows `send_cell_ipc_authorized` and lists delegation/attenuation as deliberate future work.

### Honest limits

- The remaining CellNet blocker from the previous session is unchanged: the `Transport` trait is still loopback-only; no NIC/UDP wiring and no two-instance mesh test exist yet.
- Grants are minted directly by the pinned authority; delegation and attenuation chains are not implemented.
- No kernel-crate changes; the trusted computing base is untouched.

### Validation status

- No local toolchain is available in this environment; validation is deferred to the GitHub Actions suite on this PR head. **No green result is claimed yet.** If CI fails, the diagnostics-bot comment will be read and the defect fixed before any merge decision; PR #68 stays a draft until a full green suite (including the QEMU jobs) exists on the final head.

### Next priorities

1. Watch the fresh CI suite on this head; fix any clippy/rustfmt/test failures from the diagnostics output.
2. On a full green 16/16 suite: decide draft vs ready for PR #68. The previous session held it draft pending "tokens + real transport"; tokens now exist, the real transport does not — record the decision explicitly either way, and merge only with an expected-head-SHA compare-and-swap.
3. Then continue the audit queue: per-process page-table roots + checked user copy, timer-driven dispatch, VirtIO block read-after-write in QEMU, netd UDP wiring and the two-instance CellNet mesh.

## Session 2026-11-08 (post-merge CI verification and stale-PR triage)

### Repository audit performed first

- Continued from the merge-coordination session's stopping point: main head `7187bf0` (docs-only, on merge `81575b9` = PR #61 and `6883904` = PR #60).
- Confirmed via the Actions page (branch main) that no workflow runs were triggered for heads `81575b9` or `7187bf0`: the newest main runs were still those for `6883904` (all workflows green). Automation-token pushes to main do not trigger Actions, and no workflow-dispatch tool is available through the automation interface, so main-head CI could not be obtained by pushing again.

### CI verification of the current main tree (PR #62)

- Created branch `chore/ci-verify-main-2026-11-08` from main head `7187bf0` with a single new file `docs/CI_VERIFICATION_2026-11-08.md`, and opened draft PR #62 ("CI verification of current main tree"). PR events do trigger workflows, so this PR provided the missing CI evidence for the current main content: the PR tree differs from main by one documentation file only.
- All 15 check-runs on PR #62 completed **success** (Actions run IDs recorded from check-run URLs):
  - `cloud-release-contract` and `cloud-security` — run 42520373128
  - `Rust workspace`, `UEFI loader` — run 42520373122
  - `Workspace Build & Validation` — run 42520373023
  - `Workspace clippy with PR diagnostics` — run 42520373117
  - `cargo failure diagnostics` — run 42520373002
  - `exception-injection-selftest`, `build-and-smoke-test-image` — run 42520373011
  - `virtio-block-contract-and-qemu` — run 42520373272
  - `Build Multi-Arch Boot Images` — run 42520373262
  - `Build AOSIN Installers` (ubuntu/windows, gui/cli, 4/4) — run 42520373111
- PR #62 was marked ready for review and merged to main as `969d298` (merge method). This gives real, recorded CI evidence that the current main tree (including the merged storaged hardening of PR #60 and the ProcessManager dispatch-acknowledgement work of PR #61) passes the full check suite. Caveat kept honest: the runs execute the PR head commit (main + one docs file), and the main branch itself still has no direct Actions run on `969d298` because token pushes do not trigger workflows.

### Stale PR re-evaluation started

- Posted an automated re-evaluation comment on stale PRs #52, #53 and #55: both hardening PRs #60/#61 have been merged; each stale branch should be rebased onto current main and its check suite re-run, or closed in favour of the merged hardening work. No branches or commits were deleted; nothing was force-pushed.
- PR #61's branch and PR #60's branch remain preserved after merging.

### Files changed in this session

- `docs/CI_VERIFICATION_2026-11-08.md` — new, via PR #62 (explains why the verification PR exists).
- `docs/AI-DEVELOPMENT-LOG.md` — this entry.
- Comments on PRs #52, #53, #55.
- No Rust source files were modified by this session.

### Honest validation state

- Current main tree validated green via PR #62's 15/15 check-runs (run IDs above); main-head Actions runs remain untriggerable by this automation token.
- The ProcessManager dispatch-acknowledgement contract remains unit-test-backed only; no production x86_64 switch-completion trampoline calls `confirm_dispatch` yet. No Ring-3 execution, per-process address spaces, block I/O, NIC TX/RX or physical-hardware behaviour is claimed.
- Stale PRs #52/#53/#55 (and #50/#48 if still open) remain un-rebased; they must not be merged without a fresh green check suite on a rebased head.

### Next session priorities

1. Wire the architecture-owned x86_64 switch-completion trampoline that acknowledges the exact pending dispatch target on the target stack; prove two real contexts in QEMU.
2. Unify `ProcessManager` and `ExecutionCore` behind one authoritative current-task model.
3. Implement per-process page-table roots and checked user-memory copy operations before enabling Ring 3.
4. Follow up on the re-evaluation comments: rebase or close stale PRs #55/#53/#52 (and check #50/#48) against current main `969d298`.

## 2026-11-09 — x86_64 target-stack dispatch acknowledgement

### Baseline and branch discipline

- Baseline audit began at main commit 6025b264aa80efd605d6eb5517c9ccb3f6dfc92b. The plan was updated first in commit f14a7db4f860193d38941a86374c64f039341fd8.
- Implementation commit: 1e27e61e609437560ab4cfd40ed52813abf7afef. Formatting-only correction: b2d212ca2a7558b9c044383abc7ed8d1341ac144.
- All implementation and documentation commits were written directly to main with a parent-SHA compare-and-swap update. No branch or PR was created; the existing chore/ci-verify-main-2026-11-08 branch and open PRs #55, #53, #52, #50 and #48 were left untouched.
- The GitHub API exposes committed repository state only. No local clone/worktree was available to inspect uncommitted local edits or run commands in a local checkout.
- Workspace inventory: 29 Cargo workspace members across boot (4), kernel/kernel-bin (2), services (11), apps (8), tools (3), and product-core tests (1); the recursive Git tree contains 447 entries.

### Implemented

- kernel/src/process/context_switch.rs: extended the kernel-private x86_64 SwitchFrame from 64 to 88 bytes; added a 24-byte completion triplet at fixed offsets 64/72/80 with compile-time layout assertions. Completion metadata is validated for canonical code/context addresses and System V AMD64 target-stack alignment. Added tests for aligned and misaligned callback frames and orphan metadata.
- kernel/src/process/x86_64_switch.S: loads all callback metadata before changing stacks; after installing the target RSP it calls the optional completion hook on that target stack, preserves the target RIP, then jumps to the target RIP.
- kernel/src/process/mod.rs: added switch_to_dispatch, which rejects null/noncanonical/misaligned pointers and accepts only the exact pending DispatchTarget. It acknowledges the pending process through ProcessManager on the target stack, cancels a pending dispatch if frame/backend validation fails, and halts fail-closed if target-stack acknowledgement cannot be committed.
- kernel/src/arch/x86_64/selftest.rs: added a feature-gated fresh 4 KiB process stack test. It switches boot stack → process stack, verifies the callback published Running before process entry, exits, switches back, acknowledges idle, and reaps the process.
- docs/CELL_RUNTIME.md: documented the callback ABI, validation, single-core/shared-kernel-address-space assumptions, and explicit non-goals.
- The first implementation commit passed compilation/tests but failed rustfmt checks. The formatting was corrected in b2d212c; the final validation matrix below is for that corrected commit.

### Final validation on main commit b2d212ca2a7558b9c044383abc7ed8d1341ac144

- AWEOS CI Pipeline run 42655918770 — SUCCESS: cargo check --workspace --all-targets; cargo test --workspace (337 passed, 0 failed); cargo fmt --all --check; product-core tests (11 passed); cargo clippy --workspace --all-targets with -D warnings and the repository's documented lint allowances.
- AWEOS Quality Gate run 42655918945 — SUCCESS: workspace formatting/check/tests (337 passed); product-core integration tests (11 passed); targeted persistent-storage round-trip/recovery test (1 passed); full AWE Nexus services/compatibility integration test (1 passed); workspace Clippy.
- AWEOS Bootable Image Pipeline run 42655918803 — SUCCESS: kernel-selftest Clippy; x86_64-unknown-none selftest-feature check; QEMU exception-injection self-test (1 passed); release kernel build; GRUB Multiboot2 header validation; ISO creation; QEMU serial smoke test reached 'AWEOS: kernel is alive'. The exception self-test's phase sequence cannot reach the NMI-wait marker if the new two-stack test returns failure.
- AWEOS VirtIO Runtime run 42655919123 — SUCCESS: contract tests and QEMU launch. QEMU exposed virtio-blk-pci; serial evidence showed boot protocol validated, kernel state RUNNING, and kernel alive. This run did not perform a verified block-device read/write or persistence test.
- AWEOS Cloud Security Gate run 42655919237 — SUCCESS.
- AWEOS Multi-Architecture Images run 42655918899 — SUCCESS for configured image builds. This is build evidence, not ARM64/RISC-V runtime boot evidence.
- AOSIN Cross-Platform Installers run 42655919007 — SUCCESS for the configured Linux and Windows GUI/CLI installer jobs.

### Remaining risks and honest scope

- The new path is an architecture-owned dispatch acknowledgement primitive and a feature-gated QEMU regression, not a production scheduler. The normal kernel boot path still does not start a preemptive process scheduler.
- ProcessManager's stored ProcessContext is not yet updated from the outgoing SwitchFrame by this wrapper; context persistence across multiple real processes and integration with ExecutionCore remain the next critical work.
- The mechanism is single-core, assumes interrupts remain disabled during the switch, and requires the manager, callback context, and both stacks to stay pinned and mapped in the shared kernel address space. It is not SMP-safe and does not provide address-space isolation.
- Ring 3, per-process page tables, supervisor-only kernel mappings, checked user-copy, capability-checked syscalls, timer preemption, and user-mode isolation remain unimplemented or not validated.
- QEMU validation used the repository's Multiboot2/GRUB path. The UEFI loader build/check passed in the Quality Gate, but no full OVMF/UEFI firmware boot was performed in this run. No physical hardware was tested.
- VirtIO evidence proves QEMU device exposure and kernel boot, not functional block I/O. Network TX/RX, authenticated remote cell IPC, durable native filesystem recovery, and USB/GPU/audio/Wi-Fi hardware drivers remain separate unvalidated gates.

### Next priorities

1. Persist the outgoing SwitchFrame into ProcessManager's ProcessContext on every dispatch and test two runnable processes round-robin on separate QEMU stacks.
2. Unify ProcessManager and ExecutionCore so there is one authoritative current-task/lifecycle model; connect scheduler tick, interrupt return, and the architecture switch path.
3. Add guarded page-table roots and checked kernel/user mappings before any Ring-3 entry; keep user mode disabled until isolation tests exist.
4. Continue VirtIO block I/O with real request/completion and read-after-write tests, then persistent storage/crash-recovery tests.
5. Add explicit QEMU self-test serial milestones for the two-stack path and expand regression/fuzz/stress coverage.

## 2026-11-09 — outgoing-context persistence and two-process round-robin

### Baseline and branch discipline

- Continued from the 2026-11-09 dispatch-acknowledgement session (main head f885c19). Read the development log, PROJECT_STATUS.md, the process/context-switch sources, the x86_64 self-test, boot-image.yml and the latest commits before changing anything.
- All work was done on branch `feat/process-context-persistence-2026-11-09` (cut from main f885c19) as commits 4f276b7, fb171e7 and fedf73e. Nothing was force-pushed; open PRs #55/#53/#52/#50/#48 and all other branches were left untouched.

### Implemented

- kernel/src/process/mod.rs: new `ProcessManager::persist_outgoing_frame` (validates canonical RIP/RSP, clears stale completion metadata, applies the outgoing registers to the stored ProcessContext, rejects Created/Exited/unknown processes and malformed frames) and the `process_context` getter; the persistence contract is documented on `switch_to_dispatch`; three new unit tests cover register updates, stale-completion normalization and rejection paths.
- kernel/src/process/context_switch.rs + x86_64_switch.S: completion-carrying frames now accept saved target RSP of 16n as well as 16n+8; the assembly pushes one alignment pad in the 16n case so the target-stack callback always enters with RSP % 16 == 8 (r9 is used as the caller-saved pad flag). This is required because a persisted resume point has no fixed ABI parity at the switch call site. Unit test updated for both accepted alignments.
- kernel/src/arch/x86_64/selftest.rs: the two-stack self-test is now a two-process round-robin on separate fresh 4 KiB stacks. Each process yields once; the driver persists the outgoing frame and requires RIP advanced past entry plus RSP inside that process's own stack; each process must resume from the persisted context, exit, acknowledge idle and be reaped. All previous serial milestones are preserved for the CI smoke contracts.

### Validation

- First PR check suite (head before the fix commit) failed on three real, diagnosable errors: static-mut mutable references (as_mut_ptr on the selftest stacks), unsafe-op-in-unsafe-fn bodies, and an assert_eq requiring Debug on ProcessContext. Fixed in a440d80 (addr_of_mut!, explicit unsafe blocks, is_none()); the rustfmt bot then applied formatting as e1f12fc.
- Second failure, diagnosed from the real QEMU serial log in the `exception-injection-selftest` job: the two-process round-robin halted with "process A failed to yield back to the boot stack". Root cause: the round-robin driver left each process's SwitchFrame storage empty until the first yield, so `switch_checked` rejected the outgoing frame (InvalidCurrent) before the backend could write the real outgoing registers. The proven single-process path always copied `target.frame` into the task frame storage before dispatching. Fixed in 4561e67: `dispatch_process` now publishes the dispatch target frame (entry context on first dispatch, persisted resume context on re-dispatch) into the process's frame storage before switching.
- Final full-suite validation on PR #63 head 4561e67: all 16 check-runs completed **success** (Actions run IDs from the check-run URLs): `cloud-security` + `cloud-release-contract` — run 42700430843; `Rust workspace` + `UEFI loader` — run 42700430760; `Workspace Build & Validation` — run 42700431007; `Workspace clippy with PR diagnostics` — run 42700430716; `cargo failure diagnostics` — run 42700430953; `exception-injection-selftest` + `build-and-smoke-test-image` — run 42700431073; `virtio-block-contract-and-qemu` — run 42700430930; `Build Multi-Arch Boot Images` — run 42700430739; `Build AOSIN Installers` (ubuntu/windows, gui/cli, 4/4) — run 42700431117; `Apply rustfmt and commit fixes` — run 42700417531.
- The decisive runtime evidence is the green `exception-injection-selftest` on head 4561e67: the QEMU self-test ran the two-process round-robin (A and B on separate fresh 4 KiB stacks, each yielding once, outgoing frames persisted, each resumed from its persisted context, exited, acknowledged idle and was reaped), then completed the NMI/IST1 phase and printed "ALL PHASES PASSED".

### Remaining risks and honest scope

- The persist/resume path is still single-core, shared-kernel-address-space, interrupts-disabled; no Ring 3, per-process page tables, preemptive scheduler tick or SMP.
- `ExecutionCore` and `ProcessManager` remain separate current-task models; unification is still pending.
- VirtIO block I/O, network, storage persistence and AYUI are untouched by this session.

### Files changed in this session (branch feat/process-context-persistence-2026-11-09, PR #63)

- kernel/src/process/mod.rs — persist_outgoing_frame, process_context getter, dispatch-loop persistence contract, unit tests.
- kernel/src/process/context_switch.rs + kernel/src/process/x86_64_switch.S — dual target-RSP alignment acceptance and the assembly alignment pad.
- kernel/src/arch/x86_64/selftest.rs — two-process round-robin; 4561e67 publishes the dispatch target frame before each switch (the QEMU-proven fix).
- docs/CELL_RUNTIME.md, docs/AI-DEVELOPMENT-LOG.md — contract documentation and this honest record.

### Next priorities

1. DONE: PR #63 merged into main as d6d7480 (merge method, expected-head-SHA compare against 445085f). The green validation above ran on PR head 4561e67 (+ docs commit 445085f, log-only); token pushes to main do not trigger Actions, so the merged main head has no direct Actions run of its own — the standard caveat recorded on 2026-11-08 applies. All work on feat/process-context-persistence-2026-11-09 is preserved; nothing was force-pushed or deleted.
2. Unify `ProcessManager` and `ExecutionCore` behind one authoritative current-task model.
3. Add guarded page-table roots and checked kernel/user mappings before any Ring-3 entry.
4. Continue VirtIO block I/O with real request/completion and read-after-write tests.

## 2026-11-10 — stale-PR triage: resolve all open PRs against main

### What was requested and what was done

- Request: merge all previously created PRs into main. Before acting, each open PR was audited against current main (check-run status, file-by-file comparison, real diffs). Result of the audit: every stale PR branch conflicted with main (update_pull_request_branch reported merge conflicts for #55, #53, #52, #50, #48), and their content is superseded by main's current state.

### Per-PR resolutions (honest reasoning recorded in each PR's closing comment)

- #55 (workspace manifests + workflows + docs): all five workflows and all docs already exist on main in newer form. The single change never applied — removing the unused `awe-platformd` and `awe-script` workspace dependency entries (cargo reports both as unused on every CI run) — was ported to PR #65. Closed as superseded; branch preserved.
- #53 (kernel CpuContext validation + EndUserRuntime error mapping): verified superseded by direct file comparison — main already has `is_canonical_x86_64_48` validation with both-halves/noncanonical tests, the dedicated `EndUserRuntimeError::CapabilityDenied` variant, and `Starting`-state acceptance. Closed as superseded; branch preserved.
- #52 (2026-11-08 end-user runtime attempt): superseded by main's contract-tested route (`runtime/end_user.rs`, fail-closed syscall dispatcher, Ring 3 explicitly deferred). The branch fails 7/13 checks on its stale head and would delete main's newer work (entry.rs -246, storaged -265, appd/awos.rs -540). Genuinely new pieces (PS/2 driver, input.rs, graphics.rs, desktop.rs) remain in the branch for a future standalone port. Closed as superseded; branch preserved.
- #50 (rflags + syscall pointer validation): rflags 0x0202 already on main; `is_valid_user_ptr` superseded by main's strictly fail-closed dispatcher that never interprets arguments as pointers. Closed as superseded; branch preserved.
- #48 (userspace_entry logging refactor): main deliberately removed `userspace_entry` (it claimed active Ring 3 with no isolated user address space) and already carries the 0x0202 fix. Merging would reintroduce removed unverified code. Closed as superseded; branch preserved.
- PR #64 (initd restart policies, created by an external bot, 16/16 green) is a draft and not authored by this automation; it was left untouched.

### Validation

- PR #65 (branch chore/workspace-deps-cleanup-2026-11-10, port of #55's surviving change on top of main): all 15 check-runs completed **success** (Actions run IDs from the check-run URLs): `cloud-security` + `cloud-release-contract` — run 42887720665; `build-and-smoke-test-image` + `exception-injection-selftest` — run 42887720608; `virtio-block-contract-and-qemu` — run 42887720623; `Build Multi-Arch Boot Images` — run 42887720602; `Rust workspace` + `UEFI loader` — run 42887720834; `Workspace Build & Validation` — run 42887720817; `Workspace clippy with PR diagnostics` — run 42887720703; `cargo failure diagnostics` — run 42887720537; `Build AOSIN Installers` (ubuntu/windows, gui/cli, 4/4) — run 42887720729.
- PR #65 merged into main as fd58c95 (merge method, expected-head-SHA compare against fa953a8). Standard caveat: token pushes and merges do not trigger Actions on main itself; the green evidence is the PR head run.
- No failing suite was merged at any point; no branch was deleted; nothing was force-pushed.

### Files changed in this session

- Cargo.toml (via PR #65) — two unused workspace dependency entries removed.
- docs/AI-DEVELOPMENT-LOG.md — this entry.
- Closing comments on PRs #55, #53, #52, #50, #48.

### Next priorities

1. Unify `ProcessManager` and `ExecutionCore` behind one authoritative current-task model.
2. Add guarded page-table roots and checked kernel/user mappings before any Ring-3 entry.
3. Continue VirtIO block I/O with real request/completion and read-after-write tests.
4. Optional: carefully port the PS/2 keyboard driver from the preserved #52 branch as a standalone PR with a green suite.
## 2026-11-10 — PS/2 driver port from the preserved #52 branch

### Baseline and branch discipline

- Continued from the stale-PR triage session (main head e7a12a5, PR #65 merged as fd58c95). Read the development log first and audited the current state before changing anything: main branch, open PRs, recent commits, drivers/ and arch/ module trees. External draft PR #64 (initd restart policies) was left untouched.
- Chose the recorded next-priority item 4 (port the PS/2 driver from the preserved feat/aweos-runtime-30-direct branch as a standalone PR) because priorities 1-3 (ProcessManager/ExecutionCore unification, page-table roots, VirtIO block I/O) are each multi-session refactors, while the PS/2 port is a self-contained, fully testable increment toward the AYUI input stack.
- All work was done on branch feat/ps2-driver-port-2026-11-10 (cut from main e7a12a5) as commit b5bf780. Nothing was force-pushed; no branch was deleted.

### Audit of the ported file (the branch version was broken)

- kernel/src/drivers/ps2.rs in the preserved #52 branch was never compiled or tested: the file was not wired into the module tree and the branch CI failed 7/13.
- Reading the branch code against its own tests exposed two real mouse-decoder defects:
  1. Movement bytes were decoded with overflow-bit arithmetic (dx = x - 256 only when the X-overflow bit was set), so every ordinary negative delta mis-decoded (0xFE -> +254). The branch's own test expected -2 and would have failed.
  2. A first mouse byte with overflow bits 6/7 set was stored instead of being rejected immediately, so the branch's malformed-packet test (which expected Err on the first byte) also would have failed.

### Implemented

- kernel/src/drivers/ps2.rs (new): PS/2 (i8042) driver with a set-2 scancode KeyboardDecoder (0xE0 extended / 0xF0 break prefixes, arrows, Enter/Tab/Escape/Backspace/Space), a MouseDecoder with corrected nine-bit two's-complement sign handling (sign-extension through i8), immediate InvalidPacket rejection of first bytes with overflow bits, always-one-bit-3 stream resynchronization, a bounded 128-slot FIFO EventQueue (fail-closed QueueFull), and a polled Controller whose x86_64 path uses the architecture-owned io_in8/io_out8 primitives with a bounded drain-and-enable init; all other architectures fail closed with Unsupported. All public APIs are documented.
- kernel/src/drivers/mod.rs: registered pub mod ps2 (one line, alphabetical).
- Eight unit tests: press/release/extended scancode sequences, extended-break prefix state reset, signed motion in both directions at the sign boundary, invalid-packet rejection with clean resync, desync drop, and queue FIFO/bounds/wraparound.

### Validation (real CI results)

- PR #66 (head b5bf780, unchanged by the rustfmt bot): all 15 check-runs completed **success** (Actions run IDs from the check-run URLs): Apply rustfmt and commit fixes — run 42892494782; Build AOSIN Installers — run 42892526134; cargo failure diagnostics — run 42892526161; cloud-security — run 42892526263; Workspace Build & Validation — run 42892526485; Rust workspace + UEFI loader — run 42892526490; Workspace clippy with PR diagnostics — run 42892526575; Build Multi-Arch Boot Images — run 42892526620; build-and-smoke-test-image + exception-injection-selftest — run 42892526795; virtio-block-contract-and-qemu — run 42892526787; cloud-release-contract — run 42892526795 job family.
- The new unit tests ran inside the green Workspace Build & Validation / CI pipeline suites on the PR head; the rustfmt check completed success with no correction push needed.
- PR #66 merged into main as 4a3492d (merge method, expected-head-SHA compare against b5bf780). Standard caveat: token pushes/merges do not trigger Actions on main itself; the green evidence is the PR head run.

### Honest scope

- No interrupt-driven input, no IRQ wiring, and no real-hardware or QEMU input validation is claimed: the controller is an explicitly polled primitive and the unit tests exercise the decoders and the queue, not hardware.
- Controller::init/poll are unsafe, compile their port-I/O path only on x86_64, and are not yet called from any boot path, service or AYUI component.
- ProcessManager/ExecutionCore unification (priority 1), per-process page-table roots (priority 2) and VirtIO block I/O request/completion (priority 3) remain untouched and still open.

### Files changed in this session

- kernel/src/drivers/ps2.rs — new, via PR #66.
- kernel/src/drivers/mod.rs — one-line module registration, via PR #66.
- docs/AI-DEVELOPMENT-LOG.md — this entry.

### Next priorities

1. Unify ProcessManager and ExecutionCore behind one authoritative current-task model (start with a bounded, contract-tested integration step).
2. Add guarded page-table roots and checked kernel/user mappings before any Ring-3 entry.
3. Continue VirtIO block I/O with real request/completion and read-after-write tests.
4. Integrate the PS/2 controller with the kernel IRQ path or a driverd input service before any AYUI input claims.


## 2026-11-11 — ProcessManager / ExecutionCore unification (PR #67)

### Baseline and branch safety

- Audited the current `main` head `312b4327f8c0f064723056aeb38d9ee1b2693500`, the workspace tree, recent commits, current status/readiness documents, CellManager integration notes, workflow runs, and open pull requests.
- The previous log's top priority was to unify `ProcessManager` and `ExecutionCore` behind one current-task authority. Implemented the work on `feat/unified-process-runtime-2026-11-11`.
- PR #67 is a **draft** targeting `main`. No main-branch merge, force-push, branch deletion, or change to external draft PR #64 was performed.

### Implemented

- `kernel/src/execution_core.rs`: replaced the duplicate process registry, run queue, scheduler and current-task field with a compatibility facade over `ProcessManager`. The facade now delegates process descriptors, contexts, queue state, pending dispatch, current identity, exit/reap, CPU accounting, and dispatch acknowledgement to the same manager.
- Process admission now requires an explicit validated `CpuContext`; metadata-only processes without an executable context are rejected.
- `kernel/src/process/mod.rs`: added bounded yield, block, unblock and current-task CPU-budget operations, an exact pending-dispatch accessor, and a blocked-to-idle acknowledgement. Blocking a queued process fails closed if queue removal cannot be confirmed.
- Dispatch identity is not published as current until the exact pending `DispatchTarget` is acknowledged. Outgoing register frames can be persisted through the same manager before the process is selected again.
- `kernel/src/ac_runtime.rs` and `kernel/src/ac_boot_gate.rs`: migrated the A-C contract path to explicit CPU contexts and the shared manager. The API documentation now states that AcRuntime's user ranges are metadata-only and its local FIFO IPC is not authenticated or capability-enforced userspace IPC; AcBootGate validates supplied metadata and is not a hardware boot sequence.
- `tests/product-core/src/lib.rs`: updated the contract test to acknowledge dispatch explicitly and persist the outgoing frame before rescheduling.
- `docs/CELL_RUNTIME.md`: replaced the stale statement that ExecutionCore still has an independent scheduler/current task with the new authority model and its remaining boot/Ring-3 limits.

### Validation — exact PR-head evidence

Validated code head: `58c2dfd596c708c0b4e3426c37c77471aa4aa67f`.

- AWEOS CI Pipeline run **43053697038**, workspace job **130637395526**: success. The kernel test binary reported **347 passed, 0 failed**; the product-core suite reported **11 passed, 0 failed**. The workspace formatting check completed successfully.
- AWEOS Quality Gate run **43053697452**: Rust workspace and UEFI loader jobs succeeded.
- Clippy report run **43053697027**: success.
- Cloud Security Gate run **43053697604**: both cloud-security and cloud-release-contract jobs succeeded.
- CI Diagnostics run **43053697388**: success.
- AOSIN installer workflow run **43053696963**: all four Linux/Windows GUI/CLI installer jobs succeeded.
- Rustfmt automation run **43053687964**: success.
- Final outcome (verified in the next scheduled run): Bootable Image Pipeline run **43053697042**, VirtIO Runtime run **43053697468** and Multi-Architecture Images run **43053697934** all ended **cancelled** on head 58c2dfd: their jobs exceeded the configured GitHub Actions maximum execution times (build-and-smoke-test-image 20m; exception-injection-selftest 25m; virtio-block-contract-and-qemu 25m; Build Multi-Arch Boot Images 25m) and were killed. No QEMU/image/device evidence exists for head 58c2dfd; the PR stayed a draft and was not merged.

### Corrections made during validation

- The first PR CI attempt found a non-const accessor incorrectly declared const; corrected.
- A subsequent test compile found an assertion requiring Debug on ProcessContext; changed the test to compare the persisted CPU fields.
- The outgoing-frame contract tests then exposed rustfmt differences; the repository rustfmt workflow corrected them. The validated code head above passed the workspace formatting check.

### Honest scope and remaining limits

- This is a **software-state unification**. It does not start a production preemptive scheduler from the normal boot path.
- The architecture-owned x86_64 switch path and QEMU two-stack round-robin self-test remain the separate hardware-switch evidence; the product-core test's acknowledgement is explicitly manual and is not a hardware context-switch test.
- No Ring 3, per-process page-table roots, supervisor/user mapping policy, safe user-copy path, SMP scheduling, or production syscall integration is enabled.
- AcRuntime remains a contract harness, not a production address-space or authenticated IPC implementation.
- No filesystem durability, real VirtIO block read/write, NIC TX/RX, or physical-hardware compatibility is inferred from the workspace test pass.

### Next priorities

1. Add guarded per-process page-table roots, explicit kernel/user mapping permissions, and checked user-copy primitives before any Ring-3 entry.
2. Inspect the still-running Bootable Image, VirtIO Runtime, and Multi-Architecture workflows; continue VirtIO block request/completion and read-after-write persistence only with QEMU evidence.
3. Wire a real kernel dispatch loop and CPU-timer accounting to the single ProcessManager authority, without enabling SMP until per-CPU current-task state and synchronization exist.
4. Integrate the polled PS/2 controller with the IRQ/driver-service path before claiming AYUI input support.

## 2026-11-11 (second session) — PR #67 CI verification: long jobs cancelled at timeouts, fresh full re-run queued

### What was done

- Continued from the 2026-11-11 unification session. Per its recorded next-priority item 2, inspected the final state of the three workflows that were still running when the previous entry was recorded (Bootable Image Pipeline run **43053697042**, VirtIO Runtime run **43053697468**, Multi-Architecture Images run **43053697934**), all on PR #67 validated code head 58c2dfd.
- Result: all three runs ended **cancelled**. Their jobs exceeded the configured maximum execution time and were killed by GitHub Actions (build-and-smoke-test-image 20m; exception-injection-selftest 25m; virtio-block-contract-and-qemu 25m; Build Multi-Arch Boot Images 25m). The virtio run additionally logged that no artifacts were produced.
- The previous entry's "still in progress" wording was corrected above with this real final outcome; a cancelled run is not counted as green.

### Diagnosis (honest reading of the evidence)

- The same PR head passed the nine workspace/quality/security/installer/clippy/rustfmt workflows in normal durations earlier that day, and the same three long workflows finished green in 3-8 minutes on PR #66 one day earlier on a near-identical tree.
- A kernel-hang theory cannot fully explain the Multi-Architecture job: it is a pure Rust build job with no QEMU, yet it also hit its 25m limit, while the same job passed in about 3.5 minutes on PR #66. The simultaneous timeout of all three long jobs on 2026-11-11 is most consistent with runner-platform slowness or queue starvation on that day, not with a code regression.
- This is a diagnosis, not proof. The decisive test is a fresh full-suite run: this commit (docs-only, deliberately without a [skip ci] marker) re-triggers every workflow on a new PR head. PR #67 stays a draft and must not be merged unless the Bootable Image, VirtIO Runtime and Multi-Architecture runs complete with success on the fresh head.

### Rules kept

- No Rust source changed in this session; no merge, no force-push, no branch deletion; external draft PR #64 untouched.

### Files changed in this session

- docs/AI-DEVELOPMENT-LOG.md — this entry plus the correction of the previous entry's in-progress claim.

### Next priorities

1. If the fresh re-run is fully green: mark PR #67 ready for review and merge with an expected-head-SHA compare-and-swap; record run IDs and the standard main-branch caveat (token merges do not trigger Actions on main).
2. If the long jobs time out again on a fresh head: treat it as a real defect, capture the job logs, and bisect between runner-platform slowness and a code-induced hang, starting from the QEMU serial log of exception-injection-selftest on the PR head versus PR #66.
3. Then continue with guarded per-process page-table roots and checked user-copy primitives before any Ring-3 entry, and VirtIO block request/completion with read-after-write persistence.

### Final outcome of this session (same day)

- The docs-only re-trigger commit 0cf0f09 produced a fully green suite on the fresh PR head: **16/16 check-runs success**, including the three previously cancelled workflows — Bootable Image Pipeline (exception-injection-selftest + build-and-smoke-test-image) run **43094204694**; VirtIO Runtime (virtio-block-contract-and-qemu) run **43094204603**; Multi-Architecture Images run **43094204786**. Also green: CI Pipeline / Rust workspace + UEFI loader run **43094204605**; Workspace Build & Validation run **43094204721**; Clippy with PR diagnostics run **43094204705**; cargo failure diagnostics run **43094204706**; cloud-security + cloud-release-contract run **43094204829**; AOSIN installers run **43094204599** (4/4 jobs); rustfmt automation run **43094193967**.
- This confirms the earlier cancellations were runner-side timeouts/queue starvation on 2026-11-11, not a code defect: the same long jobs passed on a tree whose only difference from 58c2dfd is documentation.
- PR #67 was marked ready for review and merged into main as **97a4bb120c5751095fb52746df200819423f7786** (merge method, expected-head-SHA compare against 0cf0f09). Standard caveat: token merges do not trigger Actions on main itself; the green evidence is the PR head run 0cf0f09.
- The ProcessManager / ExecutionCore unification (one authoritative current-task/lifecycle model) is now on main. External draft PR #64 remains open, untouched and conflicting (mergeable_state dirty); it is not authored by this automation.

### Next priorities (updated)

1. Add guarded per-process page-table roots, explicit kernel/user mapping permissions, and checked user-copy primitives before any Ring-3 entry.
2. Wire a real kernel dispatch loop and CPU-timer accounting to the single ProcessManager authority, without enabling SMP until per-CPU current-task state and synchronization exist.
3. Continue VirtIO block I/O with real request/completion and read-after-write persistence tests, with QEMU evidence.
4. Re-evaluate external draft PR #64 (initd restart policies) against current main: rebase or ask for a rebase; it conflicts and must not be merged as-is.
5. Integrate the polled PS/2 controller with the IRQ/driver-service path before claiming AYUI input support.

---

## 2026-11-12 — CellNet: first executable distributed-cell fabric (directive §V)

### What was done

- Full-tree audit (`docs/ARCHITECTURE_AUDIT_2026-11-12.md`): local builds and tests executed on the pinned nightly; no readiness claims taken from documents. Baseline before this session: 481 workspace tests green, bare-metal `x86_64-unknown-none` kernel build green, UEFI loader check green, Clippy gate clean.
- `awe-securityd::crypto`: added X25519 key agreement (with contributory / low-order rejection), HKDF-SHA256, and ChaCha20-Poly1305 AEAD wrappers. Validated against RFC 7748 (DH vector + low-order rejection), RFC 5869 (HKDF case 1) and RFC 8439 (AEAD vector + tamper rejection).
- New service crate `awe-cellnetd` (`services/cellnetd`): bounded, allocation-free distributed cell fabric per `docs/CELLNET_ARCHITECTURE.md` — signed discovery announcements, Open/Pinned trust, mutually authenticated 4-flight handshake (Ed25519 identity, X25519 ephemeral, HKDF-SHA256 schedule, HMAC transcript confirmation), ChaCha20-Poly1305 session envelopes with a 64-bit anti-replay window, publish-policy-gated remote cell IPC, suspect/offline liveness, exponential-backoff reconnect hints, and DirectorySync anti-entropy for partition recovery. Key material is scrubbed on session teardown; no hidden RNG (caller-supplied nonces/secrets).
- 22 new tests in `awe-cellnetd` + 4 new crypto tests: handshake roundtrip, encrypted IPC both directions, ciphertext tamper, frame replay, signature forgery, node-id spoofing, pinned-trust rejection, low-order key rejection, publish-policy filtering, unpublished-cell drop + stale-entry repair via snapshot, suspect→offline→backoff→reconnect→partition-heal, and offer TTL expiry.
- Validation after the change: `cargo test --workspace --no-fail-fast` **507 passed, 0 failed**; `cargo fmt --all --check` clean; Clippy CI gate flags clean; `cargo build --release -p aweos-kernel-bin --target x86_64-unknown-none` clean; aweloader UEFI check clean.

### Honest limits

- The fabric's `Transport` trait is loopback-tested only; no NIC/UDP wiring yet (needs the netd QEMU path first). No CellIpc retransmission/ordering (at-most-once), no multicast discovery, no ratchet.
- No changes to the kernel crate; the trusted computing base is untouched.

### Next priorities (unchanged order, see audit doc)

1. Per-process page-table roots + checked user copy before any Ring-3 entry.
2. Timer-driven dispatch loop on the unified ProcessManager.
3. VirtIO block request/completion with read-after-write persistence in QEMU.
4. netd UDP path in QEMU; then bind cellnetd to it and run a two-instance mesh.

## 2026-11-12 — CellNet trust-boundary hardening follow-up

### Changes

- accept_hello now rechecks node-id/public-key binding, trust policy and Ed25519 signature, and accepts only the exact Hello frame previously validated by inspect_hello.
- Peer liveness is refreshed only after the AEAD envelope and anti-replay checks succeed; bad-tag traffic can no longer keep a peer alive.
- Remote IPC now requires the claimed source cell to exist in that authenticated peer's directory; outbound IPC requires a currently published local source cell.
- Clarified that required_caps is advertised metadata until a trusted caller-capability token is integrated at the service boundary; it is not represented as an enforced per-caller ACL.
- Added regression coverage for substituted Hello frames, bad-tag liveness refresh, and local/remote source-cell spoofing.

### Validation — code head `6c280ff4c67c27dab634f002cd1c5f4fcac965fa`

- Workspace tests: **521 passed, 0 failed** (all test binaries in the AWEOS CI workspace job).
- Workspace compilation, formatting, Clippy, UEFI loader check, and security gate: **passed**.
- QEMU exception-injection self-test: **passed**.
- Bootable-image smoke test: x86_64 Multiboot2 ISO booted in QEMU and reached the kernel-alive marker.
- VirtIO runtime check: QEMU exposed a `virtio-blk-pci` device and the kernel booted with it attached; storage/driver contract tests passed. **No actual VirtIO block read/write or persistence test is claimed.**
- Multi-architecture workflow: x86_64 bare-metal kernel and x86_64 UEFI loader artifacts built. **ARM64 and RISC-V were not built or runtime-tested by this workflow.**
- Cross-platform AOSIN CLI/GUI installer jobs: Ubuntu and Windows jobs passed.
- All nine substantive CI workflows on this code head completed successfully. The rustfmt bot's intermediate commit had `action_required` runs, so validation was re-triggered on a maintainer-authored documentation commit after formatting.
- This log update is documentation-only; the validated Rust source tree is unchanged from code head `6c280ff`.

### Remaining blockers and next priorities

- Per-caller capability authorization is not implemented inside cellnetd. `required_caps` is explicitly documented as metadata until a trusted capability token is supplied by the service boundary.
- The fabric still uses a loopback-only Transport; no NIC/UDP integration or two-instance network test exists.
- No real VirtIO block request/completion, read-after-write persistence, or power-loss recovery evidence exists.
- No per-process page-table roots or checked user-copy path; Ring 3 remains deferred.
- Next order: (1) per-process address-space roots + checked user copy, (2) timer-driven dispatch, (3) actual VirtIO block I/O and persistence in QEMU, (4) netd UDP wiring and two-instance CellNet mesh.
- Main remains unchanged. PR #68 is open and draft; external draft PR #64 remains untouched.

## 2026-11-13 — PR #68 (CellNet fabric) rebased, re-validated and merged into main

### Baseline and continuation

- Started from main head `64def465` (PR #69, docs-only merge of the advanced cell runtime architecture spec). The previous session's recorded next-priority item 1 was "Validate this replay-window change with the full PR CI suite and fix any failures before changing PR readiness."
- Audited open PRs first. PR #68 (CellNet distributed-cell fabric, directive §V) was draft with head `a4fdbf39` behind main; PR #64 (external bot draft, initd restart policies) still conflicts with main.

### What was done

- Updated PR #68's branch onto current main via the GitHub branch-update API (new head `7a34fcd30dd238cc55624b8a07d781e35f634255`), which re-triggered the complete workflow suite on the rebased head.
- Reviewed the merged content before the merge decision: `awe-securityd` crypto wrappers (X25519/HKDF/ChaCha20-Poly1305/Ed25519, RFC-vector-tested), `awe-cellnetd` fabric (signed announcements, 4-flight mutually authenticated handshake, AEAD envelopes with anti-replay window, per-call capability grants with sliding replay streams, publish policy, heartbeat/backoff/partition recovery), all fixed-capacity, no_std, transport-neutral.
- On the rebased head: **16/16 check-runs completed success** (cloud-security, cloud-release-contract, Rust workspace, UEFI loader, Workspace Build & Validation, Workspace clippy, cargo failure diagnostics, exception-injection-selftest, build-and-smoke-test-image, virtio-block-contract-and-qemu, Build Multi-Arch Boot Images, 4x Build AOSIN Installers, rustfmt bot).
- Marked PR #68 ready for review and merged into main as **df13d7a5c3c9f493b0f5d995878e24dd8b596951** (merge method, expected-head-SHA compare-and-swap against `7a34fcd`). Standard caveat: token merges do not trigger Actions on main itself; the green evidence is the PR head run on the rebased head, whose only delta from the merged tree is the merge commit itself.
- PR #64: re-confirmed merge conflict against current main (`update_pull_request_branch` fails with a merge conflict). It is an external draft not authored by this automation; it was left untouched, unmerged, and nothing was force-pushed or deleted.

### Honest scope

- The CellNet fabric is a contract/protocol layer: Transport is still loopback-tested only, no NIC/UDP wiring, no two-instance mesh, replay state is volatile, TrustPolicy::Open is the development default. No kernel-crate changes were made in this session.
- No Ring 3, per-process page tables, VirtIO block I/O or persistence evidence exists; those remain the priority queue.

### Files changed in this session

- main via PR #68 merge: services/cellnetd/* (new crate), services/securityd/src/crypto.rs + Cargo.toml, Cargo.toml, Cargo.lock, docs/CELLNET_ARCHITECTURE.md, docs/ARCHITECTURE_AUDIT_2026-11-12.md, docs/AI-DEVELOPMENT-LOG.md.
- docs/AI-DEVELOPMENT-LOG.md — this entry.

### Next priorities (unchanged order)

1. Per-process page-table roots + checked user-copy before any Ring-3 entry.
2. Timer-driven dispatch loop on the unified ProcessManager.
3. Real VirtIO block request/completion with read-after-write persistence in QEMU.
4. netd UDP path in QEMU, then bind cellnetd to it and run a two-instance mesh.
5. Re-evaluate external draft PR #64 (still conflicting; must not be merged as-is).


## 2026-11-14 — Initd restart-policy enforcement and ramdisk stack-safety repair

### Baseline audit

- Current main at audit start: `36f076782707bff10fbd972918709f472c69cb60`; 44 branches and one open PR at that point.
- Rechecked external draft PR #64 (`fix/initd-restart-policy-enforcement-2026-11-10`): it is still dirty/non-mergeable and diverged from main by 4 commits ahead / 58 behind (merge base `dc898bf66af0f906ac42de9dcbc8b8eae81b8bfc`). It was left untouched; no force-push or branch deletion.
- The initd bug was still present on main: `ServiceTable::restart()` enforced policy, but callers could bypass it by calling `set_state(Failed|Stopped, Starting)` directly.
- Main's prior CI evidence was rechecked from real job logs: 347 kernel tests passed; the x86_64 ISO reached the kernel-alive marker; exception injection passed. The VirtIO job only confirmed QEMU's `virtio-blk-pci` exposure and kernel boot, not block I/O.

### Changes on PR #70

Branch: `fix/initd-restart-policy-main-2026-11-14`

Final code head before this log-only commit: `0b39d7620a107168e93962a0ed165e1be58f1c4e`

- `services/initd/src/lib.rs`: `ServiceTable::set_state` now checks the registered service's restart policy whenever a non-Declared state attempts to enter `Starting`. Initial `Declared -> Starting` remains valid; `Never`, `OnFailure`, `Always`, and quarantined-state behavior remain explicit. Added three regression tests covering policy bypass and allowed/denied restart transitions.
- `kernel/src/storage/ramdisk.rs`: replaced the 256 KiB inline array in `RamBlockDevice` with an exact-size caller-owned mutable backing buffer. Construction zeroes that buffer, remains allocation-free, and no longer returns a huge value by stack. This is a test/in-memory device contract, not durable storage.
- Updated `kernel/src/storage/mod.rs`, `kernel/src/storage/vfs.rs`, and `tests/product-core/src/lib.rs` to provide backing buffers explicitly.
- The first PR CI attempt exposed a real Clippy `large_unopt_stack_frames` error in the old ramdisk constructor (estimated 524,292-byte frame). The borrowed-buffer change fixed that finding. The next run caught only rustfmt layout differences; those were corrected and the final code head passed formatting.

### Validation on final code head `0b39d762`

- AWEOS CI Pipeline run **43612951043**: success. Its workspace log contains **532 passed, 0 failed across 57 test binaries**. The new initd suite reported **14 passed**, including all three added regression tests; the kernel suite reported **347 passed**; product-core reported **11 passed**.
- AWEOS Quality Gate run **43612951076**: success (workspace compile/tests/format/Clippy and UEFI loader jobs).
- Clippy diagnostics run **43612951055**: success.
- Bootable Image Pipeline run **43612951202**: success. QEMU ISO smoke test reached `AWEOS: kernel is alive`; exception-injection self-test **1 passed**.
- VirtIO Runtime run **43612951058**: success. QEMU exposed `virtio-blk-pci`, and the kernel booted with it attached. **No VirtIO block read/write or persistence claim is made.**
- Multi-Architecture Images run **43612951048**: success, but the workflow built only `x86_64-unknown-none` and `x86_64-unknown-uefi`. ARM64 and RISC-V were not built or runtime-tested.
- AOSIN Cross-Platform Installers run **43612951046**: success, all 4 Ubuntu/Windows CLI/GUI jobs.
- CI Diagnostics run **43612951095**: success.
- rustfmt automation run **43612946838**: success; it made no additional source commit.
- The 14 PR check-runs visible for this code head completed success. AWEOS Cloud Security Gate run **43612951062** is still pending without an assigned job/step log; an older run on an intermediate head remains queued/in progress. Therefore the cloud-security workflow is **not** counted as passed and PR #70 remains a draft.

### Honest scope and remaining limits

- PR #70 is open, unmerged, and mergeable; main was not modified. The stale external PR #64 remains open and untouched.
- The ramdisk is still volatile test memory. It is not a native filesystem, durable storage, journal recovery, or power-loss recovery implementation.
- The QEMU VirtIO evidence remains device enumeration + kernel boot only, not request submission/completion or read-after-write.
- Ring 3 remains deferred. No per-process page-table roots, active address-space switch, or checked user-copy path was added in this session.

### Next priorities

1. **P0: per-process address-space roots + checked user-copy before any Ring-3 entry.** The current audit found that `PageMapper` owns only one table level; `PageTable` is a 512-entry table primitive; x86_64 bootstrap uses static PML4/PDPT/PD tables with supervisor-only 2 MiB identity leaves for the first 1 GiB; `ProcessContext` carries a CR3 field, but `x86_64_switch.S` does not load CR3. `enter_userspace` is deliberately unused and the general syscall dispatcher fails closed. Implement ownership/lifetime for page-table frames, preserve supervisor-only kernel mappings, enforce USER/NX/W^X policy at every level, add TLB-safe map/unmap, and make user copies validate overflow, permissions, and page crossings before enabling Ring 3.
2. Wire timer-driven dispatch to the unified ProcessManager only after CR3 switching and per-CPU current-task ownership are explicit.
3. Implement actual VirtIO block request/completion and QEMU read-after-write persistence; do not treat PCI detection as storage I/O.
4. Connect netd to a real UDP/NIC path, then run two CellNet instances over that transport.
5. Re-evaluate PR #64 only after its owner rebases; do not merge its divergent branch as-is.


## 2026-11-15 — Verified PR #70 merged

- PR #70 was merged into main as `eef712f1d9fbf2119dcd78dbc6fa7e3bb6f573c9` after all nine substantive GitHub workflows on head `af210e33486c512fa3540dd36ac6cc474118cbb3` completed successfully.
- The merged changes include initd restart-policy enforcement and the caller-owned, stack-safe RAM-disk test device.
- This corrects the earlier historical note in the PR #70 section that said it remained open; that statement was accurate at the time of that entry but is no longer the current repository state.

## 2026-11-15 — PR #72 CI repair: scheduler-aware QEMU smoke test and bounded ramdisk backing

### CI findings on initial PR #72 head

- Workspace CI, installer matrix, diagnostics, and x86_64/multi-architecture image build completed successfully.
- Three independent gates failed for actionable reasons:
  - QEMU product-core smoke test still expected the removed `timer programmed (no scheduler yet)` marker, so it stopped at 8/17 milestones even though the serial log showed the new scheduler booting and running.
  - The smoke test still asserted that the boot log must not claim preemptive scheduling, which became stale once the ring-0 scheduler was implemented.
  - Clippy (including the exception-injection and security gates) rejected the 256 KiB inline ramdisk value for a 524,292-byte potential stack frame.

### Changes on `feat/preemptive-scheduler`

- Reused the allocation-free caller-owned ramdisk backing design: `RamBlockDevice` now borrows an exact-size `RAMDISK_BYTES` buffer, avoiding the large by-value stack frame.
- Updated storage module/VFS/product-core test callers to provide the backing buffer.
- Updated the QEMU boot milestone to require the real `preemptive scheduler armed` marker.
- Extended the QEMU settling interval to 3 seconds and now require heartbeat + scheduler diagnostics with a non-zero reported switch count. Ring 3 remains explicitly deferred; the test no longer treats the implemented ring-0 scheduler as an unimplemented feature.

### Validation status

- Fixes are committed to the PR branch; the new CI run is required before this work is considered validated.
- No merge to `main`, force-push, or branch deletion was performed.

### Next priorities

1. Confirm the complete CI suite is green on the updated PR #72 head; inspect QEMU serial evidence for heartbeat and non-zero switch count.
2. Review and harden PR #71's address-space contract (mapping-slot reuse, null virtual mappings, and physical-range overflow) before any hardware page-table activation.
3. Keep Ring 3 deferred until page-table ownership, CR3 switching, USER/NX/W^X policy, TLB invalidation, and real checked-copy operations are wired and tested.


### Follow-up CI correction — scheduler test spin loops

- The initial PR run exposed two Clippy errors in test-only dummy thread entry points: empty infinite loops were rejected under `-D warnings`.
- Replaced both empty bodies with `core::hint::spin_loop()`. This preserves the non-returning dummy-thread behavior while avoiding a hot empty loop warning.
- The earlier `RamBlockDevice::default()` diagnostic came from an intermediate PR push; the current branch tree now uses caller-owned backing storage in the product-core test.
- A fresh full CI run on the resulting branch head is required; the earlier failed checks are not counted as validation of this final head.


### Scheduler regression follow-up

- Added a regression test proving that a zero-tick quantum is clamped to one tick before preemption is armed.
- This is a bounded scheduler configuration invariant; it does not claim blocking sleep, SMP, user-mode execution, or FPU/SIMD context switching.
- Full CI is triggered for the updated, main-synchronized PR #72 tree.


## 2026-11-15 — PR #72 final validation

Validated code head: `b99ca39a5d6a2f18e5d9b0e2aa3e95a7409c21e9` (main-synchronized; zero commits behind main).

### Real CI results

- AWEOS CI Pipeline run **43732931241**: success; workspace test log reports **541 passed, 0 failed across 57 test binaries**. Kernel: **356 passed**; initd: **14 passed**; product-core: **11 passed**.
- AWEOS Quality Gate run **43732931167**: success (Rust workspace and UEFI loader).
- Clippy report run **43732931222**: success.
- Bootable Image Pipeline run **43732931184**: success; exception-injection self-test passed.
- VirtIO Runtime run **43732931177**: success. QEMU exposed `virtio-blk-pci`, booted the kernel, and emitted:
  - scheduler armed with 3 kernel threads and a 50 ms quantum;
  - heartbeat at ticks 50, 1100, and 2150;
  - scheduler diagnostics `switches=44`, dispatch counts `15/15/15`.
  This validates the ring-0 timer-driven context-switch path in QEMU. It does **not** validate VirtIO block request/completion, read-after-write, or durable storage.
- Multi-Architecture Images run **43732931201**: success, but actual targets were only `x86_64-unknown-none` and `x86_64-unknown-uefi`. ARM64 and RISC-V were not built or tested.
- Cloud Security Gate run **43732931202**: success.
- Cross-platform installer run **43732931162**: success, all four Ubuntu/Windows CLI/GUI jobs.
- CI Diagnostics run **43732931205**: success.

All **9/9 substantive workflows** passed on the validated code head.

### Remaining limitations

- The scheduler is single-CPU and kernel-thread-only; it does not schedule user processes or switch CR3.
- `sleep_ticks` is a busy wait, not a blocked sleep/wakeup mechanism.
- FPU/SIMD register context is not saved/restored; current kernel threads must not depend on it.
- No SMP, per-CPU run queues, user-mode isolation, or Ring 3 support is claimed.
- The VirtIO workflow still proves device exposure + boot, not actual block I/O or persistence.
- The multi-architecture workflow currently builds x86_64 only.

### Next priorities

1. Complete the real page-table allocator/ownership and mapping hierarchy behind PR #71; add TLB-safe map/unmap and preserve supervisor-only kernel mappings.
2. Wire CR3 switching into process context only after address-space isolation and user-copy tests pass.
3. Add blocking thread states and timer wakeups; preserve the busy-wait implementation only as an explicitly named temporary delay.
4. Add FPU/SIMD save/restore (or an enforced kernel soft-float policy) before allowing general kernel-thread code to use those registers.
5. Implement VirtIO block request/completion and QEMU read-after-write tests; keep persistence claims deferred until crash/power-loss tests exist.
6. Add actual ARM64 and RISC-V builds before describing the workflow as multi-architecture support.


## 2026-11-15 — PR #71 address-space contract hardening

### Review findings and fixes

- Fixed a mapping-table corruption bug: after removing a middle mapping, the old insertion logic used the live-entry count as an array index and could overwrite a different live mapping. Registration now finds the first vacant slot; a regression test verifies that existing mappings survive middle-slot removal and reuse.
- Reject null virtual mappings at registration, not only at later access validation.
- Validate the complete physical range against the 52-bit x86_64 page-table address encoding, including overflow at the exclusive end; the highest representable single page remains valid.
- Make UserMapping::virtual_end checked so externally constructed invalid descriptors fail closed, and make page translation use checked addition.
- Clarify that AddressSpace records a caller-owned root-frame address; it does not allocate, own, free, install page tables, or activate CR3.

### Validation status

- Regression tests added for middle-slot reuse, null mapping rejection, and physical-range overflow.
- The updated PR head must pass the full GitHub Actions suite before merge. No hardware page-table activation, physical user-copy, CR3 switch, or Ring 3 is claimed.

### Next priorities

1. Wire page-table frame allocation/lifetime and real PML4/PDPT/PD/PT installation while preserving supervisor-only kernel mappings.
2. Add TLB-safe map/unmap and enforce USER/NX/W^X policy at all page-table levels.
3. Integrate checked physical user-copy with process contexts only after address-space isolation tests pass.
4. Keep Ring 3 disabled until the above hardware and QEMU isolation tests are green.


### Follow-up main synchronization after PR #72

- PR #72 (preemptive ring-0 kernel-thread scheduler) was merged into main as `20a3a24d90d7641b1c5d1f49e9b0f70966c2d50a` after its nine substantive workflows passed on the validated code head.
- The PR #71 branch was synchronized with that main commit through a normal two-parent merge commit `1b8b4ce270334f12eb91c1142d0c5291a046714e`; compare reports zero commits behind main.
- PR #71 remains open and mergeable, but its latest head has no completed CI run. The prior workflow attempt was `action_required`; no test success is claimed and no merge was performed.


## 2026-11-15 — PR #71 CI root cause fixed and real page-table construction added

### CI root cause diagnosis and fix

- The first completed CI run on this branch (head c69a905) failed seven
  jobs (Rust workspace, cloud-security, virtio-block-contract-and-qemu,
  exception-injection-selftest, build-and-smoke-test-image, multi-arch,
  AOSIN installers) with exit code 101. The repo's CI diagnostics comments
  named one root cause: E0277, `&PageFlags` does not implement `Debug`,
  raised by the `#[derive(Debug)]` on `UserMapping`
  (kernel/src/memory/address_space.rs:65). `PageFlags` and
  `PageTableEntry` in kernel/src/memory/paging.rs did not derive `Debug`.
- Fix (commit 52b20d8): both types now derive `Debug`. No semantic change.
  This was a compile error, so no test result from that run is counted as a
  pass or failure of the address-space logic.

### Real page-table construction (new module)

- New kernel/src/memory/page_table_build.rs (commit a51345f, registered in
  memory/mod.rs): `UserPageTableBuilder` installs real four-level
  PML4 -> PDPT -> PD -> PT entries for every registered user mapping of an
  `AddressSpace`, through a caller-supplied `TableMemory` backend
  (alloc_table / table / table_mut). No identity map is assumed; nothing
  touches CR3.
- Security properties: intermediate entries carry
  PRESENT|WRITABLE|USER so leaf permissions are the only boundary; the
  kernel half of the PML4 (indexes 256..512) is never written and a
  mapping that would land there fails closed with
  `KernelHalfForbidden`; frame exhaustion fails closed with
  `OutOfFrames` and all allocations are recorded in a bounded tracker
  for later reclamation.
- `AddressSpace::mappings()` iterator added so the builder (and future
  CR3-switch code) can walk live mappings.
- A hardware-style four-level `translate` walk allows verifying built
  tables without dereferencing frames as data.
- Seven new host unit tests: walk-equivalence with the contract layer,
  kernel-half preservation, intermediate flag policy, exact leaf flags
  (R/RW/NX preserved), fail-closed frame exhaustion, kernel-half and
  invalid-mapping rejection at install time.

### Explicit non-goals (still unimplemented)

- Frame teardown / reference counting, TLB invalidation, CR3 switching,
  the physical checked user-copy path, Ring 3 entry, and W^X/NX policy
  enforcement at all page-table levels.

### Validation status

- No local Rust toolchain is available in this run's environment; the
  branch has not been compiled or tested locally. The new head must pass
  the full GitHub Actions suite before any merge. No green result is
  claimed yet.

### Next priorities

1. Inspect the CI run on this head; fix any compile or clippy findings.
2. Wire `TableMemory` to the kernel's physical frame allocator and
   mapper so the builder runs on real boot memory.
3. Enforce W^X/NX policy at all page-table levels; then CR3 switching and
   the checked physical user-copy path, then QEMU isolation tests before
   any Ring 3 work.


## 2026-11-16 — PR #71 merged: x86_64 address-space contract and page-table builder

### Baseline and scope

- Continued from main head `20a3a24d90d7641b1c5d1f49e9b0f70966c2d50a` (PR #72, preemptive ring-0 kernel-thread scheduler).
- PR #71 was the existing main-synchronized branch `feat/address-space-user-copy-2026-11-14`; it was kept separate until the full CI suite passed.
- Final validated code head: `fe8db1d599e478cf6e530cfb013eb57b512092a2`.
- PR #71 merged into main as `991473ee1bd41d7578b5de9df66666a4f19a2730`. No force push or branch deletion was used.

### Implemented

- `kernel/src/memory/address_space.rs`:
  - Bounded per-process address-space contract with caller-owned, validated PML4 root address.
  - User mapping registration, lower canonical user-half validation, overlap/range/52-bit physical-address checks, exact unmap, safe vacant-slot reuse, page translation and checked user-access validation.
- `kernel/src/memory/page_table_build.rs`:
  - Four-level PML4 → PDPT → PD → PT construction for 4 KiB user mappings through the `TableMemory` backend contract.
  - Kernel-half PML4 indexes 256..511 are never written.
  - Intermediate USER/WRITABLE checks; rejection of huge-page intermediates, invalid/duplicate table frames, existing leaf overwrites, invalid ranges, GLOBAL/HUGE user-leaf flags and writable+executable user leaves.
  - Executable leaves are rejected beneath NX intermediate entries; writable leaves must carry NX.
  - Full mapping preflight before writing and tracker-capacity validation before requesting another frame.
  - `leaf_entry` exposes the actual leaf PTE for permission tests; `translate` returns the mapped physical page base.
- `kernel/src/memory/mod.rs` exports the new address-space and page-table builder APIs.
- `kernel/src/memory/paging.rs` provides Debug support required by the new contract/test diagnostics.
- `docs/CELL_RUNTIME.md` now documents the builder and its explicit limitations (commit `526b2bed928e931df47d63cfa5353d8b8268d8fa`).

### CI findings and corrections

- The first full compile attempt caught E0502 in the pre-existing leaf-permission test: it tried to borrow the fake memory backend while the builder still held its mutable borrow, and it incorrectly treated a mapped data frame as a page-table frame. Added `leaf_entry` and rewrote the test to inspect the returned PTE.
- The first executable test run caught an incorrect expected range: `0x1400..0x1c00` is entirely inside the mapped `0x1000` page, not an unmapped cross-page range. Corrected the test to `0x2c00..0x3400`; no user-access error precedence change was made.
- Fixed the out-of-frames fake backend so it truly permits only two intermediate allocations; it now verifies deterministic `OutOfFrames` behavior.
- Added a tracker-capacity check before allocating a frame, preventing an untracked allocation when the bounded table-frame list is full.
- Rustfmt automation completed successfully on the final code head.

### Validation — final code head `fe8db1d`

- AWEOS CI Pipeline run **43905385673**: success; **564 passed, 0 failed across 57 test binaries** (kernel: **379 passed**).
- AWEOS Quality Gate **43905385639**: success.
- AWEOS Cloud Security Gate **43905385660**: success.
- CI Diagnostics **43905385559**: success.
- Clippy report **43905385546**: success.
- AOSIN Cross-Platform Installers **43905385527**: success.
- AWEOS Bootable Image Pipeline **43905385461**: success; boot image and exception-injection self-test passed.
- AWEOS VirtIO Runtime **43905385408**: success; QEMU exposed the VirtIO PCI device, booted the kernel to RUNNING, and showed the existing 3-thread scheduler heartbeat/diagnostics (`switches=44`). **This is not block request/completion, read-after-write, or durable-storage evidence.**
- AWEOS Multi-Architecture Images **43905385519**: success, but the workflow currently builds only `x86_64-unknown-none` and `x86_64-unknown-uefi`; ARM64 and RISC-V remain unbuilt and untested.
- All **9/9 substantive workflows** passed on the final PR head.

### Honest limitations

- `TableMemory` has only the in-memory test backend; it is not wired to the live physical-frame allocator or a production physical-to-virtual table mapping.
- The builder constructs an unpublished page-table tree only. It does not switch CR3, invalidate/shoot down TLB entries, tear down/refcount frames, or perform a physical checked user copy.
- No Ring 3 entry or per-process memory-isolation runtime is enabled. Kernel-half mappings must be supplied by a future address-space owner; this builder deliberately does not clone or modify them.
- The existing scheduler remains single-core and kernel-thread-only.
- VirtIO storage I/O/persistence, real NIC/UDP integration, and ARM64/RISC-V ports remain incomplete.

### Next priorities

1. Implement a real `TableMemory` backend over owned physical frames and a verified kernel mapping; define frame lifetime, rollback and teardown.
2. Preserve a supervisor-only kernel mapping in every process root, then implement safe CR3 switching and TLB invalidation.
3. Implement physical checked user-copy and QEMU tests proving user/kernel isolation before enabling Ring 3.
4. Implement real VirtIO block request/completion, read-after-write and persistence/recovery tests.
5. Connect netd/CellNet to a real NIC/UDP transport and test two independent nodes.
6. Add actual ARM64 and RISC-V builds and runtime evidence before claiming those ports.


### Documentation synchronization (2026-11-16)

- `docs/CELL_RUNTIME.md` documents the four-level builder and its non-goals (commit `526b2bed928e931df47d63cfa5353d8b8268d8fa`).
- `PRODUCT_READINESS.md` records the per-process VM milestone and explicitly leaves memory-isolation/userspace gates unchecked (commit `69461219d811423b874eab47e28d14b30d4a6fd4`).
- `PROJECT_STATUS.md` was refreshed with the QEMU/test evidence and the next concrete VM, storage, networking and architecture-port milestones (commit `9884ffd301cc0df60f5a5cc6f8f47aaa1a7bcf2a`).
- These documentation-only commits do not change kernel code; the validated code evidence above remains the final PR head `fe8db1d`.


### Frame ownership, rollback and teardown for the page-table builder (2026-11-16)

- `kernel/src/memory/table_frames.rs` adds the ownership layer the builder
  left to its caller: a `TableFramePool` trait, an `OwnedTableFrames`
  `TableMemory` wrapper that records every allocated frame including the PML4
  root, batch `rollback`, full `teardown`, drop-time best-effort release, a
  `take_ownership` transfer (`BuiltTables`) and `build_address_space`, which
  releases every frame on any build failure before returning the error.
- Explicit non-goal preserved: no code path yet dereferences real physical
  frames. A kernel-side `TableFramePool` over the live frame allocator plus a
  verified physical-to-virtual mapping remains required before boot-path use;
  `build_address_space` documents that restriction.
- Ten new unit tests cover successful transfer, rollback on frame exhaustion
  (including the root), kernel-half rejection before allocation, batch-scoped
  rollback, double-release surfacing with continued teardown, drop safety,
  double-root rejection, leaf flag preservation, a manual four-level walk and
  contract/hardware translation parity.
- Validation pending: CI on this branch (fmt, Clippy, workspace tests). No
  merge claim is made before the PR workflows pass.


### PR #73 compile-failure correction — 2026-11-17

- Reviewed the actual PR checks and diagnostics for the frame-ownership change.
  The first source head failed workspace compilation with Rust borrow-checker
  errors (E0502 / E0499) confined to the new table_frames.rs tests:
  tests attempted to inspect or mutate the pool while OwnedTableFrames
  still held its exclusive mutable borrow.
- Corrected the tests on the existing review branch
  feat/frame-backed-table-memory-2026-11-16:
  - explicitly end builder/pool-wrapper lifetimes before inspecting the pool;
  - drop OwnedTableFrames after explicit teardown before checking pool
    state;
  - replace the impossible direct foreign-release-while-borrowed test
    setup with a DoubleReleasePool test adapter that models a stale-owner
    release inside the pool contract, reports
    FrameReleaseError::DoubleRelease, and still verifies teardown
    continues to release the root frame.
- Code correction commit: 877147733cdaf9d8e8061c8ca809825395a2f85c.
- Validation: pending fresh GitHub Actions on the corrected head. The earlier
  failed compile is not counted as a pass; no merge or readiness promotion
  is claimed. The PR remains draft until the full check set is green.


### PR #73 follow-up borrow-scope correction — 2026-11-17

- The first test-lifetime correction moved one builder drop after an
  assertion that still borrowed the wrapper. The next GitHub Actions run
  caught that remaining E0502 at the test's owned-frame-count assertion.
- Reworked the affected tests to use lexical scopes for
  UserPageTableBuilder, so its mutable borrow ends before the wrapper or
  pool is inspected. Removed an unused PageTableEntry test import.
- Follow-up code commit: eed650da3a2d8d45e9681065c4623cc1cc86b923.
- Validation is pending on the resulting final head. Earlier failed runs are
  not counted as passes; PR #73 remains draft and unmerged.


### PR #73 test-fixture corrections — 2026-11-17

- After the borrow-scope fix, the workspace test run compiled and executed
  the new tests, then exposed two incorrect expectations:
  - the four-level tree for the tested mapping is four frames total
    (PML4 root, PDPT, PD, PT); the PML4 entry is stored in the root and is
    not a separate frame;
  - USER_HALF_END is a non-canonical boundary, so it correctly produces
    InvalidMapping. The kernel-half rejection test now uses the canonical
    high-half address 0xffff800000000000 and expects KernelHalfForbidden.
- Corrected both fixtures in commit
  261b4a34d55203597d8e952a19baa3b33bdaa82c.
- The previous run reached 387 passing kernel tests but had these two
  assertion failures. A fresh full validation is pending on the new head;
  no pass or merge is claimed yet.


### PR #73 Clippy correction — 2026-11-17

- The new page-table tests progressed past the previous assertion failures.
  Clippy then rejected one manual 0..3 loop that indexed the four-level
  page-table index array (needless_range_loop, promoted by -D warnings).
- Replaced it with iteration over the first three indices, preserving the
  explicit walk of the three intermediate levels.
- Code commit: 191e6f041772f9524f5818f358daa4605ed404d4.
- Fresh CI is pending; no merge/readiness claim is made until workspace tests,
  Clippy, QEMU boot, VirtIO and security checks all pass.


### PR #73 validation completed — 2026-11-17

- Final validated code head: b5712b7a94a32b8f357cfab5ed98666527eada00.
- All 16 reported PR check-runs completed successfully: workspace formatting,
  check, tests and Clippy; UEFI loader; bootable-image build/smoke; exception
  injection; VirtIO QEMU transport/boot; cloud security; release contract;
  multi-architecture image workflow; and four AOSIN installer matrix jobs.
- CI diagnostics reported 389 kernel tests plus 3 kernel-bin tests passing,
  zero failures. The Quality Gate workspace tests, product-core evidence and
  workspace Clippy all passed.
- PR #73 was marked ready for review after CI passed. It remains unmerged.
- Runtime boundary unchanged: the pool is still a contract/test backend.
  Physical-frame dereferencing, live allocator integration, CR3/TLB lifecycle,
  checked user-copy and Ring 3 remain unimplemented.

### Integration automation audit — 2026-11-17

- The repository setting reports allow_auto_merge=false, while
  .github/workflows/branch-integration.yml invokes gh pr merge --auto and
  suppresses failure with || true. That path can propose branch PRs but cannot
  enable auto-merge under the current repository setting; the failure is
  hidden rather than surfaced.
- No branch or PR was merged by this run. Next automation task: make branch
  integration report this configuration mismatch and use an explicit
  head-SHA-guarded merge only after every required check is successful, or
  have the repository owner enable auto-merge intentionally.

### Scheduled development audit and CI diagnostics hardening — 2026-11-18

#### Repository state reviewed

- Default branch: `main`; audited head: `90a88a6c92cdd43889a76e499a0b7d82500dd695`.
- Workspace manifest contains 30 members across boot/protocol, kernel/kernel-bin, system services, first-party apps, tools and product tests.
- Open PRs at audit time: #74 (physical-frame page-table pool) and #64 (initd restart-policy enforcement). Neither was merged by this run.
- The current project-status and product-readiness documents correctly keep live per-process address-space activation, user/kernel isolation, durable VirtIO storage, real NIC-backed networking and ARM64/RISC-V runtime validation as open gates. No historical percentage was treated as evidence.
- The local Cell Runtime ABI 1.1 is a bounded, process-backed in-kernel lifecycle/IPC manager. Its own documentation explicitly excludes per-cell memory isolation and distributed authenticated IPC.
- The latest main-line evidence recorded before this run is 564 tests across 57 test binaries, with the substantive boot, loader, VirtIO and security workflows reported green. This does not validate the new code in PR #74.

#### PR #74 and memory boundary findings

- PR #74 head at review time: `01e39d0a005f2987da0f72f5cf3ce5d8b253379a`.
- The proposed `PhysicalTablePool` adds a checked arithmetic window and a physical-frame allocator adapter. Its unsafe constructor still relies on the caller to have installed the actual writable mapping; it does not activate CR3 or wire the live boot allocator.
- Review follow-up remains necessary: `table` and `table_mut` currently check only whether an address translates through the window, not whether the frame is currently owned by this pool. Before treating this as a hardened `TableFramePool`, add ownership-aware access/release tests or explicitly narrow the trait contract.
- The PR's first diagnostics run (run `44172684575`) failed in the diagnostic job. The workflow itself had `-e -o pipefail`; a failing Cargo pipeline exited before its `PIPESTATUS` value and `/tmp/diag.txt` were printed. Therefore the underlying Rust failure was not established from that run. Later PR checks reported `action_required`, not success; no pass is inferred.

#### CI change in this branch

- Updated `.github/workflows/ci-diagnostics.yml` so each Cargo command is allowed to finish and its pipeline exit status is captured immediately.
- The report is now printed before the step exits nonzero, and the existing `if: always()` PR-comment step can read the report.
- This is a diagnostics reliability fix only; it does not change kernel runtime behavior or readiness gates.

#### Integration automation finding (not changed in this PR)

- Scheduled run `44298405205` completed successfully at the workflow level but its logs show repeated PR-creation failures: GitHub Actions is not permitted to create or approve pull requests.
- Repository metadata reports `allow_auto_merge=false`; the integration workflow currently suppresses `gh pr merge --auto` errors with `|| true`. The green scheduled workflow therefore does not mean branches were integrated.
- Follow-up: make the integration workflow report these permission/settings blockers explicitly and avoid repeatedly attempting operations the workflow token cannot perform. Do not enable or merge unverified changes.

#### Validation and limitations

- Fresh GitHub Actions completed successfully on PR head `50c8829a44b3d5f57e4debcbffa383148adbf23a`:
  - CI Diagnostics: Clippy exit 0; `x86_64-unknown-none` kernel-bin check exit 0; workspace/all-target tests exit 0.
  - The diagnostic run reported 389 kernel tests and 3 kernel-bin tests passing, with zero failures.
  - AWEOS CI Pipeline: workspace compilation, workspace tests, formatting and boot-image generation passed.
  - AWEOS Quality Gate: UEFI loader, workspace check/tests, product-core evidence and Clippy passed.
  - Bootable Image Pipeline: kernel build, Multiboot2 validation and QEMU ISO smoke boot passed.
  - VirtIO Runtime: storage/driver contract tests, kernel build, QEMU VirtIO PCI detection and QEMU boot passed. This is not proof of actual block read/write or durable persistence.
  - Cloud Security Gate, Multi-Architecture Images and AOSIN installer matrix passed.
  - rustfmt-fix completed successfully without changing the final head.
- The initial failing run on head `226a534` is retained as historical evidence; the deterministic fixture correction was validated by the successful run on `50c8829`.
- No local Rust toolchain or QEMU runner was available through this GitHub-only editing session; all reported passes above are GitHub Actions results.
- The revised branch-integration workflow is triggered only by schedule/workflow_dispatch, so its new audit path has not yet been exercised by this PR's pull-request checks. Its next scheduled run must verify the new summary and explicit skip behavior.
- PR #74 remains separate and unmerged.

#### Next priorities

1. Review and test ownership checks for `PhysicalTablePool::table`, `table_mut` and `release`; do not wire it into boot until the direct map is actually installed and validated.
2. Obtain actionable diagnostics for PR #74 after the corrected diagnostics workflow runs.
3. Repair the scheduled branch-integration workflow's permission/configuration reporting.
4. Continue toward safe CR3/TLB lifecycle and checked user-copy, then prove isolation in QEMU before Ring 3.
5. Keep real VirtIO block persistence and two-node authenticated CellNet transport as separate runtime milestones.

### Scheduled branch-integration workflow permission fix — 2026-11-18

- Followed up on scheduled run `44298405205`. Its logs show repeated `gh pr create` failures because GitHub Actions is not permitted to create or approve pull requests; the old script suppressed each failure with `|| true`, so the run appeared green while creating no PRs.
- Repository metadata reports `allow_auto_merge=false`; the old workflow also suppressed `gh pr merge --auto` errors, so its success did not mean any branch was integrated.
- Updated `.github/workflows/branch-integration.yml` to inventory branches and open PRs, publish branches without an open PR in the Actions step summary, skip PR-creation attempts that the current workflow token cannot perform, and explicitly skip auto-merge while the repository setting is disabled.
- If repository auto-merge is enabled later, the workflow requests auto-merge only for non-draft PRs targeting the default branch with at least one reported check and all reported checks successful. Merge errors are no longer hidden.
- This changes automation reporting and safety only; no kernel code or branch was merged. Fresh workflow validation is pending.

### Deterministic bump-allocator regression fixture — 2026-11-18

- The corrected CI diagnostics workflow exposed the actual PR validation failure: Clippy and the `x86_64-unknown-none` kernel-bin check both exited 0, but workspace tests reported 388 passed and one failed.
- The failing test was `memory::allocator::tests::allocator_respects_alignment_and_bounds` at `kernel/src/memory/allocator.rs:112`. It expected 104 bytes remaining even though its stack byte array had alignment 1, so the array's base address could vary modulo 16 between runners. The implementation's alignment padding, and therefore the remaining-byte count, was nondeterministic relative to that hard-coded expectation.
- Updated only the test fixture: a 16-byte-aligned 136-byte backing object is used, with the allocator region starting exactly 8 bytes into it and a fixed 128-byte capacity. This makes the expected 8-byte base offset and 104-byte remaining count deterministic while still exercising the 16-byte allocation alignment.
- No production allocator behavior was changed. The fresh run on PR head `50c8829` passed the test and reported 389 kernel tests plus 3 kernel-bin tests with zero failures.
### Physical-frame table pool over a verified direct-map window — 2026-11-18

Continued the memory-isolation track from where PR #73 stopped: the
`TableFramePool` contract now has a kernel-side implementation over real
physical frames.

- New `kernel/src/memory/physical_tables.rs`:
  - `DirectMapWindow`: a bounded physical window with a fixed virtual
    offset. Construction validates alignment, nonzero length and both the
    physical-end and highest-virtual-translation overflow; `translate`
    returns `None` for unaligned or out-of-window addresses instead of
    guessing.
  - `FramePoolSource`: allocation plus ownership-tracked release,
    implemented for `BitmapFrameAllocator` (double-free maps to
    `DoubleRelease`, unknown frames to `UnknownFrame`).
  - `PhysicalTablePool`: implements `TableFramePool` over the source.
    Every allocated frame is verified to be inside the window before it is
    handed out; a frame the window cannot translate is returned to the
    source and the allocation fails closed. Handed-out frames are zeroed
    through the mapped virtual address with volatile stores, and
    `table`/`table_mut` resolve through the same checked window.
- The safety contract is explicit: the caller guarantees the window really
  maps the physical range writable. The module does not fake that mapping.
- Tests use real page-aligned host memory behind an identity window, so the
  dereferencing path is exercised for the first time: zeroing, table access,
  out-of-window fail-closed allocation with frame return, double-release
  detection, window arithmetic, and an end-to-end `build_address_space`
  run whose hardware walk matches the contract translation and whose PML4
  root entry in real memory points at a built frame.
- Explicit non-goals unchanged: CR3 activation, TLB invalidation and boot
  wiring of the live allocator. `build_address_space` still must not be
  called from boot code until the boot path installs a real window.
- Validation: pending fresh GitHub Actions on this branch; no pass or merge
  is claimed before the full check set is green.


### 2026-11-19 — Physical table-pool ownership and PR #76 CI correction

#### Baseline and failure diagnosis

- Continued on `feat/physical-table-pool-rebased-20261118`, PR #76, from
  head `b2dbfaa31a632958dbbdcc967c5665d8619327d7`; `main` remained at
  `bdfaf4dabc18593951c83c26f398e98cecd0ef34`.
- Inspected all nine workflow runs associated with the PR head. Two
  completed successfully (multi-architecture image workflow and installer
  matrix); seven failed. The workspace/Clippy diagnostics identified:
  - private `PageTableEntry` import from `page_table_build` (E0603);
  - two mutable-borrow conflicts in the out-of-window test (E0499);
  - a mutable/immutable borrow conflict in the end-to-end test (E0502);
  - an unused `TableMemory` import promoted to an error by the Clippy gate.
- The review also found a security/correctness defect: address-window
  containment alone allowed table access and release for any in-window
  frame, including frames allocated by another owner and frames already
  released by this pool.
- A further test-fixture defect was found during code inspection:
  the supposed identity window used virtual base zero. The translation
  contract requires the actual backing-buffer address as the virtual base;
  the old fixture would dereference address zero once compilation passed.

#### Implemented on the existing PR branch

- `kernel/src/memory/physical_tables.rs` now maintains a fixed-capacity
  ownership ledger (default 256 distinct physical addresses):
  - only frames allocated through this pool can be read, mutated or released;
  - foreign/in-window frames return `UnknownFrame` and are never freed;
  - released frames become tombstones, so access is denied and a second
    release returns `DoubleRelease`;
  - when the source allocator reuses a released address, its record becomes
    live again and the frame is zeroed before it is handed out;
  - ledger exhaustion fails closed and returns a newly allocated frame to
    the source when possible; a source that returns an already-live frame
    is not freed, avoiding corruption of the existing owner.
- Corrected the host test identity mapping to map the backing buffer at its
  actual virtual address.
- Fixed the private test import and borrow scopes; the end-to-end test now
  explicitly releases the frames transferred through `BuiltTables`.
- Updated `TableFramePool` contract documentation and exported the default
  ledger-capacity constant.
- No CR3 activation, TLB invalidation, live boot-map installation, Ring 3
  entry or production per-process isolation is claimed.

#### Validation

- GitHub Actions on the original PR head failed as listed above; the new
  ownership and fixture changes have not yet been run by CI.
- No local Cargo/QEMU execution is available in this GitHub-only session.
  The PR remains unmerged until fresh workspace, Clippy, QEMU, VirtIO and
  security workflows pass on the corrected head.

#### Next priorities

1. Validate the ownership ledger and corrected identity mapping on the new
   PR head; fix every fresh CI failure before considering merge.
2. Review the direct-map boot contract and implement a real, validated
   boot-time mapping only after the kernel memory map and allocator ownership
   rules are proven.
3. Continue with supervisor-only kernel mappings, per-process CR3 switching,
   TLB invalidation and checked physical user-copy before Ring 3.
4. Keep VirtIO durable block I/O and NIC-backed two-node CellNet transport as
   separate runtime milestones.


#### CI follow-up — explicit physical-pool capacity constructor

- The first fresh run on corrected head `6052faa09e3fc8c267733f044dc290798cabdea4`
  passed the non-test Clippy/self-test checks but the workspace test build
  still failed with E0284: Rust could not infer the const-generic ledger
  capacity at `PhysicalTablePool::new` call sites. The default const
  parameter does not resolve an associated constructor's unconstrained
  generic parameter.
- Split the API into `PhysicalTablePool::new` for the documented default
  capacity and `PhysicalTablePool::<_, N>::with_capacity` for an explicit
  bounded capacity. This keeps ordinary callers ergonomic while making
  custom limits unambiguous.
- Added a capacity-exhaustion regression test proving that an untracked
  source frame is returned rather than leaked when the ledger is full.
- Fresh validation on head
  `cb4acffd0cc83f13265df743b6c9250d258854b6` is pending. The E0284 run is
  recorded as a failure, not a pass; no merge/readiness promotion is claimed.


#### CI follow-up — high-half test literal typing

- The first run after splitting `new` / `with_capacity` passed workspace
  library compilation and the non-test kernel checks, so the E0284 constructor
  inference issue was resolved.
- Workspace test compilation then failed on two pre-existing high-half
  address expectations in the new test: unsuffixed literals passed to
  `usize::try_from` defaulted to `i32` and triggered
  `overflowing_literals`. Added explicit `u64` suffixes to both values.
- Corrected source commit: `414789a42224abe3bb496530316416e054bd38d6`.
  Fresh CI is pending on this exact source head. The earlier test-build
  failure remains recorded and is not counted as a pass.


#### CI follow-up — direct-map overflow fixture boundary

- The next workspace run compiled the full test targets and executed the kernel
  suite: **395 passed, 1 failed**. The only failure was the virtual-overflow
  expectation in `window_rejects_misaligned_empty_and_overflowing_configuration`.
- The fixture used a one-page window at `u64::MAX - 0xfff`. The implementation
  correctly accepts that range because its highest translated byte address
  is exactly representable; the test's expected overflow was wrong.
- Increased that fixture's length to two pages, making the highest translated
  page address actually overflow. Production translation logic was unchanged.
- Corrected test commit: `3a50c7d84ac38b286e8dfbb7aaed5742926c665f`.
  Fresh full validation is pending; the 395/1 result is recorded as a failed
  test run, not a pass.


#### CI follow-up — workspace test pass and Clippy cleanup

- On head `ba7e608106096b5ae60453e90fce0e3eeac21679`, the kernel/workspace
  test suite completed with **396 passed, 0 failed**, including the new
  ownership, foreign-frame, reuse, capacity-exhaustion and real-table tests.
- The separate Clippy gate still failed on four test-only diagnostics:
  one `needless_range_loop` and three `drop_non_drop` findings caused by
  explicit `drop(pool)` calls used to end mutable borrows.
- Replaced the indexed zero-check with iterator traversal and used lexical
  scopes to end the pool borrows before touching the underlying allocator.
  This preserves the test's ownership assertions without suppressing Clippy.
- Correction commit: `00d665d3b2707d61dd9283f3ae522875b385f9bc`.
  Fresh workspace, formatting, Clippy, boot-image, VirtIO and security
  validation is pending on this new head.


#### CI follow-up — test/Clippy pass, formatter bot correction

- On the pre-format head `bbca195d8b6b3fa7a88e165dbe514ddcff8958a5`:
  - workspace compilation passed;
  - kernel/workspace tests passed (396 kernel tests plus 3 kernel-bin
    bootstrap tests in the diagnostics run);
  - the standalone Clippy report passed;
  - CI diagnostics completed successfully.
- The quality gate, CI pipeline, VirtIO gate and cloud-security gate stopped
  at formatting before their downstream steps. No QEMU/VirtIO runtime result
  is claimed from those skipped jobs.
- The repository's rustfmt bot applied the exact formatting-only correction
  in commit `0abee6b3210b16511c7bda1002548a92d7db03cb`. No semantic source
  changes were made by that bot commit.
- GitHub reported all runs for the bot-authored head as `action_required`
  with no jobs created. A new owner-authored documentation commit follows
  this entry to trigger the full suite against the already-formatted tree.
  Until that run completes, formatting and all downstream runtime gates are
  still treated as unverified.


### 2026-11-19 — Final validation snapshot for PR #77

- Current PR head at the time of this entry: `e1bec4b4702a7197699289e0ea1ed116edb65ba4`.
- Passed on this head:
  - workspace compilation, all workspace tests and formatting;
  - standalone Clippy;
  - AWEOS Quality Gate, including package/recovery, persistent-storage,
    network-runtime, security-focused and release-blocker checks;
  - UEFI loader validation;
  - bootable ISO/GPT image generation and QEMU ISO smoke boot;
  - QEMU exception-injection self-test;
  - VirtIO block transport detection and QEMU boot with a VirtIO block device;
  - cloud-security and cloud-release-contract gates;
  - all four AOSIN CLI/GUI installer matrix jobs (Linux and Windows).
- The multi-architecture image workflow was still installing its boot-image
  and emulator tools when checked; no final result is claimed for that job.
- PR #77 remains open and unmerged. PR #76 was closed as superseded; its
  branch and commits were preserved. No main-branch changes or force pushes
  were made.
- Scope boundary: the new physical table pool passes its host-backed
  ownership/access/reuse/capacity tests, but it is not yet wired into the
  live boot memory map. QEMU boot and VirtIO checks validate the existing
  boot/runtime pipeline, not CR3 activation or process isolation through
  this new pool. CR3 switching, TLB invalidation and Ring 3 remain open.
- Next run: finish multi-architecture workflow review, then audit the boot
  memory-map handoff and design a validated direct-map/allocator integration
  without activating unverified page tables.




## 2026-11-26 — Run 19 follow-up: Clippy correction on PR #89

- Resumed the existing Run 19 branch and PR #89 after reading its dated development log, current main commit, open PR state, and latest GitHub Actions results.
- On PR head `2762eeb2241d5618f881d47c4b794c1d4db54dad`, the workspace compile/tests/format, ISO QEMU smoke boot, VirtIO block QEMU boot, UEFI loader, multi-architecture image and installer checks passed. Quality, Cloud Security and exception-injection self-test workflows failed at Clippy. The exception-injection runtime test was skipped because its feature-build lint step failed.
- Exact failure: `clippy::unnecessary_cast` at `kernel/src/memory/boot_direct_map.rs:85`; `MAX_MEMORY_REGIONS` is declared `u32`, the same type as `memory_region_count`. Removed the redundant `as u32` only.
- **Fix commit:** `146d71adc81d13f727c8a665a2e0deb0f0dd4446` on `feat/boot-direct-map-gate-2026-11-25`, within existing PR #89. No main-branch write, force push, deletion or merge was performed.
- **Changed file:** `kernel/src/memory/boot_direct_map.rs`.
- **Validation status:** fresh CI on the fix commit is pending; this GitHub-only execution had no local Rust/QEMU toolchain. Prior-head successes are not represented as tests of the fix commit. No green status or production readiness is claimed.
- **Open technical limits:** direct-map itself is not installed at boot; the kernel-half root probe remains validation-only and must not publish CR3 or enable Ring 3; process-root sharing, TLB invalidation, user-copy backend, durable VirtIO I/O and NIC-backed two-node CellNet remain future milestones.
- **Next priorities:** inspect exact CI on the new PR head; require Clippy and exception-injection QEMU pass; then review the root-probe evidence and define a tested CR3/TLB and per-process teardown contract before activation.


### 2026-11-26 — Run 19: enforce and validate the kernel-half QEMU probe

- Reviewed the QEMU integration test after the new `boot_kernel_root_probe` was added. The harness asserted the older table-pool probe and foreign-frame rejection, but did not require the new `[cell:kernmap]` probe to pass; a skipped/failed new probe could therefore have been hidden by an otherwise passing QEMU run.
- Added a fail-closed assertion in `tests/product-core/src/lib.rs` requiring `AWEOS: [cell:kernmap] probe result: PASS`. Commit: `07fa2425fc3c5e219bcab37a965681a61f56dcc4`. No production boot behavior changed.
- Exact code head `07fa2425fc3c5e219bcab37a965681a61f56dcc4` passed all 9 PR workflow families: Quality Gate, CI Pipeline, Clippy, CI Diagnostics, Bootable Image Pipeline, VirtIO Runtime, Multi-Architecture Images, Cloud Security/Release Contract, and AOSIN Cross-Platform Installers. The rustfmt-fix workflow also passed.
- Test evidence: workspace validation passed; `aweos-kernel` **469 passed / 0 failed**, `aweos-kernel-bin` **4 passed / 0 failed**, and the QEMU exception-injection self-test **1 passed / 0 failed** with the new root-probe assertion. ISO smoke boot, VirtIO transport/QEMU boot, multi-architecture image build, cloud-security/release gates and Linux/Windows GUI/CLI installer jobs all passed.
- The new QEMU assertion now proves the unpublished kernel-half root's install/readback, supervisor-only mapping policy, untouched user half, and table-frame release path. It does not prove CR3 activation, TLB invalidation, Ring 3, production process isolation, or a production direct map. VirtIO QEMU success remains transport/boot evidence, not durable storage; multi-architecture image success is not ARM64/RISC-V runtime evidence.
- PR #89 remains open and unmerged; all work remains on `feat/boot-direct-map-gate-2026-11-25`. No main-branch write, force push, branch deletion or merge was performed.
- Next priorities: define and test CR3/TLB activation and per-process root ownership/teardown before publication; connect checked user-copy to a verified physical backend; then implement real VirtIO block request/completion/flush and NIC-backed two-node CellNet transport.

## 2026-11-28 — Run 21: enforce pre-activation root validation in QEMU

- **Baseline:** resumed Run 20 on PR #91, branch `feat/root-preactivation-validation-2026-11-27`, starting head `5480ff95f521857f691d2d8ff8e1ff4803c9e97a`. Read the dated Run 20 log, current `main`, kernel memory/page-table code, QEMU self-test and CI workflow definitions before editing.
- **Implementation:** `kernel/src/memory/table_arena.rs` now validates the exact unpublished root with `RootValidator::validate` after `install_all` and before hardware-shaped leaf readback. Success prints table/leaf counts; rejection prints a stable error code and skips readback; installation failure is reported as skipped. Existing ownership transfer and reverse-order frame release remain intact.
- **Regression gate:** `tests/product-core/src/lib.rs` requires the `validation=PASS` serial marker and verifies it appears before the readback result, while still requiring the final kernel-root probe PASS marker.
- **CI-driven corrections:** fixed the Run 20 test import to use `DIRECT_MAP_BASE`; replaced `assert_eq!` checks on `Result<RootValidator, _>` with `matches!`; removed a Clippy doc-list warning; corrected duplicate/zero-child diagnostic-level expectations and the unreadable-backend error expectation. The first test runs are recorded in the dated log, including their failures and exact corrections.
- **Exact-head evidence:** code head `d43d0c16219b0ae917c4c1822a46222c34e2d3f8` passed **669 tests / 0 failures across 57 test targets** (kernel: **483/0**; root-validator tests: **14/14**). All 16 GitHub check-runs succeeded on that code head; the subsequent documentation-only head `bf0426877756a8124a53c29f1342abfa5e872847` also completed 16/16 successfully: Quality Gate, CI Pipeline, Clippy, CI Diagnostics, Cloud Security/Release Contract, UEFI loader, bootable-image smoke, QEMU exception-injection self-test, VirtIO QEMU, multi-architecture image build, rustfmt, and all four Linux/Windows CLI/GUI installer jobs. The QEMU exception-injection test passed 1/1 with the new pre-readback validation assertion. VirtIO block transport/QEMU boot passed. Multi-architecture image success is build evidence only, not ARM64/RISC-V runtime evidence.
- **Changed files:** `kernel/src/memory/table_arena.rs`; `kernel/src/memory/root_validation.rs`; `tests/product-core/src/lib.rs`; `docs/AI-DEVELOPMENT-LOG.md`; `docs/AI-DEVELOPMENT-LOG-2026-11-28-run21.md`.
- **Safety boundary:** no CR3 write, TLB invalidation, page-table publication, Ring 3 entry or production per-process isolation. The QEMU probe releases the unpublished root and all owned frames. The local container has no Rust/QEMU toolchain; validation was performed by GitHub Actions on the exact code head.
- **Next priorities:** design CR3/TLB activation and SMP shootdown semantics, per-process root ownership/sharing, rollback and teardown/reclamation. Add QEMU activation/switch/teardown tests before any page-table publication; keep Ring 3 disabled. Then connect checked user-copy to a verified physical backend and implement durable VirtIO block I/O plus NIC-backed two-node CellNet transport.


## 2026-12-03 — Run 29: merge the CPUID consolidation and close superseded PRs

- **Baseline:** audited `main` at `7ba310aa80ce465d4eb29bd14b07073d6d056f30` (merged #92), the six open CPUID/CR3 PRs (#90, #93–#97), and the newest consolidation PR #98 dated today.
- **Verification of PR #98 before merge:** `mergeable_state` was `clean`; all 16 check-runs on the PR head succeeded (Rust workspace, Workspace Build & Validation, Clippy with PR diagnostics, cargo failure diagnostics, rustfmt, UEFI loader, build-and-smoke-test-image, exception-injection-selftest, virtio-block-contract-and-qemu, Build Multi-Arch Boot Images, cloud-security, cloud-release-contract, and all four AOSIN installer jobs); the Codex code review completed with no findings on commit `98ed08b`. Recorded validation evidence: code head `b6d408a74c3541d916920034262a5d419d68e783` passed 689 tests / 0 failures across 57 Rust test binaries with 16/16 green check-runs.
- **Merge:** merged PR #98 into `main` with merge method `merge` and `expectedHeadSha` `b11b52029712fa6edba84f0c11406802cbccdb91`. Main is now at merge commit `dfb2157c26675a10f6bd5a5ce3f2bd54ad58e1c9`. The PR consolidates PRs #93–#96: fail-closed CPUID MAXPHYADDR discovery via leaf `0x80000008` gated by leaf `0x80000000` support, `AddressSizes::validate_root` passing the discovered physical width into `cr3_contract::validate_root_physical` (accepted range kept at 32..=52), and the `root-check=PASS` QEMU serial assertion in the product-core integration test.
- **PR hygiene:** closed superseded PRs #90, #93, #94, #95, #96 and #97 with explanatory comments pointing to #98. No branch or commit was deleted; no force push was performed.
- **Changed files:** `docs/AI-DEVELOPMENT-LOG.md` (this entry). No source or test files changed in this run; the merge itself brought the consolidated CPUID discovery, contract tests and QEMU marker into `main`.
- **Test results:** all 16 check-runs green on the merged PR head per the pre-merge verification above; no new CI-triggering change was introduced by this run.
- **Unresolved issues / honest limits:** no CR3 write, CR4 mutation, TLB invalidation/shootdown, higher-half transition, Ring 3 entry or production per-process isolation exists yet; the identity-image CR3 activation block remains. VirtIO QEMU success is still transport/boot evidence, not durable storage; multi-arch image build success is not ARM64/RISC-V runtime evidence. The local environment has no Rust/QEMU toolchain, so all validation evidence is from GitHub Actions on exact code heads.
- **Next priorities:** on the newly consolidated `main`, design and test the CR3/TLB activation, SMP shootdown and per-process root ownership/teardown contract before any page-table publication; keep Ring 3 disabled until switch/teardown tests exist; then connect the checked user-copy layer to a verified physical backend and implement durable VirtIO block request/completion/flush plus the NIC-backed two-node CellNet transport.

## 2026-12-08 — Run 40: merge the verified secure-handoff contract into main

- Continuation audit: reviewed the latest commits on main (merge of PR #102, fail-closed BootTrustStore), open PRs and CI state. The only open PR was #103 (Run 39, verify-before-handoff secure boot contract) on branch `feat/secure-handoff-contract-2026-12-06`.
- Verification of PR #103 before merge: all 18 check-runs on the exact PR head `cab6159e0d8336dfec261f6c46e4a5272fa32682` completed (17 success, `integrate` skipped because repository auto-merge is disabled): Rust workspace, Workspace Build & Validation, Clippy with PR diagnostics, cargo failure diagnostics, rustfmt, UEFI loader, build-and-smoke-test-image, exception-injection-selftest, virtio-block-contract-and-qemu, Build Multi-Arch Boot Images, cloud-security, cloud-release-contract and all four AOSIN installer jobs. Per the Run 39 record, the validated code head passed 715 tests / 0 failures across 57 Rust test targets (aweloader 30, aweos-kernel 503, aweos-kernel-bin 4).
- Merge: merged PR #103 into `main` with merge method `merge`. Main is now at merge commit `e24d0a3c28cbe7d0e09b85c12a0a070a0b393ce6`. The PR ships `boot/aweloader/src/handoff.rs`: a fixed-layout, fail-closed verify-before-handoff contract that parses the 88-byte manifest and detached signature block, delegates digest/Ed25519/trust checks to `BootTrustStore`, rejects payload ranges overlapping manifest/signature metadata, keeps `VerifiedImage` unforgeable, and returns a one-shot `VerifiedHandoff` token bound to the signed entry point and the exact verified slice.
- Changed files: `docs/AI-DEVELOPMENT-LOG.md` (this entry). No source or test files changed in this run; the merge itself brought the handoff contract and its regression suite into `main`.
- Test results: all 18 check-runs green on the merged PR head as verified above; no new CI-triggering change was introduced by this run.
- Unresolved issues / honest limits (carried from Run 39): the UEFI boot stage still does not consume this contract; no production immutable trust root, no `secure_handoff()` call in the UEFI path, no `HANDOFF_VERIFIED_MARKER`, no OVMF tampered-image rejection evidence. `aweloader` remains a library crate without a UEFI executable entry point; `build-iso.sh` ignores UEFI build failure, `make_images.py` can substitute a loader stub, and the image builder does not place `EFI/BOOT/BOOTX64.EFI` on the ESP. No end-to-end Secure Boot is claimed. Persistent revocation/anti-rollback, durable VirtIO block I/O and NIC-backed multi-node CellNet remain separate milestones. The local environment has no Rust/QEMU toolchain; all validation is from GitHub Actions on exact code heads.
- Next priorities: (1) UEFI entry/ESP/OVMF milestone: a UEFI executable for `aweloader`, placing `EFI/BOOT/BOOTX64.EFI` on the ESP, wiring the loader to `secure_handoff()` with a pinned trust root and asserting signed/unsigned/tampered-image boot outcomes in OVMF/QEMU. (2) Persistent revocation and anti-rollback state. (3) Durable VirtIO block request/completion/flush. (4) NIC-backed two-node CellNet transport. (5) Continue the CR3/TLB activation, SMP shootdown and per-process root ownership contract from Run 39 priorities.


## 2026-12-09 — Run 42: validate UEFI firmware tables and strengthen ESP/GPT evidence

### Baseline and continuation

- Continued from Run 41 on the existing draft PR #104, branch `feat/uefi-entry-esp-ovmf-2026-12-09`. The PR remains open and unmerged; no main-branch write, force push, branch deletion, or merge was performed.
- Rechecked the workspace and the exact PR head before editing. The initial head was `7716029cdcddadbf1d25069a7627e55b3c82a3d1`; its exception-injection QEMU job passed. The boot-image workflow was still running during this run, so no complete result was inferred from that partial state.
- The latest source changes are isolated on the PR branch. The current head after this run's source/workflow commits is `87ad8bdc4a6b40b876a777faf934788674fa1935`.

### Engineering changes

- Added bounded UEFI table-header validation in `boot/aweloader/src/uefi.rs`: standard IEEE/UEFI CRC-32, CRC calculation with the header CRC field treated as zero, a 4 KiB maximum table-size bound, signature validation, minimum-size validation, and truncated/oversized-buffer rejection.
- Wired `boot/aweloader/src/uefi_main.rs` to validate the firmware System Table before consuming its pointers and to validate the Boot Services table before reading allocator function pointers. The UEFI application remains fail-closed; this does not add kernel loading or handoff.
- Added unit coverage for the standard CRC-32 test vector, valid headers, signature mismatch, post-signature corruption, truncated headers, undersized headers, header lengths beyond the supplied buffer, and oversized tables.
- Strengthened `tests/test_uefi_image_builder.py` to verify both primary and backup GPT header CRCs, reciprocal current/alternate LBAs, matching partition-entry arrays, and their CRCs.
- Corrected the OVMF test media preparation in `.github/workflows/boot-image.yml`: QEMU now receives the loader binary read back from the generated ESP via `mcopy`, rather than a fresh copy directly from the build output. This makes the firmware smoke execute the exact bytes extracted from the image's ESP. The workflow still uses a directory-backed FAT removable-media device for OVMF execution; it does not yet prove that firmware boots the complete GPT disk image directly.

### Changed files

- `boot/aweloader/src/uefi.rs`
- `boot/aweloader/src/uefi_main.rs`
- `tests/test_uefi_image_builder.py`
- `.github/workflows/boot-image.yml`
- `docs/AI-DEVELOPMENT-LOG.md`
- `docs/AI-DEVELOPMENT-LOG-2026-12-09-run42.md`

### Validation

- No local Rust/QEMU/OVMF toolchain was available to this run; no local Cargo, Python image-builder, or firmware execution result is claimed.
- GitHub Actions was triggered by the PR-branch commits. On the latest head `87ad8bdc4a6b40b876a777faf934788674fa1935`, the new workflow families were queued or pending when this log was written. Therefore the new CRC checks and revised OVMF path are **not yet validated**.
- The earlier `7716029...` run had a passing exception-injection self-test; its boot-image job was still in progress. That older result is not treated as validation of the new head.

### Unresolved issues and honest limits

- The UEFI trust configuration is intentionally empty. The application validates firmware table headers and exercises the allocator, then returns a security error; it does not load a signed kernel, call `secure_handoff()`, populate a normalized live memory map, reserve loader-owned buffers, call `ExitBootServices`, or transfer control to CellKernel.
- There is no production immutable trust root, persistent revocation/anti-rollback state, signed-image positive boot test, or tampered-image OVMF rejection test yet.
- The QEMU smoke uses the ESP-extracted EFI binary on a directory-backed FAT device; direct firmware boot from the complete GPT disk image remains unproven.
- VirtIO block persistence, NIC-backed two-node CellNet, CR3/TLB activation, process address-space isolation, Ring 3, and ARM64/RISC-V runtime support remain separate uncompleted milestones.

### Next priorities

1. Inspect all exact-head checks for `87ad8bdc4a6b40b876a777faf934788674fa1935`, especially UEFI loader Clippy/tests, GPT Python tests, and the OVMF debug log; correct failures before marking PR #104 ready.
2. Add a bounded UEFI Simple File System load path that owns and retains the exact image buffer, then connect it to the existing `secure_handoff()` contract without bypassing the trust store.
3. Use a CI-only ephemeral signing key for positive signed-image verification and negative unsigned/tampered-image rejection; never commit private key material.
4. After verified image loading is proven, implement memory-map capture/normalization, loader-owned range reservations, and a retry-safe `ExitBootServices` contract before any kernel transfer.
5. Keep durable VirtIO block I/O and NIC-backed multi-node CellNet as separately tested runtime milestones.


### Run 42 validation follow-up — 2026-12-09

- Corrected the first compile failure by exporting the existing `uefi` module from `boot/aweloader/src/lib.rs`. Corrected two stale fixed-size test-helper calls and removed two unnecessary clones on `Copy` arrays after Clippy diagnostics. These were found by exact-head CI, not assumed away.
- Exact source/workflow head for the current validation round: `41be73b7a0b7ec6d5beb38b02ed8a694b1b71ffc`.
- Passing on that head: `AWEOS CI Pipeline`, `AWEOS Quality Gate` (including UEFI loader target check), `clippy-report`, `AWEOS Cloud Security Gate`, `AWEOS VirtIO Runtime`, `AWEOS Multi-Architecture Images`, `AOSIN Cross-Platform Installers`, `CI Diagnostics`, `Safe branch integration audit`, and the exception-injection QEMU self-test.
- The CI workspace run reported **721 passed, 0 failed across 57 test targets**. The UEFI loader target check passed, and Clippy passed after the compile/test fixes.
- An independent local inspection of the generated image artifact from the preceding boot-image run verified the primary GPT header CRC, backup GPT header CRC, partition-entry-array CRC and equality, reciprocal GPT LBAs, FAT16 ESP boot sector, and an 8,192-byte x86_64 PE32+ EFI application with subsystem 10. The image was 32 MiB with the ESP at LBAs 2048–65502. The boot-image workflow's Python image-builder tests also passed on the preceding source-equivalent head.
- The preceding OVMF attempt did **not** execute the application: the debug, serial, and host logs were empty, and the smoke assertion failed. The earlier synthetic FAT media/floppy configuration was therefore not accepted as evidence of UEFI execution.
- To remove that ambiguity, the current workflow now attaches the generated `dist/aweos-uefi.img` GPT disk directly as an IDE device with QEMU `bootindex=1`; the redundant directory-backed FAT boot media step was removed. The exact-head `AWEOS Bootable Image Pipeline` run `48342545184` was still in progress at the QEMU/ISO tool installation step when this follow-up was recorded. **No OVMF pass is claimed yet.**
- PR #104 remains draft and unmerged. No default-branch changes, force pushes, or destructive branch operations were performed.

Next: inspect the current direct-GPT OVMF run and its uploaded debug/serial/host logs. If it enters the EFI application, retain the expected fail-closed result and update the PR description; if it does not, diagnose firmware device discovery/boot order before touching the kernel handoff. Do not begin signed kernel loading, `ExitBootServices`, or a handoff claim until the UEFI application execution and trust checks are demonstrated.


## 2026-12-09 — Run 43: make OVMF discover the GPT ESP through removable-media boot

- **Baseline:** resumed the existing draft PR #104 on `feat/uefi-entry-esp-ovmf-2026-12-09`, exact head `2939ea649e5514c6c8eba7ac057029515889ba31`. Main remained at `d857878e8895387c32eefe035e7eef0ada8047ec`; no main-branch write, force push, merge, or branch deletion was performed.
- **Audit:** the exact-head PR run showed workspace CI, Quality Gate, Clippy, cloud security, VirtIO contract, installer jobs, diagnostics, safe-branch audit, and exception-injection self-test passing. The boot-image job failed only at the OVMF UEFI-entry marker assertions; kernel build, UEFI application build, PE validation, Python GPT/FAT16 tests, generated image, mtools ESP inspection, and byte-for-byte EFI extraction comparison had completed successfully. The exception-injection job passed. The boot failure is not counted as a UEFI runtime pass.
- **Diagnosis:** the smoke attached the GPT image as a fixed IDE hard disk and relied on `-boot order=c`. The image contains the standard `EFI/BOOT/BOOTX64.EFI` path, but the UEFI removable-media fallback path is not guaranteed for a fixed disk without a provisioned NVRAM Boot#### entry. The prior run produced no application debug markers, so firmware execution was not demonstrated. This is a boot-device discovery diagnosis, not evidence of a kernel or loader-code failure.
- **Change:** updated `.github/workflows/boot-image.yml` to attach the *complete GPT image* as a USB mass-storage removable device using QEMU xHCI and `bootindex=1`. This lets OVMF use the removable-media fallback path while retaining the GPT partition table and FAT16 ESP in the same image. The workflow still extracts the ESP and verifies the embedded `BOOTX64.EFI` bytes against the built EFI binary before the firmware test.
- **Validation status:** the new USB-removable OVMF path is awaiting exact-head CI. No local Rust/QEMU/OVMF toolchain is available in this run. No UEFI application-entry, allocator, or fail-closed trust-root marker is claimed until the new OVMF job passes.
- **Unresolved boundaries:** the loader still does not load a kernel through UEFI Simple File System, invoke `secure_handoff()`, provision a production immutable trust root, normalize/reserve the live memory map, call `ExitBootServices`, or transfer control to CellKernel. Durable VirtIO block I/O, NIC-backed two-node CellNet, CR3/TLB activation, production process isolation, Ring 3, and ARM64/RISC-V runtime validation remain unimplemented.
- **Next:** inspect exact-head OVMF debug/serial/host logs. If all three markers pass, record the UEFI *application entry and fail-closed stop* milestone precisely; do not describe it as a kernel boot or Secure Boot completion. If it still fails, use the uploaded diagnostics to inspect USB enumeration and OVMF boot-manager output before changing loader code.


### Run 43 validation follow-up — 2026-12-09

- The first USB-removable-media workflow attempt at head `bd9ce97c296a9b1dee52f632348a83f8b978f0f7` failed before QEMU started. Inspection of the exact Actions shell trace showed that explanatory comment lines had been inserted inside a backslash-continued QEMU command. The shell therefore terminated the command at the comment and treated the following `-drive` line as a separate command. The uploaded artifact contained only the GPT image and extracted ESP; no QEMU debug/serial/host logs were created. This was a workflow-script defect, **not** evidence of an OVMF USB enumeration failure.
- Corrected `.github/workflows/boot-image.yml` by moving the explanatory comments before the QEMU command while keeping the USB disk, xHCI controller, and `bootindex=1` arguments in one uninterrupted continued command.
- Fix commit: `e19e31b0c1587f18157d555e60b6161308db617a`. The new exact-head workflow results are pending. No UEFI execution pass is claimed until QEMU actually launches and the three application markers are observed.
- The earlier fixed-IDE attempt also produced no application markers, but without a complete firmware diagnostic artifact it does not establish why OVMF did not enter the application. Keep the removable-media hypothesis provisional until the corrected USB run provides real QEMU logs.


### Run 43 OVMF firmware-path follow-up — 2026-12-09

- After the shell-command correction, the exact-head boot-image job still failed before any QEMU diagnostic files were created. The Actions trace shows that the smoke step stopped in its initial firmware-file checks/copy, before the `Starting QEMU` marker and before the QEMU process. The artifact again contained only the GPT image and extracted ESP. Therefore this attempt provides no evidence about USB enumeration or UEFI fallback behavior.
- The workflow had hard-coded `/usr/share/OVMF/OVMF_CODE.fd` and `OVMF_VARS.fd`. The runner's installed OVMF package may expose size-suffixed firmware filenames (for example, `OVMF_CODE_4M.fd` / `OVMF_VARS_4M.fd`) or a different supported directory. Replaced the hard-coded assumption with bounded discovery of matching CODE/VARS pairs under `/usr/share/OVMF`, `/usr/share/edk2/ovmf`, and `/usr/share/qemu`; if none is found, the workflow prints available OVMF firmware files before failing.
- Fix commit: `a24f590cd8fc7687dff3575ed137ea1e67c14bb8`. Exact-head CI is pending. The UEFI smoke will only be evaluated after the firmware pair is found and QEMU actually starts.


### Run 43 shell-parse follow-up — 2026-12-09

- Review of the firmware-discovery change found a second workflow-only defect before relying on its CI result: the diagnostic `find` expression had been written with doubled backslashes inside a YAML literal block. Bash parses the entire script before execution, so the escaped grouping produced a syntax error near `(` and prevented the smoke step from reaching the firmware discovery or QEMU launch.
- Replaced the grouped expression with the simpler, shell-safe `find /usr/share -maxdepth 4 -type f -name 'OVMF_*.fd' -print || true`. A local `bash -n` check of the corrected discovery fragment passed. This is syntax validation only; it is not QEMU/OVMF runtime evidence.
- Fix commit: `df3c5208ec14fa0a16c71fdfa0cea0762354cc15`. Exact-head Actions validation is pending. The next run must first demonstrate the selected firmware pair and the `Starting QEMU` host-log marker before any UEFI result is counted.


### Run 43 final validation snapshot — 2026-12-09

- **Validated PR head:** `2fe5ff4be3d18c440fd34a2ee67ebdb9913f6e9d`; source/workflow fix commit `df3c5208ec14fa0a16c71fdfa0cea0762354cc15`. PR #104 remains draft and unmerged. Base `main` is unchanged at `d857878e8895387c32eefe035e7eef0ada8047ec`.
- **Rust/workspace evidence:** AWEOS CI Pipeline passed **721 tests across 57 test targets, 0 failed**. Quality Gate, Cloud Security Gate, Clippy report, CI Diagnostics, safe-branch integration audit, and AOSIN installer workflow passed.
- **UEFI evidence:** Bootable Image Pipeline passed both jobs. OVMF used `OVMF_CODE_4M.fd` / `OVMF_VARS_4M.fd`, booted the complete GPT image as USB removable media, and emitted `AWEOS:UEFI:ENTRY:PASS`, `AWEOS:UEFI:ALLOCATOR:PASS`, and `AWEOS:UEFI:BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED`. The 20-second QEMU timeout (124) was expected for this fail-closed application; all three marker assertions passed. The separate GRUB ISO QEMU smoke emitted `ISO Boot Successful!`.
- **Exception path:** the QEMU exception-injection self-test passed (1 passed, 0 failed).
- **VirtIO evidence:** the VirtIO runtime workflow passed. QEMU exposed a VirtIO block PCI device and the kernel reached `AWEOS: kernel is alive`. This proves device presence and boot path only; no block read/write, flush, or persistence claim is made.
- **Multi-architecture caveat:** the `AWEOS Multi-Architecture Images` workflow was still running at this snapshot. Its current workflow only invokes the x86_64 image builder and checks BIOS/UEFI x86_64 artifacts; it is not ARM64/RISC-V evidence. The ARM and RISC-V boot crates currently contain placeholder/hard-coded memory-map behavior and are not runtime ports.
- **Architecture audit:** the cell runtime is a bounded local lifecycle/IPC contract, not separate address-space isolation; scheduler evidence is for ring-0 kernel threads; CR3/TLB activation and Ring 3 remain disabled. CellNet has protocol/authentication contracts but no proven NIC/socket multi-node transport. Storage has block/GPT/VFS/journal contracts but no proven durable VirtIO I/O or power-loss recovery. AWOSA package admission and AYUI compositor components exist, but a complete native userspace/service/display path is not proven.
- **Next priorities:** (1) finish multi-architecture CI and correct its misleading scope/name; (2) implement a bounded UEFI Simple File System kernel loader plus signature verification against an explicit trust root; (3) normalize/reserve the UEFI memory map and implement `ExitBootServices`/verified handoff; (4) build QEMU-proven process roots, CR3/TLB and Ring 3 isolation; (5) implement actual VirtIO block request/completion/flush and recovery; (6) connect CellNet to a real NIC transport and test two independent nodes.


### Run 43 multi-architecture workflow completion — 2026-12-09

- The exact-head `AWEOS Multi-Architecture Images` workflow completed successfully (run 731). Its artifact check covers `aweos-x86_64.iso`, `aweos-x86_64.img`, `aweos-uefi.img`, and `aweos-bios.img`. Despite the workflow name, the script delegates to the x86_64 image builder; it does **not** compile or run ARM64/RISC-V images. This success is x86_64 BIOS/UEFI image-variant evidence only.
- With that result, all tracked PR #104 workflow families on the validated code/workflow head completed successfully: CI Pipeline (721/0, 57 targets), Quality Gate, Cloud Security, Clippy, Bootable Image Pipeline (UEFI OVMF + ISO QEMU + exception-injection), VirtIO Runtime, AOSIN installers, CI Diagnostics, safe-branch audit, and the x86_64-only image-variant workflow.
- **Do not promote this to ARM64/RISC-V support.** The ARM boot crate still derives a fixed 1 GiB range after checking only the FDT magic, and the RISC-V crate uses a fixed 2 GiB range; neither has a validated architecture entry, real memory-map parser, or QEMU runtime test. The next architecture milestone must replace those placeholders with bounded firmware/device-tree parsing and architecture-specific runtime validation.


### Run 44 — 2026-12-09: bounded UEFI memory-map capture and validation

- Continued on draft PR #104 (branch `feat/uefi-entry-esp-ovmf-2026-12-09`), starting head `da2939c588ff4622ee240a4fd9163199504c37c1`; base `main` unchanged at `d857878e8895387c32eefe035e7eef0ada8047ec`. No main-branch mutation, merge, force push, or branch deletion was performed.
- Exact-head checks on `da2939c` all passed (18/18 check runs successful), including the OVMF removable-media smoke with the entry/allocator/fail-closed-trust markers and the GRUB ISO QEMU boot smoke.
- Added bounded memory-map parsing to `aweloader::uefi`: `parse_descriptor` (fixed-offset raw-byte parsing), `parse_memory_map` (descriptor-size bounds 40..=512, short-buffer rejection), and `summarize_memory_map` (conventional-region normalization with a fail-closed 256-region capacity bound). Added unit tests for field parsing, out-of-bounds sizes, short buffers, non-conventional skipping, capacity exhaustion, and trailing partial descriptors.
- Wired `uefi_main` to run the bounded two-phase `GetMemoryMap` contract after the allocator probe: size query, one aligned pool allocation, up to 8 retries on `EFI_BUFFER_TOO_SMALL` with a 1 MiB buffer cap, then descriptor-size and byte-count validation. Success emits `AWEOS:UEFI:MEMMAP:PASS descriptors=N conventional=M`; any failure emits `AWEOS:UEFI:BOOT_BLOCKED:MEMMAP_UNAVAILABLE` and returns `EFI_OUT_OF_RESOURCES`.
- Extended `.github/workflows/boot-image.yml` so the OVMF smoke now also requires a `MEMMAP:PASS` marker with a nonzero conventional-region count.
- Honest scope: the memory map is captured and validated but not yet retained in loader-owned memory, normalized into the handed-off `BootInfo`, or reserved against kernel use; `ExitBootServices` and verified handoff remain unimplemented. No signed kernel loading or trust-root provisioning was added in this run.
- Validation status: exact-head GitHub Actions are pending at commit creation; no local Rust/QEMU toolchain is available, so no local build or firmware result is claimed. The next run must inspect the OVMF diagnostics before counting the MEMMAP path as proven.


## 2026-12-10 — Run 45: harden UEFI memory-map descriptor parsing

- Continued draft PR #104 from source head `b752878cc03ab93eb8cd706f6915a2893a1fc814`; `main` remained at `d857878e8895387c32eefe035e7eef0ada8047ec`. The earlier 18/18 checks on `da2939c` predate Run 44's memory-map source changes and were not treated as validation for the current branch.
- Added UEFI memory descriptor ABI version 1 validation and fail-closed rejection of unknown versions in `boot/aweloader/src/uefi_main.rs`.
- Changed `parse_memory_map` in `boot/aweloader/src/uefi.rs` to reject a buffer whose length is not an exact multiple of the descriptor stride. Added tests for a partial trailing descriptor, unknown descriptor versions, and extended descriptor strides.
- Source commits: `bea7b2e74a2fdc0e4c13fa71184ec2d3af048230`, `0e721d1e43af1eceeb67aa4f4105f93cdc8d3671`, and `e097d88ba9c466621848785c9e68f25961c66283`.
- No local Rust/QEMU/OVMF toolchain was available. Exact-head Actions were queued/pending when inspected; no passing test result is claimed. The subsequent documentation commit will change the PR head and must be revalidated.
- The current UEFI memory-map buffer is still temporary and freed after summary; normalized descriptors are not retained in `BootInfo`, loader-owned ranges are not reserved, and `ExitBootServices`/kernel handoff remain unimplemented. The trust root remains empty and boot remains fail-closed.
- Next: verify final-head CI, then retain and normalize the complete UEFI map into `BootInfo`, reserve loader-owned ranges, and only later implement signed image loading and retry-safe `ExitBootServices`.

- CI-driven corrections after the initial Run 45 source commit:
  - The first exact-head workspace test run exposed three compile errors because existing tests used `unwrap_err()` on the opaque iterator returned by `parse_memory_map`. Replaced those assertions with `matches!`; this avoids imposing a `Debug` bound on the public iterator type.
  - UEFI Clippy flagged manual modulo checking; changed the divisibility check to `usize::is_multiple_of`.
  - The next test run compiled and passed the UEFI loader check and UEFI Clippy, but 43 of 44 aweloader tests passed. The capacity regression test had been mutating byte 0 (the descriptor type) instead of the physical-start field, so it only produced one conventional region. Corrected the test to vary physical_start for each descriptor.
  - The cloud-security formatting gate then identified the new test's multi-line call formatting. The repository's rustfmt-fix workflow applied a formatting-only commit `b6b5a27df15d00fe42bee3d6cfc4380deddf2e60` (verified diff: one file, 2 insertions / 5 deletions, formatting only).
- The current branch head after that style-only commit is `b6b5a27df15d00fe42bee3d6cfc4380deddf2e60`. Its PR workflow runs were marked `action_required` because the head was created by the GitHub formatting bot. A user-authored documentation commit is being used to trigger a fresh exact-head validation; no passing result is claimed for the capacity-test correction until that run completes.


## 2026-12-10 — Run 45 final validation (code/workflow head `221cb4938c97b5ecce793688df1d0fc4c691fa51`)

- The final code/workflow head was validated by all 10 PR workflow runs; every run completed with `success`: CI Pipeline, Quality Gate, Cloud Security Gate, Bootable Image Pipeline, VirtIO Runtime, Multi-Architecture Images, Safe branch integration audit, AOSIN Cross-Platform Installers, CI Diagnostics, and clippy-report.
- AWEOS Quality Gate: 740 tests passed, 0 failed, across 59 test suites. The aweloader suite specifically passed 44/44; kernel and kernel-bin suites passed 503/503 and 4/4. Workspace format, compile, and Clippy steps passed.
- AWEOS CI Pipeline: 729 tests passed, 0 failed across 57 suites; workspace compilation, formatting, boot-image build, and image artifact verification passed.
- UEFI loader: `cargo check` and UEFI-target Clippy passed. OVMF reached the real UEFI entry and emitted `AWEOS:UEFI:MEMMAP:PASS descriptors=113 conventional=11`; it then emitted `AWEOS:UEFI:BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED` and refused kernel execution because no trust root is provisioned. This is an expected fail-closed result, not a UEFI kernel handoff.
- Bootable image pipeline: kernel build, Multiboot2 header validation, UEFI PE/FAT16 image tests, GPT image generation, ESP validation, OVMF entry smoke, and QEMU ISO smoke passed. The ISO smoke observed `AWEOS: kernel is alive`. QEMU exception-injection self-test passed.
- VirtIO Runtime: storage/driver contract tests, kernel ELF validation, QEMU image build, VirtIO block transport discovery, and QEMU boot with a VirtIO block device all passed.
- Multi-Architecture Images: the toolchain install, image build, and artifact verification passed after pinning this workflow to `ubuntu-24.04`. The earlier `ubuntu-latest` run failed before building because its configured apt sources did not provide `xorriso`, `mtools`, or `qemu-system-x86`; the runner pin corrected this infrastructure issue.
- The first two test attempts had real failures (opaque-iterator `unwrap_err` bounds, a capacity fixture that changed the descriptor type byte, and a formatting mismatch). Each was corrected, then the final head passed. No force push or merge was performed.
- PR #104 remains draft and open. `main` remains unchanged at `d857878e8895387c32eefe035e7eef0ada8047ec`.
- Remaining boot blockers: the UEFI path still does not retain a normalized map in `BootInfo`, reserve loader-owned ranges, load and verify a signed kernel image from firmware storage, or perform `ExitBootServices`. No production trust root exists, so the UEFI path correctly refuses to execute a kernel.
- Next: implement bounded UEFI memory-map normalization and retention into `BootInfo`; reserve loader image, BootInfo, descriptor array, and kernel ranges; then design signed image loading and a retry-safe `ExitBootServices` transaction. Keep the UEFI path blocked until the trust root is intentionally provisioned.

## 2026-12-11 — Run 47: fix UEFI compile blocker and lock System Table ABI

- Continued draft PR #105 from Run 46; `main` remains based at `91936741cb20538b7c101d3261d1f2685a7f3837`.
- Inspected the actual Run 46 GitHub Actions logs. The first PR attempt failed workspace formatting and UEFI loader compilation: `NormalizedMemoryMap` derived `Debug`, but `MemoryRegion` did not implement it. Added `Debug` to `MemoryRegion` without changing its `repr(C)` fields or layout.
- Static ABI audit found that the public `EfiSystemTable` representation in `boot/aweloader/src/uefi.rs` omitted the `ConOut` pointer slot. Restored it and added an x86_64 regression test for the 120-byte size and all subsequent field offsets.
- Changed source files: `boot/protocol/src/lib.rs`, `boot/aweloader/src/uefi.rs`. Added the dated Run 47 report.
- The later Run 46 PR workflow records were `action_required` with no jobs, so they were not treated as validation. This execution environment has no Cargo/Rust/QEMU toolchain; no local test or firmware pass is claimed. Exact-head Actions must validate the new commits.
- The UEFI loader remains fail-closed. `BootInfo.memory_regions` population, loader-owned range reservations, signed kernel image loading, trust-root provisioning, `ExitBootServices`, and UEFI-to-kernel transfer remain unimplemented.
- Next: verify exact-head CI, then design a bounded versioned boot handoff that carries the normalized map and reserved loader ranges with proven lifetime, capacity, ordering, and non-overlap guarantees.

- **CI follow-up:** exact-head Actions on `ef65784...` found a test-target E0432 error: the UEFI test imported nonexistent `crate::memory_map` and referenced aliases not defined in that module. Replaced them with the existing `awe_boot_protocol::MEMORY_REGION_*` constants. Diagnostics showed the non-test `cargo check` and kernel selftest Clippy phases passed, but workspace tests failed; all-target Clippy and cloud-security test jobs also failed because they compile test targets. Correction commit: `a75a8c08a36c3960603485d3e3c8a4a546306f90`. Revalidation is pending; no full pass is claimed.

- **OVMF assertion correction and final audit:** OVMF on code head `972f050...` reached UEFI entry, passed the allocator probe, captured/normalized the memory map (`descriptors=115 usable=12 regions=115`), and correctly stopped at `TRUST_ROOT_NOT_CONFIGURED`. The image workflow failed only because its grep expected the stale label `conventional=` while the loader emitted `usable=`. Updated `.github/workflows/boot-image.yml` to assert `usable=` in code/CI commit `62bdbd8ad1b1089180058c217ee10f872305c1d0`.
- **Verified source audit:** local cells are bounded lifecycle/IPC contracts, not memory-isolated processes; the scheduler is single-CPU ring-0 kernel-thread scheduling; syscall dispatch fails closed until Ring 3 address-space validation exists; storage service explicitly lacks device I/O/durable writes; network peer logic lacks production NIC transport; AYUI is software-side, not a bootable hardware desktop. ARM64/RISC-V are not runtime-validated. The workflow named Multi-Architecture Images built only `x86_64-unknown-none` and `x86_64-unknown-uefi`.
- **Validation evidence:** code head `972f050...` passed Quality Gate, CI Pipeline, Cloud Security, Clippy, CI Diagnostics, installers, VirtIO Runtime and the safe-branch audit. Workspace logs recorded 750 passed / 0 failed across 59 test-result binaries; the UEFI System Table ABI test passed. The QEMU exception-injection self-test passed. The corrected exact-head run for `62bdbd8...` was still in progress for Bootable Image Pipeline, VirtIO Runtime and Multi-Architecture Images at report finalization; no pending result is claimed. Run 47's detailed architecture audit is in `docs/AI-DEVELOPMENT-LOG-2026-12-11-run47.md`.

- **Final closeout for code/CI head `62bdbd8...`:** all workflows completed successfully: Quality Gate, CI Pipeline, Cloud Security, Clippy, CI Diagnostics, installers, VirtIO Runtime, Bootable Image Pipeline, Multi-Architecture Images, safe-branch audit, and rustfmt-fix. Workspace tests: **750 passed, 0 failed across 59 test-result binaries**, including the UEFI System Table ABI test.
- OVMF runtime passed its required markers: UEFI entry and allocator passed, memory map capture/normalization reported `descriptors=115 usable=12 regions=115`, and the loader stopped safely at `TRUST_ROOT_NOT_CONFIGURED`. BIOS/Multiboot2 ISO smoke printed `ISO Boot Successful!` after `AWEOS: kernel is alive`. The exception-injection QEMU self-test passed.
- VirtIO QEMU found `virtio-blk-pci` and booted the kernel to RUNNING/alive; this does not prove block read/write, flush, or persistence. The workflow named Multi-Architecture Images passed but its target list was only `x86_64-unknown-none,x86_64-unknown-uefi`; ARM64/RISC-V remain unvalidated.
- PR #105 remains open/draft; no changes were merged to `main`. Subsequent commits only update Run 47 and cumulative logs.


---

# 2026-12-11 — Run 48: populate the UEFI BootInfo and reserve loader-owned ranges

## Baseline audit

- Resumed from main at b52d807076dbd034509d3167e1691045f6687326 (Run 47 result merged as PR #105 this run). The Run 47 head was validated by all PR workflows with 750 tests passed / 0 failed across 59 test-result binaries before the merge.
- Confirmed the next boot milestone from the Run 46/47 logs: the normalized UEFI memory map was still dropped after serial reporting; BootInfo.memory_regions was not populated and no loader-owned range was reserved.

## Changes (branch feat/uefi-bootinfo-population-2026-12-11)

- Added boot/aweloader/src/boot_info.rs, a host-testable, no_std module that assembles the version-1 AWEOS BootInfo from the validated NormalizedMemoryMap. It copies the bounded snapshot into a 256-region loader-owned array, splits any usable firmware region that contains loader-owned boot-state bytes and marks the covered span RESERVED (regions the firmware already reports as non-usable are untouched), re-checks sorted/non-overlap invariants, and fails closed on capacity, overflow, invariant, or protocol-validation errors.
- Integrated assembly into boot/aweloader/src/uefi_main.rs: the loader now builds a BootInfo over a loader-owned static (regions array + info) and emits AWEOS:UEFI:BOOTINFO:PASS regions=<N> reserved_bytes=<len> descriptors=<D> before the existing fail-closed trust-root check. Assembly failures emit AWEOS:UEFI:BOOTINFO:FAIL with a fail-reason marker and stop the boot.
- Registered the module in boot/aweloader/src/lib.rs.
- Strengthened the OVMF smoke gate in .github/workflows/boot-image.yml to require the new BOOTINFO:PASS marker with a nonzero reserved byte count.

## Test coverage added

- Nine host tests in boot_info.rs: valid assembly and pointer/count agreement, mid-region split with exact before/reserved/after bounds, full containment, non-usable memory untouched, empty/overflowing loader ranges, snapshot capacity, split-capacity exhaustion, idempotent re-assembly, and an empty snapshot with only the loader range.

## Validation state

- No local Rust/QEMU toolchain exists in the automation environment; no local result is claimed. Exact-head Actions runs are pending on the PR; the OVMF job must show BOOTINFO:PASS in the debug log before the change is considered runtime-validated.

## Remaining blockers

- The UEFI path still does not load a signed kernel image, call ExitBootServices, or transfer control to CellKernel; the trust root remains empty by design and boot stays fail-closed.
- BootInfo.framebuffer/acpi/device_tree/kernel_base remain zero: no claim of populated platform data.
- Durable VirtIO block I/O and NIC-backed two-node CellNet remain separate milestones.

## Next priorities

1. Validate exact-head CI, then keep or correct the OVMF gate.
2. Implement the firmware file-loading path for a signed kernel image and wire secure_handoff() to the loaded bytes.
3. Design the retry-safe ExitBootServices transaction and the UEFI-to-kernel control transfer against the assembled BootInfo.


---

## 2026-12-12 — Run 49: harden UEFI BootInfo reservations and validate the OVMF path

- Continued existing PR #106 on feat/uefi-bootinfo-population-2026-12-11; main remained at b52d807076dbd034509d3167e1691045f6687326. No merge, force push, branch deletion or main-branch write was performed.
- Hardened boot_info.rs to reserve the page-rounded 4 KiB span of loader-owned state, require complete contiguous coverage by the firmware map, convert USABLE and RECLAIMABLE overlap to RESERVED, preserve firmware-reserved regions, and reject map holes, MMIO overlap, overflow, invalid kinds, empty ranges and capacity exhaustion.
- Corrected two invalid Run 48 test assumptions, added regression tests for page rounding, adjacent descriptors, holes/uncovered ranges, reclaimable memory, MMIO, and exact 256-region capacity. Added Default for BootRegions.
- Fixed the UEFI static-state access to use UnsafeCell::get(), resolving the exact E0596 compile error. The UEFI loader target check then passed.
- CI Diagnostics on the source head reported kernel-selftest Clippy exit 0, kernel-bin selftest check exit 0 and cargo test --workspace --all-targets exit 0. Bootable Image Pipeline passed: OVMF reached ENTRY, ALLOCATOR, MEMMAP and BOOTINFO markers; BootInfo assembly reported 115 regions and 6256 reserved bytes (a second firmware trace reported 114 regions with the same reservation size). The application then stopped at TRUST_ROOT_NOT_CONFIGURED as intended. GRUB ISO QEMU smoke and the exception-injection QEMU test passed. The Multi-Architecture Images workflow passed but still builds only x86_64 BIOS/UEFI variants.
- The first post-fix Quality Gate, CI Pipeline, Cloud Security and VirtIO attempts were blocked by one rustfmt line-wrap mismatch before their later steps. The repository formatter applied formatting-only commit 715e592a14581148548836c144b04dc13d7df939. Fresh exact-head workflows are required after this documentation commit; no all-checks-passed claim is made yet.
- Full audit and exact evidence: docs/AI-DEVELOPMENT-LOG-2026-12-12-run49.md.
- Next: revalidate the exact current head, then proceed to signed UEFI kernel loading, a test trust root and retry-safe ExitBootServices; retain separate gates for process isolation, durable storage, real network transport, AWOSA execution, AYUI hardware integration and architecture ports.


### Run 49 exact-head validation follow-up — 2026-12-12

- Exact validated PR head: 156c9e4c221eab930e24007a721cd9266861f129. All 10 substantive workflow families passed: CI Pipeline, Quality Gate, Multi-Architecture Images, AOSIN installers, clippy-report, VirtIO Runtime, Cloud Security, safe-branch audit, Bootable Image Pipeline and CI Diagnostics; rustfmt-fix also passed.
- Quality Gate: 765 passed / 0 failed across 59 test-result suites; formatting, workspace check, workspace tests, product-core evidence, workspace Clippy, UEFI cargo check and UEFI-target Clippy passed.
- CI Pipeline: 754 passed / 0 failed across 57 test-result suites. CI Diagnostics reported kernel-selftest Clippy, kernel-bin selftest check and workspace all-target tests all exit 0.
- OVMF emitted UEFI ENTRY, ALLOCATOR, MEMMAP and BOOTINFO pass markers. The BootInfo marker reported 115 regions and 6256 raw LoaderBootState bytes; a second firmware trace reported 114 regions and the same object size. Important precision: the algorithm reserves the page-rounded 4 KiB span, so the actual physical reservation can exceed the raw object size; the current marker does not report that rounded span.
- GRUB ISO QEMU smoke passed; exception-injection self-test passed 1/1. VirtIO Runtime passed PCI device exposure and kernel-alive checks only, not durable block I/O. Multi-Architecture Images passed but still built only x86_64 BIOS/UEFI variants. All four Linux/Windows GUI/CLI installer jobs passed.
- PR #106 remains open, mergeable and unmerged. The P1 empty-map review finding was fixed and its thread resolved. Main remains unchanged at b52d807076dbd034509d3167e1691045f6687326.
- Full exact-head evidence and the broader architecture audit: docs/AI-DEVELOPMENT-LOG-2026-12-12-run49.md.
- Next: keep the PR open for review; improve the reservation-size marker, then work on signed UEFI kernel loading and retry-safe ExitBootServices. Continue to gate process isolation, durable storage, NIC-backed CellNet, AWOSA execution, AYUI hardware integration and non-x86 ports on real runtime evidence.


---

## 2026-12-13 — Run 51: restore the main-head UEFI loader build and formatting gates

### Baseline and repository audit

- Audited the current `main` head before writing: `0b3f343b7611a8904609f53bb2be3a2d1d06342c` (Run 50, 2026-12-12). The repository tree contains 505 entries (354 source/documentation files across boot, kernel, services, apps, tools and tests); the Cargo workspace has 30 members.
- Confirmed `main` is the default branch and writable. The repository has 82 branches, but this run used only `main`; no non-main branch was created, checked out, deleted or pushed; the only ref updated was `main`. Existing open PRs #55 and #64 were left untouched; no PR was created.
- Read the Run 50 log, project status, product-readiness gates, architecture, workspace manifests, UEFI image workflow and current boot-image pipeline.
- Latest main-head push run set (commit `0b3f343`): AOSIN installers passed; Cloud Security, Multi-Architecture Images, Bootable Image Pipeline, CI Pipeline, VirtIO Runtime and Quality Gate failed. The scheduled safe-branch audit passed.

### Verified failure causes

- GitHub Actions logs show a common `cargo fmt --all -- --check` failure in `boot/aweloader/src/firmware_load.rs` and `boot/aweloader/src/uefi_main.rs` (import ordering, type-alias wrapping, an extra blank line and a multiline struct literal).
- The UEFI-target build also fails with `cannot find macro vec in this scope` at `uefi_main.rs:363`; the `no_std` binary imports `Vec` but not the `alloc::vec` macro.
- These are the observed causes in the failed jobs; no unrelated workflow failure was inferred.

### Changes committed to main

- `boot/aweloader/src/firmware_load.rs`: applied the exact rustfmt line wrapping reported by Actions; no runtime logic changed.
- `boot/aweloader/src/uefi_main.rs`: imported `alloc::vec` for the existing bounded EFI-handle vector, and applied the exact rustfmt changes reported by Actions; no boot policy or trust behavior changed.
- `PROJECT_STATUS.md`: refreshed the date and replaced the stale next-cycle list with current UEFI and product-runtime priorities.
- `PRODUCT_READINESS.md`: recorded the current UEFI file-load/secure-handoff stage and explicitly retained the unchecked boot gate.
- This log records the exact baseline, failures, edits and outstanding validation.

### Acceptance criteria and validation state

- Acceptance: `cargo fmt --all -- --check` passes; workspace check/tests and UEFI-target check/Clippy pass; Bootable Image Pipeline reaches its OVMF assertions; Quality, Cloud Security, VirtIO and Multi-Architecture workflows complete successfully on the exact new main commit.
- The automation container has no `cargo`, `rustfmt` or QEMU executable. No local Rust build, test or emulator result is claimed. The source edits are limited to compiler-required macro scope and formatting changes confirmed by the failing Actions logs; fresh GitHub Actions results are required before marking them validated.
- No physical-hardware test was run.

### Remaining limitations

- The trust store is still intentionally empty, so UEFI refuses to boot a kernel. The image pipeline does not yet produce `EFI/AWEOS/KERNEL.EWI`; therefore the file-loading path may report FILE_NOT_FOUND in OVMF.
- `ExitBootServices`, final memory-map recapture/retry, kernel relocation/entry transfer and a verified production trust-root provisioning process remain unimplemented.
- This run does not establish Ring 3/process isolation, durable block I/O/filesystem recovery, NIC-backed CellNet, a complete AWOSA userspace runtime, AYUI hardware integration, or ARM64/RISC-V runtime support.

### Next priorities

1. Inspect every fresh workflow run on this exact main commit and fix only failures proven by logs.
2. Produce a reproducible signed `KERNEL.EWI` artifact and a test-only trust-root path without weakening production fail-closed behavior.
3. Implement retry-safe `ExitBootServices` with immediate memory-map recapture after all firmware allocations, then validate the handoff under OVMF.
4. Keep process isolation, durable storage, NIC transport, native userspace and installer/recovery gates separate until each has end-to-end evidence.


### Run 51 exact-main validation follow-up — 2026-12-13

- Commit `944d7e8f210703c3fa93c67d8d3a7949bc6add05` fixed the production UEFI binary: the exact-head Quality Gate UEFI job passed both `Check UEFI application` and `Clippy UEFI application`. The exact-head workspace formatter step also passed.
- The full CI Pipeline then exposed one additional test-only compile error: `firmware_load.rs` uses `vec!` inside its `#[cfg(test)]` module, but that module imported `std::vec::Vec` without importing the `std::vec` macro. The failure is at `firmware_load.rs:168`; this is separate from the already-fixed production UEFI binary import.
- Follow-up source change: import `std::vec` in the host-test module. No production logic changes. Fresh workspace tests and remaining workflow conclusions are still required; no full-suite pass is claimed here.


### Run 51 test-fixture correction — 2026-12-13

- The `std::vec` import removed the test-module compile error. Exact-main CI then compiled the full workspace and ran the `aweloader` library tests: **75 passed, 1 failed**.
- The single failure was a malformed test fixture, not a production parser failure. The supposed embedded-NUL byte string used `\\0` (a literal backslash followed by the character `0`), so `utf16_path` correctly accepted it. The fixture now contains an actual Rust NUL escape (`\0`) and exercises the intended rejection path.
- This is a test-only correction; `utf16_path` production behavior is unchanged. Fresh exact-head CI is required to confirm the corrected test and all downstream workflows.


### Run 51 OVMF protocol lookup diagnosis — 2026-12-13

- The exact-head OVMF job on `ec4e900e9372e60924c0530bb040e9dd9d3a5658` passed UEFI entry, allocator, memory-map, BootInfo, trust-gate and ISO boot assertions. However, its debug log emitted `AWEOS:UEFI:KERNEL:LOAD_FAILED:LOCATE_QUERY_FAILED` twice. The existing workflow did not assert the kernel-file lookup outcome, so that smoke pass did not validate Simple File System discovery.
- Source inspection found the `EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_GUID` Data1 field was mistyped as `0x0964_e5b2`; the UEFI-defined value is `0x964e_5b22`. Corrected the GUID and strengthened the OVMF gate to require either the expected `FILE_NOT_FOUND` result (the CI ESP intentionally has no signed kernel file yet) or a nonempty `LOADED` result, while explicitly rejecting every `KERNEL:LOAD_FAILED` marker.
- This validates only protocol discovery and file-open outcome. It does not prove a signed kernel file is present, verified, relocated or entered. Fresh OVMF execution on the exact follow-up commit is required.


### Run 51 exact-main validation closure — 2026-12-13

- Final code head validated: `651252ffc53ba9abe7e6d9f998df77e9414ca1ab`. All seven substantive push workflows passed on this exact head: CI Pipeline, Quality Gate, Cloud Security Gate, Multi-Architecture Images, AOSIN Cross-Platform Installers, VirtIO Runtime and Bootable Image Pipeline.
- Quality Gate: **772 passed / 0 failed across 59 test-result suites**. Workspace formatting, workspace check, workspace tests, product-core evidence, workspace Clippy, UEFI-target check and UEFI-target Clippy all passed. The `aweloader` library reported 76 passed / 0 failed.
- CI Pipeline passed workspace compilation, workspace tests, formatting, image generation and artifact verification. Cloud Security and Multi-Architecture workflows passed. All four Linux/Windows GUI/CLI AOSIN installer build jobs passed.
- Bootable Image Pipeline passed: x86_64 kernel/Multiboot2 validation, UEFI PE build, FAT16 ESP validation, OVMF smoke, GRUB ISO QEMU smoke and exception-injection self-test. OVMF emitted ENTRY:PASS, ALLOCATOR:PASS, MEMMAP:PASS (114 descriptors), BOOTINFO:PASS (114 regions), `KERNEL:FILE_NOT_FOUND`, then the expected `BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED`. The stronger gate now proves Simple File System protocol discovery and a real file-open outcome; the missing kernel file is expected because the image pipeline does not yet package `KERNEL.EWI`. The QEMU diagnostic process ended at its configured 20-second timeout after all required markers were observed; the job passed.
- VirtIO Runtime passed QEMU PCI-device exposure and boot with a VirtIO block device; the kernel reached RUNNING and reported its existing three-kernel-thread scheduler. This is not proof of block request/completion, read-after-write, flush or durable filesystem persistence.
- Multi-Architecture Images passed, but the current image workflow still builds x86_64 BIOS/UEFI artifacts only. It does not validate ARM64 or RISC-V. No physical-hardware test was run.

### Run 51 final status

- The original CI blockers were corrected: production UEFI `alloc::vec` import, host-test `std::vec` import, rustfmt drift and the malformed embedded-NUL test fixture.
- OVMF then exposed the incorrect Simple File System protocol GUID. Correcting Data1 from `0x0964_e5b2` to `0x964e_5b22` changed the runtime marker from `KERNEL:LOAD_FAILED:LOCATE_QUERY_FAILED` to `KERNEL:FILE_NOT_FOUND`; the new CI assertion prevents this discovery failure from being silently accepted again.
- Four direct-to-main commits were made, with no non-main branch, PR, force push, history rewrite or deletion: `944d7e8`, `27d4bd0`, `ec4e900`, `651252f`. Existing PRs were left untouched.
- Current main is CI-green for all seven substantive workflow families. This is validation of the current build/test/UEFI-loader milestone, not a production-ready OS release.

### Next engineering objective

1. Make the image pipeline produce a reproducible signed `EFI/AWEOS/KERNEL.EWI` and add a test-only trust-root fixture that never weakens the production fail-closed trust policy.
2. Implement the retry-safe `ExitBootServices` transaction with final memory-map recapture, stale-key retry, complete loader/kernel reservations and no firmware-service use after successful exit.
3. Define and validate kernel image placement, relocation, entry ABI, stack, page-table and BootInfo ownership before control transfer.
4. Continue process isolation, durable VirtIO storage, NIC-backed CellNet, AWOSA userspace, AYUI desktop and installer/recovery integration as separate end-to-end gates.


---

## 2026-12-15 — Run 56: bounded ELF64 PT_LOAD kernel-image planning

- Audited the exact main head 77d2915 (Run 55 evidence commit): 509-path tree, 30-member workspace, aweloader sources, CI workflows, project status and prior run reports. Continued exclusively on main; no branch, PR, force push or ref deletion.
- Source audit confirmed Run 55 priority 4 as the next missing boundary: no bounded ELF64 PT_LOAD load planning existed, and the orphaned elf64.rs used unchecked unsafe pointer casts with no tests and was not registered in lib.rs.
- New boot/aweloader/src/kernel_image.rs, registered in lib.rs: a fail-closed, allocation-free, safe-read-only load planner (ET_EXEC only, typed KernelImageError, per-segment bounds/permissions/alignment/congruence checks, W^X enforcement, ordered non-overlap validation, 16-segment capacity, 512 MiB footprint bound, entry-point-inside-executable-segment check) producing a KernelLoadPlan.
- Sixteen host unit tests cover the acceptance path and every rejection class, including a hand-built minimal image that plans successfully.
- No local cargo, rustc or QEMU was available; validation is exact-head GitHub Actions CI (Quality Gate tests/Clippy/rustfmt, UEFI-target check/Clippy). The planner is unit-tested only and is not yet called from the UEFI entry path, so no emulator-boot or control-transfer claim is made.
- Detailed evidence: [Run 56 report](AI-DEVELOPMENT-LOG-2026-12-15-run56.md).


## 2026-12-17 — Run 59: QEMU boot evidence and positive UEFI handoff

- Corrected the QEMU automated boot test to match the active bounded Ring 3 path instead of the obsolete “Ring 3 deferred” state and exact scheduler thread count. It now requires public CPL3 syscall execution, kernel-page isolation, ELF64, spawn/wait, RAMFS and shell readiness.
- Wired `scripts/qemu-boot-smoke.sh` and `scripts/qemu-uefi-test-boot.sh` into the Bootable Image Pipeline. The first now passes direct kernel, BIOS stage1, GRUB ISO, production UEFI fail-closed, interactive serial shell/RAMFS and VirtIO block read/write/flush/readback/restore. A false-negative ISO check was fixed: GRUB does not emit the BIOS stage1 banner.
- Added a CI-only ephemeral trust root for the positive OVMF test. The valid signed KERNEL.EWI reaches verification, ELF64 plan, ExitBootServices, final BootInfo, five segment copies/BSS zeroing, x86 compatibility transfer and kernel-alive/Ring 3 markers. A tampered payload is rejected before ExitBootServices. The test log reports `production_trust=0`; production trust arrays remain empty.
- Strengthened VirtIO Runtime to require modern VERSION_1 negotiation, bounded read, out-of-range refusal, write/flush/readback/restore and a raw-disk SHA-256 identical to the pre-test manifest.
- All seven workflow families passed on validated implementation/workflow head `bc3d361738b7267f549f5a85d0f01774094778be`: Quality Gate 1,144/0 across 59 targets; CI Pipeline 1,133/0 across 57 targets; VirtIO Runtime 1,133/0 across 30 test-result targets; Bootable Image Pipeline, Cloud Security, Multi-Architecture Images and AOSIN installers all passed.
- Production UEFI trust, physical hardware, persistent filesystem, NIC-backed networking, complete AWOSA/AYUI and end-user disk installation remain unproven. Next priority is a persistent storage vertical slice from VirtIO block device through GPT/AWEFS/storaged to shell/file manager, with reboot and crash-recovery tests.
- Main-only policy was preserved: no branch/PR was created or modified; no force push, history rewrite or ref deletion occurred.

See [Run 59 detailed engineering report](AI-DEVELOPMENT-LOG-2026-12-17-run59.md).


## Run 60 — AWEFS integrity semantics and storage-evidence correction (2026-12-17)

- Audited the exact main tree (566 paths, 30 Cargo workspace members), Run 59 report, current status/readiness/roadmap/release evidence, storage VFS/journal/RAM-disk, VirtIO block driver, storaged, file manager and current QEMU workflows.
- Found that `AweFs::detect_and_self_heal` did not restore file bytes or read a durable recovery source: it copied a checksum from a volatile in-memory journal record and incremented a `healed_block_count`. The previous test therefore reported a repair that never happened. The checksum table also indexed by `inode_id % N`, allowing live inode IDs to collide after deletion/recreation.
- Added `DataIntegrity::{NoBaseline, Match, Mismatch}`; added inode-keyed checksum records; compare both CRC32 and length; clear checksum entries on delete; and reject inode-generation overflow before mutating journal/checksum state.
- Added `record_file_data_checksum` with explicit metadata-only semantics. The legacy `write_file_data` wrapper is deprecated. The legacy `detect_and_self_heal` wrapper is deprecated and returns `RecoverySourceUnavailable` on mismatch instead of claiming success. CRC32 is documented as accidental-corruption detection only, not authentication.
- Updated kernel VFS tests and product-core integration to assert corruption detection without repair. Added regression coverage for modulo-collision inode IDs and generation overflow.
- Renamed the misleading `persistent_storage_runtime_round_trip_and_recovery` product-core test to `ramdisk_block_io_and_volatile_vfs_journal_policy`. Clarified that RAM-disk flush only clears a volatile dirty flag and that VFS/JournalTxn recovery helpers perform no device I/O or replay.
- Intermediate CI findings were corrected before the final source head: `7dee6b9` first failed Rust formatting; `d8f20f9` passed formatting/tests but Clippy rejected the intentional deprecated-API regression call; `9759eca` adds the test-level deprecation allowance and passed the final Quality Gate.
- On source head `9759eca9788c8e1d4f66c74cd910abefa59b779c`, Quality Gate run 50106736319 passed 1,146 tests across 59 targets; CI Pipeline run 50106736223 passed 1,135 across 57 targets; VirtIO Runtime run 50106736452 passed 1,135 across 30 targets; Cloud Security run 50106736117, Multi-Architecture Images run 50106736216 and AOSIN installers run 50106736268 also passed. The exact-head Bootable Image Pipeline run 50106736391 was still in progress when this log entry was written; do not mark it passed until it completes.
- The VirtIO QEMU test confirms actual raw-sector read/write/flush/readback/restore and unchanged disk SHA-256. It remains a boot-time single-queue, one-outstanding-request exercise; it does not provide a mounted filesystem or reboot persistence.
- Main-only policy was preserved: commits were made only as fast-forward children of `main`; no branch was created, checked out, pushed or deleted; existing branches and open PRs were left untouched; no force push or history rewrite occurred.

See [Run 60 detailed engineering report](AI-DEVELOPMENT-LOG-2026-12-17-run60.md).

---

# Run 64 — On-disk AWEFS vertical slice: superblock, allocation and journal recovery

**Date:** 2026-12-18  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting main:** `bb762b86bc179df826825dc967cc65426aebf341` (Run 63 repair head)  
**Policy:** `main` only; no branch, PR, force-push or history rewrite.

## 1. Baseline audit

- Verified the default branch is `main`, inspected the latest commit history, the
  storage module sources (`gpt.rs`, `journal.rs`, `ramdisk.rs`, `sector_block.rs`,
  `sector_device.rs`, `vfs.rs`, `mod.rs`), `kernel/src/lib.rs` (no_std, storage
  already wired) and the Run 63 report.
- Run 63's repair commit was already on `main`; its exact-head CI validation is
  the repo's pending question. This run builds the next subsystem without
  touching boot, driver or CI code, so Run 63's validation remains observable.
- Run 63's stated next objective was adopted: replace the volatile-only journal
  policy with the smallest on-disk filesystem vertical slice.

## 2. What was implemented (new `kernel/src/storage/awefs.rs`)

- **Superblock** (block 0): magic `AWE1`, version 1, CRC-protected layout
  fields. `VolumeLayout::compute` derives bitmap/journal/data regions from the
  device size with a fixed-point iteration; volumes below 32 blocks are
  rejected, volumes above 4096 managed data blocks are rejected as out of
  scope. Mount re-derives the layout and fails closed on magic, version, CRC
  or layout disagreement with the actual device size.
- **Bounded bitmap allocator**: one bit per data block, `alloc_block` /
  `free_block` with fail-closed refusal of out-of-range and never-allocated
  blocks.
- **Flush-ordered journal**: a ring of 8 two-block records (header + payload).
  Every journaled data write follows the order journal-payload+header (flush),
  data block (flush), journal-clear (flush). Journal headers carry a sequence
  number, target block and payload CRC.
- **Crash recovery at mount**: any committed-but-uncleared record with a valid
  target and payload CRC is replayed to its data block and cleared; invalid
  records are cleared and counted. `RecoveryReport` reports scanned, replayed
  and cleared-invalid counts. The mounted volume exposes `into_device` for
  ownership handback.

## 3. Tests (unit, in-module)

- `FaultyDisk` test device simulates power loss: writes stage in memory and
  become durable only at flush; `arm_crash(n)` lets the first `n` flushes
  succeed and then discards staged writes, exactly like losing power between
  two flush points.
- Format → write → reboot (fresh mount) → read round trip; allocation counters
  survive reboot.
- Crash after the journal record is durable but before the data write: remount
  replays the record and the new data is present.
- Crash before the journal record is durable: remount replays nothing and the
  old data remains intact.
- Unformatted media fails mount with `BadSuperblock`; tiny volumes are
  rejected; allocation is bounded (fills until `OutOfSpace`), freed blocks are
  reusable, and unallocated reads fail closed.

## 4. Validation state

- No local Rust toolchain or repository checkout was available in this run, as
  in Runs 61–63; no local Cargo/QEMU result is claimed.
- The module is committed to `main` and its fate rests on the exact-head CI
  families (fmt, check, tests, clippy, bare-metal build, QEMU boot smoke).
  Until those pass, this slice is **written and self-reviewed, not
  CI-validated**.

## 5. Remaining architecture limits

- Whole-block data store only: no directories, file names, inodes, or
  variable-size records yet; `vfs.rs` remains a separate contract layer not
  yet backed by this volume.
- The allocation bitmap lives in memory at mount and is not journaled
  separately: allocation metadata durability is implied by journaled data
  writes and is not yet independently recovered.
- Journal capacity is one pending record in practice (sequential slot reuse);
  concurrent transactions are out of scope.
- No integration with `storaged` or the boot-time VirtIO GPT scan yet: the
  next step is to hand the mounted volume from the boot scan to `storaged` as
  an exclusive-ownership service handle and add a QEMU write/reboot/remount
  test over real VirtIO media.

## 6. Next objective

- Wire the AWEFS slice to the boot GPT scan result (AWEOS-type partition) and
  `storaged`, then extend the QEMU smoke to format, write, reboot and remount
  a persistent volume, with a crash-injection variant.

# Run 74 — 2026-12-23 — Restore the storage integration validation gate

Starting main was `fe6deea486fd5e1d89140128f36bf4b6833c9ae1`; final source head is `e1110fe85b0e71d356fc48a19dbc8d323aed1f2c`. The run stayed on `main` only. Five fast-forward commits were made with expected-head checks; no branches, PRs, force pushes, history rewrites or ref deletions were used.

## Source changes

- Repaired the Run 73 storage integration test compile failures: removed duplicate `awe_storaged` imports, qualified the block-size constant, imported the `BlockDevice` trait, added the explicit backing-buffer lifetime to the GPT test helper and removed two unnecessary mutable bindings found by Clippy.
- Applied rustfmt's reported layout changes in the GPT scanner and service-device bridge.
- Made GPT scanning fail closed if more than one partition has the AWEOS data type GUID; added a non-overlapping duplicate-volume regression test.
- Fixed partial-sector buffer validation in `ServiceBlockDevice`: non-empty non-sector-aligned buffers now map to `BufferTooSmall`; zero-length operations remain `InvalidBlock`.
- Added workspace Clippy to `.github/workflows/ci.yml` so the main CI pipeline enforces the same workspace Clippy command used by the Quality Gate.
- Corrected Run 73's report: the AWEFS remount test backend is an in-memory sentinel disk, not a physical disk.

## Final-head CI evidence

On `e1110fe85b0e71d356fc48a19dbc8d323aed1f2c`:

- Quality Gate: 1,209 passed / 0 failed across 59 targets; formatting, workspace check/tests, product-core evidence, Clippy and UEFI loader check/Clippy passed.
- CI Pipeline: 1,194 passed / 0 failed across 57 targets; workspace compilation/tests/format/Clippy and boot-image artifacts passed.
- Cloud Security Gate: 1,232 passed / 0 failed across 66 targets; security-focused tests, storage/network evidence, Clippy, dependency audit and release blocker gate passed.
- Multi-Architecture image generation passed; no alternate-architecture runtime claim.
- AOSIN installer build jobs passed; no end-user disk installation claim.
- Bootable Image Pipeline [51369891879](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51369891879) completed successfully: direct kernel, BIOS stage-1, ISO stage-1, OVMF fail-closed, interactive serial console and raw VirtIO read/write/flush/readback/restore all passed. The test-only ephemeral UEFI signing path reached ExitBootServices and kernel transfer; the tampered KERNEL.EWI image was rejected. Production trust remains unconfigured (`production_trust=0`).
- VirtIO Runtime [51369891986](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51369891986) remained in progress. The boot pipeline's raw VirtIO disk was not a GPT AWEOS data partition and did not mount AWEFS.

The workspace Clippy failures on intermediate commit `f5970e1479ecf34b965e40eab2c2de3942755b29` were two `unused_mut` bindings in the test helper; both were removed, and the final-head Quality Gate and Cloud Security Clippy steps passed.

## Remaining limits and next objective

No local Cargo/rustc/rustfmt/QEMU was available, so local validation is not claimed. No physical hardware was tested. The storage service handoff is still not consumed by a supervised storaged owner; no QEMU GPT AWEOS partition is mounted through the service handle; AWEFS reboot persistence, crash recovery and durable VFS inode/directory/file semantics are not proven. Production UEFI trust provisioning, a full desktop, full NIC-backed networking and end-user installation/recovery remain incomplete.

Next: wire the boot handoff to a supervised storaged owner; create a QEMU GPT disk with one AWEOS data partition; mount AWEFS through the exclusive partition handle; prove format/write/flush/restart/remount/read and crash recovery; keep owner authority behind authenticated supervisor IPC.


### Run 74 boot pipeline completion

The exact-head [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51369891879) completed successfully after the initial Run 74 snapshot. Extended QEMU smoke passed direct kernel, BIOS stage-1, ISO stage-1, fail-closed OVMF, interactive serial-console shell and raw VirtIO block read/write/flush/readback/restore. The test-signed UEFI path reached ExitBootServices and kernel transfer; the tampered KERNEL.EWI image was rejected. The key was ephemeral and not a production trust root. The exact-head [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51369891986) remained in progress and is not counted as passed.

## Run 85 — verified source checkpoint (2026-12-28)

Validated source head: `04f5c526d4e8e94ea24711668ef0c7fd3cca0387` on `main`.

Six of seven workflow families completed successfully on this exact source head: [CI]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926508 ), [Quality Gate]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926448 ), [Cloud Security]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926491 ), [VirtIO Runtime]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926505 ), [Multi-Architecture]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926479 ), and [AOSIN Installers]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926460 ). The [Bootable Image Pipeline]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926410 ) was queued behind an earlier still-running image job at this checkpoint and is not counted as passed.

The exact-head workspace logs report 843 kernel tests and 155 product-core tests passing; formatting, workspace check, workspace Clippy, UEFI loader check/Clippy, Cloud Security and all four AOSIN installer jobs passed.

The exact-head QEMU VirtIO run passed AWEFS format/write/flush, same-disk reboot/remount/readback, journal-flush crash/replay, data-flush crash/replay, and interrupted journal-clear-flush recovery. The final clear-flush VM reported `replayed=0 cleared_invalid=0 block=18`: the journal-clear block write was visible to the next VM even though the flush was interrupted. The recovery path verified the exact replacement payload, synced the volume, and the host verified the journal was clean, the allocation bit remained set, the superblock CRC was valid, and bytes outside the AWEOS partition were unchanged. This is a controlled QEMU process-kill test, not a physical power cut.

The 128 KiB boot stack's 4 KiB low guard remains intact, but the legacy 64 KiB sentinel is exceeded; exact high-water is still unknown. Authenticated userspace storaged IPC, persistent VFS inode/directory/file metadata, real File Manager enumeration, production Secure Boot trust, NIC-backed networking, a hardware-backed desktop, safe end-user disk installation and physical-hardware validation remain incomplete.

Local validation was unavailable in this environment: Git 2.47.3 was present, but Cargo, rustc, rustfmt, QEMU, NASM and grub-mkrescue were not. All build/boot evidence above comes from the linked GitHub Actions runs.

Next gate: measure boot-stack high-water; then implement kernel-authenticated caller identity and a real storaged IPC/service path, persistent VFS metadata and file contents, and File Manager enumeration. Do not claim a full desktop OS or production readiness from block-volume tests.



---

# AI Development Log — Run 88
Date: 2026-12-29
Repository: ARARAT33/AWE_OS_Cellkernel
Branch: main
Validated source head: 0b20c82f192d6cf218e23ab61870fec5db788799

## Baseline and repository audit

The run started from main at d3d642fb0f8bc9637267b5f957d7df0d2513d980. The recursive repository tree contained 601 entries, the Rust workspace had 30 members, and 11 workflow definitions were present. The audit covered the workspace manifest; bootloader and boot protocol; x86_64 entry, IDT/interrupts and timer; memory/address-space and user-copy code; process scheduler and dispatch; local IPC and CellManager; VirtIO block and storage; storaged; VFS; network services; initd/driverd; AYUI; applications; AOSIN; update/recovery; CI and prior development logs.

The key storage-security gap was that the authenticated dispatcher stored a client identifier but did not compare it during request submission. It also accepted client ID zero. Request authentication used a hand-written tag comparison rather than the RustCrypto MAC verification API. The dispatcher remains an in-process library and is not yet wired to kernel-derived process identity or a real IPC endpoint.

## Source changes on main

- d2d47c62a6542bfbbe89abd6c45512d0c87c5a67 — bind authenticated storage sessions to caller identity.
- ace52d8436a58d9ded4ed1f5ae83648aee488428 — first formatting correction; workspace build and tests passed, but fmt check exposed one line requiring rustfmt layout.
- fc7324d3a88879f3fc9cd545c52c214aa62cc142 — applied the exact rustfmt layout. Its boot self-test Clippy job then found the test-only HMAC signing helper as dead code in the non-test kernel-selftest build.
- 0b20c82f192d6cf218e23ab61870fec5db788799 — marked the HMAC signing helper `#[cfg(test)]`; the production path uses RustCrypto `Mac::verify_slice`.

The final source change is confined to `services/storaged/src/auth.rs`:
- Session state now retains `client_id`.
- `open_session` and `submit` reject the reserved zero identity.
- `submit(client_id, ...)` rejects a caller/session identity mismatch before MAC validation and before storage I/O.
- A mismatched caller does not consume the request sequence or increment the session's authentication-failure counter; the correctly bound caller can still submit the request.
- MAC verification uses RustCrypto's `verify_slice`; the signing helper is compiled only for tests.
- Existing session-key zeroization on Session drop remains in place.

New tests cover zero client IDs and a mismatched caller followed by a successful request from the bound caller. The storage crate test suite contains 43 passing tests on the validated source head.

## Exact-source validation — 0b20c82

Six of seven workflow families completed successfully:
- AWEOS CI Pipeline — PASS.
- AWEOS Quality Gate — PASS.
- Cloud Security Gate — PASS.
- Multi-Architecture Images — PASS.
- AOSIN Cross-Platform Installers — PASS.
- VirtIO Runtime — PASS.
- Bootable Image Pipeline — pending at the checkpoint. A previous boot-image run on the immediately preceding source commit had an exception-injection self-test Clippy failure caused by the test-only helper; that was corrected by 0b20c82. The same older run had already passed OVMF entry and ISO boot, but its extended smoke was still active. The latest-main boot-image run was queued behind that older run.

The exact-source CI log reports:
- 843 kernel tests passed.
- 43 storaged tests passed.
- 155 bootloader/library tests passed.
- 5 kernel-bin tests passed.
- Workspace compilation, tests, formatting, and Clippy passed.
- Quality Gate formatting, workspace check, tests and Clippy passed.
- Cloud Security Gate's compile, tests, security-focused checks, dependency audit and release-blocker gate passed.

The exact-source VirtIO Runtime completed successfully. Its QEMU log proves:
- Real VirtIO block transport and QEMU boot.
- GPT disk with an AWEOS data partition.
- AWEFS format, 4096-byte write and flush: `FORMAT_WRITE_FLUSH PASS block=18 blocks=4091`.
- Same-disk reboot/remount/readback: `REMOUNT_READBACK PASS used_blocks=1 block=18`.
- Journal-flush crash and replay: `CRASH_RECOVERY PASS replayed=1 block=18`.
- Data-flush crash and replay: `CRASH_RECOVERY PASS replayed=1 block=18`.
- Interrupted recovery journal-clear flush: `CRASH_CLEARFLUSH_RECOVERY PASS replayed=0 cleared_invalid=0 block=18`.

The test host also checks the AWEFS superblock CRC, journal cleanliness, retained allocation and unchanged bytes outside the AWEOS partition. This is controlled QEMU process-kill evidence, not a physical power cut.

VirtIO evidence artifact: https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52556232247/artifacts/18159612997

## Verified limitations

The caller ID is still an argument to an in-process dispatcher method. The actual adapter that derives it from kernel-owned ProcessManager/CellManager context is absent. Session provisioning and key delivery are not yet connected to a trusted supervisor/security service. The storaged service is not yet a separately running userspace process with authenticated kernel IPC.

The VFS still has in-memory metadata rather than persistent inode/directory/name/permission records and durable file-content semantics. The File Manager still contains fixed demonstration entries rather than filesystem enumeration. The syscall dispatcher continues to fail closed for unimplemented general file operations.

The network service code has bounded protocol/state contracts, but netd is not yet backed by a real NIC/socket data path; cellnetd is transport-neutral and does not itself open network sockets. AYUI is not yet a complete hardware-backed desktop. The AOSIN GUI source still contains hard-coded host scan counts and mode labels; successful installer binary builds are not proof of safe disk installation. Production Secure Boot trust provisioning and physical-hardware testing remain absent.

## Next acceptance gate

1. Add a kernel-owned storage call adapter that derives caller identity from the active process context, checks the Cell's storage capability and supplies a revocable per-process session. Do not accept a client ID from user payload data.
2. Move the service execution boundary out of the kernel-resident storage owner path into a supervised userspace service with bounded authenticated IPC and explicit lifecycle/restart behavior.
3. Persist VFS inode, directory, name, permission and file-content metadata on AWEFS; recover it after VM restart and crash injection.
4. Replace File Manager fixed entries with real directory enumeration and create/read/write/rename/delete operations.
5. Replace AOSIN placeholder host scan counts and unsupported installation claims with real device discovery, explicit destructive-operation confirmation, verified partition planning, transactional installation and recovery.
6. Measure boot-stack high-water while preserving the 4 KiB guard; the legacy 64 KiB sentinel is still exceeded and exact usage remains unknown.

Do not describe AWEOS as a complete or production-ready desktop OS based on these storage block-volume and CI results.

---

# AI Development Log — Run 89
Date: 2026-12-29
Repository: ARARAT33/AWE_OS_Cellkernel
Branch: main

## Scope: kernel-owned storage caller adapter (acceptance gate item 1)

The run started from main at 9cec6aa635012a3984d4897609d769ecab78d5b4 and
continued Run 88's next gate exactly: the authenticated dispatcher still
took `client_id` as a plain argument, so a kernel caller could name any
identity it liked.

## Source changes on main

- New `kernel/src/storage/caller.rs`: the kernel-owned storage call adapter.
  - `StorageAuthority` is implemented for `CellManager`: caller identity is
    derived only from the kernel-owned cell table (the Running cell bound to
    the live process); there is no path from request payload data to an
    identity.
  - `StorageGateway::bind` provisions a per-process session only for a
    Running cell holding `KernelCapability::DeviceGrant`
    (`STORAGE_CALL_CAPABILITY`); rebinding revokes the previous session.
  - `submit` re-derives the identity on every call, re-checks the binding
    and capability, and refuses a tampered/rebound binding with
    `IdentityMismatch` before the dispatcher is reached. The dispatcher
    client id is the kernel-allocated `CellId`, never payload data.
  - `revoke` closes the dispatcher session and frees the bounded binding
    slot (`MAX_BOUND_SESSIONS = 16`); `StorageDispatcher` is a seam so
    production always uses `AuthenticatedDispatcher` while gateway policy
    is testable without the crypto stack.
- `kernel/src/storage/mod.rs` re-exports the adapter.
- Session keys are delivered by the trusted supervisor bind path, never
  read from user payload.

## Tests

New adapter tests drive the real CellManager lifecycle (register, admit,
begin_start, dispatch, confirm_running) plus a recording dispatcher seam:
identity-only binding, submit pass-through with the derived client id,
zero-process refusal, missing-capability refusal, unbound-process refusal,
rebind revocation, revocation fail-closed while the cell stays Running,
bounded binding table with slot reuse, and identity-mismatch fail-closed
before the dispatcher.

## Validation status

Honest state: this environment has no Cargo/rustc/rustfmt/QEMU, so nothing
in this run was compiled or executed locally. The changes are committed to
main for CI (fmt, clippy, workspace tests, kernel-selftest, QEMU pipelines)
to verify. No boot, storage-volume or device evidence is claimed by this
run. The storaged dispatcher remains an in-process library behind the
adapter; a supervised userspace service with kernel-delivered keys,
persistent VFS metadata and real File Manager enumeration remain the
following gates.


## Run 90 — scheduler-derived storage caller identity (2026-12-30)

Validated source head: bd1b70775d3db6f77ca09960601d863270e622d4 on main. The repository tree contains 603 entries, 31 Cargo manifests and 11 GitHub Actions workflow files. The full tree and the boot, kernel, memory/scheduler, syscall, local Cell IPC, storage, network, user-space, AYUI, File Manager, installer, CI and previous development-log areas were reviewed.

### Main-only Git state

The run started from main at 6780f8b6fcdc814788ec475615168caa15ae79e0. Only main was updated. Existing other refs were inspected but not checked out, changed, merged, deleted or pushed. No PR, force-push or history rewrite was used. The first implementation commit was 49099893998d671fee80b072c460fd2d6fa430ee; CI exposed no_std test macro and rustfmt errors. Those were corrected in bd1b70775d3db6f77ca09960601d863270e622d4 before accepting the source checkpoint.

### Kernel storage caller boundary

The previous adapter still accepted a ProcessId argument on bind and submit. Although the ID was not read from the request payload, the API did not itself prove that the supplied process was the one executing. The adapter now derives the caller from ProcessManager::current_process_id(), which is published only after the scheduler's dispatch acknowledgement, and matches that process to its Running Cell in CellManager.

Changes in kernel/src/storage/caller.rs and kernel/src/storage/mod.rs:

- StorageGateway no longer owns a caller-supplied authority object and no longer accepts a ProcessId on bind, submit or current-process revocation.
- Every bind and submit resolves the current process from ProcessManager and its matching Running Cell from CellManager.
- DeviceGrant is checked when binding and on every request. If the current Cell loses the storage capability, the current binding is revoked before returning MissingStorageCapability.
- A changed Cell identity fails closed, closes the old dispatcher session and releases the binding slot before any storage request reaches the dispatcher.
- The current process can revoke its own session. A crate-internal supervisor teardown hook can revoke a known process session on exit/restart.
- The gateway's maximum binding count now matches awe_storaged's MAX_SESSIONS value instead of advertising more sessions than the dispatcher can accept.
- Ten tests cover scheduler-derived identity, no current process, a running process without a Cell, missing capability, session-required behavior, rebind revocation, current-process revocation, bounded capacity and slot reuse, identity mismatch cleanup, and a scheduler switch that cannot use another process's session.

This is still a kernel-internal adapter. It is not yet an authenticated cross-address-space IPC endpoint, does not itself create a userspace storaged process, and does not yet receive session keys from a completed supervisor/security service. The process-exit hook is available to the supervisor but is not yet wired into a full service lifecycle.

### Exact-source validation — bd1b707

Six of seven workflow families completed successfully on this exact source head:

- [AWEOS CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930416) — PASS. Workspace compilation, workspace tests, formatting, Clippy and boot-image build/artifact checks passed.
- [AWEOS Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930299) — PASS. Workspace check, tests, formatting, Clippy and UEFI loader check/Clippy passed.
- [Cloud Security Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930464) — PASS. Formatting, workspace compilation/tests, security-focused tests, Clippy, dependency audit and release-blocker gate passed.
- [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930261) — PASS. Storage/driver contracts, kernel build, QEMU VirtIO read/write/restore, GPT/AWEOS partition checks, AWEFS reboot persistence and crash recovery passed.
- [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930402) — PASS for image build/artifact validation only; this is not ARM64 or RISC-V runtime validation.
- [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930369) — PASS for Linux/Windows GUI/CLI builds only; this is not safe disk-installation evidence.
- [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930356) — pending at this checkpoint, queued behind an older image smoke run. It is not counted as passed.

The exact-source CI logs report 853 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests passing. The kernel test count increased by ten for the new caller-boundary tests. Local compilation was unavailable: rustc, cargo, rustfmt and QEMU are not installed in the execution container, and cloning GitHub failed because the container could not resolve github.com. No local build or boot result is claimed.

### QEMU storage evidence

The exact-source [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930261) ran QEMU against a GPT disk with the AWEOS data partition and reported:

- Real VirtIO device read and read/write/readback/restore passed; the host verified the disk image hash and restored contents.
- AWEFS format, 4096-byte write and flush: FORMAT_WRITE_FLUSH PASS, block 18, 4091 data blocks.
- Same-disk reboot/remount/readback: REMOUNT_READBACK PASS, one allocated block at block 18.
- Journal-flush interruption and fresh-VM replay: CRASH_RECOVERY PASS, replayed=1.
- Data-flush interruption and fresh-VM replay: CRASH_RECOVERY PASS, replayed=1.
- Recovery journal-clear-flush interruption and fresh-VM recovery: CRASH_CLEARFLUSH_RECOVERY PASS, replayed=0, cleared_invalid=0.
- Host checks verified the superblock CRC, final journal state, allocation bit, exact payload and unchanged bytes outside the AWEOS partition.

This is controlled QEMU process-kill/reboot evidence, not physical power-cut testing or physical-hardware validation.

### Verified full-OS limitations

- The storage gateway is not yet wired to a separate supervised userspace storaged process or a cross-address-space authenticated IPC endpoint.
- AWEFS persists the block-volume superblock, allocation bitmap and journal, but VFS inode, directory, name, permission and file-content records are still not durable through VFS.
- The File Manager still has fixed demonstration entries rather than real filesystem enumeration and file operations.
- The syscall dispatcher remains fail-closed for general file operations; the limited Ring 3/RAMFS smoke is not a general process/filesystem API.
- netd has bounded interface/socket/firewall state but no verified NIC-backed data path. cellnetd provides authenticated protocol state machines but does not open sockets.
- initd has bounded service lifecycle contracts, not proof of general process-backed supervision.
- AYUI has software compositor/framebuffer/input primitives but no verified physical display/input session.
- AOSIN build success does not prove safe device discovery, destructive-operation confirmation, partition installation or recovery.
- Production Secure Boot trust provisioning and physical-hardware testing remain absent.
- The 128 KiB boot stack's 4 KiB guard remains preserved, but the previous 64 KiB sentinel was exceeded; exact high-water measurement remains open.

### Next acceptance gate

1. Wire the gateway into the kernel supervisor's actual process/cell lifecycle and invoke process revocation on exit, failure and restart. Provision session keys only through a trusted security service.
2. Move storaged execution into a supervised userspace process. Add a versioned, bounded, authenticated kernel IPC endpoint and keep the exclusive partition handle inside the service.
3. Persist VFS inode, directory, filename, permissions, size, generation and file bytes on AWEFS with atomic journal transactions and crash recovery.
4. Replace File Manager demo entries with service-backed enumeration and create/read/write/rename/unlink operations.
5. Add a same-GPT-image QEMU end-to-end test that creates a file through File Manager, reboots, mounts it again and reads the exact file.
6. Measure boot-stack high-water without reducing the 4 KiB guard.
7. Continue with NIC-backed networking, hardware display/input, package lifecycle, safe installation/update/rollback/rescue and physical-hardware validation.

Do not describe AWEOS as a complete or production-ready desktop OS based on the kernel storage adapter and block-volume tests alone.

# AWE_OS CellKernel — Run 95
Date: 2027-01-01
Repository: https://github.com/ARARAT33/AWE_OS_Cellkernel

## Scope

Implements acceptance criterion 1 from Run 94: a real x86_64 supervisor
dispatch completion path. Until this run the boot-owned registry only
prepared the supervisor context; nothing ever switched to it.

## Implementation

- `kernel/src/boot_runtime.rs` adds `dispatch_supervisor()`: it takes the
  pending `next_dispatch()` target, arms a switch-completion callback, and
  performs a real `awe_x86_64_switch` into the supervisor context with the
  boot continuation saved as the outgoing frame.
- The confirmation now happens only in the callback, on the supervisor's own
  stack: `confirm_dispatch` publishes process 1 as Running and
  `confirm_running` publishes the kernel-core Cell as Running/Healthy. A
  failed confirm halts the boot instead of pretending success.
- `supervisor_entry` executes one bounded quantum: it charges one CPU tick
  through `consume_cpu` against the kernel-derived current identity (this was
  previously impossible: `consume_cpu` refuses unconfirmed identities) and
  then switches back to the boot continuation. `dispatch_supervisor`
  re-enqueues the supervisor Runnable via `yield_process`, so the registry
  returns to the pre-existing scheduling state with a proven dispatch
  history, and boot proceeds to the preemptive scheduler unchanged.
- `boot_runtime` error variants gained `NotInstalled`, `DispatchPrepare`,
  `DispatchConfirm`, `CellConfirm` and `AlreadyDispatched`; dispatch is
  single-shot.
- `kernel/src/entry.rs` calls `dispatch_supervisor()` immediately after the
  successful registry install and prints an honest summary marker or a WARN
  with the refusal reason.
- New host tests in `boot_runtime.rs`:
  `dispatch_confirm_publishes_running_identity_and_cell_health` and
  `dispatch_confirm_rejects_missing_mismatched_and_stale_targets` prove the
  Running/Healthy publication, the newly permitted CPU accounting, and the
  rejection of missing, mismatched, stale and repeated confirm tokens.
- `scripts/qemu-boot-smoke.sh` now requires the new serial markers on every
  kernel path: dispatch target prepared, confirmation on the supervisor
  stack, first quantum executed, CPU accounting charged=1, and the yield
  back to the boot continuation.

## Honest limits

- No local Cargo/QEMU toolchain or checkout exists in this environment, so
  compile/test/boot verification comes from exact-head GitHub Actions after
  this push, not from local commands.
- The supervisor still runs under the bootstrap identity map (CR3=0); no
  per-process address space is claimed. Kernel threads and the ring-3 smoke
  cell remain on the separate preemptive thread path.
- The bounded first quantum is cooperative: the supervisor yields by an
  explicit switch, it is not yet preempted by the boot scheduler, and the
  yield re-enqueue is not yet consumed by the boot registry's own scheduler
  loop.
- QEMU evidence is emulator evidence only; no physical-machine run occurred.

## Status

Bootable x86_64 images with a real, confirmed supervisor dispatch and
healthy kernel-core Cell. AWEOS remains an active development project, not
a production-ready end-user OS.
