## Run 96 — storage/service gate (2027-01-02)

Validated source head: `f870c3b1709611842941ec1be0549cb2f78c34f8`. All seven exact-head workflow families pass; QEMU validates AWEFS block-volume format/write/flush, same-disk reboot/remount/readback and journal-flush, data-flush and recovery-clear-flush crash/recovery scenarios. The bootable-image workflow also confirms one real x86_64 supervisor dispatch and its one-tick cooperative quantum.

**Current boundary:** supervisor dispatch is no longer absent: process 1 is switched to once, acknowledged on its own stack, charged one CPU tick, and yielded back Runnable; the kernel-core Cell is Running/Healthy. This is not a general scheduler loop, and the re-enqueued process is not consumed by a boot ProcessManager scheduling loop. The supervisor uses bootstrap CR3=0. `take_supervised_storage_service()` still has no production consumer, `StorageGateway::new` is still test-only, and `install_process_teardown_hook` has no production call site. The HMAC dispatcher remains in-process and lacks trusted cross-address-space key/IPC integration. VFS inode/name/journal state is in-memory; File Manager still has fixed entries and a hard-coded mounted flag. Do not treat AWEFS block persistence as persistent VFS files.

Acceptance sequence:

1. Add repeatable ProcessManager scheduling with outgoing-context persistence and exact pending-token cancellation; prove at least two dispatch/yield cycles in QEMU.
2. Integrate per-process address spaces and CR3/TLB switching before running storage services; validate checked user-copy and isolation.
3. Launch storaged as a separate supervised Cell, consume the exclusive partition service handle and enforce DeviceGrant.
4. Provision session keys from trusted securityd state and connect bounded versioned authenticated IPC across address spaces.
5. Install teardown revocation and test stop/fault/restart in QEMU; no stale storage session may survive Cell rebind.
6. Persist VFS metadata and file contents on AWEFS with atomic journal transactions and crash recovery.
7. Connect File Manager to service-backed enumeration and create/read/write/rename/unlink.
8. Prove create → flush → reboot → remount → exact read/list/rename/unlink on the same GPT image.

Keep production UEFI trust, physical power-loss, physical hardware, NIC-backed networking and hardware AYUI as separate release gates. Measure boot-stack high-water without weakening the 4 KiB guard. See [Run 96 report](AI-DEVELOPMENT-LOG-2027-01-02-run96.md).

---

## Run 92 — next storage runtime gate (2026-12-31)

Validated source head: `777d5bf1d459ee888258ed378741daf4e8124164`. All seven workflow families passed. The exact-head [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990028017) validates AWEFS format/write/flush, same-image reboot/remount/readback and journal-flush, data-flush and recovery-clear-flush crash boundaries. The [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027837) validates x86_64 BIOS/ISO/OVMF QEMU paths, Ring 3/RAMFS/shell/VirtIO smoke and a CI-only ephemeral signed-UEFI handoff with tamper rejection.

**Do not mark the service boundary complete:** `StorageGateway::new` is test-only; `install_process_teardown_hook` has no production call site; `take_supervised_storage_service()` is not consumed by a userspace service loop; `AcRuntime` is a contract harness, not a production userspace runtime. The VFS uses in-memory metadata arrays and File Manager still has fixed entries/hard-coded mounted state.

Acceptance sequence:

1. Integrate ProcessManager/CellManager into the boot-time execution runtime and prove real process dispatch/current identity/address-space isolation.
2. Launch storaged as a supervised userspace Cell, consume the exclusive partition service handle and enforce DeviceGrant.
3. Add bounded versioned authenticated IPC across address spaces and trusted session-key provisioning.
4. Install the teardown hook and prove process-exit/fault/restart revocation in QEMU; no stale session may survive Cell rebind.
5. Persist VFS inode/directory/name/permission/size/generation and file-data records on AWEFS with atomic commit/recovery.
6. Connect File Manager to real service-backed enumeration and create/read/write/rename/unlink.
7. Prove File Manager create → flush → reboot → remount → exact read/list/rename/unlink on the same GPT disk.

The production UEFI trust root is still empty; the successful signed UEFI run uses only an ephemeral CI test key. Physical power-loss and physical hardware remain untested. Measure boot-stack high-water while preserving the 4 KiB guard.

See [Run 92 report](docs/AI-DEVELOPMENT-LOG-2026-12-31-run92.md).

---

## Run 90 — scheduler-derived caller identity (2026-12-30)

**Validated source head:** bd1b70775d3db6f77ca09960601d863270e622d4 on main.

