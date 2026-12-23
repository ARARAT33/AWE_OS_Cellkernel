# Run 72 — storage handoff audit and safe AWEFS integration gate

**Date:** 2026-12-22  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Starting source/main head:** `1a07b49aae5b6e7173992696aa09b6895c73ba18`  
**Policy:** direct `main` only; no branch creation/use/push, no PR, no force-push, no history rewrite, no ref deletion.

## 1. Scope and environment

This run re-audited the complete recursive repository inventory and the storage path from the boot-time VirtIO probe through GPT validation, the exclusive storaged handle, AWEFS and the current service crate. The tree contains **582 paths** (not truncated), **30 Cargo workspace members plus the root manifest**, and **11 GitHub Actions workflow definitions**.

The connected GitHub identity has repository push/admin permission. `main` is the default branch and is currently unprotected. Existing non-main refs were left untouched.

The execution container has Git but **no `rustc`, `cargo`, `rustfmt` or QEMU**. DNS/network access to the Rust distribution host is unavailable, so installing the toolchain was not possible. No local Rust formatting, compilation, tests or emulator run is claimed. To avoid committing uncompiled kernel changes, this run made a documentation/architecture checkpoint only.

## 2. Exact-main CI evidence

All seven push-triggered workflow families completed successfully on source head `1a07b49aae5b6e7173992696aa09b6895c73ba18`:

| Workflow | Run | Result and evidence |
|---|---:|---|
| AWEOS Quality Gate | [51097946960](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51097946960) | Passed; Rust workspace check/tests, formatting and Clippy jobs succeeded. |
| AWEOS CI Pipeline | [51097947042](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51097947042) | Passed; workspace build/tests, formatting and boot-image artifact checks succeeded. |
| AWEOS VirtIO Runtime | [51097947091](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51097947091) | Passed; QEMU VirtIO raw-sector read/write/flush/readback/restore succeeded and the disk-content SHA-256 matched the pre-test image. |
| AWEOS Bootable Image Pipeline | [51097947040](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51097947040) | Passed; direct kernel, BIOS stage-1, ISO, OVMF fail-closed, interactive serial shell, VirtIO block smoke, test-signed UEFI handoff and tamper rejection succeeded. |
| AWEOS Cloud Security Gate | [51097948266](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51097948266) | Passed. |
| AWEOS Multi-Architecture Images | [51097947060](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51097947060) | Image build passed; this is not ARM64/RISC-V runtime evidence. |
| AOSIN Installers | [51097947036](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/51097947036) | Linux/Windows GUI and CLI installer artifacts built; this is not a tested end-user disk installation. |

The boot logs contain these passing smoke markers: `qemu-kernel-direct`, `bios-stage1-img`, `iso-stage1`, `uefi-ovmf-fail-closed`, `serial-console-interactive` and `virtio-blk-real-read-write`. The VirtIO runtime log also reports a successful raw-disk restore with SHA-256 `3b6a07d0d404fab4e23b6d34bc6696a6a312dd92821332385e5af7c01c421351`.

**UEFI boundary:** the normal production OVMF path correctly stops at `TRUST_ROOT_NOT_CONFIGURED`. The positive signed handoff uses a CI-only ephemeral key and reports `production_trust=0`; it is not production Secure Boot provisioning. No physical hardware was tested.

## 3. Verified source findings

### 3.1 The previous capacity-boundary fix is present

`ExclusivePartitionDevice::new` now independently rejects `bounds.end_lba() > device.capacity_sectors()`. Its regression test constructs bounds valid for a larger disk and verifies refusal against a smaller backend. The Run 71 exact-head CI repair and the current-head workflows validate this change.

### 3.2 The published storage handle still has no consumer

A repository-wide code search for `take_service_storage` finds the accessor definition in `kernel/src/drivers/virtio_blk_real.rs`, but no runtime caller. `scan_boot_gpt` publishes the handle into the single-shot slot; it is not consumed by a running storaged process. `services/storaged` still contains bounded volume/mount/cache/package metadata and the exclusive device contract, not a long-running block-I/O service loop.

The owner token remains a plain identifier. It is an in-service consistency check, not authentication of a caller or a kernel-issued capability. It must not be exposed directly to untrusted user processes until a trusted supervisor/IPC boundary supplies caller identity.

### 3.3 GPT selection is not safe enough for filesystem writes

