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

The x86_64 UEFI application now has a real firmware file-discovery and bounded file-loading path. It reads the reserved `\\EFI\\AWEOS\\KERNEL.EWI` path, passes loaded bytes through `secure_handoff()`, and contains a retry-bounded `ExitBootServices` transaction that recaptures and validates the final memory map and rebuilds BootInfo before the firmware call.

The current production trust arrays are intentionally empty. Consequently, the OVMF path stops at `TRUST_ROOT_NOT_CONFIGURED`; the current image builder does not place `KERNEL.EWI` in the ESP, and the positive signature-verification / ExitBootServices path is not yet exercised by OVMF. The transaction's host-side validation is covered by aweloader unit tests, but that is not firmware runtime evidence.

No end-to-end Secure Boot, UEFI-to-kernel transfer, ELF `PT_LOAD` loading, production key provisioning, persistent revocation/anti-rollback, or physical-hardware validation is claimed. The existing GRUB/Multiboot2 QEMU boot is a separate BIOS-style path and does not prove UEFI handoff.