The kernel storage gateway no longer accepts a ProcessId argument. It derives the caller from ProcessManager's acknowledged current process, matches that process to its Running Cell in CellManager, and checks DeviceGrant at bind and on every submit. Capability loss revokes the current binding. The gateway's bounded session count matches the authenticated dispatcher's session table. Ten new tests cover current-process identity, no current process, unbound process, capability denial, revocation, rebinding, table exhaustion/slot reuse, identity mismatch cleanup and scheduler switching.

Exact-head CI passes 853 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests. The [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930261) passes QEMU AWEFS format/write/flush, same-disk reboot/remount/readback, journal-flush replay, data-flush replay and recovery-clear-flush interruption/recovery. The [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52777930356) was queued behind an older extended smoke run and is not counted as passed.

**Remaining:** the gateway is not connected to a supervised userspace storaged process or cross-address-space authenticated IPC. Trusted key provisioning and process-exit revocation integration remain incomplete. Persistent VFS inode/directory/file semantics and File Manager enumeration remain absent. Physical hardware and production Secure Boot are unvalidated.

**Next:** integrate the gateway into the supervisor lifecycle; implement bounded versioned kernel IPC and userspace storaged; persist VFS metadata and file bytes; connect File Manager; then prove create/write/flush/reboot/remount/read/list/rename/unlink on the same GPT disk. Measure boot-stack high-water without weakening the 4 KiB guard.

---

## Run 86 — authenticated storaged dispatch boundary (2026-12-28)

`services/storaged/src/auth.rs` adds the trusted request boundary in front of
`SupervisedStorageService`: dependency-free SHA-256/HMAC-SHA256 (FIPS/RFC
vector-tested), bounded sessions with dispatcher-held keys, all-zero-key
refusal, constant-time tag comparison, strictly increasing per-session
sequence numbers (replay/reorder rejected), fail-closed session lockout after
four consecutive authentication failures, sector-aligned payloads, exact
read-buffer matching, read-only write refusal, and malformed-header refusals
that never reach the device. The supervised service's owner/capability/bounds
checks remain authoritative underneath. Thirteen unit tests cover the vectors
and every refusal path.

Limits: the dispatcher is still an in-process trusted component, not kernel
IPC; keys are provisioned by the boot path, no transport or revocation exists;
no local toolchain, so exact-head CI is the authority and no pass is claimed.

Next: wire the dispatcher to `take_supervised_storage_service()` in kernel-bin
and prove authenticated write -> flush -> reboot -> read-back in QEMU; measure
boot-stack high-water; then persistent VFS.

## Run 85 storage gate status (2026-12-28)

Validated source head: `04f5c526d4e8e94ea24711668ef0c7fd3cca0387` on `main`.

Six of seven workflow families completed successfully on this exact source head: [CI]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926508 ), [Quality Gate]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926448 ), [Cloud Security]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926491 ), [VirtIO Runtime]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926505 ), [Multi-Architecture]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926479 ), and [AOSIN Installers]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926460 ). The [Bootable Image Pipeline]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926410 ) was queued behind an earlier still-running image job at this checkpoint and is not counted as passed.

The exact-head workspace logs report 843 kernel tests and 155 product-core tests passing; formatting, workspace check, workspace Clippy, UEFI loader check/Clippy, Cloud Security and all four AOSIN installer jobs passed.

The exact-head QEMU VirtIO run passed AWEFS format/write/flush, same-disk reboot/remount/readback, journal-flush crash/replay, data-flush crash/replay, and interrupted journal-clear-flush recovery. The final clear-flush VM reported `replayed=0 cleared_invalid=0 block=18`: the journal-clear block write was visible to the next VM even though the flush was interrupted. The recovery path verified the exact replacement payload, synced the volume, and the host verified the journal was clean, the allocation bit remained set, the superblock CRC was valid, and bytes outside the AWEOS partition were unchanged. This is a controlled QEMU process-kill test, not a physical power cut.

The 128 KiB boot stack's 4 KiB low guard remains intact, but the legacy 64 KiB sentinel is exceeded; exact high-water is still unknown. Authenticated userspace storaged IPC, persistent VFS inode/directory/file metadata, real File Manager enumeration, production Secure Boot trust, NIC-backed networking, a hardware-backed desktop, safe end-user disk installation and physical-hardware validation remain incomplete.

Local validation was unavailable in this environment: Git 2.47.3 was present, but Cargo, rustc, rustfmt, QEMU, NASM and grub-mkrescue were not. All build/boot evidence above comes from the linked GitHub Actions runs.

