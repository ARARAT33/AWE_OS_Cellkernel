# Storage Runtime Next Gate

**Status:** design/acceptance contract only; not implemented.  
**Baseline source head:** `1a07b49aae5b6e7173992696aa09b6895c73ba18`.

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

## Not yet proven

- A running storaged process or service loop consuming the boot handle.
- AWEFS mounted on the real QEMU VirtIO partition.
- Files/inodes/directories or file-manager persistence.
- QEMU filesystem reboot persistence or device-backed crash recovery.
- Physical hardware compatibility or production Secure Boot provisioning.
