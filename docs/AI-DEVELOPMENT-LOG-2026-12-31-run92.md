# AWE_OS CellKernel — Run 92
Date: 2026-12-31
Repository: https://github.com/ARARAT33/AWE_OS_Cellkernel

## Validated source revision

- Starting `main`: `ac2521d84dc8e319a2d2af5123cc2739997a9f2e`.
- Source fix commit: `777d5bf1d459ee888258ed378741daf4e8124164`.
- Parent: `ac2521d84dc8e319a2d2af5123cc2739997a9f2e`.
- The source commit changes only `kernel/src/teardown.rs`; no other branch, PR, force-push or history rewrite was used.
- The main branch was not protected in the GitHub metadata. The update was still performed as a normal fast-forward; no force update was requested.

## Repository audit

The recursive main tree contained 606 entries, 31 Cargo manifests and 11 GitHub Actions workflow files. This run reviewed the current development log and Run 90/91 reports, workspace and build configuration, bootloader and kernel entry, process/scheduler/Cell code, storage gateway, AWEFS/VFS, storaged, initd, AYUI/File Manager, installer and CI workflows.

The most important finding is that the Run 91 process-teardown hook is a registry and tested callback path, not yet a production-wired storage revocation path:

- `install_process_teardown_hook` has no production call site; code search finds its definition and the development report only.
- `StorageGateway::new` is used only by tests. No production gateway instance was found.
- `take_supervised_storage_service()` is exposed by the VirtIO boot module but has no userspace service-loop consumer.
- `kernel-bin/src/main.rs` calls `boot_supervised_storage()`, which creates/holds a boot-owned service object; that does not establish a separately scheduled userspace storaged process.
- `kernel/src/ac_runtime.rs` explicitly describes itself as a contract harness, not a production userspace runtime. Its UserRange records are metadata, and its FIFO IPC is not authenticated cross-address-space IPC.
- The ProcessManager/CellManager path is exercised by the execution-core and cell tests, but it is not yet integrated as the boot-time process/service runtime.
- `kernel/src/storage/vfs.rs` keeps inode/name/journal tables in fixed in-memory arrays. AWEFS block-volume persistence does not yet make VFS metadata or ordinary file contents durable.
- `apps/filemanager/src/lib.rs` still supplies fixed entries and initializes `awefs_mounted` to true; this is not evidence of a real mount or service-backed directory enumeration.

These findings supersede any wording that could imply the Run 91 hook is already installed or that storaged is already a userspace service.

## CI regression and repair