Next gate: measure boot-stack high-water; then implement kernel-authenticated caller identity and a real storaged IPC/service path, persistent VFS metadata and file contents, and File Manager enumeration. Do not claim a full desktop OS or production readiness from block-volume tests.


**Status (Run 83):** GPT AWEOS partition selection, QEMU AWEFS block-volume reboot persistence, and one QEMU journal-flush crash/replay scenario are implemented and emulator-tested. All seven workflow families passed on main head b3139fa463ac800a4b26a593b3da159c8aeb15fb; source head b1be91903d3c6d241a14079d2606aed41598b0d0. This is not physical power-loss testing or persistent VFS file-system readiness.
**Remaining:** QEMU post-data-flush and recovery-clear-flush crash variants; measured boot-stack high-water; authenticated userspace storaged dispatch; persistent VFS inode/directory/file semantics; real File Manager enumeration; physical-device and production Secure Boot validation.

## Run 83 exact-main verification

The [VirtIO Runtime workflow](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079991) passed. Its job log confirms VM 1 FORMAT_WRITE_FLUSH PASS, VM 2 REMOUNT_READBACK PASS on the same GPT image, CRASH_BOUNDARY PASS after the real journal flush, and a fresh recovery VM with CRASH_RECOVERY PASS replayed=1. Host checks verify the superblock CRC, cleared journal headers, retained allocation, exact payload and unchanged bytes outside the AWEOS partition.

The [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52131079928) passed direct kernel, BIOS/GRUB stage1, ISO, OVMF UEFI fail-closed, serial shell, raw VirtIO, test-signed UEFI handoff and tamper rejection. The 128 KiB stack's low guard is intact, but the old 64 KiB sentinel is exceeded. Production Secure Boot trust remains unprovisioned.

The next QEMU crash cases must distinguish the second data flush from the first journal flush. For recovery-clear interruption, do not assume whether a host process kill made the clear write durable: allow either a valid pending record or a durably cleared slot, then require a subsequent recovery/mount to converge to the exact committed payload with a clean journal. Keep these results separate from host FaultyDisk unit tests and from physical power-loss claims.

The storage service remains a boot-time owner object; the test path directly consumes its handle in feature-gated kernel code. No authenticated userspace dispatcher exists. VFS inode/name/checksum metadata is volatile and file bytes are not persisted through VFS. Never expose OwnerToken as caller authentication and never auto-format on boot.

---

---

# Storage Runtime Next Gate

**Status:** GPT selection, AWEOS data-partition images, QEMU AWEFS block-volume reboot persistence, and one QEMU journal-flush crash/replay scenario are implemented and emulator-tested. The crash test stops after a successful real VirtIO flush, the host SIGKILLs QEMU, and a fresh VM replays one record from the same disk. Host checks verify exact payload, cleared journal headers, allocation state and partition-boundary preservation. This is not physical power-loss testing.
**Validated source head:** `b1be91903d3c6d241a14079d2606aed41598b0d0`. Six workflow families passed at the checkpoint; Bootable Image Pipeline remained in progress.
**Remaining:** QEMU crash variants after data flush and during recovery clear-flush; authenticated userspace storaged dispatch; persistent VFS inode/directory/file semantics; real File Manager enumeration; physical-device and production Secure Boot validation.

## Implemented in source (Runs 73–76; exact-head CI validated)

- A fixed AWEOS data-partition type GUID is defined in GPT on-disk byte order.
- GPT scan selects by exact type GUID, independent of partition-entry order.
- Unpartitioned, ESP-only and unknown-type-only disks produce no AWEOS handle; whole-disk fallback is removed.
- The exclusive storaged partition handle is adapted to the kernel sector-device interface with partition-relative addressing and explicit permission errors.
- A host integration test formats and remounts AWEFS over an in-memory sentinel disk and checks the surrounding sectors. This is not QEMU or physical-device persistence evidence.
- Run 74 additionally rejects more than one matching AWEOS data partition instead of silently selecting the first.

## Safety invariants

