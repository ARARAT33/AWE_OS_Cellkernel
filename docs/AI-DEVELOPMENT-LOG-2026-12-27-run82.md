# AWE_OS_CELLKERNEL — Run 82 engineering report

**Date:** 2026-12-27  
**Repository:** [ARARAT33/AWE_OS_Cellkernel](https://github.com/ARARAT33/AWE_OS_Cellkernel)  
**Validated source head:** `b1be91903d3c6d241a14079d2606aed41598b0d0`

## Mission checkpoint

This run continued from the actual `main` tree, not from the previous narrative. The recursive tree contains 594 entries, the Rust workspace has 30 members plus the root manifest, and 11 GitHub Actions workflow definitions. The current architecture remains an x86_64-first kernel/OS integration project; a complete consumer desktop OS is not yet established.

## Main-only Git procedure

The remote `main` ref was inspected before each source write. All source changes were committed directly to `main`; no branch was created, checked out, merged or pushed, and no PR or force-push was used. The repository has many pre-existing branches, but this run touched only `main`. GitHub reports `main` as unprotected. A local working tree was not available in this execution environment, so local dirty-state inspection was impossible; a local tool probe found no `cargo`, `rustc`, `rustfmt` or `qemu-system-x86_64`. Validation therefore used the repository's GitHub Actions runners.

## Real blocker identified

Run 81 added three host `FaultyDisk` crash tests, but its new helper was declared `async` despite performing synchronous block-device operations. The helper returned a future where the tests expected a block number, and the new source also needed rustfmt normalization. These issues were corrected before the final source head. The larger product blocker remains the absence of a real userspace storage request dispatcher and persistent VFS file/directory semantics.

## Source and workflow changes

- `kernel/src/storage/awefs.rs`: corrected `leave_pending_record` to be synchronous and accept the backing byte array directly; the simulated reboot borrow is dropped immediately.
- `kernel/Cargo.toml` and `kernel-bin/Cargo.toml`: added CI-only `qemu-storage-crash-write-test` and `qemu-storage-crash-recovery-test` features.
- `kernel/src/drivers/virtio_blk_real.rs`: added a feature-gated block-device wrapper that counts the two journal writes, delegates the flush to the real VirtIO-backed device, emits a crash-boundary marker only after that flush succeeds, and then stops guest execution. The recovery mode mounts the same partition and requires exactly one journal replay plus exact payload verification.
- `.github/workflows/virtio-runtime.yml`: clones the clean GPT/AWEFS test image, boots the crash writer, SIGKILLs the QEMU process after the journal-flush marker, boots a fresh recovery VM against the same raw image, and checks the recovered payload, cleared journal headers, allocation bit and bytes outside the AWEOS partition.

The crash mode is explicitly test-only. It does not run during normal boot and does not format the volume.

## QEMU evidence

The exact-head [VirtIO Runtime workflow](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986511) passed. Its serial evidence includes:

- GPT scan found exactly two partitions; the supervised owner reported volume 1, mount 1, start LBA 57344 and 32728 sectors.
- VM 1: `FORMAT_WRITE_FLUSH PASS block=18 blocks=4091`.
- VM 2: `REMOUNT_READBACK PASS used_blocks=1 block=18`.
- Crash VM: `CRASH_BOUNDARY PASS stage=journal-flush` after the underlying VirtIO flush succeeded; the host then killed the QEMU process without a guest shutdown.
- Recovery VM: `CRASH_RECOVERY PASS replayed=1 block=18`.
- Host-side verification passed for exact replacement payload bytes, zeroed journal headers, retained allocation bit, valid AWEFS superblock CRC and unchanged bytes before/after the AWEOS partition.

This is emulator-tested journal replay after a controlled QEMU process kill at a real flush boundary. It is not physical power-loss testing, not proof of recovery at every later flush boundary, and not evidence of a production userspace storage daemon.

## CI status at checkpoint

On source head `b1be91903d3c6d241a14079d2606aed41598b0d0`:

| Workflow family | Result |
|---|---|
| [CI Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986510) | PASS |
| [Quality Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986490) | PASS |
| [Cloud Security Gate](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986559) | PASS |
| [VirtIO Runtime](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986511) | PASS |
| [Multi-Architecture Images](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986526) | PASS |
| [AOSIN Installers](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986618) | PASS |
| [Bootable Image Pipeline](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52129986572) | IN PROGRESS at checkpoint |

The workspace validation reports 843 kernel tests and 155 product-core tests passed, with formatting, workspace check and Clippy successful. The Bootable Image Pipeline had already passed kernel/Multiboot2 validation, UEFI application build, GPT/ESP image generation, OVMF UEFI entry and QEMU ISO boot; extended smoke and exception-injection jobs were still running when this report was written. No pass is claimed for that unfinished workflow.

## Verified product limitations

- `SupervisedStorageService` is still a boot-time owner object. Its `OwnerToken` is not kernel-authenticated caller identity, and there is no authenticated userspace IPC dispatcher consuming the handle.
- The QEMU AWEFS test path directly consumes the service's device handle inside feature-gated kernel test code; it does not exercise a userspace `storaged` process.
- The VFS does not yet persist inode, directory, filename, permission and file-content metadata end-to-end. The File Manager still uses fixed entries and a hard-coded mounted flag.
- Network daemon data structures are not a NIC-backed Ethernet/IP/TCP/UDP runtime.
- AYUI is not yet a complete hardware-backed desktop with real display/input/session integration.
- AOSIN installer binaries build, but that is not proof of a safe end-user disk installation, update or rollback.
- Production Secure Boot trust is not provisioned; the signed UEFI path uses ephemeral CI test trust.
- QEMU reports the former 64 KiB stack boundary as exceeded while the 128 KiB stack's 4 KiB low guard remains intact. Exact stack high-water measurement is still required.
- No physical hardware has been tested.

## Next objective

1. Extend QEMU crash injection to the post-data flush and recovery clear-flush boundaries, with exact old-or-committed state assertions.
2. Measure boot-stack high-water rather than relying only on the former 64 KiB sentinel.
3. Implement a trusted supervisor/IPC dispatcher that derives caller identity from kernel-owned context and consumes the supervised storage handle without re-exporting it.
4. Persist VFS inode/directory/file metadata and file bytes on AWEFS; test create/read/rename/delete across reboot.
5. Replace File Manager's fixed entries with real VFS enumeration and error handling.
6. Continue with NIC-backed network and hardware-backed AYUI vertical slices.

**Final status:** AWEFS now has QEMU-tested GPT/VirtIO reboot persistence and one QEMU journal-flush crash/replay scenario. AWEOS is still not a complete, installable, production-ready end-user OS.
