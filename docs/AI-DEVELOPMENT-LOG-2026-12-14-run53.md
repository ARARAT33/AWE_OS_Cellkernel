# Run 53 — 2026-12-14 — main-only CellKernel boot-chain audit

## Scope and baseline

- Repository: `ARARAT33/AWE_OS_Cellkernel`.
- Default and target branch: `main`; baseline head: `1f0b384192dbf08f3c1d10826916dd45c2a74b2a` (2026-12-14 15:37:47 UTC).
- The recursive Git tree contains 507 paths. The workspace is split into boot protocol/loader, kernel and kernel-bin, system services, first-party apps, tools and product-core tests.
- Inspected the current tree, workspace manifest, UEFI entry, file loader, trust store, image verifier, handoff contract, ExitBootServices transaction, BootInfo assembly, kernel entry, image builder, boot workflow, status/readiness documents and previous Run 52 report.
- Existing open PRs #55 and #64 remain untouched. No other branch was created, checked out, updated or used. No PR, force push, ref deletion or history rewrite was performed.

## Exact-main CI evidence

All seven push-triggered workflow families on baseline head `1f0b384` completed with `success`:

| Workflow | Run ID | Result |
|---|---:|---|
| AWEOS CI Pipeline | 49324155075 | success |
| AWEOS Quality Gate | 49324154963 | success |
| AWEOS Bootable Image Pipeline | 49324154846 | success |
| AWEOS VirtIO Runtime | 49324155044 | success |
| AWEOS Multi-Architecture Images | 49324154886 | success |
| AWEOS Cloud Security Gate | 49324154974 | success |
| AOSIN Cross-Platform Installers | 49324155006 | success |

The Bootable Image Pipeline's two jobs, `build-and-smoke-test-image` and `exception-injection-selftest`, both succeeded. The Quality Gate's Rust workspace and UEFI loader jobs succeeded. The installer workflow's four Linux/Windows GUI/CLI jobs succeeded. The UEFI diagnostics and bootable-image artifacts were uploaded for this exact head.

The successful Multi-Architecture Images workflow is not ARM64/RISC-V runtime evidence: the current boot-image targets remain x86_64. The VirtIO workflow proves the existing QEMU device/boot path, not durable block read/write, flush or filesystem persistence. The latest Quality Gate job was confirmed successful; an exact test-count total was not extracted from its job log during this run, so no new count is asserted.

## UEFI source audit: what exists

- `efi_main` validates the UEFI System Table and Boot Services headers, installs a bounded UEFI pool allocator, and performs an allocator probe.
- The initial firmware memory map is captured, descriptor-version/stride validated, normalized and bounded.
- The loader discovers Simple File System protocol handles and reads the bounded `\\EFI\\AWEOS\\KERNEL.EWI` path.
- Loaded bytes are passed to `secure_handoff()`, which parses the manifest/signature block and delegates SHA-256 + strict Ed25519 verification to the trust store.
- The source contains a retry-bounded ExitBootServices transaction: a static 64 KiB BSS map buffer, at most eight attempts, final-map recapture and normalization, loader-owned-range coverage validation, final BootInfo reconstruction, then the firmware ExitBootServices call.
- The current successful EBS path emits `EBS:DONE` and `KERNEL_ENTRY_PENDING`, then halts. It does not transfer control to CellKernel.

## OVMF runtime boundary on current main

The current ESP builder places the UEFI application at `EFI/BOOT/BOOTX64.EFI` but does not package `EFI/AWEOS/KERNEL.EWI`. The production trust arrays in `uefi_main.rs` are empty. The current OVMF workflow therefore validates UEFI entry, allocator and initial memory-map markers, then expects the missing kernel file and `BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED`. It explicitly asserts that `EBS:DONE` is absent and that final BootInfo assembly remains deferred until the post-verification memory-map capture.

Therefore the current CI proves:
- OVMF can discover and execute the EFI application.
- The UEFI allocator probe and initial memory-map validation execute.
- The loader fails closed with no trusted kernel configured.
- The separate GRUB/Multiboot2 ISO QEMU smoke reaches the kernel alive marker.

