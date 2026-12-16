# AWEOS Bootloader

The boot system is split into small firmware/architecture adapters and one stable kernel handoff protocol.

## Supported architecture targets

- x86 32-bit
- x86_64
- ARM 32-bit
- AArch64
- RISC-V 32-bit
- RISC-V 64-bit

These are architecture design/build targets, not proof of runtime support on every listed machine.

## Security requirements

The production loader must authenticate the kernel image and every privileged module before execution. It must reject malformed metadata, overlapping memory claims and unsupported ABI versions. Recovery and diagnostic paths must not silently execute untrusted privileged code.

## Current implementation status

The repository contains:

- a versioned BootInfo ABI
- architecture-neutral loader handoff
- low-level Rust primitives for six CPU targets
- x86 BIOS stage-1 entry
- platform-specific boot design documents
- a reusable no-std Ed25519/SHA-256 image-verification primitive in aweloader::security::verify_signed_image

The verifier checks the SHA-256 digest of the manifest-selected kernel payload and an Ed25519 signature over canonical, domain-separated manifest fields plus signature metadata. Its 72-byte detached signature block uses little-endian version, algorithm and key-ID fields followed by a 64-byte signature. Trusted public keys are supplied separately by the caller.

The x86_64 UEFI application has a bounded firmware file-discovery/loading path for the reserved `\\EFI\\AWEOS\\KERNEL.EWI` file. After secure_handoff() verifies a candidate, the entry calls plan_verified_kernel() to validate the exact authenticated payload as an x86_64 ELF64 ET_EXEC image with bounded PT_LOAD segments and an entry point matching the signed manifest. This produces a load plan only; it performs no segment memory writes, page-table mapping, stack setup or control transfer.

The production trust arrays are intentionally empty. The current image builder does not place KERNEL.EWI in the ESP, so OVMF reaches KERNEL:FILE_NOT_FOUND and BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED. The positive signature-verification, ELF-plan and ExitBootServices paths are not exercised in firmware. ExitBootServices transaction validation is covered by host tests, not positive OVMF runtime evidence.

No end-to-end Secure Boot, UEFI-to-kernel transfer, actual ELF PT_LOAD memory loading, production key provisioning, persistent revocation/anti-rollback, or physical-hardware validation is claimed. The existing GRUB/Multiboot2 QEMU boot is a separate BIOS-style path and does not prove UEFI handoff.
