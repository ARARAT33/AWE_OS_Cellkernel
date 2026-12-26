# Storage Runtime Next Gate

**Status:** GPT selection, AWEOS data-partition images and QEMU AWEFS block-volume reboot persistence are implemented and emulator-tested. The exact-head VirtIO Runtime gate passes VM 1 format/write/flush and VM 2 remount/readback on the same GPT disk, with allocation-bit, GPT-metadata and partition-boundary checks. Host FaultyDisk tests simulate selected flush failures; complete crash-boundary and QEMU power-loss recovery remain open. Authenticated userspace storaged dispatch and persistent VFS file semantics are not proven.
**Validated source head:** `0b14e8541fbd09fd1645d8d2cc0aeccf879eab6e` (all seven workflow families passed; exact links in the Run 80 report).
**Run 76:** the kernel now exports the existing `boot_supervised_storage()` and `take_supervised_storage_service()` boot API; storaged/product-core tests, formatting, workspace checks/tests and Clippy pass. The boot function consumes the handoff once and stores the service object in a single-shot kernel slot. There is still no userspace dispatcher or authenticated IPC.
**Current QEMU storage evidence:** the generated GPT image has an ESP and exactly one AWEOS data partition. The same image passes VM 1 AWEFS format/write/flush and VM 2 remount/readback. This is a clean VM stop/restart test, not abrupt power-loss injection.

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
- Complete host simulated crash coverage for the post-data/pre-journal-clear flush and interruption during recovery's clear flush; then QEMU VirtIO abrupt power-loss recovery.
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
