# Run 60 — AWEFS integrity semantics and storage-evidence correction

**Date:** 2026-12-17  
**Repository:** `ARARAT33/AWE_OS_Cellkernel`  
**Source head:** `9759eca9788c8e1d4f66c74cd910abefa59b779c`  
**Branch policy:** main only

## 1. Repository audit

The audit started from main `82427f4032c0ebdb42786a19ca5301bd04f437af`, then inspected the current tree, workspace manifests, Run 59 report, status/readiness/roadmap/release evidence, storage VFS/journal/RAM-disk, VirtIO block path, storaged, file manager and CI. The exact source tree contains 566 paths and the Cargo workspace has 30 members.

All pre-existing branches and open PRs were left untouched. No branch was created, checked out, pushed or deleted, and no PR was created.

## 2. Real defect found

The old `AweFs::detect_and_self_heal` name and test claimed that corrupted file data was repaired. The implementation did not read a second copy, write the original bytes to a block device, or execute durable journal replay. It merely copied a CRC value from a volatile in-memory VFS journal record and incremented a counter. This could report a repair while the data remained corrupted.

The checksum table also used `inode_id % N` as its slot. After file deletion and inode-ID growth, two live files could map to the same slot and overwrite each other's checksum.

A product-core test was also named `persistent_storage_runtime_round_trip_and_recovery`, although it used a caller-owned RAM buffer and an in-memory VFS journal. That was a RAM block round-trip and volatile journal-policy test, not persistence or crash recovery.

## 3. Changes committed to main

- `7dee6b9f298f61620c56b6ba0f59947314faf26d` — introduced explicit integrity detection and inode-keyed checksum records.
- `d8f20f991277d55717538bcfc34b69de760b6b44` — applied Rust formatting after CI reported the exact formatting diff.
- `9759eca9788c8e1d4f66c74cd910abefa59b779c` — fixed the Clippy deprecation warning and clarified volatile storage semantics.

The source changes:
- Added `DataIntegrity::NoBaseline`, `Match` and `Mismatch`, comparing both CRC32 and byte length.
- Added inode-identity keyed checksum records instead of modulo slots.
- Cleared checksum records when a file is deleted.
- Checked inode-generation overflow before changing checksum/journal state.
- Added `record_file_data_checksum`, explicitly documented as in-memory metadata only.
- Deprecated `write_file_data` as a metadata-only compatibility wrapper.
- Deprecated `detect_and_self_heal`; it now returns `RecoverySourceUnavailable` on a mismatch and never claims a repair.
- Updated product-core tests to verify detection rather than fake healing.
- Renamed the RAM-only round-trip test to `ramdisk_block_io_and_volatile_vfs_journal_policy`.
- Clarified that `RamBlockDevice::flush`, VFS journal commits and `JournalTxn` transitions do not persist or replay media.

## 4. Exact-main CI evidence

On source head `9759eca9788c8e1d4f66c74cd910abefa59b779c`:

| Workflow | Run | Result |
|---|---:|---|
| Quality Gate | [50106736319](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736319) | Passed: 1,146 tests / 0 failures across 59 targets; format, workspace check, tests, product-core evidence, Clippy and UEFI check/Clippy |
| CI Pipeline | [50106736223](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736223) | Passed: 1,135 tests / 0 failures across 57 targets; boot image build/artifact checks |
| VirtIO Runtime | [50106736452](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736452) | Passed: 1,135 tests / 0 failures across 30 targets; QEMU guest block I/O |
| Cloud Security Gate | [50106736117](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736117) | Passed, including tests, Clippy, dependency audit surface and release blocker gate |
| Multi-Architecture Images | [50106736216](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736216) | Passed |
| AOSIN Installers | [50106736268](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736268) | Passed all four native Linux/Windows GUI/CLI jobs |
| Bootable Image Pipeline | [50106736391](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50106736391) | In progress when this report was written; not counted as passed |

The final source head passed the tests and Clippy. The earlier intermediate commits exposed formatting and deprecation-warning issues; both were corrected before this final source head.

## 5. Runtime evidence boundary

The VirtIO Runtime job logged:
- Modern VirtIO VERSION_1 negotiation and one block queue.
- A real sector read.
- A scratch-sector write.
- Device flush.
- Readback checksum match.
- Restore of the original sector and another flush/readback.
- Raw-disk SHA-256 identical to the pre-test manifest.

This is real QEMU block I/O, but the current driver remains a boot-time, one-queue, one-outstanding-request, polled path. It is not a general block service and does not mount AWEFS.

The previous main head `82427f4` had successful BIOS/ISO/QEMU and CI-only signed UEFI handoff evidence. The exact-head Run 60 Bootable Image Pipeline was still running at report time. The production UEFI trust arrays remain empty; the positive signed image uses an ephemeral CI-only trust root. No physical hardware was tested.

## 6. Remaining blockers

- No persistent AWEFS superblock, inode table, allocation map or mounted file-data path.
- No on-disk journal records or real replay/rollback after power loss.
- `storaged` remains a bounded metadata/cache manager and performs no device I/O.
- The file manager still presents fixed example entries rather than a mounted filesystem.
- The VirtIO driver has no general runtime service, queue scheduling or multi-request completion path.
- No NIC-backed end-to-end network service, complete AWOSA runtime, full AYUI desktop, production trust root or end-user disk installer.
- Physical hardware validation remains absent.

## 7. Next objective

Build the first real persistent storage vertical slice:
1. Extract a reusable bounded block-device interface from the current VirtIO boot-time path.
2. Add a safe adapter between the device's 512-byte sectors and the storage layer's 4096-byte blocks, including read-modify-write and flush ordering.
3. Connect GPT partition discovery to the actual device.
4. Implement an on-disk AWEFS superblock, versioned metadata and allocation map.
5. Add a durable journal whose commit point is tied to successful device flushes.
6. Mount the volume through storaged and expose actual directory/file operations to the shell and file manager.
7. Prove write → flush → reboot → remount → read, then add crash-injection and fsck recovery tests.

Do not mark storage complete until those tests pass.
