import importlib.util
import shutil
import struct
import tempfile
import unittest
import unittest.mock
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("aweos_image_builder", ROOT / "scripts" / "make_images.py")
BUILDER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(BUILDER)


def valid_kernel_elf(load_span=128):
    # ELF64 header + one PT_LOAD program header covering the
    # first `load_span` bytes, like the real kernel image the
    # BIOS stage1 stages (see BUILDER.kernel_load_span).
    data = bytearray(max(128, load_span))
    data[:4] = b"\x7fELF"
    data[4] = 2
    data[5] = 1
    struct.pack_into("<H", data, 18, 0x3E)
    struct.pack_into("<Q", data, 0x20, 64)   # e_phoff
    struct.pack_into("<H", data, 0x36, 56)   # e_phentsize
    struct.pack_into("<H", data, 0x38, 1)    # e_phnum
    struct.pack_into("<I", data, 64, 1)      # p_type = PT_LOAD
    struct.pack_into("<Q", data, 64 + 8, 0)  # p_offset
    struct.pack_into("<Q", data, 64 + 32, load_span)  # p_filesz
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
        crc_input[16:20] = b"\x00" * 4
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
        partition = image[partition_start:partition_start + BUILDER.GPT_ESP_SECTORS * 512]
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

    def test_disk_with_kernel_ewi_places_it_at_reserved_esp_path(self):
        efi = valid_efi_application()
        # Larger than one 2 KiB cluster so the FAT chain is exercised.
        kernel_ewi = bytes((index * 7) % 256 for index in range(5000))
        with tempfile.TemporaryDirectory() as directory:
            image_path = Path(directory) / "aweos-uefi-test.img"
            BUILDER.build_gpt_fat_img(
                valid_kernel_elf(),
                efi,
                b"set timeout=0\n",
                str(image_path),
                kernel_ewi_bytes=kernel_ewi,
            )
            image = image_path.read_bytes()

        partition_start = 2048 * 512
        partition = image[partition_start : partition_start + BUILDER.GPT_ESP_SECTORS * 512]
        fat = partition[512 : 512 + 64 * 512]
        root_offset = (1 + 2 * 64) * 512
        root = partition[root_offset : root_offset + 32 * 512]
        efi_entry = next(
            entry for entry in directory_entries(root) if entry[:11] == b"EFI        "
        )

        cluster_size = 4 * 512
        data_area = (1 + 2 * 64 + 32) * 512

        def cluster_data(cluster):
            offset = data_area + (cluster - 2) * cluster_size
            return partition[offset : offset + cluster_size]

        def recover(entry):
            size = struct.unpack_from("<I", entry, 28)[0]
            recovered = bytearray()
            current = first_cluster(entry)
            while current < 0xFFF8:
                recovered.extend(cluster_data(current))
                current = struct.unpack_from("<H", fat, current * 2)[0]
            return bytes(recovered[:size])

        efi_dir = cluster_data(first_cluster(efi_entry))
        aweos_entry = next(
            entry
            for entry in directory_entries(efi_dir)
            if entry[:11] == b"AWEOS      "
        )
        aweos_dir = cluster_data(first_cluster(aweos_entry))
        kernel_entry = next(
            entry
            for entry in directory_entries(aweos_dir)
            if entry[:11] == b"KERNEL  EWI"
        )
        self.assertEqual(recover(kernel_entry), kernel_ewi)

        # The fallback loader is still present and intact alongside it.
        boot_entry = next(
            entry
            for entry in directory_entries(efi_dir)
            if entry[:11] == b"BOOT       "
        )
        boot_dir = cluster_data(first_cluster(boot_entry))
        loader_entry = next(
            entry
            for entry in directory_entries(boot_dir)
            if entry[:11] == b"BOOTX64 EFI"
        )
        self.assertEqual(recover(loader_entry), efi)


