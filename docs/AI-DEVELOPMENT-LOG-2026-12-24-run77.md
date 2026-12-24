# Run 77 — GPT disk images with the AWEOS data partition and QEMU boot proof

**Date:** 2026-12-24
**Repository:** `ARARAT33/AWE_OS_Cellkernel`
**Starting main:** `db9aaa320273d85e6e400402818677d332c4e3b8` (Run 76 docs head; Run 76 source head `b118a154` fully CI-green, 7/7 workflow families)
**Policy:** direct `main` only; no branches, no PRs, no force-push, no history rewrite.

## 1. Audit

- Run 76 closed the storaged test/export repairs; all seven workflow families
  passed on `b118a154` (Quality 1,218/0, CI 1,201/0, Cloud Security 1,241/0,
  VirtIO Runtime 1,201/0, Bootable Image, Multi-Arch, AOSIN).
- The documented critical gap remained: no bootable image carried an AWEOS
  data partition, so the supervised boot owner was never exercised on QEMU
  media (`GPT scan error=invalid-metadata`, `supervised service skipped`).

## 2. Implementation (commit `4e31ea07`)

- `scripts/make_images.py`:
  - Frozen on-disk AWEOS data-partition type GUID constant, byte-identical to
    the kernel's `AWEOS_DATA_PARTITION_TYPE_GUID`.
  - `gpt_layout()`, `gpt_partition_entry()`, `build_gpt_metadata()`: one
    validated layout + shared CRC-valid primary/backup header and entry-array
    construction, replacing the ad-hoc single-entry code.
  - `build_gpt_fat_img` now emits the ESP (2048..57343, FAT16 contents
    unchanged) plus exactly one AWEOS data partition (57344..total-34,
    unformatted zeros — no auto-format, gate invariant 5).
  - `build_empty_gpt_disk()` + `--test-gpt-disk` CLI: standalone GPT test
    disk needing no build artifacts (protective MBR, ESP entry, one AWEOS
    data entry, backup GPT), sized via `--size-mib`.
- `tests/test_uefi_image_builder.py`: GUID parity with the kernel constant,
  exactly-one-AWEOS-entry and bounds checks on the boot image, full header /
  entry-array CRC and identity validation, standalone-disk validation and a
  tiny-disk refusal; the ESP FAT16 tests were retargeted to the new ESP span.
- `.github/workflows/virtio-runtime.yml`: new "QEMU boot with GPT AWEOS data
  disk" step generates the GPT disk, boots the kernel ISO against it and
  requires the real serial evidence chain: `GPT scan OK partitions=2`,
  `service handle published start_lba=`, `supervised service ACTIVE`; then
  asserts the disk image is byte-identical after boot and the GPT headers /
  exactly-one-AWEOS-entry structure survived (the boot block exercise is
  capacity-derived and restores the last sector it wrote). GPT evidence files
  added to the artifact upload.

## 3. Honest state

- No local Rust toolchain or Python in the run container; the Python changes
  were hand-verified against the exact upstream sources and are CI-validated.
  CI was pending at run end; no pass claimed.
- What this proves once green: the boot GPT scan and the supervised storaged
  owner run against a real QEMU disk image with the AWEOS data partition, and
  boot is net non-destructive.
- Still open: explicit test-only AWEFS format/write/flush on the partition,
  VM restart + remount + readback, crash injection at journal flush
  boundaries, a supervised dispatch loop with authenticated requests, and the
  persistent inode/dir/file layer.

## 4. Next objective

Add the test-only AWEFS format/write/flush path on the boot-owned service
device (explicitly gated, never a boot fallback), then the two-QEMU-run
reboot/remount/readback proof on the same image, and crash injection at
journal commit boundaries.
