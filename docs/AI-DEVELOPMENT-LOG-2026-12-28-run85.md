# AWE_OS_CELLKERNEL — Run 85 Engineering Report

Date: 2026-12-28  
Repository: [ARARAT33/AWE_OS_Cellkernel](https://github.com/ARARAT33/AWE_OS_Cellkernel)  
Validated source commit: `04f5c526d4e8e94ea24711668ef0c7fd3cca0387`  
Branch: `main` only

## 1. Repository audit

The current tree contains 597 entries, 30 Rust workspace members and 11 workflow definitions. The audit covered the previous Run 84 log, workspace manifests, boot entry/linker path, BIOS/UEFI loader sources, memory, scheduler, interrupts, syscalls, IPC, CellManager, VirtIO, GPT/AWEFS, storaged, network services, AWOSA/initd, AYUI, File Manager, AOSIN and CI workflows.

The verified product blocker remains the gap between the kernel-owned storage handle and a real authenticated userspace storage service, followed by persistent VFS file/directory semantics.

## 2. Failure diagnosis and correction

The Run 84 clear-flush QEMU scenario had a test-contract error. Its `CrashAtFlush` wrapper always called the underlying device's `flush()` before emitting the crash marker. Consequently, the recovery mount's journal-clear flush had already completed; the next VM correctly reported `replayed=0`, while the workflow incorrectly required `replayed=1`. This was not an AWEFS data-loss result.

The fix separates two crash boundaries:
- Journal and data-flush scenarios still stop after the selected real VirtIO flush succeeds.
- The recovery clear-flush scenario now stops before the selected flush completes, after the journal-clear block write has been submitted.

A dedicated recovery feature accepts the legitimate post-interruption states (pending valid record, already-persisted clear, or one recoverable torn header), but requires the exact committed payload, one allocated block, a successful final sync, and a clean journal after recovery. The host-side checks continue to verify partition boundaries, superblock CRC, allocation bitmap, journal headers and exact data bytes.

## 3. Changes committed directly to main

- `kernel/src/drivers/virtio_blk_real.rs`: added before/after-trigger flush behavior, a dedicated clear-flush recovery test, and feature gates for the new recovery mode.
- `kernel/Cargo.toml`: declared `qemu-storage-crash-clearflush-recovery-test`.
- `kernel-bin/Cargo.toml`: exposed the matching kernel-bin feature.
- `.github/workflows/virtio-runtime.yml`: builds a dedicated recovery ISO, boots the same crash image, and publishes the new recovery log/artifact.
- Rust formatting was corrected after exact-head CI reported the precise rustfmt diff; a subsequent compile exposed four helper cfg lists that also needed the new feature, and those were corrected.

Commit sequence on main:
- `7655d36fd3e52b1938a80feba4410ecdf2f234dc` — Run 84 formatting repair.
- `4fce30bf5bf093b2f5a8401afc8d33c811463265` — correct interrupted journal-clear flush semantics and add dedicated recovery mode.
- `94dc2b03eb134acf06d458f0a232bb116eceb6a9` — apply rustfmt.
- `04f5c526d4e8e94ea24711668ef0c7fd3cca0387` — enable all four shared recovery helpers under the new feature.

No branch was created or checked out, no PR was opened, and no force-push or history rewrite was used.

## 4. Exact-head validation

On source head `04f5c52`:

| Workflow | Result |
|---|---|
| [CI Pipeline]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926508 ) | PASS |
| [Quality Gate]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926448 ) | PASS |
| [Cloud Security Gate]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926491 ) | PASS |
| [VirtIO Runtime]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926505 ) | PASS |
| [Multi-Architecture Images]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926479 ) | PASS |
| [AOSIN Installers]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926460 ) | PASS — 4/4 jobs |
| [Bootable Image Pipeline]( https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52323926410 ) | Pending/queued; not counted as passed |

The workspace logs report 843 kernel tests and 155 product-core tests passing. Formatting, workspace check, Clippy and UEFI loader checks passed.

### QEMU AWEFS evidence

The exact-head VirtIO Runtime log records:

- `FORMAT_WRITE_FLUSH PASS block=18 blocks=4091`.
- `REMOUNT_READBACK PASS used_blocks=1 block=18`.
- Journal-flush crash followed by `CRASH_RECOVERY PASS replayed=1 block=18`.
- Data-flush crash followed by `CRASH_RECOVERY PASS replayed=1 block=18`.
- Interrupted recovery clear-flush boundary followed by `CRASH_CLEARFLUSH_RECOVERY PASS replayed=0 cleared_invalid=0 block=18`.
- Host checks: `virtio-crash-dataflush.img` and `virtio-crash-clearflush.img` both converged after recovery.

The clear-flush result is valid: the data replay flush completed before the journal-clear write; the next VM saw the cleared header even though the later flush was interrupted. Exact payload and clean-journal checks passed. This is QEMU process termination at controlled guest boundaries, not physical power-loss evidence.

## 5. Limitations

- The boot-stack low guard is intact, but `legacy64k=EXCEEDED`; exact high-water is not measured.
- The test adapter still consumes the supervised device handle directly in feature-gated kernel code. There is no authenticated userspace storaged dispatcher.
- VFS inode, directory, filename, permission and file-content persistence is not complete.
- File Manager still uses fixed/demo entries.
- Network services are not yet a complete NIC-backed stack; AYUI is not a verified hardware desktop.
- AOSIN builds do not prove safe disk installation or recovery.
- Production Secure Boot trust is not provisioned.
- No physical hardware was tested.

Local tools were unavailable except Git 2.47.3: Cargo, rustc, rustfmt, QEMU, NASM and grub-mkrescue were absent. No local build or boot result is claimed.

## 6. Next objective

1. Measure boot-stack high-water without weakening the current 128 KiB guard.
2. Establish kernel-authenticated process identity and a real, bounded, revocable storaged IPC path.
3. Persist VFS inode/directory/name/permission/file-data state through AWEFS transactions and recovery.
4. Replace File Manager's fixed entries with real filesystem enumeration and file operations.
5. Continue networking, hardware-backed AYUI, package/update/install/recovery as vertical slices.

The OS remains not production-ready. Block-volume persistence and selected QEMU crash boundaries are validated; the full end-user OS is not complete.

