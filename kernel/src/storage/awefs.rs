//! On-disk AWEFS vertical slice: superblock, bounded bitmap allocator and a
//! flush-ordered journal with crash recovery.
//!
//! Honest scope: this is the smallest durable volume format that survives a
//! simulated power loss. It manages whole data blocks only (no directories,
//! no files, no variable-size inodes yet), bounds managed volume size to
//! [`MAX_DATA_BLOCKS`], and uses a fixed ring of [`JOURNAL_SLOTS`] two-block
//! records. All multi-block state changes follow one order: journal record
//! first (flush), data block second (flush), journal clear third (flush).
//! Recovery replays any committed-but-uncleared record found at mount time,
//! so a crash between the data write and the journal clear still converges
//! to the recorded data. Records are reused in sequence order, so at most
//! the newest uncommitted record can be pending at any time.
//!
//! Persistence contract: the allocation bitmap lives on disk. Mount reads
//! and validates it, and every allocation or free writes its bitmap block
//! back and flushes before any data write to the affected block, so an
//! allocated block is never lost and a freed block is never resurrected
//! after a crash. The superblock is a versioned, non-overlapping 72-byte
//! layout with a CRC over its first 64 bytes; journal headers carry their
//! own magic, version, length and CRC so torn or forged records are cleared
//! instead of replayed.

use super::{BLOCK_SIZE, BlockDevice, StorageError, crc32};

/// Format magic stored at the start of the superblock.
pub const AWEFS_MAGIC: [u8; 4] = *b"AWE1";
/// On-disk format version understood by this module. Version 2 replaced the
/// overlapping Run 64 superblock layout with the bounded layout below.
pub const AWEFS_VERSION: u16 = 2;
/// Serialization of the superblock: fields end at byte 64, the CRC occupies
/// bytes 64..68 and bytes 68..72 stay zero, so no field overlaps the CRC.
pub const SUPERBLOCK_SIZE: usize = 72;
/// Journal record slots; each occupies two blocks (header + payload).
pub const JOURNAL_SLOTS: u64 = 8;
/// Journal header magic stored at the start of a record header block.
pub const JOURNAL_MAGIC: [u8; 4] = *b"AWJ1";
/// Journal header format version understood by this module.
pub const JOURNAL_VERSION: u16 = 1;
/// Serialization of the journal header: fields end at byte 28, the header
/// CRC occupies bytes 28..32, and the rest of the block stays zero.
pub const JOURNAL_HEADER_SIZE: usize = 32;
/// Maximum number of data blocks a single volume may manage.
pub const MAX_DATA_BLOCKS: u64 = 4096;
/// Number of 64-bit words in the in-memory allocation bitmap. The on-disk
/// bitmap blocks are wider than this; words beyond the capacity are zero
/// padding and are never stored in memory.
pub const BITMAP_WORDS: usize = (MAX_DATA_BLOCKS as usize) / 64;
/// Smallest acceptable volume in 4 KiB blocks.
pub const MIN_VOLUME_BLOCKS: u64 = 32;

/// Failure modes of the AWEFS vertical slice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AwefsError {
    /// Underlying device refused the operation.
    Io(StorageError),
    /// Device is smaller than the minimum viable volume.
    VolumeTooSmall,
    /// Device is larger than this slice is able to manage.
    VolumeTooLarge,
    /// Superblock magic, version, length or CRC did not validate.
    BadSuperblock,
    /// Superblock layout disagrees with the actual device size.
    LayoutMismatch,
    /// On-disk allocation bitmap holds bits outside the managed data region.
    BitmapCorrupt,
    /// Journal header failed its magic, version, length or CRC validation.
    JournalCorrupt,
    /// Block number outside the managed data region, or not allocated.
    InvalidBlock,
    /// No free data block remains.
    OutOfSpace,
    /// A prior durable write/flush failed; remount before further access.
    VolumePoisoned,
}

impl From<StorageError> for AwefsError {
    fn from(error: StorageError) -> Self {
        Self::Io(error)
    }
}

/// Concrete block layout of a formatted volume.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumeLayout {
    pub total_blocks: u64,
    pub bitmap_start: u64,
    pub bitmap_blocks: u64,
    pub journal_start: u64,
    pub journal_blocks: u64,
    pub data_start: u64,
    pub data_blocks: u64,
}

impl VolumeLayout {
    /// Derive the layout for a device of `total_blocks` blocks.
    pub fn compute(total_blocks: u64) -> Result<Self, AwefsError> {
        if total_blocks < MIN_VOLUME_BLOCKS {
            return Err(AwefsError::VolumeTooSmall);
        }
        let journal_blocks = JOURNAL_SLOTS * 2;
        // The bitmap size depends on the data region and the data region on
        // the bitmap size; two fixed-point iterations converge for every
        // size accepted here.
        let mut data_blocks = total_blocks - 1 - journal_blocks;
        let mut bitmap_blocks = data_blocks.div_ceil((BLOCK_SIZE as u64) * 8);
        for _ in 0..2 {
            data_blocks = total_blocks - 1 - bitmap_blocks - journal_blocks;
            bitmap_blocks = data_blocks.div_ceil((BLOCK_SIZE as u64) * 8);
        }
        if data_blocks > MAX_DATA_BLOCKS {
            return Err(AwefsError::VolumeTooLarge);
        }
        if data_blocks == 0 {
            return Err(AwefsError::VolumeTooSmall);
        }
        Ok(Self {
            total_blocks,
            bitmap_start: 1,
            bitmap_blocks,
            journal_start: 1 + bitmap_blocks,
            journal_blocks,
            data_start: 1 + bitmap_blocks + journal_blocks,
            data_blocks,
        })
    }

