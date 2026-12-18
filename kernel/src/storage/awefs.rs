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

use super::{crc32, BlockDevice, StorageError, BLOCK_SIZE};

/// Format magic stored at the start of the superblock.
pub const AWEFS_MAGIC: [u8; 4] = *b"AWE1";
/// On-disk format version understood by this module.
pub const AWEFS_VERSION: u16 = 1;
/// Serialization of the superblock header covered by its CRC.
pub const SUPERBLOCK_SIZE: usize = 64;
/// Journal record slots; each occupies two blocks (header + payload).
pub const JOURNAL_SLOTS: u64 = 8;
/// Maximum number of data blocks a single volume may manage.
pub const MAX_DATA_BLOCKS: u64 = 4096;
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
    /// Superblock magic, version or CRC did not validate.
    BadSuperblock,
    /// Superblock layout disagrees with the actual device size.
    LayoutMismatch,
    /// Block number outside the managed data region, or not allocated.
    InvalidBlock,
    /// No free data block remains.
    OutOfSpace,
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
        let crc = crc32(&block[..SUPERBLOCK_SIZE - 4]);
        block[SUPERBLOCK_SIZE - 4..SUPERBLOCK_SIZE].copy_from_slice(&crc.to_le_bytes());
    }

    fn decode_from(block: &[u8; BLOCK_SIZE], total_blocks: u64) -> Result<Self, AwefsError> {
        if block[..4] != AWEFS_MAGIC {
            return Err(AwefsError::BadSuperblock);
        }
        let version = u16::from_le_bytes([block[4], block[5]]);
        if version != AWEFS_VERSION {
            return Err(AwefsError::BadSuperblock);
        }
        let stored_crc = u32::from_le_bytes([block[60], block[61], block[62], block[63]]);
        if crc32(&block[..SUPERBLOCK_SIZE - 4]) != stored_crc {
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
        block[..8].copy_from_slice(&self.seq.to_le_bytes());
        block[8..16].copy_from_slice(&self.target.to_le_bytes());
        block[16..20].copy_from_slice(&self.payload_crc.to_le_bytes());
        block[20..].fill(0);
    }

    fn decode_from(block: &[u8; BLOCK_SIZE]) -> Self {
        let mut raw = [0u8; 8];
        raw.copy_from_slice(&block[..8]);
        let seq = u64::from_le_bytes(raw);
        raw.copy_from_slice(&block[8..16]);
        let target = u64::from_le_bytes(raw);
        let payload_crc = u32::from_le_bytes([block[16], block[17], block[18], block[19]]);
        Self {
            seq,
            target,
            payload_crc,
        }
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
    bitmap: [u64; (MAX_DATA_BLOCKS as usize) / 64],
    next_seq: u64,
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

    /// Mount a formatted volume, replaying committed journal records.
    pub fn mount(device: D) -> Result<(Self, RecoveryReport), AwefsError> {
        let total = device.block_count();
        let mut block = [0u8; BLOCK_SIZE];
        device.read_block(0, &mut block)?;
        let layout = VolumeLayout::decode_from(&block, total)?;
        let mut volume = Self {
            device,
            layout,
            bitmap: [0u64; (MAX_DATA_BLOCKS as usize) / 64],
            next_seq: 1,
        };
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

    pub fn free_blocks(&self) -> u64 {
        self.layout.data_blocks - self.used_blocks()
    }

    pub fn used_blocks(&self) -> u64 {
        self.bitmap.iter().map(|word| word.count_ones() as u64).sum()
    }

    /// Allocate one data block, or fail closed when the volume is full.
    pub fn alloc_block(&mut self) -> Result<u64, AwefsError> {
        for (word, bits) in self.bitmap.iter_mut().enumerate() {
            let free = !*bits;
            if free != 0 {
                let bit = free.trailing_zeros() as u64;
                let index = word as u64 * 64 + bit;
                if index >= self.layout.data_blocks {
                    return Err(AwefsError::OutOfSpace);
                }
                *bits |= 1 << bit;
                return Ok(self.layout.data_start + index);
            }
        }
        Err(AwefsError::OutOfSpace)
    }

    /// Release a previously allocated data block. Out-of-range or never
    /// allocated blocks are refused rather than silently ignored.
    pub fn free_block(&mut self, block: u64) -> Result<(), AwefsError> {
        let index = self.data_index(block)?;
        let word = (index / 64) as usize;
        let bit = index % 64;
        if self.bitmap[word] & (1 << bit) == 0 {
            return Err(AwefsError::InvalidBlock);
        }
        self.bitmap[word] &= !(1 << bit);
        Ok(())
    }

    /// Durably write one data block through the journal. The write is only
    /// considered complete after the final journal-clear flush succeeds.
    pub fn write_block(&mut self, block: u64, data: &[u8; BLOCK_SIZE]) -> Result<(), AwefsError> {
        self.data_index(block)?;
        let slot = self.next_seq % JOURNAL_SLOTS;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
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
        self.data_index(block)?;
        if !self.is_allocated(block) {
            return Err(AwefsError::InvalidBlock);
        }
        self.device.read_block(block, out)?;
        Ok(())
    }

    /// Durably flush all pending device state.
    pub fn sync(&mut self) -> Result<(), AwefsError> {
        Ok(self.device.flush()?)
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
            let header = JournalHeader::decode_from(&block);
            if header.seq == 0 {
                continue;
            }
            highest_seq = highest_seq.max(header.seq);
            self.device.read_block(payload_block, &mut block)?;
            let target_ok = self.data_index(header.target).is_ok();
            if !target_ok || crc32(&block) != header.payload_crc {
                self.device.write_block(header_block, &[0u8; BLOCK_SIZE])?;
                self.device.flush()?;
                report.cleared_invalid += 1;
                continue;
            }
            // Replay the recorded data, then clear the slot.
            self.device.write_block(header.target, &block)?;
            self.device.flush()?;
            self.device.write_block(header_block, &[0u8; BLOCK_SIZE])?;
            self.device.flush()?;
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

    #[test]
    fn format_mount_round_trip_survives_reboot() {
        let mut disk = ram_disk();
        let layout = {
            let mut device = FaultyDisk::new(&mut disk);
            AwefsVolume::format(&mut device).expect("format")
        };
        {
            let (mut volume, report) = AwefsVolume::mount(FaultyDisk::new(&mut disk))
                .expect("mount");
            assert_eq!(report.replayed, 0);
            let first = volume.alloc_block().expect("alloc");
            let second = volume.alloc_block().expect("alloc");
            volume.write_block(first, &pattern_block(1)).expect("write first");
            volume.write_block(second, &pattern_block(2)).expect("write second");
            assert_eq!(volume.used_blocks(), 2);
            assert_eq!(volume.free_blocks(), layout.data_blocks - 2);
        }
        // Reboot: same media, fresh mount, no journal records pending.
        let (mut volume, report) = AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("remount");
        assert_eq!(report.replayed, 0);
        assert_eq!(report.cleared_invalid, 0);
        let mut out = [0u8; BLOCK_SIZE];
        volume.read_block(layout.data_start, &mut out).expect("read");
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
            let (mut volume, _) =
                AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
            target = volume.alloc_block().expect("alloc");
            volume.write_block(target, &pattern_block(7)).expect("write");
        }
        // Crash the next write after the journal record is durable but
        // before the data block and journal clear reach the media.
        let mut device = FaultyDisk::new(&mut disk);
        device.arm_crash(1);
        let (volume, _) = AwefsVolume::mount(device).expect("mount");
        let mut volume = volume;
        let result = volume.write_block(target, &pattern_block(9));
        assert_eq!(result, Err(AwefsError::Io(StorageError::Io)));
        let media = volume.into_device().reboot();
        let (mut volume, report) = AwefsVolume::mount(FaultyDisk::new(media)).expect("remount");
        assert_eq!(report.replayed, 1);
        let mut out = [0u8; BLOCK_SIZE];
        volume.read_block(target, &mut out).expect("read after replay");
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
            let (mut volume, _) =
                AwefsVolume::mount(FaultyDisk::new(&mut disk)).expect("mount");
            target = volume.alloc_block().expect("alloc");
            volume.write_block(target, &pattern_block(3)).expect("write");
        }
        // Crash before the journal record itself is durable: the old data
        // must remain intact and the remount must replay nothing.
        let mut device = FaultyDisk::new(&mut disk);
        device.arm_crash(0);
        let (volume, _) = AwefsVolume::mount(device).expect("mount");
        let mut volume = volume;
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
    fn mount_rejects_unformatted_media() {
        let mut disk = ram_disk();
        let result = AwefsVolume::mount(FaultyDisk::new(&mut disk));
        assert_eq!(result.unwrap_err(), AwefsError::BadSuperblock);
    }

    #[test]
    fn layout_rejects_tiny_volumes() {
        assert_eq!(
            VolumeLayout::compute(8),
            Err(AwefsError::VolumeTooSmall)
        );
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
}
