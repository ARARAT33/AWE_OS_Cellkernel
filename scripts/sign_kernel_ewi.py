#!/usr/bin/env python3
"""Build a signed KERNEL.EWI for the aweloader UEFI path (TEST ONLY).

This tool exists so the UEFI loader's verified-boot path can be exercised
under QEMU/OVMF before a production trust root is provisioned. It generates
an ephemeral Ed25519 key pair in memory, signs the kernel ELF payload into
the KERNEL.EWI layout defined by docs/SECURE_BOOT_IMAGE_FORMAT.md, writes
only the public key (hex) for compilation into a `test-trust-root` loader
build, and discards the private seed. The private key is never written to
disk, never printed, and must never be committed or shipped.

A loader built with the resulting public key trusts exactly one ephemeral
test key. That is NOT production trust: anyone can run this script and
produce a kernel such a loader accepts. Production loaders are built
without the `test-trust-root` feature and keep the empty, fail-closed
trust root.

Image layout (little-endian):
  [0, 88)     manifest (magic AWEOS001, digest = SHA-256 of payload)
  [88, 160)   signature block (version 1, algorithm 1 = Ed25519, key id)
  [160, 256)  zero padding
  [256, ...)  kernel ELF payload, exactly as built

Ed25519 signing is a small pure-stdlib implementation of RFC 8032 so the
tool needs no third-party packages. It is verified against the RFC 8032
test vector in tests/test_sign_kernel_ewi.py. Signing one 120-byte
canonical manifest message is fast enough; do not use this as a general
signing service.
"""

import argparse
import hashlib
import secrets
import struct
import sys
from pathlib import Path

# Must match boot/aweloader/src/security.rs and handoff.rs.
MANIFEST_MAGIC = b"AWEOS001"
MANIFEST_VERSION = 1
MANIFEST_WIRE_SIZE = 88
SIGNATURE_BLOCK_VERSION = 1
SIGNATURE_ALGORITHM_ED25519 = 1
SIGNATURE_BLOCK_SIZE = 72
FLAG_SIGNED = 1 << 0
BOOT_PROTOCOL_VERSION = 1
ARCHITECTURE_X86_64 = 2
PAYLOAD_OFFSET = 256
SIGNED_DOMAIN = b"AWEOS:IMAGE:MANIFEST:V1\0"
# Clearly a test key id; production key ids are provisioned separately.
TEST_KEY_ID = 0x7E57_0001


# --- Ed25519 (RFC 8032), signing only -------------------------------------

