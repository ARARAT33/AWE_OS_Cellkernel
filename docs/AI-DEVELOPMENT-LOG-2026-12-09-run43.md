## 2026-12-09 — Run 43: OVMF removable-media boot diagnosis

### Baseline
- Repository: `ARARAT33/AWE_OS_Cellkernel`
- Branch: `feat/uefi-entry-esp-ovmf-2026-12-09`
- Starting PR head: `2939ea649e5514c6c8eba7ac057029515889ba31`
- Base: `main` at `d857878e8895387c32eefe035e7eef0ada8047ec`
- PR #104 remains draft; no main-branch mutation, merge, force push, or branch deletion.

### Findings
- Exact-head checks already passing: workspace CI, Quality Gate, Clippy, Cloud Security, VirtIO contract, installer jobs, CI diagnostics, safe-branch audit, and QEMU exception-injection self-test.
- Boot-image job passed kernel build, UEFI application build, PE32+ validation, Python image-builder tests, GPT/FAT16 construction, ESP readback, and byte-for-byte EFI binary comparison.
- OVMF failed at the UEFI application marker assertions. The run did not show the EFI entry/allocator/fail-closed markers, so it is not UEFI execution evidence.
- Likely cause: the full GPT image was exposed as a fixed IDE disk without an NVRAM boot entry. The standard removable-media fallback path is not guaranteed for that device type.

### Change
- `.github/workflows/boot-image.yml`: attach the complete GPT image through QEMU xHCI as USB mass-storage removable media with `bootindex=1`, allowing OVMF to discover `EFI/BOOT/BOOTX64.EFI` through the removable-media fallback path.
- `docs/AI-DEVELOPMENT-LOG.md`: append this run's diagnosis, exact scope, validation status, and next steps.

### Validation
- Pending exact-head GitHub Actions after the workflow update.
- No local Cargo/QEMU/OVMF toolchain was available; no local build or firmware pass is claimed.

### Not implemented
- No UEFI Simple File System kernel loading, `secure_handoff()` call, production trust root, live memory-map handoff, `ExitBootServices`, or kernel transfer.
- No durable VirtIO storage, NIC-backed multi-node CellNet, CR3/TLB activation, Ring 3, production process isolation, or ARM64/RISC-V runtime proof.

### Next
Inspect the new exact-head OVMF diagnostics. Count a pass only if entry, allocator, and fail-closed trust-root markers are observed.


### Validation follow-up — QEMU command was not launched

- The first USB-removable-media attempt at `bd9ce97c296a9b1dee52f632348a83f8b978f0f7` failed before QEMU started. The shell trace showed that comment lines were inserted inside a backslash-continued QEMU command; the command ended at the comment and the next `-drive` line became a separate command. The uploaded artifact contained only the GPT image and extracted ESP, with no QEMU logs. This was a workflow-script defect, not an OVMF firmware/device result.
- Fixed by moving the comments before the QEMU command. The corrected workflow keeps the complete GPT USB disk, xHCI controller, and `bootindex=1` arguments in one continued command.
- Fix commit: `e19e31b0c1587f18157d555e60b6161308db617a`. Exact-head CI and the actual OVMF execution are pending; no UEFI runtime pass is claimed.