    fn encode_into(&self, block: &mut [u8; BLOCK_SIZE]) {
        block[..4].copy_from_slice(&AWEFS_MAGIC);
        block[4..6].copy_from_slice(&AWEFS_VERSION.to_le_bytes());
        block[6..8].copy_from_slice(&(SUPERBLOCK_SIZE as u16).to_le_bytes());
        block[8..16].copy_from_slice(&self.total_blocks.to_le_bytes());
        block[16..24].copy_from_slice(&self.bitmap_start.to_le_bytes());
        block[24..32].copy_from_slice(&self.bitmap_blocks.to_le_bytes());
        block[32..40].copy_from_slice(&self.journal_start.to_le_bytes());
        block[40..48].copy_from_slice(&self.journal_blocks.to_le_bytes());
        block[48..56].copy_from_slice(&self.data_start.to_le_bytes());
        block[56..64].copy_from_slice(&self.data_blocks.to_le_bytes());
        block[68..SUPERBLOCK_SIZE].fill(0);
        let crc = crc32(&block[..64]);
        block[64..68].copy_from_slice(&crc.to_le_bytes());
    }

    fn decode_from(block: &[u8; BLOCK_SIZE], total_blocks: u64) -> Result<Self, AwefsError> {
        if block[..4] != AWEFS_MAGIC {
            return Err(AwefsError::BadSuperblock);
        }
        let version = u16::from_le_bytes([block[4], block[5]]);
        if version != AWEFS_VERSION {
            return Err(AwefsError::BadSuperblock);
        }
        let header_len = u16::from_le_bytes([block[6], block[7]]);
        if header_len as usize != SUPERBLOCK_SIZE {
            return Err(AwefsError::BadSuperblock);
        }
        let stored_crc = u32::from_le_bytes([block[64], block[65], block[66], block[67]]);
        if crc32(&block[..64]) != stored_crc {
            return Err(AwefsError::BadSuperblock);
        }
        if block[68..SUPERBLOCK_SIZE].iter().any(|byte| *byte != 0) {
            return Err(AwefsError::BadSuperblock);
        }
        let read_u64 = |offset: usize| -> u64 {
            let mut raw = [0u8; 8];
            raw.copy_from_slice(&block[offset..offset + 8]);
            u64::from_le_bytes(raw)
        };
        let layout = Self {
            total_blocks: read_u64(8),
            bitmap_start: read_u64(16),
            bitmap_blocks: read_u64(24),
            journal_start: read_u64(32),
            journal_blocks: read_u64(40),
            data_start: read_u64(48),
            data_blocks: read_u64(56),
        };
        if layout.total_blocks != total_blocks {
            return Err(AwefsError::LayoutMismatch);
        }
        if layout != Self::compute(total_blocks)? {
            return Err(AwefsError::LayoutMismatch);
        }
        Ok(layout)
    }
}

/// Journal record header as stored in the first block of a record slot.
struct JournalHeader {
    seq: u64,
    target: u64,
    payload_crc: u32,
}

impl JournalHeader {
    fn encode_into(&self, block: &mut [u8; BLOCK_SIZE]) {
        block[..4].copy_from_slice(&JOURNAL_MAGIC);
        block[4..6].copy_from_slice(&JOURNAL_VERSION.to_le_bytes());
        block[6..8].copy_from_slice(&(JOURNAL_HEADER_SIZE as u16).to_le_bytes());
        block[8..16].copy_from_slice(&self.seq.to_le_bytes());
        block[16..24].copy_from_slice(&self.target.to_le_bytes());
        block[24..28].copy_from_slice(&self.payload_crc.to_le_bytes());
        let crc = crc32(&block[..28]);
        block[28..32].copy_from_slice(&crc.to_le_bytes());
        block[JOURNAL_HEADER_SIZE..].fill(0);
    }

    /// Decode a header that is known not to be an all-zero free slot. Any
    /// magic, version, length or CRC disagreement fails closed so a torn or
    /// forged record is never trusted.
    fn decode_from(block: &[u8; BLOCK_SIZE]) -> Result<Self, AwefsError> {
        if block[..4] != JOURNAL_MAGIC {
            return Err(AwefsError::JournalCorrupt);
        }
        let version = u16::from_le_bytes([block[4], block[5]]);
        if version != JOURNAL_VERSION {
            return Err(AwefsError::JournalCorrupt);
        }
        let header_len = u16::from_le_bytes([block[6], block[7]]);
        if header_len as usize != JOURNAL_HEADER_SIZE {
            return Err(AwefsError::JournalCorrupt);
        }
        let stored_crc = u32::from_le_bytes([block[28], block[29], block[30], block[31]]);
        if crc32(&block[..28]) != stored_crc {
            return Err(AwefsError::JournalCorrupt);
        }
        let read_u64 = |offset: usize| -> u64 {
            let mut raw = [0u8; 8];
            raw.copy_from_slice(&block[offset..offset + 8]);
            u64::from_le_bytes(raw)
        };
        Ok(Self {
            seq: read_u64(8),
            target: read_u64(16),
            payload_crc: u32::from_le_bytes([block[24], block[25], block[26], block[27]]),
        })
    }
}

/// Outcome of journal replay performed during mount.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RecoveryReport {
    pub slots_scanned: u64,
    pub replayed: u64,
    pub cleared_invalid: u64,
}