_Q = 2**255 - 19
_L = 2**252 + 27742317777372353535851937790883648493
_D = (-121665 * pow(121666, _Q - 2, _Q)) % _Q
_I = pow(2, (_Q - 1) // 4, _Q)


def _xrecover(y):
    xx = (y * y - 1) * pow(_D * y * y + 1, _Q - 2, _Q)
    x = pow(xx, (_Q + 3) // 8, _Q)
    if (x * x - xx) % _Q != 0:
        x = (x * _I) % _Q
    if x % 2 != 0:
        x = _Q - x
    return x


_BY = (4 * pow(5, _Q - 2, _Q)) % _Q
_BX = _xrecover(_BY)
_B = (_BX % _Q, _BY % _Q)


def _edwards(p, q):
    x1, y1 = p
    x2, y2 = q
    denom = pow(1 + _D * x1 * x2 * y1 * y2, _Q - 2, _Q)
    x3 = (x1 * y2 + x2 * y1) * denom % _Q
    denom = pow(1 - _D * x1 * x2 * y1 * y2, _Q - 2, _Q)
    y3 = (y1 * y2 + x1 * x2) * denom % _Q
    return x3, y3


def _scalarmult(p, e):
    if e == 0:
        return 0, 1
    q = _scalarmult(p, e // 2)
    q = _edwards(q, q)
    if e & 1:
        q = _edwards(q, p)
    return q


def _encode_point(p):
    x, y = p
    bits = [(y >> i) & 1 for i in range(255)] + [x & 1]
    return bytes(
        sum(bits[i * 8 + j] << j for j in range(8)) for i in range(32)
    )


def ed25519_public_key(seed: bytes) -> bytes:
    """Derive the Ed25519 public key for a 32-byte seed (RFC 8032)."""
    if len(seed) != 32:
        raise ValueError("Ed25519 seed must be 32 bytes")
    digest = hashlib.sha512(seed).digest()
    scalar = int.from_bytes(digest[:32], "little")
    scalar &= (1 << 254) - 8
    scalar |= 1 << 254
    return _encode_point(_scalarmult(_B, scalar))


def ed25519_sign(seed: bytes, message: bytes) -> bytes:
    """Return the 64-byte Ed25519 signature of message under seed."""
    if len(seed) != 32:
        raise ValueError("Ed25519 seed must be 32 bytes")
    digest = hashlib.sha512(seed).digest()
    scalar = int.from_bytes(digest[:32], "little")
    scalar &= (1 << 254) - 8
    scalar |= 1 << 254
    public_key = _encode_point(_scalarmult(_B, scalar))
    nonce = int.from_bytes(
        hashlib.sha512(digest[32:] + message).digest(), "little"
    ) % _L
    r_point = _scalarmult(_B, nonce)
    r_encoded = _encode_point(r_point)
    challenge = int.from_bytes(
        hashlib.sha512(r_encoded + public_key + message).digest(), "little"
    ) % _L
    s_value = (nonce + challenge * scalar) % _L
    return r_encoded + s_value.to_bytes(32, "little")


# --- KERNEL.EWI construction ----------------------------------------------


def kernel_entry_from_elf(kernel: bytes) -> int:
    """Validate the payload is an x86_64 ET_EXEC ELF64 and return e_entry."""
    if len(kernel) < 64 or kernel[:4] != b"\x7fELF":
        raise ValueError("kernel payload is not an ELF image")
    if kernel[4] != 2 or kernel[5] != 1:
        raise ValueError("kernel payload must be little-endian ELF64")
    image_type, machine = struct.unpack_from("<HH", kernel, 16)
    if image_type != 2:
        raise ValueError(f"kernel payload must be ET_EXEC, got type {image_type}")
    if machine != 0x3E:
        raise ValueError(f"kernel payload must be x86_64, got machine {machine:#x}")
    entry = struct.unpack_from("<Q", kernel, 24)[0]
    if entry == 0:
        raise ValueError("kernel payload declares a zero entry point")
    return entry


def build_manifest(kernel: bytes, entry: int) -> bytes:
    digest = hashlib.sha256(kernel).digest()
    manifest = struct.pack(
        "<8sHHIIIQQQII32s",
        MANIFEST_MAGIC,
        MANIFEST_VERSION,
        MANIFEST_WIRE_SIZE,
        BOOT_PROTOCOL_VERSION,
        ARCHITECTURE_X86_64,
        FLAG_SIGNED,
        PAYLOAD_OFFSET,
        len(kernel),
        entry,
        BOOT_PROTOCOL_VERSION,  # min_boot_version
        0,  # reserved
        digest,
    )
    assert len(manifest) == MANIFEST_WIRE_SIZE
    return manifest


def canonical_signing_message(manifest: bytes, key_id: int) -> bytes:
    """The 120-byte message the loader verifies (see security.rs)."""
    message = (
        SIGNED_DOMAIN
        + manifest
        + struct.pack(
            "<HHI",
            SIGNATURE_BLOCK_VERSION,
            SIGNATURE_ALGORITHM_ED25519,
            key_id,
        )
    )
    assert len(message) == 120
    return message


def build_kernel_ewi(kernel: bytes, seed: bytes, key_id: int = TEST_KEY_ID):
    """Return (image_bytes, public_key_bytes) for a signed KERNEL.EWI."""
    if key_id == 0:
        raise ValueError("key id 0 is reserved and can never be trusted")
    entry = kernel_entry_from_elf(kernel)
    manifest = build_manifest(kernel, entry)
    signature = ed25519_sign(seed, canonical_signing_message(manifest, key_id))
    signature_block = struct.pack(
        "<HHI",
        SIGNATURE_BLOCK_VERSION,
        SIGNATURE_ALGORITHM_ED25519,
        key_id,
    ) + signature
    assert len(signature_block) == SIGNATURE_BLOCK_SIZE
    image = bytearray(PAYLOAD_OFFSET + len(kernel))
    image[:MANIFEST_WIRE_SIZE] = manifest
    image[MANIFEST_WIRE_SIZE : MANIFEST_WIRE_SIZE + SIGNATURE_BLOCK_SIZE] = (
        signature_block
    )
    image[PAYLOAD_OFFSET:] = kernel
    return bytes(image), ed25519_public_key(seed)


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(
        description=(
            "Sign a kernel ELF into a TEST-ONLY KERNEL.EWI with an "
            "ephemeral Ed25519 key. The private seed is generated in "
            "memory and discarded; only the public key is written."
        )
    )
    parser.add_argument("--kernel", required=True, help="kernel ELF payload path")
    parser.add_argument("--out", required=True, help="KERNEL.EWI output path")
    parser.add_argument(
        "--public-key-out",
        required=True,
        help="write the ephemeral test public key (64 hex chars) here",
    )
    parser.add_argument(
        "--key-id",
        type=lambda value: int(value, 0),
        default=TEST_KEY_ID,
        help=f"test key id (default {TEST_KEY_ID:#010x})",
    )
    args = parser.parse_args(argv)

    kernel = Path(args.kernel).read_bytes()
    seed = secrets.token_bytes(32)
    try:
        image, public_key = build_kernel_ewi(kernel, seed, args.key_id)
    except ValueError as error:
        print(f"sign_kernel_ewi: {error}", file=sys.stderr)
        return 1
    finally:
        # Best effort: drop the only reference to the ephemeral seed.
        seed = b"\0" * 32
        del seed

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(image)
    public_key_path = Path(args.public_key_out)
    public_key_path.parent.mkdir(parents=True, exist_ok=True)
    public_key_path.write_text(public_key.hex() + "\n", encoding="ascii")
    print(
        f"TEST-ONLY signed KERNEL.EWI: {out_path} "
        f"({len(image)} bytes, payload {len(kernel)} bytes, "
        f"key_id={args.key_id:#010x})"
    )
    print(
        "Ephemeral test public key written to "
        f"{public_key_path}; private seed discarded, never stored."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
