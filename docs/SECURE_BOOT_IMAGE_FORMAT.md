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

The x86_64 UEFI adapter now locates the reserved `\\EFI\\AWEOS\\KERNEL.EWI` file, loads it with a fixed size cap, and invokes `secure_handoff()` before attempting the retry-bounded `ExitBootServices` transaction. The image verifier and trust store are therefore connected to the firmware control path in source.

The production trust-key arrays in `uefi_main.rs` remain empty, and the
production ESP image still packages no `KERNEL.EWI`, so the production
OVMF smoke reaches UEFI entry, allocator and initial memory-map
validation, then reports `KERNEL:FILE_NOT_FOUND` and
`BOOT_BLOCKED:TRUST_ROOT_NOT_CONFIGURED`. The workflow explicitly
requires that `EBS:DONE` is absent in that production configuration.

The CI-only ephemeral-key validation step is implemented and observed
(2026-12-17, `scripts/qemu-uefi-test-boot.sh`, evidence in
`docs/BOOT_EVIDENCE.md`): `scripts/sign_kernel_ewi.py` generates an
ephemeral Ed25519 pair in memory, signs `KERNEL.EWI`, writes only the
public key, and discards the private seed; the aweloader
`test-trust-root` feature compiles that one public key in (build fails
without it) and announces itself as non-production at entry; the ESP
builder optionally places the image at `EFI/AWEOS/KERNEL.EWI`. Under
QEMU/OVMF the valid image verified, passed transfer planning and
`ExitBootServices`, was copied to its segment destinations, and control
transferred to CellKernel, which reached RUNNING from the real UEFI
memory map. A one-byte-tampered image was rejected at verification with
no `ExitBootServices` and no kernel execution.

That is test trust only: anyone can mint an ephemeral pair and a
matching loader, so a `test-trust-root` build must never ship.
Production key provisioning, rotation, persistent revocation/
anti-rollback, hardware UEFI Secure Boot integration and
physical-hardware validation remain separate requirements. Do not
describe this as end-to-end Secure Boot until those gates pass.