class Stage1StagingTests(unittest.TestCase):
    def test_kernel_load_span_is_pt_load_end_not_file_size(self):
        # Trailing non-load bytes (symtab/strtab in the real
        # kernel) are not staged by BIOS stage1.
        kernel = valid_kernel_elf(load_span=128) + b"\x00" * 4096
        self.assertEqual(BUILDER.kernel_load_span(kernel), 128)

    def test_kernel_load_span_refuses_span_past_staging_window(self):
        # One byte past the 0x8000..0x9F000 stage1 staging window
        # must fail the image build, not crash BIOS boot by
        # staging into the VGA aperture.
        limit = BUILDER.STAGE1_STAGING_LIMIT - BUILDER.STAGE1_STAGING_BASE
        self.assertEqual(
            BUILDER.kernel_load_span(valid_kernel_elf(load_span=limit)), limit
        )
        with self.assertRaises(ValueError):
            BUILDER.kernel_load_span(valid_kernel_elf(load_span=limit + 1))

    def test_stage1_fits_mbr_code_area_and_bootsector_patches_dap(self):
        # Stage1 shares its sector with the MBR partition table at
        # offset 446 in the GPT images; the fallback bytes and the
        # assembled bytes must both stay inside the code area.
        self.assertLessEqual(len(BUILDER.STAGE1_FALLBACK), BUILDER.STAGE1_MAX_BYTES)
        code, sec_off, lba_off = BUILDER.assemble_stage1()
        self.assertLessEqual(len(code), BUILDER.STAGE1_MAX_BYTES)
        bootsector = BUILDER.make_stage1_bootsector(64, 1175)
        self.assertEqual(len(bootsector), 512)
        self.assertEqual(bootsector[510:512], b"\x55\xaa")
        self.assertEqual(struct.unpack_from("<Q", bootsector, lba_off)[0], 64)
        self.assertEqual(struct.unpack_from("<H", bootsector, sec_off)[0], 1175)

    @unittest.skipUnless(
        all(shutil.which(tool) for tool in ("as", "ld", "objcopy", "nm")),
        "binutils not available to assemble stage1.s",
    )
    def test_stage1_fallback_matches_assembled_source(self):
        # The fallback is used silently when binutils is missing,
        # so it must not drift from boot/x86/bios/stage1.s.
        code, _, _ = BUILDER.assemble_stage1()
        self.assertEqual(code, BUILDER.STAGE1_FALLBACK)

    def test_stage1_over_mbr_code_area_refuses_to_build(self):
        oversized = (b"\x90" * (BUILDER.STAGE1_MAX_BYTES + 1), 0, 8)
        with unittest.mock.patch.object(
            BUILDER, "assemble_stage1", return_value=oversized
        ):
            with self.assertRaises(ValueError):
                BUILDER.make_stage1_bootsector(64, 1175)

    def test_kernel_load_span_refuses_malformed_program_headers(self):
        kernel = bytearray(valid_kernel_elf())
        struct.pack_into("<H", kernel, 0x38, 0)  # e_phnum = 0
        with self.assertRaises(ValueError):
            BUILDER.kernel_load_span(bytes(kernel))
        kernel = bytearray(valid_kernel_elf())
        struct.pack_into("<Q", kernel, 64 + 32, 10_000)  # p_filesz past EOF
        with self.assertRaises(ValueError):
            BUILDER.kernel_load_span(bytes(kernel))