1. The boot path may scan GPT read-only, but it must not infer an AWEOS data volume from “first partition”.
2. AWEOS storage is selected only by one documented, stable project-specific GPT type GUID. Do not reuse the EFI System Partition GUID or infer the target from partition order, label text or size.
3. No matching AWEOS partition means **no writable storage handle**. Never fall back to the whole disk.
4. The selected partition bounds are validated against the actual backend capacity and remain relative at every storaged API boundary.
5. `AwefsVolume::format` is destructive and may run only through an explicit installer/repair operation after target identity and user authorization are confirmed. It is never an automatic boot fallback.
6. `AwefsVolume::mount` may replay or clear journal records and therefore may write/flush. The runtime mount path requires a writable device and negotiated flush support; otherwise it must fail closed or use a separately designed, genuinely read-only mount mode.
7. The current `OwnerToken` is not caller authentication. Keep it inside the trusted owner until kernel/supervisor IPC provides an authenticated caller identity and revocable capability.
8. No file-manager, package or update operation may claim persistence until the block volume, persistent file metadata and actual file bytes are connected end-to-end.

## Implementation sequence

### A. GPT target selection

- Freeze one custom AWEOS data-partition type GUID in the architecture and image/installer documentation.
- Extend GPT scan results to return the matching partition, not an arbitrary first entry.
- Correct the current “LBA-ordered” comment or explicitly sort before using any LBA-order semantics.
- Reject duplicate AWEOS data partitions unless a deterministic multi-volume policy is implemented.
- Preserve the ESP and every unknown partition byte-for-byte.
- Add tests for reordered GPT entry arrays, ESP-only media, unknown partitions, no partition table, duplicate AWEOS type entries, overlaps and backend-capacity mismatch.

### B. Storaged device bridge and ownership

- Bridge `ExclusivePartitionDevice<S: SectorIo>` to the kernel's 512-byte `SectorDevice` and 4096-byte `BlockDevice` interfaces.
- Keep partition-relative sector numbering; the wrapper must never expose absolute disk LBAs to ordinary callers.
- Map `NotOwner` and `NotPermitted` to a typed permission-denied error. Preserve read-only, unsupported flush, bounds, buffer and I/O errors distinctly.
- Consume the boot-published handle exactly once. Refuse duplicate publication/consumption and report absence as an explicit no-device state.
- Do not call the service “running” until a real supervised runtime loop or process consumes requests.

### C. AWEFS block-volume integration

- Require a matching AWEOS partition and WRITE+FLUSH capabilities before a recovery-capable mount.
- Never auto-format on boot. Formatting is a separate explicit action and must not run against an ESP or unknown partition.
- Test format → allocate → write → sync → reconstruct backend → mount → exact readback.
- Preserve sentinel bytes in sectors immediately before and after the AWEOS partition.
- Inject power loss at each journal commit/clear flush boundary; remount must either return the old committed state or replay the complete committed record, never report a partial write as successful.

### D. QEMU and product validation

- Build a GPT test image with an ESP and a dedicated AWEOS data partition.
- Attach the same raw disk image to the booted QEMU guest; do not substitute an in-memory RAM disk for the persistence test.
- Perform an explicit test format, write a deterministic payload, flush, stop the VM, start a new VM with the same disk image, remount and verify the payload.
- Add a crash-injection variant and verify the raw disk image outside the target partition is unchanged.
- Keep separate evidence labels: compiled, unit-tested, QEMU raw-device-tested, QEMU filesystem-remount-tested, physical-hardware-tested and production-ready.

## Run 77: AWEOS data partition in real disk images

- `scripts/make_images.py` now builds every GPT disk image with the existing
  EFI System Partition (2048..57343) plus exactly one AWEOS data partition
  (57344..total-34) typed with the frozen on-disk GUID
  `e0 05 a1 5e 00 00 a1 4e b7 d3 9c 2f 5e 3b 1d 0a`, byte-identical to
  `kernel::storage::AWEOS_DATA_PARTITION_TYPE_GUID`; primary/backup headers
  and the 16 KiB entry array share one CRC-valid implementation.
- New `build_empty_gpt_disk()` / `--test-gpt-disk` CLI generates a
  standalone GPT test disk (ESP entry + one AWEOS data entry) without any
  kernel or loader artifacts; the AWEOS partition region stays zero, so the
  image never auto-formats storage (invariant 5).
- `tests/test_uefi_image_builder.py` pins GUID parity with the kernel
  constant, exactly-one-AWEOS-entry, bounds, both header CRCs, entry-array
  identity and the tiny-disk refusal.
- The VirtIO Runtime workflow boots the kernel ISO against the generated
  GPT disk and requires `GPT scan OK partitions=2`, the published service
  handle and the supervised service ACTIVE serial lines, then proves the
  disk is byte-identical after boot and the GPT metadata survived (the
  boot-time block exercise writes and restores only the last sector).

## Not yet proven