It does **not** prove:
- A signed `KERNEL.EWI` is present or positively verified in OVMF.
- Final BootInfo assembly or the ExitBootServices success path executes in firmware.
- The kernel ELF `PT_LOAD` segments are copied/zeroed to validated destinations.
- A verified entry address is mapped executable or that UEFI transfers control to CellKernel.
- Production Secure Boot, physical USB boot, or physical-hardware compatibility.

The ExitBootServices module's host unit tests validate its parsing/coverage/retry contract; those tests are not a substitute for OVMF execution of the firmware call.

## Source findings and next implementation priorities

1. **Multi-volume lookup edge case:** `open_kernel_file` returns `FILE_NOT_FOUND` immediately when the first Simple File System volume lacks the kernel file. It should continue through the remaining handles and report not-found only after all volumes are checked. The returned handle-buffer byte count should also be rejected if it is not an exact multiple of the handle size. This was identified but not changed in this documentation-only run.
2. **Positive signed-image OVMF path:** add a CI-only ephemeral Ed25519 key, compile only its public key into a dedicated test loader feature, create a signed `KERNEL.EWI` using the documented canonical 120-byte message, and place it at the reserved ESP path. Never commit the private test key or include it in the image.
3. **Negative security cases:** OVMF must reject unsigned, tampered payload, tampered manifest and unknown-key images before ExitBootServices. A valid image must reach `EBS:DONE`; the test should also verify the final BootInfo marker.
4. **ELF loading and transfer:** after EBS runtime is proven, implement bounded ELF64 program-header validation, safe PT_LOAD destination planning/copy/zero, W^X policy, reserved-range checks, required page-table/stack/ABI setup and the first kernel-owned serial marker. Do not reuse the current `VerifiedHandoff::transfer` until its executable mapping preconditions are actually met.
5. **Whole-OS vertical slices:** keep the boot chain as the immediate blocker, then advance real block I/O/persistence, NIC-backed CellNet, Ring 3/process isolation, AWOSA execution and AYUI hardware integration. Local operation must remain independent of AWENET.

## Changes in this run

Documentation only. Updated the cumulative log, project status, product readiness, boot architecture, product gap matrix, roadmap, boot README and signed-image format integration boundary to match the current source and exact-main CI evidence. No kernel or loader source was changed.

## Validation and environment

- GitHub main ref and exact-head Actions runs were inspected before writing.
- Documentation edits were checked with exact-match replacement assertions before commit.
- This execution container has Python 3 and OpenSSL, but no `cargo`, `rustc` or QEMU executable. No local Rust build, Clippy, unit test or firmware boot is claimed.
- Documentation-only commit `11d205df34aeb5b94cc9ad7493f094947e3b5a74` was pushed to `main`. All seven push-triggered workflow families on that exact head completed successfully: CI Pipeline (49327650991), Quality Gate (49327650978), Bootable Image Pipeline (49327650824), VirtIO Runtime (49327650775), Multi-Architecture Images (49327650831), Cloud Security Gate (49327650791) and AOSIN installers (49327651107).
- On that exact head, the Quality Gate's Rust workspace and UEFI loader jobs succeeded; the Bootable Image Pipeline's OVMF/GRUB smoke and exception-injection jobs succeeded; the CI workspace build/validation succeeded; and all four installer matrix jobs succeeded. No source files changed in this documentation commit.
- No local Cargo/rustc/QEMU toolchain is available; the above are GitHub Actions results, not local execution or physical-hardware validation.

## Next-run acceptance criteria

- The UEFI test loader is built only with a CI-only trust-root feature and an ephemeral private key generated during that job.
- The ESP contains the signed kernel image at the exact firmware path.
- OVMF records a valid image verification marker and reaches successful ExitBootServices.
- OVMF rejects each tampered/unsigned case before ExitBootServices.
- Production builds still have no test key and fail closed until a separately managed production public trust root is provisioned.
- No UEFI-to-kernel transfer is claimed until a validated ELF load/entry/stack/BootInfo mapping path reaches the kernel-owned marker.