/// Formatted, mountable AWEFS volume over any [`BlockDevice`].
pub struct AwefsVolume<D> {
    device: D,
    layout: VolumeLayout,
    /// One bit per data block; capacity is bounded by the layout check.
    bitmap: [u64; BITMAP_WORDS],
    next_seq: u64,
    /// A failed write/flush may have partially reached the device. All
    /// subsequent operations fail closed until the volume is remounted.
    poisoned: bool,
}

impl<D: BlockDevice> AwefsVolume<D> {
    /// Format the device in place and return its layout. All previous
    /// contents are destroyed; the caller is expected to own the device.
    pub fn format(device: &mut D) -> Result<VolumeLayout, AwefsError> {
        let layout = VolumeLayout::compute(device.block_count())?;
        let mut block = [0u8; BLOCK_SIZE];
        device.write_block(0, &block)?;
        for index in 0..layout.bitmap_blocks {
            device.write_block(layout.bitmap_start + index, &block)?;
        }
        for index in 0..layout.journal_blocks {
            device.write_block(layout.journal_start + index, &block)?;
        }
        layout.encode_into(&mut block);
        device.write_block(0, &block)?;
        device.flush()?;
        Ok(layout)
    }

    /// Mount a formatted volume, replaying committed journal records. The
    /// on-disk allocation bitmap is read and validated before any replay.
    pub fn mount(mut device: D) -> Result<(Self, RecoveryReport), AwefsError> {
        let total = device.block_count();
        let mut block = [0u8; BLOCK_SIZE];
        device.read_block(0, &mut block)?;
        let layout = VolumeLayout::decode_from(&block, total)?;
        let mut volume = Self {
            device,
            layout,
            bitmap: [0u64; BITMAP_WORDS],
            next_seq: 1,
            poisoned: false,
        };
        volume.load_bitmap()?;
        let report = volume.recover_journal()?;
        Ok((volume, report))
    }

    /// Release the device handle (used by crash-injection tests).
    pub fn into_device(self) -> D {
        self.device
    }

    pub const fn layout(&self) -> &VolumeLayout {
        &self.layout
    }

    fn ensure_healthy(&self) -> Result<(), AwefsError> {
        if self.poisoned {
            Err(AwefsError::VolumePoisoned)
        } else {
            Ok(())
        }
    }

    pub fn free_blocks(&self) -> u64 {
        self.layout.data_blocks - self.used_blocks()
    }

    pub fn used_blocks(&self) -> u64 {
        self.bitmap
            .iter()
            .map(|word| word.count_ones() as u64)
            .sum()
    }

    /// Allocate one data block, or fail closed when the volume is full.
    /// The bitmap update is made durable (written and flushed) before the
    /// block number is handed out, so an allocation survives a crash.
    pub fn alloc_block(&mut self) -> Result<u64, AwefsError> {
        self.ensure_healthy()?;
        for (word, current) in self.bitmap.iter().copied().enumerate() {
            let free = !current;
            if free != 0 {
                let bit = free.trailing_zeros() as u64;
                let index = word as u64 * 64 + bit;
                if index >= self.layout.data_blocks {
                    return Err(AwefsError::OutOfSpace);
                }
                self.bitmap[word] = current | (1u64 << bit);
                if let Err(error) = self.sync_bitmap(index) {
                    self.bitmap[word] = current;
                    self.poisoned = true;
                    return Err(error);
                }
                return Ok(self.layout.data_start + index);
            }
        }
        Err(AwefsError::OutOfSpace)
    }

    /// Release a previously allocated data block. Out-of-range or never
    /// allocated blocks are refused rather than silently ignored. The
    /// bitmap update is made durable before returning.
    pub fn free_block(&mut self, block: u64) -> Result<(), AwefsError> {
        self.ensure_healthy()?;
        let index = self.data_index(block)?;
        let word = (index / 64) as usize;
        let bit = index % 64;
        let current = self.bitmap[word];
        if current & (1u64 << bit) == 0 {
            return Err(AwefsError::InvalidBlock);
        }
        self.bitmap[word] = current & !(1u64 << bit);
        if let Err(error) = self.sync_bitmap(index) {
            self.bitmap[word] = current;
            self.poisoned = true;
            return Err(error);
        }
        Ok(())
    }

    /// Durably write one data block through the journal. The block must be
    /// allocated; writes to unallocated blocks fail closed so stale media
    /// can never be mistaken for live data. The write is only considered
    /// complete after the final journal-clear flush succeeds.
    pub fn write_block(&mut self, block: u64, data: &[u8; BLOCK_SIZE]) -> Result<(), AwefsError> {
        self.ensure_healthy()?;
        self.data_index(block)?;
        if !self.is_allocated(block) {
            return Err(AwefsError::InvalidBlock);
        }
        let result = self.write_block_inner(block, data);
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }

    fn write_block_inner(&mut self, block: u64, data: &[u8; BLOCK_SIZE]) -> Result<(), AwefsError> {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        let slot = seq % JOURNAL_SLOTS;
        let header_block = self.layout.journal_start + slot * 2;
        let payload_block = header_block + 1;
        // 1. Journal payload first, header last, so a torn record most
        //    likely reads as free or fails its CRC.
        self.device.write_block(payload_block, data)?;
        let header = JournalHeader {
            seq,
            target: block,
            payload_crc: crc32(data),
        };
        let mut header_buf = [0u8; BLOCK_SIZE];
        header.encode_into(&mut header_buf);
        self.device.write_block(header_block, &header_buf)?;
        self.device.flush()?;
        // 2. Durable data write.
        self.device.write_block(block, data)?;
        self.device.flush()?;
        // 3. Clear the journal slot so the record is no longer pending.
        self.device.write_block(header_block, &[0u8; BLOCK_SIZE])?;
        self.device.flush()?;
        Ok(())
    }