- A supervised userspace storaged dispatch loop with authenticated IPC consuming `take_supervised_storage_service()`; the QEMU test constructs the owner but then consumes its device handle directly in feature-gated kernel test code.
- QEMU coverage for the post-data flush and recovery clear-flush boundaries. The journal-record flush boundary now passes on a real QEMU VirtIO-backed image; host FaultyDisk tests cover selected later boundaries.
- Persistent VFS inode/directory/file operations and real File Manager enumeration.
- Physical hardware compatibility or production Secure Boot provisioning.

## Run 74 exact-head evidence

On `e1110fe85b0e71d356fc48a19dbc8d323aed1f2c`, Quality Gate, CI Pipeline and Cloud Security Gate passed with 1,209/0 across 59 targets, 1,194/0 across 57 targets and 1,232/0 across 66 targets respectively. Workspace Clippy is now included in the main CI pipeline and passed. OVMF UEFI entry smoke, QEMU ISO boot and exception-injection self-test passed. The extended boot smoke and VirtIO Runtime were still running when the checkpoint was written; they are not counted as passes here. See the Run 74 report for exact run links.



### Bootable Image Pipeline result — Run 74

The exact-head Bootable Image Pipeline passed OVMF UEFI entry smoke, QEMU ISO boot, direct-kernel/BIOS/ISO smoke, the interactive serial-console shell, exception injection, and raw VirtIO block read/write/flush/readback/restore. The test-only signed UEFI handoff reached ExitBootServices and kernel transfer; tampered KERNEL.EWI was rejected. The test key is ephemeral and not a production trust root. The raw VirtIO smoke disk is not the GPT AWEOS data partition, and the separate exact-head VirtIO Runtime run remains pending.

## Run 76 exact-head evidence

On source head `b118a1540457095b6e784a85205ba68a2757d877`, all seven workflow families passed: Quality Gate 1,218/0 across 59 targets; CI Pipeline 1,201/0 across 57; Cloud Security 1,241/0 across 66; VirtIO Runtime 1,201/0 across 30; Bootable Image Pipeline; Multi-Architecture Images; and AOSIN Installers. Exact links: [Quality](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846432), [CI](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846403), [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846446), [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846480), [Bootable Image](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846345), [Multi-Architecture](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846416), [AOSIN](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51614846528).

The raw unpartitioned smoke disk intentionally still reports `GPT scan error=invalid-metadata` / `supervised service skipped`; the new separate GPT-disk boot step is the positive case. The VirtIO QEMU log explicitly confirms the missing data-partition boundary: `GPT scan error=invalid-metadata` and `supervised service skipped: no service handle`. The host AWEFS sentinel-disk remount tests pass, but this is not QEMU reboot persistence. The signed UEFI test is ephemeral CI-only (`production_trust=0`); no physical hardware was tested.

## Run 78 — boot-stack/DMA isolation correction (2026-12-25)

The Run 77 [VirtIO Runtime workflow](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51812122810) passed VM 1 format/write/flush but failed VM 2 mount with `bitmap-corrupt`. The uploaded disk was inspected: the superblock CRC and persisted payload were valid, while invalid bitmap words contained the live VirtIO descriptor records and DMA addresses. The test kernel ELF places the 4 KiB DMA page at `0x187000` and the 64 KiB boot stack at `0x18b000`, making stack-scratch/DMA overlap the leading diagnosis.

Run 78 increases the boot stack to 128 KiB, reserves a 4 KiB low-end canary and a second sentinel at the former 64 KiB boundary, marks the QEMU format/remount entrypoints `#[inline(never)]`, and requires post-storage canary evidence in the raw/GPT/format/remount QEMU workflow paths. The legacy-boundary result is emitted as `legacy64k=WITHIN` or `legacy64k=EXCEEDED`; the workflow records either result while requiring the enlarged stack's low guard to remain intact.

**Acceptance gate (pending exact-head CI):** `cargo fmt --all -- --check`; `cargo test --workspace --all-targets`; intact low guard on all QEMU paths; VM 1 `FORMAT_WRITE_FLUSH PASS`; VM 2 `REMOUNT_READBACK PASS`; exact 4096-byte payload; allocation bitmap bit retained; unchanged bytes outside the AWEOS partition; valid primary and backup GPT metadata. No local Rust/QEMU run or physical-hardware test is claimed.

If green, next add journal-flush crash injection; if not, use the new canary and QEMU logs to localize the remaining stack or persistence failure.


## Run 80 — QEMU AWEFS reboot persistence passed (2026-12-26)

