# AWEOS signed kernel image format v1

This document defines the first reusable signature-verification contract for the AWEOS loader. It is a library-level format contract, not a claim that the firmware boot path currently enforces it.

## 1. Trust model

The loader receives a trusted-key table from platform configuration. Each entry contains a nonzero 32-bit key ID and a 32-byte Ed25519 public key. The table must be pinned by immutable loader configuration or another authenticated trust mechanism. A key table read from the same untrusted image is not a trust root.

No private signing key belongs in this repository, in a boot image, or in the loader binary.

Duplicate matching key IDs are rejected as ambiguous. Unknown key IDs, zero key IDs, unsupported signature versions and unsupported algorithms fail closed.

## 2. Manifest digest

The v1 Manifest retains its existing ABI. The image_digest field is SHA-256 over exactly the payload range:

```text
image[image_offset .. image_offset + image_size]
```

The range is checked with overflow-safe arithmetic and must fit inside the supplied image. The digest is compared in constant time.

## 3. Detached signature block

The signature block is exactly 72 bytes:

| Offset | Length | Field | Encoding |
| ---: | ---: | --- | --- |
| 0 | 2 | Version | little-endian u16; value 1 |
| 2 | 2 | Algorithm | little-endian u16; value 1 = Ed25519 |
| 4 | 4 | Key ID | little-endian u32; nonzero |
| 8 | 64 | Signature | Ed25519 signature |

The parser accepts a byte slice at least 72 bytes long and reads only the first 72 bytes. Verification rejects unsupported version or algorithm values.

## 4. Canonical signed message

The signer signs a 120-byte message. It is not the raw in-memory Rust struct and contains no compiler padding.

The message is:

1. 24-byte domain separator: AWEOS:IMAGE:MANIFEST:V1 followed by a NUL byte
2. The manifest fields in declaration order, encoded as little-endian integers and exact byte arrays (88 bytes total).
3. Signature-block version (u16 LE), algorithm (u16 LE), and key ID (u32 LE).

The signature itself is excluded. The digest field is included, binding the signature to the kernel payload hash. The signature metadata is included, binding the algorithm and selected key identifier to the signed message.

## 5. Verification order

verify_signed_image performs the following checks:

1. Structural manifest and architecture validation.
2. Signature-block version, algorithm and nonzero key-ID validation.
3. Checked conversion and bounds validation of the payload range.
4. SHA-256 calculation and constant-time digest comparison.
5. Unique trusted-key lookup.
6. Strict Ed25519 verification of the canonical signed message.

Any failed check returns false. The verifier does not mutate the image or keyring.

## 6. Integration boundary

The x86_64 UEFI adapter locates the reserved `\\EFI\\AWEOS\\KERNEL.EWI` file, loads it under a fixed size cap and calls secure_handoff(). On success, the UEFI entry passes the resulting VerifiedImage to plan_verified_kernel(). The latter validates the authenticated payload as an x86_64 ELF64 ET_EXEC image and checks PT_LOAD ranges, permissions, alignment/congruence, W^X, overlap and equality of the ELF entry with the signed manifest entry. It returns a bounded load plan only; it does not write segment memory, construct page tables or transfer control.

The production trust-key arrays in uefi_main.rs remain empty. The current ESP builder does not package KERNEL.EWI, so the OVMF smoke reports KERNEL:FILE_NOT_FOUND and BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED. It explicitly requires EBS:DONE to be absent. Thus neither positive signature verification, ELF planning in firmware nor successful ExitBootServices is currently proven by OVMF.

The ExitBootServices transaction is implemented with a static 64 KiB buffer, bounded retries, final-map validation, loader-range coverage checks and final BootInfo reconstruction; its pure validation logic has unit tests. After a successful firmware call, the current UEFI path still halts at KERNEL_ENTRY_PENDING. It does not yet copy ELF PT_LOAD segments into their destinations, establish the required page mappings/stack or transfer control to CellKernel.

The next validation step is a CI-only ephemeral signing key and test-only trust root: package a matching signed KERNEL.EWI, prove the valid-image path through ExitBootServices under OVMF, and separately reject unsigned, tampered, unknown-key and rollback images. Never place the private test key in the repository or boot image. Production key provisioning, rotation, persistent revocation/anti-rollback, hardware UEFI Secure Boot integration and physical-hardware validation remain open.