    /// Read one allocated data block. Reading an unallocated block is
    /// refused so callers cannot mistake stale media for live data.
    pub fn read_block(&mut self, block: u64, out: &mut [u8; BLOCK_SIZE]) -> Result<(), AwefsError> {
        self.ensure_healthy()?;
        self.data_index(block)?;
        if !self.is_allocated(block) {
            return Err(AwefsError::InvalidBlock);
        }
        self.device.read_block(block, out)?;
        Ok(())
    }

    /// Durably flush all pending device state.
    pub fn sync(&mut self) -> Result<(), AwefsError> {
        self.ensure_healthy()?;
        if let Err(error) = self.device.flush() {
            self.poisoned = true;
            return Err(error.into());
        }
        Ok(())
    }

    /// Read the on-disk allocation bitmap into memory, failing closed when
    /// any bit outside the managed data region is set. On-disk words beyond
    /// the fixed in-memory capacity are padding: they must be zero (any set
    /// bit there is already rejected as out-of-region) and are never stored.
    fn load_bitmap(&mut self) -> Result<(), AwefsError> {
        let words_per_block = (BLOCK_SIZE / 8) as u64;
        let mut block = [0u8; BLOCK_SIZE];
        for bitmap_block in 0..self.layout.bitmap_blocks {
            self.device
                .read_block(self.layout.bitmap_start + bitmap_block, &mut block)?;
            for (word_index, raw) in block.as_chunks::<8>().0.iter().enumerate() {
                let word = u64::from_le_bytes(*raw);
                let global = bitmap_block * words_per_block + word_index as u64;
                let start = global * 64;
                let valid = if start >= self.layout.data_blocks {
                    0
                } else {
                    let span = (self.layout.data_blocks - start).min(64);
                    if span == 64 {
                        u64::MAX
                    } else {
                        (1u64 << span) - 1
                    }
                };
                if word & !valid != 0 {
                    return Err(AwefsError::BitmapCorrupt);
                }
                if (global as usize) < BITMAP_WORDS {
                    self.bitmap[global as usize] = word;
                }
            }
        }
        Ok(())
    }

    /// Write the bitmap block covering `index` back to the device and
    /// flush, making the allocation state durable. Words the in-memory
    /// bitmap does not represent are serialized as zero padding.
    fn sync_bitmap(&mut self, index: u64) -> Result<(), AwefsError> {
        let words_per_block = (BLOCK_SIZE / 8) as u64;
        let bitmap_block = index / words_per_block;
        let mut block = [0u8; BLOCK_SIZE];
        let (words, _) = block.as_chunks_mut::<8>();
        for (word_index, slot) in words.iter_mut().enumerate() {
            let global = (bitmap_block * words_per_block) as usize + word_index;
            let word = if global < BITMAP_WORDS {
                self.bitmap[global]
            } else {
                0
            };
            slot.copy_from_slice(&word.to_le_bytes());
        }
        self.device
            .write_block(self.layout.bitmap_start + bitmap_block, &block)?;
        self.device.flush()?;
        Ok(())
    }

    fn data_index(&self, block: u64) -> Result<u64, AwefsError> {
        if block < self.layout.data_start {
            return Err(AwefsError::InvalidBlock);
        }
        let index = block - self.layout.data_start;
        if index >= self.layout.data_blocks {
            return Err(AwefsError::InvalidBlock);
        }
        Ok(index)
    }

    fn is_allocated(&self, block: u64) -> bool {
        match self.data_index(block) {
            Ok(index) => self.bitmap[(index / 64) as usize] & (1 << (index % 64)) != 0,
            Err(_) => false,
        }
    }

    /// Clear one journal slot durably.
    fn clear_slot(&mut self, header_block: u64) -> Result<(), AwefsError> {
        self.device.write_block(header_block, &[0u8; BLOCK_SIZE])?;
        self.device.flush()?;
        Ok(())
    }

    fn recover_journal(&mut self) -> Result<RecoveryReport, AwefsError> {
        let mut report = RecoveryReport {
            slots_scanned: JOURNAL_SLOTS,
            ..RecoveryReport::default()
        };
        let mut block = [0u8; BLOCK_SIZE];
        let mut highest_seq = 0u64;
        for slot in 0..JOURNAL_SLOTS {
            let header_block = self.layout.journal_start + slot * 2;
            let payload_block = header_block + 1;
            self.device.read_block(header_block, &mut block)?;
            if block[..JOURNAL_HEADER_SIZE].iter().all(|byte| *byte == 0) {
                continue;
            }
            let header = match JournalHeader::decode_from(&block) {
                Ok(header) => header,
                Err(AwefsError::JournalCorrupt) => {
                    self.clear_slot(header_block)?;
                    report.cleared_invalid += 1;
                    continue;
                }
                Err(error) => return Err(error),
            };
            if header.seq == 0 {
                self.clear_slot(header_block)?;
                report.cleared_invalid += 1;
                continue;
            }
            highest_seq = highest_seq.max(header.seq);
            self.device.read_block(payload_block, &mut block)?;
            let target_ok =
                self.data_index(header.target).is_ok() && self.is_allocated(header.target);
            if !target_ok || crc32(&block) != header.payload_crc {
                self.clear_slot(header_block)?;
                report.cleared_invalid += 1;
                continue;
            }
            // Replay the recorded data, then clear the slot.
            self.device.write_block(header.target, &block)?;
            self.device.flush()?;
            self.clear_slot(header_block)?;
            report.replayed += 1;
        }
        self.next_seq = highest_seq.wrapping_add(1).max(1);
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::storage::RAMDISK_BYTES;

    /// Device wrapper simulating power loss: writes land in a staging area
    /// and become durable only at flush. `arm_crash(n)` makes the first `n`
    /// flushes succeed and then discards all staged writes at the next
    /// flush and reports `Io`, exactly like losing power between two flush
    /// points.
    struct FaultyDisk<'a> {
        backing: &'a mut [u8; RAMDISK_BYTES],
        staged: std::vec::Vec<(u64, [u8; BLOCK_SIZE])>,
        flushes_until_crash: u32,
    }

