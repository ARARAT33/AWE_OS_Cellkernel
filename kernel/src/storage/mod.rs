//! AWE storage core contracts.
//! Hardware drivers implement these bounded interfaces; policy and filesystem
//! layers remain independent of the transport.

#![allow(dead_code)]

pub mod awefs;
pub mod caller;
pub mod gpt;
pub mod journal;
pub mod ramdisk;
pub mod sector_block;
pub mod sector_device;
pub mod service_device;
pub mod vfs;

pub use caller::{
    StorageAuthority, StorageCallerError, StorageDispatcher, StorageGateway,
    MAX_BOUND_SESSIONS, STORAGE_CALL_CAPABILITY,
};
pub use awefs::{
    AwefsError, AwefsVolume, JOURNAL_SLOTS, MAX_DATA_BLOCKS, RecoveryReport, VolumeLayout,
};
pub use gpt::{
    GptError, GptHeader, GptPartition, crc32, parse_header, parse_partition,
    validate_partition_array_crc,
};
pub use journal::{JournalError, JournalState, JournalTxn, RecoveryDecision, decide_recovery};
pub use ramdisk::{RAMDISK_BLOCKS, RAMDISK_BYTES, RamBlockDevice};
pub use sector_block::{AdapterStats, SECTORS_PER_BLOCK, SectorBlockAdapter};
pub use sector_device::{SECTOR_SIZE, SectorDevice, validate_sector_range};
pub use service_device::ServiceBlockDevice;
pub use vfs::{
    AweFs, DataIntegrity, FileName, FsError, Inode, JournalRecord, NodeKind, RecoveryAction, Vfs,
};

pub const BLOCK_SIZE: usize = 4096;

/// Stable AWEOS data-partition type GUID, in on-disk (GPT) byte order.
///
/// Canonical UUID: `5ea105e0-0000-4ea1-b7d3-9c2f5e3b1d0a`. GPT stores the
/// first three fields little-endian, so the on-disk byte sequence is
/// e0 05 a1 5e | 00 00 | a1 4e | b7 d3 9c 2f 5e 3b 1d 0a. Partition
/// discovery grants AWEOS storage only to partitions of exactly this type;
/// every other type (ESP, vendor, unknown) is invisible to the
/// storage-service path. See docs/STORAGE_RUNTIME_NEXT_GATE.md.
pub const AWEOS_DATA_PARTITION_TYPE_GUID: [u8; 16] = [
    0xe0, 0x05, 0xa1, 0x5e, 0x00, 0x00, 0xa1, 0x4e, 0xb7, 0xd3, 0x9c, 0x2f, 0x5e, 0x3b, 0x1d, 0x0a,
];

