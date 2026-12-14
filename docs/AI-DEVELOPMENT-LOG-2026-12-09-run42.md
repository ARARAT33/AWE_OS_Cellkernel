## 2026-12-09 — Run 42: validate UEFI firmware tables and strengthen ESP/GPT evidence

### Baseline and continuation

- Continued from Run 41 on the existing draft PR #104, branch `feat/uefi-entry-esp-ovmf-2026-12-09`. The PR remains open and unmerged; no main-branch write, force push, branch deletion, or merge was performed.
- Rechecked the workspace and the exact PR head before editing. The initial head was `7716029cdcddadbf1d25069a7627e55b3c82a3d1`; its exception-injection QEMU job passed. The boot-image workflow was still running during this run, so no complete result was inferred from that partial state.
- The latest source changes are isolated on the PR branch. The current head after this run's source/workflow commits is `87ad8bdc4a6b40b876a777faf934788674fa1935`.

### Engineering changes

- Added bounded UEFI table-header validation in `boot/aweloader/src/uefi.rs`: standard IEEE/UEFI CRC-32, CRC calculation with the header CRC field treated as zero, a 4 KiB maximum table-size bound, signature validation, minimum-size validation, and truncated/oversized-buffer rejection.
- Wired `boot/aweloader/src/uefi_main.rs` to validate the firmware System Table before consuming its pointers and to validate the Boot Services table before reading allocator function pointers. The UEFI application remains fail-closed; this does not add kernel loading or handoff.
- Added unit coverage for the standard CRC-32 test vector, valid headers, signature mismatch, post-signature corruption, truncated headers, undersized headers, header lengths beyond the supplied buffer, and oversized tables.
- Strengthened `tests/test_uefi_image_builder.py` to verify both primary and backup GPT header CRCs, reciprocal current/alternate LBAs, matching partition-entry arrays, and their CRCs.
- Corrected the OVMF test media preparation in `.github/workflows/boot-image.yml`: QEMU now receives the loader binary read back from the generated ESP via `mcopy`, rather than a fresh copy directly from the build output. This makes the firmware smoke execute the exact bytes extracted from the image's ESP. The workflow still uses a directory-backed FAT removable-media device for OVMF execution; it does not yet prove that firmware boots the complete GPT disk image directly.

### Changed files

- `boot/aweloader/src/uefi.rs`
- `boot/aweloader/src/uefi_main.rs`
- `tests/test_uefi_image_builder.py`
- `.github/workflows/boot-image.yml`
- `docs/AI-DEVELOPMENT-LOG.md`
- `docs/AI-DEVELOPMENT-LOG-2026-12-09-run42.md`

### Validation

- No local Rust/QEMU/OVMF toolchain was available to this run; no local Cargo, Python image-builder, or firmware execution result is claimed.
- GitHub Actions was triggered by the PR-branch commits. On the latest head `87ad8bdc4a6b40b876a777faf934788674fa1935`, the new workflow families were queued or pending when this log was written. Therefore the new CRC checks and revised OVMF path are **not yet validated**.
- The earlier `7716029...` run had a passing exception-injection self-test; its boot-image job was still in progress. That older result is not treated as validation of the new head.

### Unresolved issues and honest limits

- The UEFI trust configuration is intentionally empty. The application validates firmware table headers and exercises the allocator, then returns a security error; it does not load a signed kernel, call `secure_handoff()`, populate a normalized live memory map, reserve loader-owned buffers, call `ExitBootServices`, or transfer control to CellKernel.
- There is no production immutable trust root, persistent revocation/anti-rollback state, signed-image positive boot test, or tampered-image OVMF rejection test yet.
- The QEMU smoke uses the ESP-extracted EFI binary on a directory-backed FAT device; direct firmware boot from the complete GPT disk image remains unproven.
- VirtIO block persistence, NIC-backed two-node CellNet, CR3/TLB activation, process address-space isolation, Ring 3, and ARM64/RISC-V runtime support remain separate uncompleted milestones.

### Next priorities

1. Inspect all exact-head checks for `87ad8bdc4a6b40b876a777faf934788674fa1935`, especially UEFI loader Clippy/tests, GPT Python tests, and the OVMF debug log; correct failures before marking PR #104 ready.
2. Add a bounded UEFI Simple File System load path that owns and retains the exact image buffer, then connect it to the existing `secure_handoff()` contract without bypassing the trust store.
3. Use a CI-only ephemeral signing key for positive signed-image verification and negative unsigned/tampered-image rejection; never commit private key material.
4. After verified image loading is proven, implement memory-map capture/normalization, loader-owned range reservations, and a retry-safe `ExitBootServices` contract before any kernel transfer.
5. Keep durable VirtIO block I/O and NIC-backed multi-node CellNet as separately tested runtime milestones.


### Run 42 validation follow-up — 2026-12-09

- Corrected the first compile failure by exporting the existing `uefi` module from `boot/aweloader/src/lib.rs`. Corrected two stale fixed-size test-helper calls and removed two unnecessary clones on `Copy` arrays after Clippy diagnostics. These were found by exact-head CI, not assumed away.
- Exact source/workflow head for the current validation round: `41be73b7a0b7ec6d5beb38b02ed8a694b1b71ffc`.
- Passing on that head: `AWEOS CI Pipeline`, `AWEOS Quality Gate` (including UEFI loader target check), `clippy-report`, `AWEOS Cloud Security Gate`, `AWEOS VirtIO Runtime`, `AWEOS Multi-Architecture Images`, `AOSIN Cross-Platform Installers`, `CI Diagnostics`, `Safe branch integration audit`, and the exception-injection QEMU self-test.
- The CI workspace run reported **721 passed, 0 failed across 57 test targets**. The UEFI loader target check passed, and Clippy passed after the compile/test fixes.
- An independent local inspection of the generated image artifact from the preceding boot-image run verified the primary GPT header CRC, backup GPT header CRC, partition-entry-array CRC and equality, reciprocal GPT LBAs, FAT16 ESP boot sector, and an 8,192-byte x86_64 PE32+ EFI application with subsystem 10. The image was 32 MiB with the ESP at LBAs 2048–65502. The boot-image workflow's Python image-builder tests also passed on the preceding source-equivalent head.
- The preceding OVMF attempt did **not** execute the application: the debug, serial, and host logs were empty, and the smoke assertion failed. The earlier synthetic FAT media/floppy configuration was therefore not accepted as evidence of UEFI execution.
- To remove that ambiguity, the current workflow now attaches the generated `dist/aweos-uefi.img` GPT disk directly as an IDE device with QEMU `bootindex=1`; the redundant directory-backed FAT boot media step was removed. The exact-head `AWEOS Bootable Image Pipeline` run `48342545184` was still in progress at the QEMU/ISO tool installation step when this follow-up was recorded. **No OVMF pass is claimed yet.**
- PR #104 remains draft and unmerged. No default-branch changes, force pushes, or destructive branch operations were performed.

Next: inspect the current direct-GPT OVMF run and its uploaded debug/serial/host logs. If it enters the EFI application, retain the expected fail-closed result and update the PR description; if it does not, diagnose firmware device discovery/boot order before touching the kernel handoff. Do not begin signed kernel loading, `ExitBootServices`, or a handoff claim until the UEFI application execution and trust checks are demonstrated.
