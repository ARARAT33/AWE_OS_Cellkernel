# AWE_OS CellKernel — Run 59 Engineering Report
Date: 2026-12-17
Validated implementation/workflow commit: `bc3d361738b7267f549f5a85d0f01774094778be`

## Summary

This run corrected a stale QEMU boot-test contract, promoted the existing full QEMU smoke scripts into CI, added a positive test-signed UEFI handoff gate, and strengthened the VirtIO runtime workflow so it proves real block I/O and post-restore disk integrity. All seven workflow families passed on the validated implementation/workflow commit.

## Main-only Git activity

All writes were made directly to `main` after checking the current head and using compare-and-swap ref updates. No branch was created or checked out; no PR was created or changed; no force push, history rewrite, ref deletion or overwrite was performed. Existing branches and open PRs (#107, #64 and #55) were left untouched.

Commits:
- [`9e944bc`](https://github.com/ARARAT33/AWE_OS_Cellkernel/commit/9e944bcbea914ffab14d5f9e74ec2310af06fce7) — updated the QEMU automated boot test to require the current bounded Ring 3 path: public ABI execution, kernel-page isolation fault, ELF64 load/exit, spawn/wait, RAMFS mount and shell readiness. The previous exact scheduler-thread-count and “Ring 3 deferred” assertions were stale.
- [`07097d1`](https://github.com/ARARAT33/AWE_OS_Cellkernel/commit/07097d1b984f6e3b8fcfb9a5d4928cd8e22715c4) — wired the extended QEMU and signed UEFI test harnesses into CI; added actual VirtIO read/write/flush/readback/restore and raw-disk hash assertions.
- [`bc3d361`](https://github.com/ARARAT33/AWE_OS_Cellkernel/commit/bc3d361738b7267f549f5a85d0f01774094778be) — corrected the ISO smoke's extra marker: GRUB/Multiboot2 does not emit the BIOS stage1 banner. The shared kernel/Ring 3 milestones remain mandatory.

## Exact CI evidence

All seven workflow families completed successfully on `bc3d361`:

| Workflow | Run | Result |
|---|---:|---|
| Quality Gate | [50102078178](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50102078178) | PASS — 1,144/0 across 59 test targets |
| CI Pipeline | [50102078137](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50102078137) | PASS — 1,133/0 across 57 test targets |
| Bootable Image Pipeline | [50102078102](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50102078102) | PASS — BIOS/ISO/UEFI/Ring 3/shell/VirtIO plus signed UEFI |
| VirtIO Runtime | [50102078029](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50102078029) | PASS — 1,133/0 across 30 test-result targets; real QEMU block I/O |
| Cloud Security Gate | [50102078063](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50102078063) | PASS |
| Multi-Architecture Images | [50102078117](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50102078117) | PASS — image/build validation only, not ARM/RISC-V runtime |
| AOSIN Cross-Platform Installers | [50102078382](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50102078382) | PASS — Linux/Windows GUI and CLI build matrix |

The test-only signing helper also passed five unit tests, including the RFC 8032 Ed25519 test vector and KERNEL.EWI layout/manifest checks.

## Runtime evidence

### Extended QEMU boot smoke

All six checks passed:
- direct x86_64 kernel boot;
- BIOS stage1 image boot;
- GRUB/Multiboot2 ISO boot;
- production UEFI fail-closed path;
- interactive serial shell with RAMFS/file-operation checks;
- VirtIO block read/write/flush/readback/restore.

The ISO test initially reported a false negative because it expected the BIOS stage1 banner from a GRUB boot. The captured ISO serial log already showed the Multiboot2 kernel entry and all required kernel/Ring 3 markers. The check now uses the shared kernel milestones rather than the BIOS-only banner, and the full script passes.

### Positive UEFI handoff under OVMF

The valid test-signed image:
- loaded a 576,200-byte KERNEL.EWI containing a 575,944-byte payload;
- passed Ed25519 verification with the ephemeral test key (key ID 2119630849; `production_trust=0`);
- passed ELF64 planning for five PT_LOAD segments, entry physical address 1,052,672 (`0x101000`);
- completed `ExitBootServices`;
- built final BootInfo with 116 memory-map regions/descriptors;
- copied 531,981 segment bytes and zeroed 864,288 BSS bytes;
- executed the x86 compatibility transfer;
- reached `AWEOS boot: x86_64 UEFI entry`, `kernel state = RUNNING`, and `kernel is alive`;
- continued into the bounded Ring 3 path, including the kernel-page isolation fault test.

The tampered image reported `KERNEL:VERIFY:REJECTED` before `ExitBootServices`; its serial log contains no kernel-entry/alive marker.

Artifacts:
- [Signed UEFI handoff evidence](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50102078102/artifacts/17139736319)
- [Bootable images and QEMU smoke logs](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50102078102/artifacts/17139876284)
- [OVMF diagnostics](https://github.com/ARARAT33/AWE_OS_Cellkernel/actions/runs/50102078102/artifacts/17138034216)

### VirtIO block I/O

The VirtIO workflow now requires:
- modern `VERSION_1` negotiation;
- bounded sector read;
- out-of-range read refusal;
- write, flush, readback, restore and final statistics;
- raw 64 MiB QEMU disk size and SHA-256 identical to the pre-test manifest after restore.

This proves the tested QEMU block request path and flush/restore behavior. It does not prove a mounted persistent filesystem, power-loss recovery or production storage reliability.

## Remaining product gaps

- Production UEFI trust arrays are empty; the positive path uses a temporary CI-only public key. No firmware Secure Boot configuration or production signing root is provisioned.
- No physical hardware has been tested.
- RAMFS remains volatile; `storaged` is not yet backed by a persistent filesystem. The VirtIO driver is still a bounded boot/runtime probe, not a general registered block-device service.
- No NIC-backed end-to-end network or multi-node CellNet runtime is proven.
- AWOSA is not yet a complete service supervisor; AYUI is not a complete hardware-backed desktop.
- AOSIN GUI/CLI artifacts build, but this is not yet an ordinary-user disk installer, live USB, first-boot, update and recovery product.
- ARM64/RISC-V image builds do not prove runtime support.
- The VirtIO driver still emits `unsafe_op_in_unsafe_fn` warnings; explicit unsafe blocks and local safety invariants should be cleaned up next.

## Next engineering objective: persistent storage vertical slice

1. Turn the current VirtIO probe into a bounded reusable block-device interface with capacity, read/write/flush and read-only semantics.
2. Connect the device to GPT discovery and the storage service.
3. Implement a persistent AWEFS volume with a validated superblock, allocation metadata, ordered journal/flush semantics and recovery.
4. Add QEMU reboot and crash-injection tests proving file contents survive restart and interrupted transactions recover safely.
5. Mount the volume through the service/runtime and expose real file operations to the shell and file manager.

Only after that should the next full-stack slice expand NIC-backed networking, AWOSA supervision, AYUI desktop, package installation, the end-user installer and recovery.
