#!/usr/bin/env python3
"""
AWEOS Image Builder
Generates:
1. dist/aweos-x86_64.iso (ISO-9660 El Torito bootable hybrid image)
2. dist/aweos-x86_64.img (GPT + FAT partitioned raw disk image with MBR bootloader)
3. dist/aweos-uefi.img (UEFI ESP disk image)
4. dist/aweos-bios.img (BIOS MBR disk image with kernel bootloader)
And copies them to build/ directory.
"""

import os
import sys
import struct
import shutil
import zlib
import subprocess
from pathlib import Path

SECTOR_SIZE_ISO = 2048
SECTOR_SIZE_DISK = 512

# Frozen AWEOS data-partition type GUID, on-disk (GPT) byte order.
# Canonical UUID: 5ea105e0-0000-4ea1-b7d3-9c2f5e3b1d0a; GPT stores the
# first three fields little-endian. Must match
# kernel::storage::AWEOS_DATA_PARTITION_TYPE_GUID byte for byte: the
# boot GPT scan grants storage only to a partition of exactly this
# type (docs/STORAGE_RUNTIME_NEXT_GATE.md).
AWEOS_DATA_PARTITION_TYPE_GUID = bytes.fromhex('e005a15e0000a14eb7d39c2f5e3b1d0a')
ESP_TYPE_GUID = bytes.fromhex('28732AC11FF8D211BA4B00A0C93EC93B')
GPT_ENTRY_ARRAY_LBA = 2
GPT_ENTRY_COUNT = 128
GPT_ENTRY_SIZE = 128
GPT_FIRST_USABLE_LBA = 2048
GPT_ESP_SECTORS = 55296  # 27 MiB ESP; the AWEOS partition follows and is
                         # aligned to complete 4 KiB AWEFS blocks.


def gpt_layout(total_sectors: int):
    """Validate and return (esp_start, esp_end, aweos_start, aweos_end,
    backup_entries_lba) for an AWEOS GPT disk image."""
    backup_entries_lba = total_sectors - 33
    esp_start = GPT_FIRST_USABLE_LBA
    esp_end = esp_start + GPT_ESP_SECTORS - 1
    aweos_start = esp_end + 1
    last_usable_lba = total_sectors - 34
    available_sectors = last_usable_lba - aweos_start + 1
    # The kernel's SectorBlockAdapter exposes complete 4096-byte blocks
    # only. Keep the GPT partition itself sector-aligned to that contract;
    # the final 0..7 usable sectors remain unallocated before backup GPT.
    aweos_sector_count = available_sectors - (available_sectors % 8)
    if aweos_sector_count < 1024:
        raise ValueError(
            f'disk of {total_sectors} sectors is too small for the ESP '
            'plus a usable, 4 KiB-aligned AWEOS data partition'
        )
    aweos_end = aweos_start + aweos_sector_count - 1
    return esp_start, esp_end, aweos_start, aweos_end, backup_entries_lba


def gpt_partition_entry(type_guid: bytes, unique_guid: bytes,
                        first_lba: int, last_lba: int, name: str) -> bytes:
    if len(type_guid) != 16 or len(unique_guid) != 16:
        raise ValueError('GPT GUIDs must be exactly 16 bytes')
    if first_lba < 1 or last_lba < first_lba:
        raise ValueError('invalid GPT partition bounds')
    entry = bytearray(GPT_ENTRY_SIZE)
    entry[0:16] = type_guid
    entry[16:32] = unique_guid
    struct.pack_into('<Q', entry, 32, first_lba)
    struct.pack_into('<Q', entry, 40, last_lba)
    entry[56:GPT_ENTRY_SIZE] = name.encode('utf-16le')[:72].ljust(72, b'\x00')
    return bytes(entry)


def build_gpt_metadata(total_sectors: int, entries, disk_guid: bytes):
    """Primary/backup GPT headers plus the zero-padded entry array for
    the given 128-byte partition entries; both headers CRC-valid and
    both entry arrays identical."""
    if len(disk_guid) != 16:
        raise ValueError('disk GUID must be exactly 16 bytes')
    if not 1 <= len(entries) <= GPT_ENTRY_COUNT:
        raise ValueError('GPT images must carry 1..128 partition entries')
    esp_start, esp_end, _, _, backup_entries_lba = gpt_layout(total_sectors)
    if esp_start < GPT_ENTRY_ARRAY_LBA + 1:
        raise ValueError('first usable LBA overlaps the GPT metadata')
    _ = (esp_start, esp_end)
    entry_array = bytearray(GPT_ENTRY_COUNT * GPT_ENTRY_SIZE)
    for index, entry in enumerate(entries):
        entry_array[index * GPT_ENTRY_SIZE:(index + 1) * GPT_ENTRY_SIZE] = entry

    header = bytearray(92)
    header[0:8] = b'EFI PART'
    header[8:12] = struct.pack('<I', 0x00010000)
    header[12:16] = struct.pack('<I', 92)
    header[24:32] = struct.pack('<Q', 1)
    header[32:40] = struct.pack('<Q', total_sectors - 1)
    header[40:48] = struct.pack('<Q', GPT_FIRST_USABLE_LBA)
    header[48:56] = struct.pack('<Q', total_sectors - 34)
    header[56:72] = disk_guid
    header[72:80] = struct.pack('<Q', GPT_ENTRY_ARRAY_LBA)
    header[80:84] = struct.pack('<I', GPT_ENTRY_COUNT)
    header[84:88] = struct.pack('<I', GPT_ENTRY_SIZE)
    header[88:92] = struct.pack('<I', zlib.crc32(entry_array) & 0xFFFFFFFF)
    header[16:20] = struct.pack('<I', zlib.crc32(header) & 0xFFFFFFFF)

    backup_header = bytearray(header)
    backup_header[24:32] = struct.pack('<Q', total_sectors - 1)
    backup_header[32:40] = struct.pack('<Q', 1)
    backup_header[72:80] = struct.pack('<Q', backup_entries_lba)
    backup_header[16:20] = b'\x00' * 4
    backup_header[16:20] = struct.pack(
        '<I', zlib.crc32(backup_header) & 0xFFFFFFFF
    )
    return bytes(header), bytes(entry_array), bytes(backup_header)

