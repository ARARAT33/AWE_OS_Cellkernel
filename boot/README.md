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

This is not yet an end-to-end Secure Boot implementation. The current UEFI adapter does not load an image, obtain an immutable production trust root, parse this signature block from a boot medium, or call verify_signed_image before handoff. The verifier's API and tests therefore do not prove that the real firmware boot path rejects an unsigned or tampered image. Hardware UEFI Secure Boot integration and physical-hardware validation also remain open.

A complete production bootloader still requires firmware-specific image loading, trusted-key provisioning/rotation, cryptographic verification wired into the actual pre-handoff path, memory-map acquisition, rollback policy backed by persistent trusted state, and physical-hardware validation for each target family. These pieces are implemented incrementally rather than represented as fake universal support.