    impl<'a> FaultyDisk<'a> {
        fn new(backing: &'a mut [u8; RAMDISK_BYTES]) -> Self {
            Self {
                backing,
                staged: std::vec::Vec::new(),
                flushes_until_crash: u32::MAX,
            }
        }

        fn arm_crash(&mut self, survive_flushes: u32) {
            self.flushes_until_crash = survive_flushes;
        }

        /// Simulate the reboot itself: staged writes are lost.
        fn reboot(self) -> &'a mut [u8; RAMDISK_BYTES] {
            self.backing
        }
    }

    impl BlockDevice for FaultyDisk<'_> {
        fn block_count(&self) -> u64 {
            (RAMDISK_BYTES / BLOCK_SIZE) as u64
        }
        fn read_block(&mut self, block: u64, out: &mut [u8]) -> Result<(), StorageError> {
            let start = (block as usize) * BLOCK_SIZE;
            out.copy_from_slice(&self.backing[start..start + BLOCK_SIZE]);
            Ok(())
        }
        fn write_block(&mut self, block: u64, data: &[u8]) -> Result<(), StorageError> {
            let mut buf = [0u8; BLOCK_SIZE];
            buf.copy_from_slice(data);
            self.staged.push((block, buf));
            Ok(())
        }
        fn flush(&mut self) -> Result<(), StorageError> {
            if self.flushes_until_crash == 0 {
                self.flushes_until_crash = u32::MAX;
                self.staged.clear();
                return Err(StorageError::Io);
            }
            self.flushes_until_crash -= 1;
            for (block, buf) in self.staged.drain(..) {
                let start = (block as usize) * BLOCK_SIZE;
                self.backing[start..start + BLOCK_SIZE].copy_from_slice(&buf);
            }
            Ok(())
        }
    }

    fn pattern_block(seed: u8) -> [u8; BLOCK_SIZE] {
        let mut block = [0u8; BLOCK_SIZE];
        for (index, byte) in block.iter_mut().enumerate() {
            *byte = seed.wrapping_add(index as u8);
        }
        block
    }

    fn ram_disk() -> std::boxed::Box<[u8; RAMDISK_BYTES]> {
        let backing = std::vec![0u8; RAMDISK_BYTES];
        backing
            .into_boxed_slice()
            .try_into()
            .expect("exact ramdisk size")
    }

    fn reseat_superblock_crc(disk: &mut [u8; RAMDISK_BYTES]) {
        let crc = crc32(&disk[..64]);
        disk[64..68].copy_from_slice(&crc.to_le_bytes());
    }

    #[test]
    fn format_mount_round_trip_survives_reboot() {
        let mut disk = ram_disk();
        let layout = {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format")
        };
        {
            let (mut volume, report) =
                AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
            assert_eq!(report.replayed, 0);
            let first = volume.alloc_block().expect("alloc");
            let second = volume.alloc_block().expect("alloc");
            volume
                .write_block(first, &pattern_block(1))
                .expect("write first");
            volume
                .write_block(second, &pattern_block(2))
                .expect("write second");
            assert_eq!(volume.used_blocks(), 2);
            assert_eq!(volume.free_blocks(), layout.data_blocks - 2);
        }
        // Reboot: same media, fresh mount, no journal records pending. The
        // allocation bitmap is reloaded from disk, so both blocks are still
        // allocated and their data round-trips.
        let (mut volume, report) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("remount");
        assert_eq!(report.replayed, 0);
        assert_eq!(report.cleared_invalid, 0);
        assert_eq!(volume.used_blocks(), 2);
        let mut out = [0u8; BLOCK_SIZE];
        volume
            .read_block(layout.data_start, &mut out)
            .expect("read");
        assert_eq!(out, pattern_block(1));
        volume
            .read_block(layout.data_start + 1, &mut out)
            .expect("read");
        assert_eq!(out, pattern_block(2));
    }

    #[test]
    fn crash_between_journal_and_data_write_is_replayed() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        let target;
        {
            let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
            target = volume.alloc_block().expect("alloc");
            volume
                .write_block(target, &pattern_block(7))
                .expect("write");
        }
        // Crash the next write after the journal record is durable but
        // before the data block and journal clear reach the media.
        let mut device = FaultyDisk::new(&mut disk);
        device.arm_crash(1);
        let (mut volume, _) = AwefsVolume::mount(device).expect("mount");
        let result = volume.write_block(target, &pattern_block(9));
        assert_eq!(result, Err(AwefsError::Io(StorageError::Io)));
        let media = volume.into_device().reboot();
        let (mut volume, report) = AwefsVolume::mount(FaultyDisk::new(media)).expect("remount");
        assert_eq!(report.replayed, 1);
        let mut out = [0u8; BLOCK_SIZE];
        volume
            .read_block(target, &mut out)
            .expect("read after replay");
        assert_eq!(out, pattern_block(9));
    }

    #[test]
    fn crash_during_journal_flush_leaves_old_data() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        let target;
        {
            let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
            target = volume.alloc_block().expect("alloc");
            volume
                .write_block(target, &pattern_block(3))
                .expect("write");
        }
        // Crash before the journal record itself is durable: the old data
        // must remain intact and the remount must replay nothing.
        let mut device = FaultyDisk::new(&mut disk);
        device.arm_crash(0);
        let (mut volume, _) = AwefsVolume::mount(device).expect("mount");
        assert_eq!(
            volume.write_block(target, &pattern_block(4)),
            Err(AwefsError::Io(StorageError::Io))
        );
        let media = volume.into_device().reboot();
        let (mut volume, report) = AwefsVolume::mount(FaultyDisk::new(media)).expect("remount");
        assert_eq!(report.replayed, 0);
        let mut out = [0u8; BLOCK_SIZE];
        volume.read_block(target, &mut out).expect("read");
        assert_eq!(out, pattern_block(3));
    }

    #[test]
    fn crash_between_data_flush_and_journal_clear_is_replayed() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        let target;
        {
            let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
            target = volume.alloc_block().expect("alloc");
            volume
                .write_block(target, &pattern_block(5))
                .expect("write");
        }
        // Crash after the data block is durable but before the third
        // journal-clear flush: the pending record must be replayed so the
        // committed payload converges.
        let mut device = FaultyDisk::new(&mut disk);
        device.arm_crash(2);
        let (mut volume, _) = AwefsVolume::mount(device).expect("mount");
        let result = volume.write_block(target, &pattern_block(11));
        assert_eq!(result, Err(AwefsError::Io(StorageError::Io)));
        let media = volume.into_device().reboot();
        let (mut volume, report) = AwefsVolume::mount(FaultyDisk::new(media)).expect("remount");
        assert_eq!(report.replayed, 1);
        assert_eq!(report.cleared_invalid, 0);
        let mut out = [0u8; BLOCK_SIZE];
        volume
            .read_block(target, &mut out)
            .expect("read after replay");
        assert_eq!(out, pattern_block(11));
    }

    /// Leave a committed-but-uncleared journal record on the media, exactly
    /// like a power loss between the data flush and the journal clear.
    async fn leave_pending_record(disk: &mut std::boxed::Box<[u8; RAMDISK_BYTES]>) -> u64 {
        let mut disk_ref = disk;
        {
            let mut device = FaultyDisk::new(&mut disk_ref);
            AwefsVolume::format(&mut device).expect("format");
        }
        let target;
        {
            let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk_ref)).expect("mount");
            target = volume.alloc_block().expect("alloc");
            volume
                .write_block(target, &pattern_block(7))
                .expect("write");
        }
        let mut device = FaultyDisk::new(&mut disk_ref);
        device.arm_crash(1);
        let (mut volume, _) = AwefsVolume::mount(device).expect("mount");
        assert_eq!(
            volume.write_block(target, &pattern_block(9)),
            Err(AwefsError::Io(StorageError::Io))
        );
        let _media = volume.into_device().reboot();
        target
    }

    #[test]
    fn crash_during_recovery_data_flush_leaves_old_data() {
        let mut disk = ram_disk();
        let target = leave_pending_record(&mut disk);
        // Crash the recovery replay's own data flush: the old data must
        // survive, the mount must fail closed, and the record must remain
        // so the next mount replays it.
        let mut device = FaultyDisk::new(&mut disk);
        device.arm_crash(0);
        let outcome = AwefsVolume::mount(device);
        assert!(matches!(outcome, Err(AwefsError::Io(StorageError::Io))));
        let (mut volume, report) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("remount");
        assert_eq!(report.replayed, 1);
        assert_eq!(report.cleared_invalid, 0);
        let mut out = [0u8; BLOCK_SIZE];
        volume
            .read_block(target, &mut out)
            .expect("read after recovery");
        assert_eq!(out, pattern_block(9));
    }

    #[test]
    fn crash_during_recovery_journal_clear_replays_again() {
        let mut disk = ram_disk();
        let target = leave_pending_record(&mut disk);
        // Crash the recovery's journal-clear flush: the replayed data is
        // already durable, so the next mount replays the same record
        // idempotently and converges on the committed payload.
        let mut device = FaultyDisk::new(&mut disk);
        device.arm_crash(1);
        let outcome = AwefsVolume::mount(device);
        assert!(matches!(outcome, Err(AwefsError::Io(StorageError::Io))));
        let (mut volume, report) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("remount");
        assert_eq!(report.replayed, 1);
        let mut out = [0u8; BLOCK_SIZE];
        volume
            .read_block(target, &mut out)
            .expect("read after second recovery");
        assert_eq!(out, pattern_block(9));
    }

    #[test]
    fn mount_rejects_unformatted_media() {
        let mut disk = ram_disk();
        let result = AwefsVolume::mount(FaultyDisk::new(&mut disk));
        let error = result.err().expect("mount should fail");
        assert_eq!(error, AwefsError::BadSuperblock);
    }

    #[test]
    fn layout_rejects_tiny_volumes() {
        assert_eq!(VolumeLayout::compute(8), Err(AwefsError::VolumeTooSmall));
        assert!(VolumeLayout::compute(MIN_VOLUME_BLOCKS).is_ok());
    }

    #[test]
    fn allocation_is_bounded_and_freed_blocks_are_reusable() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
        let total = volume.layout().data_blocks;
        let mut allocated = std::vec::Vec::new();
        for _ in 0..total {
            allocated.push(volume.alloc_block().expect("alloc until full"));
        }
        assert_eq!(volume.alloc_block(), Err(AwefsError::OutOfSpace));
        let victim = allocated[0];
        volume.free_block(victim).expect("free");
        assert_eq!(volume.free_block(victim), Err(AwefsError::InvalidBlock));
        assert_eq!(volume.alloc_block().expect("realloc"), victim);
        // Unallocated reads fail closed.
        let scratch = allocated[1];
        volume.free_block(scratch).expect("free scratch");
        let mut out = [0u8; BLOCK_SIZE];
        assert_eq!(
            volume.read_block(scratch, &mut out),
            Err(AwefsError::InvalidBlock)
        );
    }

    #[test]
    fn superblock_magic_bitflip_is_rejected() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        disk[0] ^= 0xff;
        let error = AwefsVolume::mount(FaultyDisk::new(&mut disk))
            .err()
            .expect("mount should fail");
        assert_eq!(error, AwefsError::BadSuperblock);
    }

    #[test]
    fn superblock_field_bitflip_is_rejected_by_crc() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        disk[20] ^= 0x01; // inside bitmap_start, covered by the CRC
        let error = AwefsVolume::mount(FaultyDisk::new(&mut disk))
            .err()
            .expect("mount should fail");
        assert_eq!(error, AwefsError::BadSuperblock);
    }

    #[test]
    fn superblock_header_length_is_validated() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        // Forge a consistent CRC around a wrong stored header length.
        disk[6] = 71;
        disk[7] = 0;
        reseat_superblock_crc(&mut disk);
        let error = AwefsVolume::mount(FaultyDisk::new(&mut disk))
            .err()
            .expect("mount should fail");
        assert_eq!(error, AwefsError::BadSuperblock);
    }

    #[test]
    fn superblock_unknown_version_is_rejected() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        disk[4..6].copy_from_slice(&99u16.to_le_bytes());
        reseat_superblock_crc(&mut disk);
        let error = AwefsVolume::mount(FaultyDisk::new(&mut disk))
            .err()
            .expect("mount should fail");
        assert_eq!(error, AwefsError::BadSuperblock);
    }

    #[test]
    fn unallocated_write_fails_closed() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
        let target = volume.layout().data_start;
        let mut out = [0u8; BLOCK_SIZE];
        assert_eq!(
            volume.write_block(target, &pattern_block(1)),
            Err(AwefsError::InvalidBlock)
        );
        assert_eq!(
            volume.read_block(target, &mut out),
            Err(AwefsError::InvalidBlock)
        );
        // After allocating, the same operations succeed.
        let allocated = volume.alloc_block().expect("alloc");
        volume
            .write_block(allocated, &pattern_block(1))
            .expect("write");
        volume.read_block(allocated, &mut out).expect("read");
        assert_eq!(out, pattern_block(1));
    }

    #[test]
    fn bitmap_updates_are_durable_across_remount() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        let first;
        {
            let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
            first = volume.alloc_block().expect("alloc");
            volume.alloc_block().expect("alloc second");
            volume.free_block(first).expect("free");
            assert_eq!(volume.used_blocks(), 1);
        }
        // The freed and kept allocation states both survive the reboot.
        let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("remount");
        assert_eq!(volume.used_blocks(), 1);
        assert_eq!(volume.alloc_block().expect("realloc"), first);
    }

    #[test]
    fn crash_during_alloc_flush_leaves_block_free() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        let mut device = FaultyDisk::new(&mut disk);
        device.arm_crash(0);
        let (mut volume, _) = AwefsVolume::mount(device).expect("mount");
        assert_eq!(volume.alloc_block(), Err(AwefsError::Io(StorageError::Io)));
        let media = volume.into_device().reboot();
        let (volume, report) = AwefsVolume::mount(FaultyDisk::new(media)).expect("remount");
        assert_eq!(report.replayed, 0);
        assert_eq!(report.cleared_invalid, 0);
        assert_eq!(volume.used_blocks(), 0);
        assert_eq!(volume.free_blocks(), volume.layout().data_blocks);
    }

    #[test]
    fn bitmap_corruption_outside_data_region_is_rejected() {
        let mut disk = ram_disk();
        let layout = {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format")
        };
        {
            let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
            volume.alloc_block().expect("alloc");
        }
        // Set the first bit past the managed data region on the media.
        let byte = (layout.data_blocks / 8) as usize;
        disk[layout.bitmap_start as usize * BLOCK_SIZE + byte] |= 1 << (layout.data_blocks % 8);
        let error = AwefsVolume::mount(FaultyDisk::new(&mut disk))
            .err()
            .expect("mount should fail");
        assert_eq!(error, AwefsError::BitmapCorrupt);
    }

    #[test]
    fn nonzero_bitmap_word_beyond_capacity_is_rejected() {
        let mut disk = ram_disk();
        let layout = {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format")
        };
        // The on-disk bitmap block holds far more 64-bit words than the
        // in-memory bitmap. A nonzero word beyond the managed data region
        // must fail mount instead of overflowing the in-memory array.
        let base = layout.bitmap_start as usize * BLOCK_SIZE;
        let last_word = base + BLOCK_SIZE - 8;
        disk[last_word..last_word + 8].copy_from_slice(&1u64.to_le_bytes());
        let error = AwefsVolume::mount(FaultyDisk::new(&mut disk))
            .err()
            .expect("mount should fail");
        assert_eq!(error, AwefsError::BitmapCorrupt);
    }

    #[test]
    fn bitmap_padding_beyond_capacity_stays_zero_on_disk() {
        let mut disk = ram_disk();
        let layout = {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format")
        };
        {
            let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
            let first = volume.alloc_block().expect("alloc");
            volume.write_block(first, &pattern_block(6)).expect("write");
        }
        // Serialization must zero-pad every word the in-memory bitmap does
        // not represent instead of indexing out of bounds, and a fresh
        // mount must still accept and reload the resulting media.
        let base = layout.bitmap_start as usize * BLOCK_SIZE;
        let padding = &disk[base + BITMAP_WORDS * 8..base + BLOCK_SIZE];
        assert!(padding.iter().all(|byte| *byte == 0));
        AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("remount with padding");
    }

    #[test]
    fn torn_journal_header_is_cleared_not_replayed() {
        let mut disk = ram_disk();
        let layout = {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format")
        };
        let target;
        {
            let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
            target = volume.alloc_block().expect("alloc");
            volume
                .write_block(target, &pattern_block(5))
                .expect("write");
        }
        // Leave a committed-but-uncleared journal record on the media.
        let mut device = FaultyDisk::new(&mut disk);
        device.arm_crash(1);
        let (mut volume, _) = AwefsVolume::mount(device).expect("mount");
        assert_eq!(
            volume.write_block(target, &pattern_block(9)),
            Err(AwefsError::Io(StorageError::Io))
        );
        let media = volume.into_device().reboot();
        // Corrupt the pending record header so its integrity fails: the
        // record must be cleared, never replayed. The pending record was
        // written with seq 1 in the second volume, so slot 1 is used.
        let pending = (layout.journal_start + 2) as usize * BLOCK_SIZE;
        media[pending] ^= 0xff;
        let (mut volume, report) = AwefsVolume::mount(FaultyDisk::new(media)).expect("remount");
        assert_eq!(report.replayed, 0);
        assert_eq!(report.cleared_invalid, 1);
        let mut out = [0u8; BLOCK_SIZE];
        volume.read_block(target, &mut out).expect("read");
        assert_eq!(out, pattern_block(5));
    }
    #[test]
    fn failed_allocation_flush_rolls_back_memory_and_requires_remount() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
        volume.device.arm_crash(0);
        assert_eq!(volume.alloc_block(), Err(AwefsError::Io(StorageError::Io)));
        assert_eq!(volume.used_blocks(), 0);
        assert_eq!(volume.alloc_block(), Err(AwefsError::VolumePoisoned));

        let media = volume.into_device().reboot();
        let (volume, _) = AwefsVolume::mount(FaultyDisk::new(media)).expect("remount");
        assert_eq!(volume.used_blocks(), 0);
    }

    #[test]
    fn failed_free_flush_keeps_block_allocated_and_requires_remount() {
        let mut disk = ram_disk();
        {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format");
        }
        let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
        let target = volume.alloc_block().expect("alloc");
        let original = pattern_block(17);
        volume
            .write_block(target, &original)
            .expect("write original");
        volume.device.arm_crash(0);
        assert_eq!(
            volume.free_block(target),
            Err(AwefsError::Io(StorageError::Io))
        );
        assert_eq!(volume.used_blocks(), 1);
        let mut out = [0u8; BLOCK_SIZE];
        assert_eq!(
            volume.read_block(target, &mut out),
            Err(AwefsError::VolumePoisoned)
        );

        let media = volume.into_device().reboot();
        let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(media)).expect("remount");
        assert_eq!(volume.used_blocks(), 1);
        volume
            .read_block(target, &mut out)
            .expect("read after remount");
        assert_eq!(out, original);
    }

    #[test]
    fn journal_recovery_refuses_unallocated_targets() {
        let mut disk = ram_disk();
        let layout = {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format")
        };
        let target;
        {
            let (mut volume, _) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
            target = volume.alloc_block().expect("alloc");
            volume
                .write_block(target, &pattern_block(23))
                .expect("write original");
            volume.free_block(target).expect("free");
        }

        let payload = pattern_block(99);
        {
            let mut device = FaultyDisk::new(&mut disk);
            let header_block = layout.journal_start + 2;
            let payload_block = header_block + 1;
            let mut header_buf = [0u8; BLOCK_SIZE];
            JournalHeader {
                seq: 1,
                target,
                payload_crc: crc32(&payload),
            }
            .encode_into(&mut header_buf);
            device
                .write_block(payload_block, &payload)
                .expect("write payload");
            device
                .write_block(header_block, &header_buf)
                .expect("write header");
            device.flush().expect("flush journal");
        }

        let (mut volume, report) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("remount");
        assert_eq!(report.replayed, 0);
        assert_eq!(report.cleared_invalid, 1);
        assert_eq!(volume.alloc_block().expect("reallocate"), target);
        let mut out = [0u8; BLOCK_SIZE];
        volume.read_block(target, &mut out).expect("read original");
        assert_eq!(out, pattern_block(23));
    }
}