The exact-main [VirtIO Runtime run #51842804518](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51842804518) passes the two-VM storage gate. VM 1 prints `FORMAT_WRITE_FLUSH PASS block=18 blocks=4091`; VM 2 prints `REMOUNT_READBACK PASS used_blocks=1 block=18`. The same GPT disk is reused. The workflow checks the 4096-byte expected payload, allocation bitmap bit, primary/backup GPT metadata and unchanged bytes before/after the AWEOS partition.

The kernel boot marker reports `legacy64k=EXCEEDED` with the 128 KiB low guard intact: the storage call path crosses the old 64 KiB threshold, so the stack must not be reduced; exact high-water remains to be measured.

The test adapter consumes the `SupervisedStorageService` device handle through `take_device()` and invokes AWEFS directly. It does not prove a persistent userspace storaged dispatcher, authenticated IPC, VFS file/directory semantics or crash recovery. The next gate is journal-boundary crash injection, followed by the trusted service dispatcher and persistent VFS integration.


## Run 80 exact-head validation (2026-12-26)

All seven workflow families passed on `0b14e8541fbd09fd1645d8d2cc0aeccf879eab6e`: [CI](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566904), [Quality](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566844), [Cloud Security](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566819), [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566833), [Bootable Image](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566810), [Multi-Architecture](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566907), and [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51968566940).

The QEMU VirtIO run prints `FORMAT_WRITE_FLUSH PASS` in VM 1 and `REMOUNT_READBACK PASS` in VM 2. The bootable-image run also completes extended BIOS/ISO/UEFI/Ring 3/RAMFS/shell/VirtIO smoke and the ephemeral test-trust signed UEFI handoff/tamper-rejection test. Production UEFI trust remains empty/fail-closed. Host FaultyDisk tests already simulate selected crash points; they are not physical power-loss evidence.


## Run 82 — QEMU journal-flush crash/replay (2026-12-27)

The exact-head [VirtIO Runtime workflow](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986511) passes the following sequence on a GPT disk containing an ESP and one AWEOS data partition:

1. VM 1 explicitly formats AWEFS, allocates block 18, writes 4096 bytes and flushes.
2. VM 2 remounts the same disk and reads the exact payload.
3. A separate crash VM begins a replacement write. The feature-gated wrapper delegates the journal payload/header writes and the first flush to the real VirtIO block device. Only after that flush succeeds does it emit `CRASH_BOUNDARY PASS stage=journal-flush` and stop guest execution.
4. The host sends SIGKILL to the QEMU process. No guest shutdown or filesystem unmount runs.
5. A fresh recovery VM mounts the same disk, reports `CRASH_RECOVERY PASS replayed=1 block=18`, and reads the replacement payload.
6. Host checks pass for exact payload bytes, cleared journal headers, retained allocation bit, AWEFS superblock CRC and unchanged bytes outside the AWEOS partition.

This is a controlled QEMU process-kill test at one durable journal boundary, not a physical power cut and not coverage of every flush boundary. The test path directly consumes the supervised device handle in kernel test code; authenticated userspace storaged IPC remains unimplemented.

The source head also passes the workspace tests (843 kernel and 155 product-core tests), formatting, workspace check and Clippy. CI, Quality, Cloud Security, Multi-Architecture and AOSIN Installers passed; the Bootable Image Pipeline was still running when this checkpoint was recorded. See [Run 82 report](docs/AI-DEVELOPMENT-LOG-2026-12-27-run82.md).


## Run 88 update — 2026-12-29

Exact source head `0b20c82` passed the VirtIO Runtime workflow. QEMU verified GPT AWEOS partition discovery, AWEFS format/write/flush, same-disk reboot/remount/readback, journal-flush crash/replay, data-flush crash/replay, and interruption before the recovery journal-clear flush completed. Final clear-flush recovery reported `replayed=0 cleared_invalid=0 block=18`; host-side partition-boundary, allocation, superblock and journal checks passed.

The storaged dispatcher now binds sessions to a non-zero client ID and rejects a mismatched ID before I/O. This ID is still passed to the in-process API; no kernel-derived caller adapter, authenticated IPC endpoint or separately supervised userspace storaged process exists yet.

Next acceptance gate: derive caller identity from the active kernel process/cell context; check and revoke storage capability; provision keys through a trusted supervisor; dispatch bounded requests to a userspace storaged process; persist VFS inode/directory/file metadata; and verify File Manager file operations across reboot and crash recovery. QEMU evidence is not physical power-loss or physical-hardware validation.
