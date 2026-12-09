import importlib.util
import struct
import tempfile
import unittest
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("aweos_image_builder", ROOT / "scripts" / "make_images.py")
BUILDER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(BUILDER)


def valid_kernel_elf():
    data = bytearray(128)
    data[:4] = b"\x7fELF"
    data[4] = 2
    data[5] = 1
    struct.pack_into("<H", data, 18, 0x3E)
    return bytes(data)


def valid_efi_application():
    data = bytearray(0x180)
    data[0:2] = b"MZ"
    struct.pack_into("<I", data, 0x3C, 0x40)
    data[0x40:0x44] = b"PE\0\0"
    struct.pack_into("<H", data, 0x44, 0x8664)
    struct.pack_into("<H", data, 0x54, 0xF0)
    optional_header = 0x58
    struct.pack_into("<H", data, optional_header, 0x20B)
    struct.pack_into("<H", data, optional_header + 68, 10)
    return bytes(data)


def directory_entries(data):
    for offset in range(0, len(data), 32):
        entry = data[offset:offset + 32]
        if len(entry) < 32 or entry[0] == 0:
            break
        if entry[0] != 0xE5:
            yield entry


def first_cluster(entry):
    return struct.unpack_from("<H", entry, 26)[0]


class UefiImageBuilderTests(unittest.TestCase):
    def read_and_validate_gpt_header(self, image, lba):
        offset = lba * 512
        header = bytearray(image[offset:offset + 512])
        self.assertEqual(header[0:8], b"EFI PART")
        header_size = struct.unpack_from("<I", header, 12)[0]
        self.assertEqual(header_size, 92)
        stored_crc = struct.unpack_from("<I", header, 16)[0]
        crc_input = bytearray(header[:header_size])
        crc_input[16:20] = b"\\x00" * 4
        self.assertEqual(zlib.crc32(crc_input) & 0xFFFFFFFF, stored_crc)
        return header[:header_size]

    def test_accepts_x86_64_pe32_plus_efi_application(self):
        BUILDER.validate_efi_application(valid_efi_application())

    def test_rejects_placeholder_or_non_pe_bytes(self):
        with self.assertRaises(ValueError):
            BUILDER.validate_efi_application(b"AWEOS_EFI_LOADER_STUB")

    def test_rejects_non_efi_pe_subsystem(self):
        image = bytearray(valid_efi_application())
        struct.pack_into("<H", image, 0x58 + 68, 3)
        with self.assertRaises(ValueError):
            BUILDER.validate_efi_application(bytes(image))

    def test_disk_contains_fat16_efi_boot_fallback_path_and_backup_gpt(self):
        efi = valid_efi_application()
        with tempfile.TemporaryDirectory() as directory:
            image_path = Path(directory) / "aweos-uefi.img"
            BUILDER.build_gpt_fat_img(valid_kernel_elf(), efi, b"set timeout=0\n", str(image_path))
            image = image_path.read_bytes()

        total_sectors = len(image) // 512
        primary = self.read_and_validate_gpt_header(image, 1)
        backup = self.read_and_validate_gpt_header(image, total_sectors - 1)

        self.assertEqual(struct.unpack_from("<Q", primary, 24)[0], 1)
        self.assertEqual(struct.unpack_from("<Q", primary, 32)[0], total_sectors - 1)
        self.assertEqual(struct.unpack_from("<Q", backup, 24)[0], total_sectors - 1)
        self.assertEqual(struct.unpack_from("<Q", backup, 32)[0], 1)

        entry_count = struct.unpack_from("<I", primary, 80)[0]
        entry_size = struct.unpack_from("<I", primary, 84)[0]
        self.assertEqual(entry_count, 128)
        self.assertEqual(entry_size, 128)
        entries_size = entry_count * entry_size
        primary_entries_lba = struct.unpack_from("<Q", primary, 72)[0]
        backup_entries_lba = struct.unpack_from("<Q", backup, 72)[0]
        primary_entries_start = primary_entries_lba * 512
        backup_entries_start = backup_entries_lba * 512
        primary_entries = image[primary_entries_start:primary_entries_start + entries_size]
        backup_entries = image[backup_entries_start:backup_entries_start + entries_size]
        self.assertEqual(len(primary_entries), entries_size)
        self.assertEqual(primary_entries, backup_entries)

        entries_crc = zlib.crc32(primary_entries) & 0xFFFFFFFF
        self.assertEqual(struct.unpack_from("<I", primary, 88)[0], entries_crc)
        self.assertEqual(struct.unpack_from("<I", backup, 88)[0], entries_crc)

        partition_start = 2048 * 512
        partition = image[partition_start:partition_start + 63455 * 512]
        self.assertEqual(partition[54:62], b"FAT16   ")

        fat = partition[512:512 + 64 * 512]
        root_offset = (1 + 2 * 64) * 512
        root = partition[root_offset:root_offset + 32 * 512]
        efi_entry = next(entry for entry in directory_entries(root) if entry[:11] == b"EFI        ")
        efi_cluster = first_cluster(efi_entry)

        cluster_size = 4 * 512
        data_area = (1 + 2 * 64 + 32) * 512

        def cluster_data(cluster):
            offset = data_area + (cluster - 2) * cluster_size
            return partition[offset:offset + cluster_size]

        efi_dir = cluster_data(efi_cluster)
        boot_entry = next(entry for entry in directory_entries(efi_dir) if entry[:11] == b"BOOT       ")
        boot_cluster = first_cluster(boot_entry)
        boot_dir = cluster_data(boot_cluster)
        loader_entry = next(
            entry for entry in directory_entries(boot_dir) if entry[:11] == b"BOOTX64 EFI"
        )
        loader_cluster = first_cluster(loader_entry)
        loader_size = struct.unpack_from("<I", loader_entry, 28)[0]

        recovered = bytearray()
        current = loader_cluster
        while current < 0xFFF8:
            recovered.extend(cluster_data(current))
            current = struct.unpack_from("<H", fat, current * 2)[0]
        self.assertEqual(loader_size, len(efi))
        self.assertEqual(bytes(recovered[:loader_size]), efi)


if __name__ == "__main__":
    unittest.main()