# Assembled boot/x86/bios/stage1.s (438 bytes), used only when
# as/ld/objcopy are unavailable. Regenerate whenever stage1.s
# changes, including the dap_sectors/dap_lba offsets returned by
# assemble_stage1's fallback path; a unit test fails on drift.
STAGE1_FALLBACK = (
    b'\xea\x05|\x00\x00\xfa1\xc0\x8e\xd8\x8e\xc0\x8e\xd0\xbc\x00'
    b'|\xfb\x88\x16\\}\x80\xfa\xe0r\x0b\xc6\x06\x94}\x07'
    b'\xc7\x06\x92}\x10\x00\xb6\x03\xbep}\xb9\x05\x00\xac\x88'
    b'\xc2\xac\xee\xe2\xf9\xbe]}\xe8K\x00\xa1\x8c}\xa3\x8e'
    b'}\x83>\x8e}\x00tl\xa1\x8e};\x06\x92}v'
    b'\x03\xa1\x92}\xa3~}\xa3\x90}\xbe|}\x8a\x16\\'
    b'}\xb4B\xcd\x13s1\xb0E\xe8\t\x00\xb8E\x0e\xcd'
    b'\x10\xfa\xf4\xeb\xfcRP\xba\xfd\x03\xec\xa8 t\xf8X'
    b'\xba\xf8\x03\xeeZ\xc3\xac\x08\xc0t\x0c\xe8\xe7\xff\xb4\x0e'
    b'\xbb\x07\x00\xcd\x10\xeb\xef\xc3\xa1\x90})\x06\x8e}\x01'
    b'\x06\x84}\x83\x16\x86}\x00\x8a\x0e\x94}\xd3\xe0\x01\x06'
    b'\x82}\xeb\x8d\xb0L\xe8\xbc\xff\xfa\xe4\x92$\xfe\x0c\x02'
    b'\xe6\x92\x0f\x01\x16\xb0}\x0f \xc0f\x83\xc8\x01\x0f"'
    b'\xc0\xea\xd6|\x08\x00f\xb8\x10\x00\x8e\xd8\x8e\xc0\x8e\xe0'
    b'\x8e\xe8\x8e\xd0\xbc\x00|\x00\x00\xfc\xbd\x00\x80\x00\x00\x81'
    b'}\x00\x7fELFuF\x8b] \x01\xeb\x0f\xb7U'
    b'6\x0f\xb7M8\x85\xc9t%QS\x83;\x01u\x17'
    b'\x8bs\x08\x01\xee\x8b{\x18\x8bK \xf3\xa4\x8bK('
    b'+K 1\xc0\xf3\xaa[Y\x01\xd3I\xeb\xd7\xb0J'
    b'\xe8\x14\x00\x00\x001\xc01\xdb\x8bM\x18\xff\xe1\xb0!'
    b'\xe8\x04\x00\x00\x00\xfa\xf4\xeb\xf5RPf\xba\xfd\x03\xec'
    b'\xa8 t\xf7Xf\xba\xf8\x03\xeeZ\xc3\x00Boo'
    b'ting AWEOS...\r\n\x00'
    b'\xf9\x00\xfb\x80\xf8\x03\xf9\x00\xfb\x03\x90\x90\x10\x00\x00\x00'
    b'\x00\x00\x00\x08\x10\x00\x00\x00\x00\x00\x00\x00\x00\x02\x00\x00'
    b'\x00\x00@\x00\x05\x90f\x90\x00\x00\x00\x00\x00\x00\x00\x00'
    b'\xff\xff\x00\x00\x00\x9a\xcf\x00\xff\xff\x00\x00\x00\x92\xcf\x00'
    b'\x17\x00\x98}\x00\x00'
)

