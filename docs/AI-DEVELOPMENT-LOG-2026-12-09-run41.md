## 2026-12-09 — Run 41: add a real UEFI application entry and fail-closed ESP smoke path

### Baseline audit

- Resumed from main at d857878e8895387c32eefe035e7eef0ada8047ec (Run 40 / merged PR #103). Confirmed the repository is public and writable, the workspace contains 30 members, and the latest main-head Actions families completed successfully: CI Pipeline, Quality Gate, Bootable Image Pipeline, VirtIO Runtime, Multi-Architecture Images, Cloud Security/Release Contract, AOSIN installers, and the scheduled safe-branch audit.
- The latest main-head QEMU ISO smoke and exception-injection jobs passed. VirtIO QEMU proved PCI device exposure and kernel boot-to-RUNNING, not block request/completion or durable persistence. Multi-architecture image build success remains build evidence only, not ARM64/RISC-V runtime support.
- Open PRs #55 and #64 remain unrelated and were left untouched. The previous UEFI branch feat/uefi-entry-esp-smoke-2026-12-08 is an ancestor of current main and was not reused.
- Reconfirmed the critical UEFI gap from Run 40: aweloader was library-only; the image builder substituted AWEOS_EFI_LOADER_STUB; the FAT ESP had no EFI/BOOT/BOOTX64.EFI; and no OVMF test executed the application.

### Changes prepared on a new isolated branch

- Added an opt-in UEFI executable target to boot/aweloader/Cargo.toml. It is excluded from ordinary host --all-targets builds unless uefi-app is explicitly enabled.
- Added boot/aweloader/src/uefi_main.rs with an x86_64 efi_main entry, System Table signature/size validation, UEFI text-console output, and optional QEMU debugcon markers. The current trust configuration is intentionally empty; the executable returns EFI_SECURITY_VIOLATION rather than booting an unverified image. It explicitly does not claim that kernel loading or secure_handoff() is integrated.
- Hardened scripts/make_images.py: removed kernel/EFI placeholder substitution, validates the kernel as ELF64 x86_64 and the loader as PE32+ x86_64 EFI Application, builds the FAT16 EFI/BOOT/BOOTX64.EFI fallback path, and writes the backup GPT header/partition-entry array.
- Updated scripts/build-iso.sh to build the UEFI executable and stop suppressing loader/image-build failures.
- Added tests/test_uefi_image_builder.py for PE validation, stub rejection, FAT16 fallback-path contents, and backup GPT presence.
- Extended .github/workflows/boot-image.yml to build the UEFI target, run the image-builder tests, and execute the EFI application under OVMF/QEMU, requiring both the entry marker and the fail-closed missing-trust-root marker.

### Validation state at commit creation

- CI results are pending on the new PR head; no test pass is claimed until the exact-head GitHub Actions runs finish.
- No local Rust/QEMU toolchain is available in the automation execution environment, so no local Cargo, PE-linker, or OVMF result is claimed.

### Remaining blockers

- The UEFI application currently validates entry and trust-store configuration only. It does not yet locate/load a signed kernel image, call secure_handoff() on firmware-loaded bytes, populate a real UEFI memory map, call ExitBootServices, or transfer control to CellKernel.
- The trust store is empty by design; no production immutable public key is provisioned. This run must not be described as end-to-end Secure Boot or a bootable UEFI kernel.
- The GPT/FAT image and OVMF smoke test will need exact-head CI confirmation. Persistent revocation/anti-rollback, durable VirtIO block I/O, NIC-backed two-node CellNet, and CR3/TLB/process address-space activation remain separate milestones.

### Next priorities

1. Inspect every exact-head workflow and the OVMF debug log artifact; fix any PE, FAT, GPT, or firmware-boot regressions before marking the PR ready.
2. Add a signed kernel-image container and firmware file-loading path, then call secure_handoff() against the exact loaded bytes and a provisioned immutable trust root.
3. Populate and validate the complete UEFI memory map, reserve loader-owned buffers, and implement a safe ExitBootServices retry contract before handoff.
4. Keep the unsigned/tampered-image rejection tests, then add positive signed-image boot evidence with a CI-only ephemeral signing key (never commit private key material).
5. Continue with durable VirtIO block request/completion/flush and NIC-backed two-node CellNet after the UEFI trust boundary is proven.