class GptAweosDataPartitionTests(unittest.TestCase):
    def read_headers_and_entries(self, image):
        total_sectors = len(image) // 512

        def header(lba):
            data = bytearray(image[lba * 512:(lba + 1) * 512])
            self.assertEqual(data[0:8], b"EFI PART")
            stored = struct.unpack_from("<I", data, 16)[0]
            check = bytearray(data[:92])
            check[16:20] = b"\x00" * 4
            self.assertEqual(zlib.crc32(check) & 0xFFFFFFFF, stored)
            return data[:92]

        primary = header(1)
        backup = header(total_sectors - 1)
        entry_count = struct.unpack_from("<I", primary, 80)[0]
        entry_size = struct.unpack_from("<I", primary, 84)[0]
        entries_lba = struct.unpack_from("<Q", primary, 72)[0]
        span = entry_count * entry_size
        entries = image[entries_lba * 512:entries_lba * 512 + span]
        backup_entries_lba = struct.unpack_from("<Q", backup, 72)[0]
        self.assertEqual(
            entries,
            image[backup_entries_lba * 512:backup_entries_lba * 512 + span],
        )
        self.assertEqual(
            struct.unpack_from("<I", primary, 88)[0],
            zlib.crc32(entries) & 0xFFFFFFFF,
        )
        return primary, backup, entries

    def present_entries(self, entries):
        result = []
        for offset in range(0, len(entries), 128):
            entry = entries[offset:offset + 128]
            if any(entry):
                result.append(entry)
        return result

    def test_aweos_data_partition_type_guid_matches_kernel_constant(self):
        self.assertEqual(
            BUILDER.AWEOS_DATA_PARTITION_TYPE_GUID,
            bytes.fromhex('e005a15e0000a14eb7d39c2f5e3b1d0a'),
        )

    def test_disk_image_has_exactly_one_aweos_data_partition(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'img'
            BUILDER.build_gpt_fat_img(
                valid_kernel_elf(), valid_efi_application(),
                b"set timeout=0\n", str(path),
            )
            image = path.read_bytes()
        total_sectors = len(image) // 512
        primary, _, entries = self.read_headers_and_entries(image)
        esp_start, esp_end, aweos_start, aweos_end, backup_entries_lba = (
            BUILDER.gpt_layout(total_sectors)
        )
        self.assertEqual(backup_entries_lba, total_sectors - 33)
        self.assertEqual(
            struct.unpack_from("<Q", primary, 40)[0],
            BUILDER.GPT_FIRST_USABLE_LBA,
        )
        present = self.present_entries(entries)
        self.assertEqual(len(present), 2)
        esp, aweos = present
        self.assertEqual(esp[0:16], BUILDER.ESP_TYPE_GUID)
        self.assertEqual(aweos[0:16], BUILDER.AWEOS_DATA_PARTITION_TYPE_GUID)
        self.assertEqual(struct.unpack_from("<Q", esp, 32)[0], esp_start)
        self.assertEqual(struct.unpack_from("<Q", esp, 40)[0], esp_end)
        self.assertEqual(struct.unpack_from("<Q", aweos, 32)[0], aweos_start)
        self.assertEqual(struct.unpack_from("<Q", aweos, 40)[0], aweos_end)
        self.assertEqual((aweos_end - aweos_start + 1) % 8, 0)
        self.assertLessEqual(aweos_end, total_sectors - 34)
        data_name = 'AWEOS Data'.encode('utf-16le')
        self.assertEqual(aweos[56:56 + len(data_name)], data_name)
        # The AWEOS partition region stays zero: the image builder never
        # auto-formats storage (gate invariant 5).
        partition = image[aweos_start * 512:(aweos_end + 1) * 512]
        self.assertTrue(all(byte == 0 for byte in partition[:4096]))

    def test_empty_gpt_disk_is_valid_and_carries_aweos_partition(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'gpt.img'
            BUILDER.build_empty_gpt_disk(str(path))
            image = path.read_bytes()
        total_sectors = len(image) // 512
        mbr = image[:512]
        self.assertEqual(mbr[510:512], b"\x55\xaa")
        self.assertEqual(mbr[450], 0xEE)
        primary, backup, entries = self.read_headers_and_entries(image)
        _, _, aweos_start, aweos_end, _ = BUILDER.gpt_layout(total_sectors)
        aweos = [
            entry for entry in self.present_entries(entries)
            if entry[0:16] == BUILDER.AWEOS_DATA_PARTITION_TYPE_GUID
        ]
        self.assertEqual(len(aweos), 1)
        self.assertEqual(struct.unpack_from("<Q", aweos[0], 32)[0], aweos_start)
        self.assertEqual(struct.unpack_from("<Q", aweos[0], 40)[0], aweos_end)
        self.assertEqual((aweos_end - aweos_start + 1) % 8, 0)
        self.assertLessEqual(aweos_end, total_sectors - 34)
        self.assertEqual(
            struct.unpack_from("<Q", backup, 72)[0], total_sectors - 33
        )
        self.assertEqual(
            struct.unpack_from("<Q", backup, 24)[0], total_sectors - 1
        )

    def test_default_qemu_disk_fits_the_bounded_awefs_volume(self):
        total_sectors = 44 * 2048
        _, _, aweos_start, aweos_end, _ = BUILDER.gpt_layout(total_sectors)
        aweos_blocks = (aweos_end - aweos_start + 1) // 8
        self.assertEqual((aweos_end - aweos_start + 1) % 8, 0)
        self.assertGreaterEqual(aweos_blocks, 32)
        self.assertLessEqual(aweos_blocks, 4096)

    def test_empty_gpt_disk_refuses_tiny_disk(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'tiny.img'
            with self.assertRaises(ValueError):
                BUILDER.build_empty_gpt_disk(str(path), total_sectors=4096)


if __name__ == "__main__":
    unittest.main()