def assemble_stage1():
    root = Path(__file__).resolve().parent.parent
    stage1_s = root / 'boot' / 'x86' / 'bios' / 'stage1.s'
    build_dir = root / 'build'
    stage1_o = build_dir / 'stage1.o'
    stage1_elf = build_dir / 'stage1.elf'
    stage1_bin = build_dir / 'stage1.bin'

    if stage1_s.exists() and shutil.which('as') and shutil.which('ld') and shutil.which('objcopy'):
        try:
            subprocess.run(['as', '--32', str(stage1_s), '-o', str(stage1_o)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            subprocess.run(['ld', '-m', 'elf_i386', '--Ttext', '0x7C00', str(stage1_o), '-o', str(stage1_elf)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            subprocess.run(['objcopy', '-O', 'binary', str(stage1_elf), str(stage1_bin)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

            nm_out = subprocess.check_output(['nm', str(stage1_elf)], text=True)
            sec_off, lba_off = None, None
            for line in nm_out.splitlines():
                parts = line.strip().split()
                if len(parts) >= 3:
                    addr = int(parts[0], 16) - 0x7C00
                    if parts[2] == 'dap_sectors':
                        sec_off = addr
                    elif parts[2] == 'dap_lba':
                        lba_off = addr

            if stage1_bin.exists() and sec_off is not None and lba_off is not None:
                bin_bytes = stage1_bin.read_bytes()
                stage1_o.unlink(missing_ok=True)
                stage1_elf.unlink(missing_ok=True)
                stage1_bin.unlink(missing_ok=True)
                return bin_bytes, sec_off, lba_off
        except Exception:
            pass

    return STAGE1_FALLBACK, 396, 388

# Stage1 shares its sector with the MBR partition table at offset
# 446 in the GPT disk images, so code+data must end before it;
# growing past it would silently corrupt the GDT/strings there
# (the ISO boot sector alone would still work). Fail the build.
STAGE1_MAX_BYTES = 446


def make_stage1_bootsector(start_lba: int, sector_count: int) -> bytearray:
    code_bytes, sec_off, lba_off = assemble_stage1()
    if len(code_bytes) > STAGE1_MAX_BYTES:
        raise ValueError(
            f'BIOS stage1 is {len(code_bytes)} bytes, over the '
            f'{STAGE1_MAX_BYTES}-byte MBR code area before the '
            'partition table at offset 446'
        )
    code = bytearray(code_bytes)
    if len(code) < 512:
        code.extend(b'\x00' * (512 - len(code)))

    # Patch DAP sector count and DAP LBA at dynamic symbol offsets
    struct.pack_into('<H', code, sec_off, min(sector_count, 65535))
    struct.pack_into('<Q', code, lba_off, start_lba)

    code[510:512] = b'\x55\xAA'
    return code

def pad_to_sector(data: bytearray, sector_size: int) -> bytearray:
    rem = len(data) % sector_size
    if rem != 0:
        data.extend(b'\x00' * (sector_size - rem))
    return data


def validate_kernel_elf(data: bytes):
    """Reject empty, non-ELF and non-x86_64 kernel artifacts."""
    if len(data) < 64 or data[:4] != b'\x7fELF':
        raise ValueError('kernel artifact is missing a valid ELF header')
    if data[4] != 2 or data[5] != 1:
        raise ValueError('kernel artifact must be little-endian ELF64')
    machine = struct.unpack_from('<H', data, 18)[0]
    if machine != 0x3E:
        raise ValueError(f'kernel ELF machine must be x86_64 (0x3e), got 0x{machine:04x}')


# BIOS stage1 stages the kernel ELF at 0x8000 in conventional
# memory (boot/x86/bios/stage1.s): above the boot sector/stack at
# 0x7C00, below the VGA aperture at 0xA0000 which does not store
# bytes. 0x9F000 leaves the usual EBDA reserve untouched. Stage1
# only needs the PT_LOAD span (symtab/strtab are never staged),
# so the image builder patches dap_sectors for that span and
# refuses to build an image whose span no longer fits: kernel
# growth past the window must fail here, loudly, instead of
# silently staging the .data tail into VGA memory and crashing
# BIOS/ISO boot (observed 2026-12-17 when the span crossed the
# old 0x10000 staging window).
STAGE1_STAGING_BASE = 0x8000
STAGE1_STAGING_LIMIT = 0x9F000


def kernel_load_span(data: bytes) -> int:
    """Bytes of the kernel ELF stage1 must stage: the end of the
    last PT_LOAD segment's file contents. Fail closed on a
    malformed program-header table or a span that does not fit
    the stage1 staging window."""
    validate_kernel_elf(data)
    phoff = struct.unpack_from('<Q', data, 0x20)[0]
    phentsize = struct.unpack_from('<H', data, 0x36)[0]
    phnum = struct.unpack_from('<H', data, 0x38)[0]
    if phnum == 0 or phentsize < 56 or phoff + phnum * phentsize > len(data):
        raise ValueError('kernel ELF program-header table is missing or truncated')
    span = 0
    for index in range(phnum):
        header = phoff + index * phentsize
        p_type = struct.unpack_from('<I', data, header)[0]
        if p_type != 1:  # PT_LOAD
            continue
        p_offset = struct.unpack_from('<Q', data, header + 8)[0]
        p_filesz = struct.unpack_from('<Q', data, header + 32)[0]
        if p_offset + p_filesz > len(data):
            raise ValueError('kernel PT_LOAD segment extends past the ELF file')
        span = max(span, p_offset + p_filesz)
    if span == 0:
        raise ValueError('kernel ELF has no PT_LOAD segment to stage')
    if STAGE1_STAGING_BASE + span > STAGE1_STAGING_LIMIT:
        raise ValueError(
            f'kernel PT_LOAD span {span} bytes does not fit the BIOS stage1 '
            f'staging window {STAGE1_STAGING_BASE:#x}..{STAGE1_STAGING_LIMIT:#x}; '
            'stage1 needs a chunked loader before the kernel grows further'
        )
    return span


def validate_efi_application(data: bytes):
    """Require an x86_64 PE32+ EFI application, never a placeholder stub."""
    if len(data) < 0xA0 or data[:2] != b'MZ':
        raise ValueError('UEFI loader is missing a valid DOS/PE header')
    pe_offset = struct.unpack_from('<I', data, 0x3C)[0]
    optional_offset = pe_offset + 24
    if pe_offset + 4 + 20 > len(data) or data[pe_offset:pe_offset + 4] != b'PE\x00\x00':
        raise ValueError('UEFI loader is missing a valid PE signature')
    machine = struct.unpack_from('<H', data, pe_offset + 4)[0]
    optional_size = struct.unpack_from('<H', data, pe_offset + 20)[0]
    if optional_size < 70 or optional_offset + optional_size > len(data):
        raise ValueError('UEFI loader PE optional header is truncated')
    magic = struct.unpack_from('<H', data, optional_offset)[0]
    subsystem = struct.unpack_from('<H', data, optional_offset + 68)[0]
    if machine != 0x8664 or magic != 0x20B or subsystem != 10:
        raise ValueError(
            'UEFI loader must be x86_64 PE32+ EFI application '
            f'(machine=0x{machine:04x}, magic=0x{magic:04x}, subsystem={subsystem})'
        )


def _fat16_dir_entry(short_name: bytes, attributes: int, cluster: int, size: int = 0) -> bytes:
    if len(short_name) != 11:
        raise ValueError('FAT16 short names must contain exactly 11 bytes')
    entry = bytearray(32)
    entry[:11] = short_name
    entry[11] = attributes
    struct.pack_into('<H', entry, 26, cluster)
    struct.pack_into('<I', entry, 28, size)
    return bytes(entry)


def populate_fat16_esp(fat_bytes: bytearray, efi_loader_bytes: bytes,
                       kernel_ewi_bytes: bytes = None):
    """Populate a FAT16 ESP with EFI/BOOT/BOOTX64.EFI and a root README.

    When kernel_ewi_bytes is given, also place it at the loader's reserved
    path EFI/AWEOS/KERNEL.EWI. The default (None) preserves the production
    image, which ships no kernel image and boots fail-closed.
    """
    validate_efi_application(efi_loader_bytes)
    if kernel_ewi_bytes is not None and len(kernel_ewi_bytes) == 0:
        raise ValueError('KERNEL.EWI must not be empty')

    bytes_per_sector = 512
    sectors_per_cluster = 4
    cluster_size = bytes_per_sector * sectors_per_cluster
    fat_sectors = 64
    root_dir_sectors = 32
    data_area_sector = 1 + 2 * fat_sectors + root_dir_sectors
    data_area_offset = data_area_sector * bytes_per_sector
    if len(fat_bytes) < data_area_offset + 8 * cluster_size:
        raise ValueError('FAT16 ESP is too small for the boot directory and EFI loader')

    efi_cluster_count = (len(efi_loader_bytes) + cluster_size - 1) // cluster_size
    first_efi_cluster = 5
    last_efi_cluster = first_efi_cluster + efi_cluster_count - 1
    # Optional EFI/AWEOS directory (one cluster) plus the KERNEL.EWI chain,
    # allocated after the loader chain so the production layout is unchanged.
    aweos_dir_cluster = None
    first_ewi_cluster = None
    ewi_cluster_count = 0
    last_cluster = last_efi_cluster
    if kernel_ewi_bytes is not None:
        aweos_dir_cluster = last_efi_cluster + 1
        ewi_cluster_count = (len(kernel_ewi_bytes) + cluster_size - 1) // cluster_size
        first_ewi_cluster = aweos_dir_cluster + 1
        last_cluster = first_ewi_cluster + ewi_cluster_count - 1
    fat_capacity = (fat_sectors * bytes_per_sector) // 2
    if last_cluster >= min(fat_capacity, 0xFFF0):
        raise ValueError('UEFI loader/KERNEL.EWI is too large for the FAT16 volume')
    if data_area_offset + (last_cluster - 1) * cluster_size > len(fat_bytes):
        raise ValueError('UEFI loader/KERNEL.EWI does not fit in the ESP data area')

    fat = bytearray(fat_sectors * bytes_per_sector)

    def set_fat_entry(cluster: int, value: int):
        struct.pack_into('<H', fat, cluster * 2, value)

    set_fat_entry(0, 0xFFF8)
    set_fat_entry(1, 0xFFFF)
    set_fat_entry(2, 0xFFFF)  # EFI directory
    set_fat_entry(3, 0xFFFF)  # BOOT directory
    set_fat_entry(4, 0xFFFF)  # README.TXT
    for index in range(efi_cluster_count):
        cluster = first_efi_cluster + index
        next_cluster = cluster + 1 if index + 1 < efi_cluster_count else 0xFFFF
        set_fat_entry(cluster, next_cluster)
    if kernel_ewi_bytes is not None:
        set_fat_entry(aweos_dir_cluster, 0xFFFF)  # EFI/AWEOS directory
        for index in range(ewi_cluster_count):
            cluster = first_ewi_cluster + index
            next_cluster = cluster + 1 if index + 1 < ewi_cluster_count else 0xFFFF
            set_fat_entry(cluster, next_cluster)

    fat_bytes[bytes_per_sector:bytes_per_sector + len(fat)] = fat
    second_fat = bytes_per_sector + len(fat)
    fat_bytes[second_fat:second_fat + len(fat)] = fat

    root_dir = bytearray(root_dir_sectors * bytes_per_sector)
    root_dir[0:32] = _fat16_dir_entry(b'AWEOS_BOOT ', 0x08, 0)
    readme = b'AWEOS CellKernel UEFI system partition.\n'
    root_dir[32:64] = _fat16_dir_entry(b'README  TXT', 0x20, 4, len(readme))
    root_dir[64:96] = _fat16_dir_entry(b'EFI        ', 0x10, 2)
    root_dir_offset = (1 + 2 * fat_sectors) * bytes_per_sector
    fat_bytes[root_dir_offset:root_dir_offset + len(root_dir)] = root_dir

    efi_dir = bytearray(cluster_size)
    efi_dir[0:32] = _fat16_dir_entry(b'.          ', 0x10, 2)
    efi_dir[32:64] = _fat16_dir_entry(b'..         ', 0x10, 0)
    efi_dir[64:96] = _fat16_dir_entry(b'BOOT       ', 0x10, 3)
    if kernel_ewi_bytes is not None:
        efi_dir[96:128] = _fat16_dir_entry(b'AWEOS      ', 0x10, aweos_dir_cluster)
    fat_bytes[data_area_offset:data_area_offset + cluster_size] = efi_dir

    boot_dir = bytearray(cluster_size)
    boot_dir[0:32] = _fat16_dir_entry(b'.          ', 0x10, 3)
    boot_dir[32:64] = _fat16_dir_entry(b'..         ', 0x10, 2)
    boot_dir[64:96] = _fat16_dir_entry(
        b'BOOTX64 EFI', 0x20, first_efi_cluster, len(efi_loader_bytes)
    )
    boot_dir_offset = data_area_offset + cluster_size
    fat_bytes[boot_dir_offset:boot_dir_offset + cluster_size] = boot_dir

    readme_offset = data_area_offset + 2 * cluster_size
    fat_bytes[readme_offset:readme_offset + len(readme)] = readme

    for index in range(efi_cluster_count):
        cluster = first_efi_cluster + index
        source_start = index * cluster_size
        source_end = min(source_start + cluster_size, len(efi_loader_bytes))
        target_offset = data_area_offset + (cluster - 2) * cluster_size
        fat_bytes[target_offset:target_offset + source_end - source_start] = (
            efi_loader_bytes[source_start:source_end]
        )

    if kernel_ewi_bytes is not None:
        aweos_dir = bytearray(cluster_size)
        aweos_dir[0:32] = _fat16_dir_entry(b'.          ', 0x10, aweos_dir_cluster)
        aweos_dir[32:64] = _fat16_dir_entry(b'..         ', 0x10, 2)
        aweos_dir[64:96] = _fat16_dir_entry(
            b'KERNEL  EWI', 0x20, first_ewi_cluster, len(kernel_ewi_bytes)
        )
        aweos_dir_offset = data_area_offset + (aweos_dir_cluster - 2) * cluster_size
        fat_bytes[aweos_dir_offset:aweos_dir_offset + cluster_size] = aweos_dir
        for index in range(ewi_cluster_count):
            cluster = first_ewi_cluster + index
            source_start = index * cluster_size
            source_end = min(source_start + cluster_size, len(kernel_ewi_bytes))
            target_offset = data_area_offset + (cluster - 2) * cluster_size
            fat_bytes[target_offset:target_offset + source_end - source_start] = (
                kernel_ewi_bytes[source_start:source_end]
            )

def u32_both(val: int) -> bytes:
    return struct.pack('<I', val) + struct.pack('>I', val)

def u16_both(val: int) -> bytes:
    return struct.pack('<H', val) + struct.pack('>H', val)

def iso_date_time() -> bytes:
    return bytes([126, 8, 19, 12, 0, 0, 0])

def make_directory_record(extent_sector: int, data_len: int, name: str, is_dir: bool = False) -> bytes:
    encoded_name = name.encode('ascii')
    name_len = len(encoded_name)
    rec_len = 33 + name_len
    if rec_len % 2 != 0:
        rec_len += 1

    flags = 0x02 if is_dir else 0x00
    rec = bytearray()
    rec.append(rec_len)
    rec.append(0)
    rec.extend(u32_both(extent_sector))
    rec.extend(u32_both(data_len))
    rec.extend(iso_date_time())
    rec.append(flags)
    rec.append(0)
    rec.append(0)
    rec.extend(u16_both(1))
    rec.append(name_len)
    rec.extend(encoded_name)
    if len(rec) < rec_len:
        rec.extend(b'\x00' * (rec_len - len(rec)))
    return bytes(rec)

def build_iso(kernel_bytes: bytes, efi_loader_bytes: bytes, grub_cfg_bytes: bytes, out_path: str):
    iso = bytearray(32768) # Sectors 0-15 reserved
    current_sector = 23 # Sector 23 is Stage1 El Torito Boot Sector

    stage1_sector = current_sector
    current_sector += 1

    kernel_sector = current_sector
    kernel_len = len(kernel_bytes)
    kernel_disk_sectors = (kernel_len + SECTOR_SIZE_DISK - 1) // SECTOR_SIZE_DISK
    kernel_iso_sectors = (kernel_len + SECTOR_SIZE_ISO - 1) // SECTOR_SIZE_ISO
    current_sector += kernel_iso_sectors

    efi_sector = current_sector
    efi_len = len(efi_loader_bytes)
    current_sector += (efi_len + SECTOR_SIZE_ISO - 1) // SECTOR_SIZE_ISO

    grub_sector = current_sector
    grub_len = len(grub_cfg_bytes)
    current_sector += (grub_len + SECTOR_SIZE_ISO - 1) // SECTOR_SIZE_ISO

    total_sectors = current_sector

    # Sector 16: Primary Volume Descriptor
    pvd = bytearray(SECTOR_SIZE_ISO)
    pvd[0] = 1
    pvd[1:6] = b'CD001'
    pvd[6] = 1
    pvd[8:40] = b'AWEOS                           '
    pvd[40:72] = b'AWEOS_BOOT                      '
    pvd[80:88] = u32_both(total_sectors)
    pvd[120:124] = u16_both(SECTOR_SIZE_ISO)
    pvd[132:140] = u32_both(10)
    pvd[140:144] = struct.pack('<I', 18)
    pvd[148:152] = struct.pack('>I', 18)
    pvd[156:190] = make_directory_record(20, SECTOR_SIZE_ISO, '\x00', is_dir=True)
    pvd[190:318] = b'AWEOS_PUBLISHER                 '.ljust(128, b' ')

    # Sector 17: El Torito Boot Record Volume Descriptor
    boot_rec = bytearray(SECTOR_SIZE_ISO)
    boot_rec[0] = 0
    boot_rec[1:6] = b'CD001'
    boot_rec[6] = 1
    boot_rec[7:39] = b'EL TORITO SPECIFICATION'.ljust(32, b'\x00')
    boot_rec[71:75] = struct.pack('<I', 19) # Boot Catalog LBA = sector 19

    # Sector 18: Volume Descriptor Set Terminator
    term = bytearray(SECTOR_SIZE_ISO)
    term[0] = 255
    term[1:6] = b'CD001'
    term[6] = 1

    # Sector 19: Boot Catalog
    boot_catalog = bytearray(SECTOR_SIZE_ISO)
    val_entry = bytearray(32)
    val_entry[0] = 0x01
    val_entry[1] = 0x00
    val_entry[4:28] = b'AWEOS BOOT              '
    val_entry[30] = 0x55
    val_entry[31] = 0xAA

    word_sum = 0
    for i in range(0, 32, 2):
        if i != 28:
            word = struct.unpack_from('<H', val_entry, i)[0]
            word_sum += word
    checksum = (0x10000 - (word_sum & 0xFFFF)) & 0xFFFF
    struct.pack_into('<H', val_entry, 28, checksum)

    init_entry = bytearray(32)
    init_entry[0] = 0x88 # Bootable
    init_entry[1] = 0x00 # No Emulation
    struct.pack_into('<H', init_entry, 6, 4) # 4 512-byte sectors (2KB)
    struct.pack_into('<I', init_entry, 8, stage1_sector) # Load RBA = sector 23

    boot_catalog[0:32] = val_entry
    boot_catalog[32:64] = init_entry

    # Sector 20: Root Directory
    root_dir_data = bytearray()
    root_dir_data.extend(make_directory_record(20, SECTOR_SIZE_ISO, '\x00', is_dir=True))
    root_dir_data.extend(make_directory_record(20, SECTOR_SIZE_ISO, '\x01', is_dir=True))
    root_dir_data.extend(make_directory_record(21, SECTOR_SIZE_ISO, 'BOOT', is_dir=True))
    root_dir_data.extend(make_directory_record(22, SECTOR_SIZE_ISO, 'EFI', is_dir=True))
    pad_to_sector(root_dir_data, SECTOR_SIZE_ISO)

    # Sector 21: BOOT Directory
    boot_dir_data = bytearray()
    boot_dir_data.extend(make_directory_record(21, SECTOR_SIZE_ISO, '\x00', is_dir=True))
    boot_dir_data.extend(make_directory_record(20, SECTOR_SIZE_ISO, '\x01', is_dir=True))
    boot_dir_data.extend(make_directory_record(kernel_sector, kernel_len, 'AWEOS;1'))
    boot_dir_data.extend(make_directory_record(grub_sector, grub_len, 'GRUB.CFG;1'))
    pad_to_sector(boot_dir_data, SECTOR_SIZE_ISO)

    # Sector 22: EFI Directory
    efi_dir_data = bytearray()
    efi_dir_data.extend(make_directory_record(22, SECTOR_SIZE_ISO, '\x00', is_dir=True))
    efi_dir_data.extend(make_directory_record(20, SECTOR_SIZE_ISO, '\x01', is_dir=True))
    efi_dir_data.extend(make_directory_record(efi_sector, efi_len, 'BOOTX64.EFI;1'))
    pad_to_sector(efi_dir_data, SECTOR_SIZE_ISO)

    # Sector 23: Stage1 Boot sector (El Torito No-Emulation)
    # CD INT 13h extended reads address 2048-byte sectors, so patch
    # the DAP LBA/count in ISO sector units (stage1 detects the CD
    # boot drive and advances its buffer by 2048 bytes per sector).
    # Stage1 stages only the PT_LOAD span, not the whole ELF file.
    kernel_cd_sectors = (kernel_load_span(kernel_bytes) + SECTOR_SIZE_ISO - 1) // SECTOR_SIZE_ISO
    stage1_boot = make_stage1_bootsector(kernel_sector, kernel_cd_sectors)
    pad_to_sector(stage1_boot, SECTOR_SIZE_ISO)

    # Assembly of ISO image
    iso.extend(pvd)
    iso.extend(boot_rec)
    iso.extend(term)
    iso.extend(boot_catalog)
    iso.extend(root_dir_data)
    iso.extend(boot_dir_data)
    iso.extend(efi_dir_data)
    iso.extend(stage1_boot)

    k_data = bytearray(kernel_bytes)
    pad_to_sector(k_data, SECTOR_SIZE_ISO)
    iso.extend(k_data)

    e_data = bytearray(efi_loader_bytes)
    pad_to_sector(e_data, SECTOR_SIZE_ISO)
    iso.extend(e_data)

    g_data = bytearray(grub_cfg_bytes)
    pad_to_sector(g_data, SECTOR_SIZE_ISO)
    iso.extend(g_data)

    with open(out_path, 'wb') as f:
        f.write(iso)
    print(f"Created ISO image: {out_path} ({len(iso)} bytes)")

def build_gpt_fat_img(kernel_bytes: bytes, efi_loader_bytes: bytes, grub_cfg_bytes: bytes, out_path: str,
                      kernel_ewi_bytes: bytes = None):
    validate_kernel_elf(kernel_bytes)
    validate_efi_application(efi_loader_bytes)
    total_sectors = 65536
    image = bytearray(total_sectors * SECTOR_SIZE_DISK)

    kernel_len = len(kernel_bytes)
    # Stage1 stages only the PT_LOAD span, not the whole ELF file.
    kernel_disk_sectors = (kernel_load_span(kernel_bytes) + SECTOR_SIZE_DISK - 1) // SECTOR_SIZE_DISK
    kernel_lba = 64

    # Sector 0: MBR + Stage1 Boot Sector
    stage1 = make_stage1_bootsector(kernel_lba, kernel_disk_sectors)

    # Protective GPT partition entry at 0x1BE (446)
    stage1[446] = 0x00
    stage1[447:450] = b'\x00\x02\x00'
    stage1[450] = 0xEE
    stage1[451:454] = b'\xFF\xFF\xFF'
    stage1[454:458] = struct.pack('<I', 1)
    stage1[458:462] = struct.pack('<I', total_sectors - 1)
    stage1[510:512] = b'\x55\xAA'
    image[0:512] = stage1

    # Embed Kernel Payload at LBA 64
    kernel_offset = kernel_lba * SECTOR_SIZE_DISK
    image[kernel_offset:kernel_offset + len(kernel_bytes)] = kernel_bytes

    esp_start, esp_end, aweos_start, aweos_end, backup_entries_lba = gpt_layout(
        total_sectors
    )
    part_start_lba = esp_start
    part_end_lba = esp_end
    part_sectors = esp_end - esp_start + 1

    esp_unique_guid = bytes.fromhex('112233445566778899AABBCCDDEEFF00')
    aweos_unique_guid = bytes.fromhex('00112233445566778899AABBCCDDEEFF')
    disk_guid = bytes([0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88])
    entries = [
        gpt_partition_entry(
            ESP_TYPE_GUID, esp_unique_guid, esp_start, esp_end,
            'EFI System Partition',
        ),
        gpt_partition_entry(
            AWEOS_DATA_PARTITION_TYPE_GUID, aweos_unique_guid,
            aweos_start, aweos_end, 'AWEOS Data',
        ),
    ]
    gpt_header, gpt_entries, backup_header = build_gpt_metadata(
        total_sectors, entries, disk_guid
    )

    image[512:604] = gpt_header
    image[1024:1024 + len(gpt_entries)] = gpt_entries

    # GPT requires a backup partition-entry array and header at the end of disk.
    backup_entries_offset = backup_entries_lba * SECTOR_SIZE_DISK
    image[backup_entries_offset:backup_entries_offset + len(gpt_entries)] = gpt_entries
    backup_header_offset = (total_sectors - 1) * SECTOR_SIZE_DISK
    image[backup_header_offset:backup_header_offset + len(backup_header)] = backup_header

    fat_offset = part_start_lba * SECTOR_SIZE_DISK
    fat_bytes = bytearray(part_sectors * SECTOR_SIZE_DISK)

    bpb = bytearray(512)
    bpb[0:3] = b'\xEB\x3C\x90'
    bpb[3:11] = b'AWEOS1.0'
    bpb[11:13] = struct.pack('<H', 512)
    bpb[13] = 4
    bpb[14:16] = struct.pack('<H', 1)
    bpb[16] = 2
    bpb[17:19] = struct.pack('<H', 512)
    bpb[19:21] = struct.pack('<H', 0)
    bpb[21] = 0xF8
    bpb[22:24] = struct.pack('<H', 64)
    bpb[24:26] = struct.pack('<H', 32)
    bpb[26:28] = struct.pack('<H', 64)
    bpb[28:32] = struct.pack('<I', part_start_lba)
    bpb[32:36] = struct.pack('<I', part_sectors)
    bpb[36] = 0x80
    bpb[38] = 0x29
    bpb[39:43] = struct.pack('<I', 0x12345678)
    bpb[43:54] = b'AWEOS_BOOT '
    bpb[54:62] = b'FAT16   '
    bpb[510:512] = b'\x55\xAA'
    fat_bytes[0:512] = bpb

    populate_fat16_esp(fat_bytes, efi_loader_bytes, kernel_ewi_bytes)

    image[fat_offset:fat_offset + len(fat_bytes)] = fat_bytes

    with open(out_path, 'wb') as f:
        f.write(image)
    print(f"Created disk image: {out_path} ({len(image)} bytes)")

def build_empty_gpt_disk(out_path: str, total_sectors: int = 44 * 2048):
    """Standalone GPT test disk for CI/QEMU: protective MBR, an
    unformatted ESP entry and exactly one AWEOS data partition, with
    CRC-valid primary/backup headers and identical entry arrays. Needs
    no kernel or loader artifacts, so CI can generate it before any
    build. The AWEOS partition region stays zero: nothing here formats
    storage (gate invariant 5)."""
    esp_start, esp_end, aweos_start, aweos_end, backup_entries_lba = gpt_layout(
        total_sectors
    )
    image = bytearray(total_sectors * SECTOR_SIZE_DISK)
    mbr = bytearray(SECTOR_SIZE_DISK)
    mbr[446] = 0x00
    mbr[447:450] = b'\x00\x02\x00'
    mbr[450] = 0xEE
    mbr[451:454] = b'\xFF\xFF\xFF'
    struct.pack_into('<I', mbr, 454, 1)
    struct.pack_into('<I', mbr, 458, total_sectors - 1)
    mbr[510:512] = b'\x55\xAA'
    image[0:SECTOR_SIZE_DISK] = mbr
    entries = [
        gpt_partition_entry(
            ESP_TYPE_GUID,
            bytes.fromhex('112233445566778899AABBCCDDEEFF00'),
            esp_start, esp_end, 'EFI System Partition',
        ),
        gpt_partition_entry(
            AWEOS_DATA_PARTITION_TYPE_GUID,
            bytes.fromhex('00112233445566778899AABBCCDDEEFF'),
            aweos_start, aweos_end, 'AWEOS Data',
        ),
    ]
    gpt_header, gpt_entries, backup_header = build_gpt_metadata(
        total_sectors, entries, bytes(range(16))
    )
    image[512:604] = gpt_header
    image[1024:1024 + len(gpt_entries)] = gpt_entries
    backup_entries_offset = backup_entries_lba * SECTOR_SIZE_DISK
    image[backup_entries_offset:backup_entries_offset + len(gpt_entries)] = gpt_entries
    backup_header_offset = (total_sectors - 1) * SECTOR_SIZE_DISK
    image[backup_header_offset:backup_header_offset + len(backup_header)] = backup_header
    with open(out_path, 'wb') as f:
        f.write(image)
    print(
        f'Created GPT test disk: {out_path} ({len(image)} bytes) '
        f'ESP={esp_start}..{esp_end} '
        f'AWEOS_DATA={aweos_start}..{aweos_end} '
        f'aweos_sectors={aweos_end - aweos_start + 1}'
    )


def main():
    args = sys.argv[1:]
    if '--test-gpt-disk' in args:
        index = args.index('--test-gpt-disk')
        if index + 1 >= len(args):
            raise SystemExit('--test-gpt-disk requires an output path')
        out_path = args[index + 1]
        total_sectors = 44 * 2048
        if '--size-mib' in args:
            size_index = args.index('--size-mib')
            if size_index + 1 >= len(args):
                raise SystemExit('--size-mib requires a value')
            total_sectors = int(args[size_index + 1]) * 2048
        build_empty_gpt_disk(out_path, total_sectors)
        return

    root = Path(__file__).resolve().parent.parent
    out_dir = root / 'dist'
    build_dir = root / 'build'
    out_dir.mkdir(parents=True, exist_ok=True)
    build_dir.mkdir(parents=True, exist_ok=True)

    kernel_path = root / 'target' / 'x86_64-unknown-none' / 'release' / 'aweos'
    efi_loader_path = root / 'target' / 'x86_64-unknown-uefi' / 'release' / 'aweloader.efi'

    if not kernel_path.is_file():
        raise SystemExit(f"Missing x86_64 kernel artifact: {kernel_path}")
    kernel_bytes = kernel_path.read_bytes()
    try:
        validate_kernel_elf(kernel_bytes)
    except ValueError as error:
        raise SystemExit(f"Invalid kernel artifact: {error}") from error

    if not efi_loader_path.is_file():
        raise SystemExit(f"Missing x86_64 UEFI application: {efi_loader_path}")
    efi_loader_bytes = efi_loader_path.read_bytes()
    try:
        validate_efi_application(efi_loader_bytes)
    except ValueError as error:
        raise SystemExit(f"Invalid UEFI application: {error}") from error

    grub_cfg_path = root / 'kernel-bin' / 'grub.cfg'
    if not grub_cfg_path.is_file():
        raise SystemExit(f"Missing GRUB configuration: {grub_cfg_path}")
    grub_cfg = grub_cfg_path.read_bytes()

    iso_path = out_dir / 'aweos-x86_64.iso'
    img_path = out_dir / 'aweos-x86_64.img'
    uefi_img_path = out_dir / 'aweos-uefi.img'
    bios_img_path = out_dir / 'aweos-bios.img'
    efi_path = out_dir / 'BOOTX64.EFI'

    efi_path.write_bytes(efi_loader_bytes)

    if shutil.which('grub-mkrescue') and shutil.which('xorriso') and kernel_path.exists():
        iso_root = out_dir / 'iso'
        grub_dir = iso_root / 'boot' / 'grub'
        grub_dir.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(kernel_path, iso_root / 'boot' / 'aweos')
        shutil.copyfile(root / 'kernel-bin' / 'grub.cfg', grub_dir / 'grub.cfg')
        try:
            subprocess.run(
                ['grub-mkrescue', '-o', str(iso_path), str(iso_root)],
                check=True,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            print(f"Created GRUB ISO image: {iso_path} ({iso_path.stat().st_size} bytes)")
        except (OSError, subprocess.CalledProcessError) as error:
            print(
                f"WARNING: grub-mkrescue failed ({error}); using the Python ISO builder.",
                file=sys.stderr,
            )
            build_iso(kernel_bytes, efi_loader_bytes, grub_cfg, str(iso_path))
    else:
        if shutil.which('grub-mkrescue') and not shutil.which('xorriso'):
            print(
                "WARNING: xorriso is missing; using the Python ISO builder.",
                file=sys.stderr,
            )
        build_iso(kernel_bytes, efi_loader_bytes, grub_cfg, str(iso_path))

    build_gpt_fat_img(kernel_bytes, efi_loader_bytes, grub_cfg, str(img_path))
    build_gpt_fat_img(kernel_bytes, efi_loader_bytes, grub_cfg, str(uefi_img_path))
    build_gpt_fat_img(kernel_bytes, efi_loader_bytes, grub_cfg, str(bios_img_path))

    # Also sync to build/ directory
    for artifact in ['aweos-x86_64.iso', 'aweos-x86_64.img', 'aweos-uefi.img', 'aweos-bios.img']:
        src = out_dir / artifact
        dst = build_dir / artifact
        if src.exists():
            shutil.copyfile(src, dst)

if __name__ == '__main__':
    main()