/// True only for the exact AWEOS data-partition type GUID: no prefix
/// match, no fallback, no "close enough".
pub fn is_aweos_data_partition(partition: &GptPartition) -> bool {
    partition.type_guid == AWEOS_DATA_PARTITION_TYPE_GUID
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageError {
    InvalidBlock,
    BufferTooSmall,
    ReadOnly,
    Permission,
    Io,
    Unsupported,
    InvalidMetadata,
    TooLarge,
}
impl From<GptError> for StorageError {
    fn from(error: GptError) -> Self {
        match error {
            GptError::BufferTooSmall => Self::BufferTooSmall,
            GptError::InvalidHeaderSize
            | GptError::InvalidLbaRange
            | GptError::InvalidEntrySize
            | GptError::TooManyPartitions
            | GptError::InvalidPartitionRange
            | GptError::HeaderCrcMismatch
            | GptError::PartitionArrayCrcMismatch
            | GptError::BadSignature
            | GptError::UnsupportedRevision
            | GptError::ZeroDiskGuid
            | GptError::ZeroUniqueGuid
            | GptError::OverlappingPartitions
            | GptError::DuplicateUniqueGuid => Self::InvalidMetadata,
        }
    }
}

pub trait BlockDevice {
    fn block_size(&self) -> usize {
        BLOCK_SIZE
    }
    fn block_count(&self) -> u64;
    fn read_block(&mut self, block: u64, out: &mut [u8]) -> Result<(), StorageError>;
    fn write_block(&mut self, block: u64, data: &[u8]) -> Result<(), StorageError>;
    fn flush(&mut self) -> Result<(), StorageError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceGeometry {
    pub block_size: u32,
    pub blocks: u64,
    pub read_only: bool,
}
impl DeviceGeometry {
    pub const fn new(block_size: u32, blocks: u64, read_only: bool) -> Self {
        Self {
            block_size,
            blocks,
            read_only,
        }
    }
    pub const fn bytes(self) -> Option<u64> {
        self.blocks.checked_mul(self.block_size as u64)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GptScanSummary {
    pub header: GptHeader,
    pub partitions: u16,
    /// The one present, validated partition whose type GUID is exactly
    /// `AWEOS_DATA_PARTITION_TYPE_GUID`, if any. Its LBAs were checked
    /// against the header, the disk size and the whole partition set
    /// before this summary was produced. Selection is by type identity,
    /// not entry-array position: an EFI system partition or any other
    /// type is never selected, and an unpartitioned disk never selects
    /// anything (there is deliberately no whole-disk fallback).
    pub aweos_partition: Option<GptPartition>,
}

pub fn scan_gpt<D: BlockDevice>(device: &mut D) -> Result<GptScanSummary, StorageError> {
    if device.block_size() < gpt::GPT_SECTOR_SIZE
        || !device.block_size().is_multiple_of(gpt::GPT_SECTOR_SIZE)
    {
        return Err(StorageError::Unsupported);
    }
    let sectors_per_block = device.block_size() / gpt::GPT_SECTOR_SIZE;
    let disk_last_lba = device
        .block_count()
        .checked_mul(sectors_per_block as u64)
        .and_then(|s| s.checked_sub(1))
        .ok_or(StorageError::InvalidBlock)?;
    let mut block = [0u8; BLOCK_SIZE];
    device.read_block(0, &mut block)?;
    let header = gpt::parse_header(&block[gpt::GPT_SECTOR_SIZE..], disk_last_lba)?;
    let entry_bytes = (header.partition_count as usize)
        .checked_mul(header.partition_entry_size as usize)
        .ok_or(StorageError::TooLarge)?;
    if entry_bytes > 16 * 1024 {
        return Err(StorageError::TooLarge);
    }
    let mut entries = [0u8; 16 * 1024];
    let first_block = header.partition_entry_lba / sectors_per_block as u64;
    let first_sector_in_block =
        (header.partition_entry_lba % sectors_per_block as u64) as usize * gpt::GPT_SECTOR_SIZE;
    let block_count = (first_sector_in_block + entry_bytes).div_ceil(device.block_size());
    for index in 0..block_count {
        device.read_block(first_block + index as u64, &mut block)?;
        let source_start = if index == 0 { first_sector_in_block } else { 0 };
        let destination_start = if index == 0 {
            0
        } else {
            index * device.block_size() - first_sector_in_block
        };
        let copy_len = core::cmp::min(
            device.block_size() - source_start,
            entry_bytes.saturating_sub(destination_start),
        );
        if copy_len == 0 {
            break;
        }
        entries[destination_start..destination_start + copy_len]
            .copy_from_slice(&block[source_start..source_start + copy_len]);
    }
    gpt::validate_partition_array_crc(&entries[..entry_bytes], header.partition_array_crc32)?;
    // Collect present partitions (count is bounded by
    // GPT_MAX_PARTITIONS in parse_header) so cross-partition checks
    // (LBA overlap, duplicate unique GUID) run before the scan is
    // reported as valid.
    let mut found = [None; gpt::GPT_MAX_PARTITIONS];
    let mut partitions = 0usize;
    for index in 0..header.partition_count as usize {
        let start = index * header.partition_entry_size as usize;
        let end = start + header.partition_entry_size as usize;
        if let Some(partition) = gpt::parse_partition(&entries[start..end], &header, disk_last_lba)?
        {
            found[partitions] = Some(partition);
            partitions += 1;
        }
    }
    let mut present = [gpt::GptPartition {
        type_guid: [0; 16],
        unique_guid: [0; 16],
        first_lba: 0,
        last_lba: 0,
        attributes: 0,
    }; gpt::GPT_MAX_PARTITIONS];
    for (slot, partition) in present.iter_mut().zip(found.iter().flatten()) {
        *slot = *partition;
    }
    gpt::validate_partition_set(&present[..partitions])?;
    let partitions = partitions as u16;
    // The current storage policy supports exactly one AWEOS data volume.
    // Multiple matching partitions are ambiguous and must not silently
    // select whichever entry happens to appear first in the GPT array.
    let mut aweos_partition = None;
    for partition in found.iter().flatten() {
        if is_aweos_data_partition(partition) {
            if aweos_partition.is_some() {
                return Err(StorageError::InvalidMetadata);
            }
            aweos_partition = Some(*partition);
        }
    }
    Ok(GptScanSummary {
        header,
        partitions,
        aweos_partition,
    })
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    #[test]
    fn scans_real_gpt_metadata_through_block_device() {
        let mut backing = std::vec![0u8; RAMDISK_BYTES];
        let storage: &mut [u8; RAMDISK_BYTES] = backing
            .as_mut_slice()
            .try_into()
            .expect("exact ramdisk size");
        let mut disk = RamBlockDevice::new(storage, false);
        let mut block = [0u8; BLOCK_SIZE];
        let entry_offset = 1024usize;
        block[entry_offset] = 1;
        block[entry_offset + 16] = 2;
        block[entry_offset + 32..entry_offset + 40].copy_from_slice(&34u64.to_le_bytes());
        block[entry_offset + 40..entry_offset + 48].copy_from_slice(&100u64.to_le_bytes());
        let partition_crc = crc32(&block[entry_offset..entry_offset + 128]);
        let header_offset = 512usize;
        block[header_offset..header_offset + 8].copy_from_slice(&gpt::GPT_SIGNATURE);
        block[header_offset + 8..header_offset + 12]
            .copy_from_slice(&gpt::GPT_REVISION_1_0.to_le_bytes());
        block[header_offset + 12..header_offset + 16]
            .copy_from_slice(&(gpt::GPT_HEADER_MIN_SIZE as u32).to_le_bytes());
        block[header_offset + 24..header_offset + 32].copy_from_slice(&1u64.to_le_bytes());
        block[header_offset + 32..header_offset + 40].copy_from_slice(&511u64.to_le_bytes());
        block[header_offset + 40..header_offset + 48].copy_from_slice(&34u64.to_le_bytes());
        block[header_offset + 56] = 0xA5; // non-zero disk GUID
        block[header_offset + 48..header_offset + 56].copy_from_slice(&480u64.to_le_bytes());
        block[header_offset + 72..header_offset + 80].copy_from_slice(&2u64.to_le_bytes());
        block[header_offset + 80..header_offset + 84].copy_from_slice(&1u32.to_le_bytes());
        block[header_offset + 84..header_offset + 88]
            .copy_from_slice(&(gpt::GPT_PARTITION_ENTRY_MIN_SIZE as u32).to_le_bytes());
        block[header_offset + 88..header_offset + 92].copy_from_slice(&partition_crc.to_le_bytes());
        let mut header_copy = block;
        header_copy[header_offset + 16..header_offset + 20].fill(0);
        let header_crc =
            crc32(&header_copy[header_offset..header_offset + gpt::GPT_HEADER_MIN_SIZE]);
        block[header_offset + 16..header_offset + 20].copy_from_slice(&header_crc.to_le_bytes());
        disk.write_block(0, &block).expect("write GPT");
        let summary = scan_gpt(&mut disk).expect("scan GPT");
        assert_eq!(summary.partitions, 1);
        assert_eq!(summary.header.partition_count, 1);
    }

    /// Minimal valid GPT with the given present partitions. The entry
    /// array sits at LBA 2 (byte 1024), one 128-byte entry each, with
    /// unique GUIDs derived from the entry index.
    fn gpt_test_disk<'a>(
        backing: &'a mut std::vec::Vec<u8>,
        entries: &[([u8; 16], u64, u64)],
    ) -> RamBlockDevice<'a> {
        backing.clear();
        backing.resize(RAMDISK_BYTES, 0);
        let storage: &mut [u8; RAMDISK_BYTES] = backing
            .as_mut_slice()
            .try_into()
            .expect("exact ramdisk size");
        let mut disk = RamBlockDevice::new(storage, false);
        let mut block = [0u8; BLOCK_SIZE];
        let header_offset = 512usize;
        block[header_offset..header_offset + 8].copy_from_slice(&gpt::GPT_SIGNATURE);
        block[header_offset + 8..header_offset + 12]
            .copy_from_slice(&gpt::GPT_REVISION_1_0.to_le_bytes());
        block[header_offset + 12..header_offset + 16]
            .copy_from_slice(&(gpt::GPT_HEADER_MIN_SIZE as u32).to_le_bytes());
        block[header_offset + 24..header_offset + 32].copy_from_slice(&1u64.to_le_bytes());
        block[header_offset + 32..header_offset + 40].copy_from_slice(&511u64.to_le_bytes());
        block[header_offset + 40..header_offset + 48].copy_from_slice(&34u64.to_le_bytes());
        block[header_offset + 48..header_offset + 56].copy_from_slice(&480u64.to_le_bytes());
        block[header_offset + 56] = 0xA5; // non-zero disk GUID
        block[header_offset + 72..header_offset + 80].copy_from_slice(&2u64.to_le_bytes());
        let entry_count = std::cmp::max(entries.len(), 1);
        block[header_offset + 80..header_offset + 84]
            .copy_from_slice(&(entry_count as u32).to_le_bytes());
        block[header_offset + 84..header_offset + 88]
            .copy_from_slice(&(gpt::GPT_PARTITION_ENTRY_MIN_SIZE as u32).to_le_bytes());
        for (index, (type_guid, first, last)) in entries.iter().enumerate() {
            let entry_offset = 1024usize + index * gpt::GPT_PARTITION_ENTRY_MIN_SIZE;
            block[entry_offset..entry_offset + 16].copy_from_slice(type_guid);
            block[entry_offset + 16] = (index as u8) + 1; // non-zero unique GUID
            block[entry_offset + 32..entry_offset + 40].copy_from_slice(&first.to_le_bytes());
            block[entry_offset + 40..entry_offset + 48].copy_from_slice(&last.to_le_bytes());
        }
        let array_end = 1024 + entry_count * gpt::GPT_PARTITION_ENTRY_MIN_SIZE;
        let partition_crc = crc32(&block[1024..array_end]);
        block[header_offset + 88..header_offset + 92].copy_from_slice(&partition_crc.to_le_bytes());
        let mut header_copy = block;
        header_copy[header_offset + 16..header_offset + 20].fill(0);
        let header_crc =
            crc32(&header_copy[header_offset..header_offset + gpt::GPT_HEADER_MIN_SIZE]);
        block[header_offset + 16..header_offset + 20].copy_from_slice(&header_crc.to_le_bytes());
        disk.write_block(0, &block).expect("write GPT");
        disk
    }

    const ESP_TYPE_GUID: [u8; 16] = [
        0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9,
        0x3b,
    ];
    const UNKNOWN_TYPE_GUID: [u8; 16] = [0x77; 16];

    #[test]
    fn gpt_selection_picks_only_the_aweos_data_partition_type() {
        let mut backing = std::vec![0u8; 0];
        let mut disk = gpt_test_disk(
            &mut backing,
            &[
                (ESP_TYPE_GUID, 34, 100),
                (AWEOS_DATA_PARTITION_TYPE_GUID, 204, 255),
            ],
        );
        let summary = scan_gpt(&mut disk).expect("scan GPT");
        assert_eq!(summary.partitions, 2);
        let selected = summary
            .aweos_partition
            .expect("AWEOS data partition selected");
        assert_eq!(selected.type_guid, AWEOS_DATA_PARTITION_TYPE_GUID);
        assert_eq!(selected.first_lba, 204);
        assert_eq!(selected.last_lba, 255);
    }

    #[test]
    fn gpt_selection_is_independent_of_entry_array_order() {
        let mut backing = std::vec![0u8; 0];
        let mut disk = gpt_test_disk(
            &mut backing,
            &[
                (AWEOS_DATA_PARTITION_TYPE_GUID, 204, 255),
                (ESP_TYPE_GUID, 34, 100),
            ],
        );
        let summary = scan_gpt(&mut disk).expect("scan GPT");
        let selected = summary
            .aweos_partition
            .expect("AWEOS data partition selected");
        assert_eq!((selected.first_lba, selected.last_lba), (204, 255));
    }

    #[test]
    fn gpt_selection_fails_closed_without_an_aweos_partition() {
        let mut backing = std::vec![0u8; 0];
        {
            let mut disk = gpt_test_disk(&mut backing, &[(ESP_TYPE_GUID, 34, 100)]);
            assert_eq!(scan_gpt(&mut disk).expect("scan").aweos_partition, None);
        }
        {
            let mut disk = gpt_test_disk(&mut backing, &[(UNKNOWN_TYPE_GUID, 34, 100)]);
            assert_eq!(scan_gpt(&mut disk).expect("scan").aweos_partition, None);
        }
        {
            let mut disk = gpt_test_disk(&mut backing, &[]);
            assert_eq!(scan_gpt(&mut disk).expect("scan").aweos_partition, None);
        }
    }

    #[test]
    fn gpt_selection_rejects_multiple_aweos_data_partitions() {
        let mut backing = std::vec![0u8; 0];
        let mut disk = gpt_test_disk(
            &mut backing,
            &[
                (AWEOS_DATA_PARTITION_TYPE_GUID, 204, 255),
                (AWEOS_DATA_PARTITION_TYPE_GUID, 300, 351),
            ],
        );
        assert_eq!(
            scan_gpt(&mut disk),
            Err(StorageError::InvalidMetadata),
            "ambiguous AWEOS data volumes must not be selected by GPT entry order"
        );
    }

    #[test]
    fn aweos_partition_type_guid_must_match_exactly() {
        let mut near = AWEOS_DATA_PARTITION_TYPE_GUID;
        near[15] ^= 1;
        let partition = |type_guid: [u8; 16]| GptPartition {
            type_guid,
            unique_guid: [1; 16],
            first_lba: 34,
            last_lba: 100,
            attributes: 0,
        };
        assert!(is_aweos_data_partition(&partition(
            AWEOS_DATA_PARTITION_TYPE_GUID
        )));
        assert!(!is_aweos_data_partition(&partition(near)));
        assert!(!is_aweos_data_partition(&partition(ESP_TYPE_GUID)));
    }
}
