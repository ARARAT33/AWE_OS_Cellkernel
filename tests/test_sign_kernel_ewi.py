import hashlib
import importlib.util
import struct
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location(
    "sign_kernel_ewi", ROOT / "scripts" / "sign_kernel_ewi.py"
)
SIGNER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(SIGNER)


def fake_kernel_elf(entry=0x101000, size=512):
    data = bytearray(size)
    data[:4] = b"\x7fELF"
    data[4] = 2  # ELFCLASS64
    data[5] = 1  # little-endian
    data[6] = 1  # version
    struct.pack_into("<H", data, 16, 2)  # ET_EXEC
    struct.pack_into("<H", data, 18, 0x3E)  # EM_X86_64
    struct.pack_into("<Q", data, 24, entry)
    return bytes(data)


class Ed25519Tests(unittest.TestCase):
    def test_rfc8032_test_vector_1(self):
        # RFC 8032 section 7.1, TEST 1 (empty message).
        seed = bytes.fromhex(
            "9d61b19deffd5a60ba844af492ec2cc4"
            "4449c5697b326919703bac031cae7f60"
        )
        public_key = bytes.fromhex(
            "d75a980182b10ab7d54bfed3c964073a"
            "0ee172f3daa62325af021a68f707511a"
        )
        signature = bytes.fromhex(
            "e5564300c360ac729086e2cc806e828a"
            "84877f1eb8e5d974d873e06522490155"
            "5fb8821590a33bacc61e39701cf9b46b"
            "d25bf5f0595bbe24655141438e7a100b"
        )
        self.assertEqual(SIGNER.ed25519_public_key(seed), public_key)
        self.assertEqual(SIGNER.ed25519_sign(seed, b""), signature)


class KernelEwiTests(unittest.TestCase):
    def test_layout_matches_loader_contract(self):
        kernel = fake_kernel_elf()
        seed = bytes(range(32))
        image, public_key = SIGNER.build_kernel_ewi(kernel, seed)

        self.assertEqual(len(public_key), 32)
        self.assertEqual(len(image), SIGNER.PAYLOAD_OFFSET + len(kernel))
        self.assertEqual(image[SIGNER.PAYLOAD_OFFSET :], kernel)
        # Padding between signature block and payload is zero.
        self.assertEqual(
            image[160 : SIGNER.PAYLOAD_OFFSET],
            bytes(SIGNER.PAYLOAD_OFFSET - 160),
        )

        magic = image[:8]
        version, header_size = struct.unpack_from("<HH", image, 8)
        boot_protocol, architecture, flags = struct.unpack_from("<III", image, 12)
        image_offset, image_size, kernel_entry = struct.unpack_from(
            "<QQQ", image, 24
        )
        min_boot_version, reserved = struct.unpack_from("<II", image, 48)
        digest = image[56:88]
        self.assertEqual(magic, b"AWEOS001")
        self.assertEqual((version, header_size), (1, 88))
        self.assertEqual((boot_protocol, architecture, flags), (1, 2, 1))
        self.assertEqual(image_offset, SIGNER.PAYLOAD_OFFSET)
        self.assertEqual(image_size, len(kernel))
        self.assertEqual(kernel_entry, 0x101000)
        self.assertEqual((min_boot_version, reserved), (1, 0))
        self.assertEqual(digest, hashlib.sha256(kernel).digest())

        sig_version, sig_algorithm, key_id = struct.unpack_from("<HHI", image, 88)
        self.assertEqual((sig_version, sig_algorithm), (1, 1))
        self.assertEqual(key_id, SIGNER.TEST_KEY_ID)
        self.assertEqual(len(image[96:160]), 64)

    def test_canonical_message_is_120_bytes(self):
        kernel = fake_kernel_elf()
        manifest = SIGNER.build_manifest(kernel, 0x101000)
        message = SIGNER.canonical_signing_message(manifest, SIGNER.TEST_KEY_ID)
        self.assertEqual(len(message), 120)
        self.assertTrue(message.startswith(b"AWEOS:IMAGE:MANIFEST:V1\0"))
        self.assertEqual(message[24:112], manifest)

    def test_rejects_non_exec_and_zero_entry(self):
        kernel = bytearray(fake_kernel_elf())
        struct.pack_into("<H", kernel, 16, 3)  # ET_DYN
        with self.assertRaises(ValueError):
            SIGNER.build_kernel_ewi(bytes(kernel), bytes(32))
        with self.assertRaises(ValueError):
            SIGNER.build_kernel_ewi(fake_kernel_elf(entry=0), bytes(32))

    def test_rejects_reserved_key_id(self):
        with self.assertRaises(ValueError):
            SIGNER.build_kernel_ewi(fake_kernel_elf(), bytes(32), key_id=0)


if __name__ == "__main__":
    unittest.main()