Before the fix, the latest main revision had four workflow families fail at `cargo fmt --all -- --check`. The logs showed only two rustfmt differences in `kernel/src/teardown.rs` (the test helper's iterator chain and `register_process` signature). The workspace tests/build steps had run before the formatting gate.

The fix applies exactly those rustfmt line breaks. It changes no runtime behavior:

- `SEEN.iter().for_each(...)` is formatted across two lines.
- The `register_process` helper signature is formatted on one line.
- Diff: 3 insertions, 5 deletions.

## Exact-source CI — all seven workflow families passed

All results below target source commit `777d5bf1d459ee888258ed378741daf4e8124164`.

| Workflow | Run | Result |
|---|---:|---|
| AWEOS CI Pipeline | [52990027870](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027870) | PASS |
| AWEOS Quality Gate | [52990027874](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027874) | PASS |
| AWEOS Cloud Security Gate | [52990027861](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027861) | PASS |
| AWEOS VirtIO Runtime | [52990028017](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990028017) | PASS |
| Multi-Architecture Images | [52990027941](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027941) | PASS |
| AOSIN Installers | [52990027885](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027885) | PASS |
| Bootable Image Pipeline | [52990027837](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027837) | PASS |

The CI log reports 858 kernel tests, 155 product-core tests, 43 storaged tests and 5 kernel-bin tests passing. Formatting, workspace validation/Clippy, UEFI loader validation/Clippy, cloud security and cloud release contract checks passed. The four AOSIN Linux/Windows GUI/CLI installer build jobs passed; that is build evidence, not proof of safe installation to a physical disk. Multi-architecture image generation is not alternate-architecture runtime validation.

## QEMU, boot-image and storage evidence

The Bootable Image Pipeline completed successfully:

- Kernel-direct QEMU boot: PASS.
- BIOS stage-1 image boot: PASS.
- ISO stage-1 boot: PASS.
- UEFI OVMF production-loader path: PASS as a fail-closed test. The production trust root is still empty, so this path stops at `TRUST_ROOT_NOT_CONFIGURED` before ExitBootServices.
- Interactive serial console: PASS.
- Real VirtIO block read/write/readback/restore: PASS.
- Extended BIOS/ISO/UEFI/Ring 3/RAMFS/shell/VirtIO smoke: PASS.
- Test-only signed UEFI handoff: PASS. An ephemeral Ed25519 test key verified the signed KERNEL.EWI, the loader completed its plan and ExitBootServices, copied the image, transferred control and the kernel reached its alive marker.
- Tamper rejection: PASS. Flipping one byte in the signed payload produced `KERNEL:VERIFY:REJECTED`; the tampered image did not reach ExitBootServices or the kernel.

The test trust root is ephemeral and CI-only. It does not configure production Secure Boot trust or establish a production signing/provisioning process.

The exact-head VirtIO Runtime also passed:

- `FORMAT_WRITE_FLUSH PASS block=18 blocks=4091`.
- Same-image reboot/remount/readback: `REMOUNT_READBACK PASS used_blocks=1 block=18`.
- Journal-flush crash and replay: `replayed=1`.
- Data-flush crash and replay: `replayed=1`.
- Recovery-clear-flush interruption and convergence: `CRASH_CLEARFLUSH_RECOVERY PASS replayed=0 cleared_invalid=0 block=18`.

Host checks verified the expected payload, superblock CRC, allocation bit, clean journal and unchanged bytes outside the AWEOS partition. These are controlled QEMU process-kill/reboot tests, not physical power-loss or physical-hardware tests.

The Bootable Image Pipeline uploaded the `aweos-bootable-images` artifact (4,504,936 bytes) and the UEFI signed-handoff evidence artifact. Download them from the [successful Bootable Image Pipeline run](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/52990027837) under its Artifacts section.

## Readiness boundaries

Implemented/tested in this run: formatting repair; exact-main CI; x86_64 BIOS/ISO QEMU boot; UEFI OVMF entry and fail-closed production trust behavior; CI-only signed UEFI handoff/tamper rejection; QEMU VirtIO and AWEFS block persistence/crash recovery.

Not established: production Secure Boot trust provisioning, a physical USB boot, physical hardware compatibility, a safe end-user disk installation, a real userspace storaged process, authenticated cross-address-space IPC, a production-installed teardown hook, durable VFS inode/directory/file semantics, a service-backed File Manager, NIC-backed networking, or a hardware-backed graphical desktop.

The boot stack remains 128 KiB with a 4 KiB low guard. The legacy 64 KiB sentinel is exceeded; exact stack high-water is still unknown.

## Next objective and measurable acceptance

The next critical gate is to make process/service execution real before adding more storage facade code:

1. Instantiate the authoritative process and Cell managers in the non-test boot runtime, not only in harnesses/selftests.
2. Demonstrate real process dispatch and current-process identity across a scheduler switch.
3. Launch storaged as a supervised userspace Cell with an actual address space and a least-privilege DeviceGrant.
4. Consume the boot-created service handle in that service, establish bounded versioned kernel IPC, provision keys from a trusted security component, and install the teardown callback.
5. In QEMU, prove that a storage session is revoked on graceful stop, fault exit and restart, and that a replacement process cannot reuse the old session.
6. Add durable VFS inode/directory/name/permission/size/generation and file-data records on AWEFS with atomic updates and crash recovery.
7. Replace File Manager's fixed entries and hard-coded mounted state with real service-backed enumeration and create/read/write/rename/unlink.
8. Prove create → flush → reboot → remount → exact read/list/rename/unlink on the same GPT image.
9. Measure boot-stack high-water without weakening the 4 KiB guard.

Do not claim full OS readiness from successful image generation or QEMU boot alone. Physical hardware, ordinary-user installation, updates, recovery and the complete native desktop remain future gates.