The current `GptScanSummary.first_partition` comment describes an LBA-ordered selection, but the implementation assigns `found.iter().flatten().next()`. The entries are collected in GPT partition-entry-array order; `validate_partition_set` checks duplicate unique GUIDs and overlap but does not sort the entries by LBA.

More importantly, `publish_service_storage` grants the first present validated partition, or the **whole disk when no partition is present**. There is no AWEOS data-partition type-GUID filter. This is currently a read-only GPT scan followed by handle publication, so no media is being formatted or mounted by this path. However, it is a hard safety blocker before any write path is added: an ESP or unrelated user partition must never be selected as the AWEOS filesystem target, and an empty partition table must never imply permission to format the whole disk.

### 3.4 AWEFS mount/format operations are not read-only

`AwefsVolume::format` explicitly destroys prior device contents by writing the superblock, bitmap and journal regions. `AwefsVolume::mount` invokes journal recovery; recovery can replay committed records and clear invalid/torn records, which writes and flushes the device. Therefore the future mount path must require the appropriate write and flush capabilities, and formatting must be an explicit installer/repair action—not an automatic boot-time fallback.

AWEFS currently provides a bounded on-disk block volume, allocation bitmap and journal recovery. It does not yet provide persistent inode, directory, filename or ordinary file operations. The existing VFS and file-manager presentation are not yet backed by this volume.

### 3.5 Current QEMU storage evidence stops at raw sectors

The VirtIO Runtime workflow proves the current bounded raw-sector exercise, including read, scratch write, flush, readback, restore and unchanged disk hash. It does **not** prove that the boot-published handle is consumed, AWEFS is mounted on QEMU media, or filesystem data survives a VM restart. The UEFI positive-handoff test does not attach a VirtIO block device; its log explicitly reports the storage probe skipped.

## 4. Next engineering objective and acceptance criteria

The next source-changing run should implement the following in order:

1. **Partition identity:** define and document one stable AWEOS data-partition type GUID. Make GPT discovery select only that exact type. Remove the first-partition and whole-disk writable fallback. A disk with only an ESP, an unknown partition, or no partitions must yield no writable AWEOS storage handle.
2. **GPT regression tests:** construct tables with ESP first and AWEOS data second, reverse their entry-array order, add unknown partitions, and omit the AWEOS partition. The selected AWEOS bounds must remain identical; no match must fail closed.
3. **Device bridge:** implement a bounded adapter from the storaged-owned partition handle to the kernel sector/block-device interface. Preserve relative partition addressing and map owner/capability denial to an explicit permission error rather than generic I/O.
4. **Service ownership:** consume `take_service_storage()` exactly once through a bounded, supervised storaged owner. Keep the plain owner token internal until caller authentication is backed by the kernel/supervisor boundary.
5. **Host integration test:** use a test-only sector backend with sentinel sectors before and after the selected partition. Format only the isolated test partition, allocate/write/sync, reconstruct the device handle, remount and verify exact bytes; prove the sentinels remain unchanged.
6. **QEMU persistence test:** attach a GPT image containing a separate ESP and AWEOS data partition; use the same disk image across VM restarts; verify format (only when explicitly requested), write, flush, remount and readback. Add crash injection at journal flush boundaries and verify recovery.
7. **File layer:** only after block persistence is demonstrated, add persistent inode/directory/file semantics and connect VFS, shell and file manager to real storage operations.

Acceptance is not met by compiling alone. It requires the GPT selection tests, storaged ownership tests, AWEFS remount/read test, exact-head CI, and a QEMU reboot-persistence result. Physical-hardware validation remains a separate gate.

## 5. Changes and validation in this run

- No kernel, bootloader, service or application source was changed.
- This report and the companion [Storage Runtime Next Gate](STORAGE_RUNTIME_NEXT_GATE.md) make the partition-selection and mount/format safety requirements explicit.
- The exact-main CI results above are evidence for the unchanged source head `1a07b49aae5b6e7173992696aa09b6895c73ba18`, not for any new implementation.
- No local Rust/QEMU test result is claimed.
- No branch was created, checked out, pushed or deleted; no pull request, force-push or history rewrite was performed.

## 6. Next run

Implement the AWEOS GPT partition-type selection and the handle-to-AWEFS device bridge with host integration tests. Do not write to a disk image until the explicit AWEOS data partition is identified and the test image proves that the ESP and all out-of-partition sentinel sectors remain unchanged.
