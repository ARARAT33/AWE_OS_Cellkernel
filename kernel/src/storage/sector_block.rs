//! 512-byte-sector device to 4096-byte-block storage adapter.
//!
//! Bridges the `SectorDevice` hardware contract onto the storage core's
//! `BlockDevice` (4096-byte blocks) so GPT scanning, AWEFS and storaged
//! can run over real 512-byte-sector hardware. Writes are write-through:
//! every block or byte written is fully on the device before the call
//! returns, so `flush()` ordering is simply "all writes issued, then the
//! device flush". Partial-block writes go through an explicit bounded
//! read-modify-write path that never alters bytes outside the requested
//! range.
//!
//! Honest limits: no write-back cache, no request queue, no partition
//! awareness, and the device capacity must be an exact multiple of one
//! block (the leftover tail would otherwise be silently unusable, so it
//! is refused instead).

use super::sector_device::{SECTOR_SIZE, SectorDevice, validate_sector_range};
use super::{BLOCK_SIZE, BlockDevice, StorageError};

/// Whole 512-byte sectors covered by one 4096-byte storage block.
pub const SECTORS_PER_BLOCK: usize = BLOCK_SIZE / SECTOR_SIZE;

/// Bounded I/O accounting, host-verifiable and reported to diagnostics.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AdapterStats {
    pub block_reads: u64,
    pub block_writes: u64,
    pub full_sector_writes: u64,
    pub read_modify_writes: u64,
    pub bytes_written: u64,
}

/// Adapter implementing 4096-byte `BlockDevice` over 512-byte sectors.
pub struct SectorBlockAdapter<D: SectorDevice> {
    device: D,
    capacity_sectors: u64,
    read_only: bool,
    stats: AdapterStats,
}

impl<D: SectorDevice> SectorBlockAdapter<D> {
    /// Wraps a real device. Fails closed on zero capacity or on a
    /// capacity that is not a whole number of storage blocks.
    pub fn new(device: D, read_only: bool) -> Result<Self, StorageError> {
        let capacity_sectors = device.capacity_sectors();
        if capacity_sectors == 0 {
            return Err(StorageError::InvalidBlock);
        }
        if !capacity_sectors.is_multiple_of(SECTORS_PER_BLOCK as u64) {
            return Err(StorageError::InvalidBlock);
        }
        Ok(Self {
            device,
            capacity_sectors,
            read_only,
            stats: AdapterStats::default(),
        })
    }

    pub const fn read_only(&self) -> bool {
        self.read_only
    }

    pub const fn stats(&self) -> AdapterStats {
        self.stats
    }

    pub fn into_inner(self) -> D {
        self.device
    }

    /// Byte-granular write with explicit read-modify-write on any
    /// partially covered sector. Returns the number of bytes written.
    /// Fails closed before touching the device if the range is invalid.
    pub fn write_bytes(&mut self, byte_offset: u64, data: &[u8]) -> Result<usize, StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnly);
        }
        if data.is_empty() {
            return Err(StorageError::InvalidBlock);
        }
        let capacity_bytes = self
            .capacity_sectors
            .checked_mul(SECTOR_SIZE as u64)
            .ok_or(StorageError::TooLarge)?;
        let end = byte_offset
            .checked_add(data.len() as u64)
            .ok_or(StorageError::InvalidBlock)?;
        if end > capacity_bytes {
            return Err(StorageError::InvalidBlock);
        }
        let mut written = 0usize;
        let mut cursor = byte_offset;
        while written < data.len() {
            let sector = cursor / SECTOR_SIZE as u64;
            let offset_in_sector = (cursor % SECTOR_SIZE as u64) as usize;
            let chunk = core::cmp::min(SECTOR_SIZE - offset_in_sector, data.len() - written);
            let covers_whole_sector = offset_in_sector == 0 && chunk == SECTOR_SIZE;
            if covers_whole_sector {
                self.device
                    .write_sectors(sector, &data[written..written + chunk])?;
                self.stats.full_sector_writes += 1;
            } else {
                let mut raw = [0u8; SECTOR_SIZE];
                self.device.read_sectors(sector, &mut raw)?;
                raw[offset_in_sector..offset_in_sector + chunk]
                    .copy_from_slice(&data[written..written + chunk]);
                self.device.write_sectors(sector, &raw)?;
                self.stats.read_modify_writes += 1;
            }
            cursor += chunk as u64;
            written += chunk;
        }
        self.stats.bytes_written += written as u64;
        Ok(written)
    }
}

impl<D: SectorDevice> BlockDevice for SectorBlockAdapter<D> {
    fn block_count(&self) -> u64 {
        self.capacity_sectors / SECTORS_PER_BLOCK as u64
    }

    fn read_block(&mut self, block: u64, out: &mut [u8]) -> Result<(), StorageError> {
        if out.len() != BLOCK_SIZE {
            return Err(StorageError::BufferTooSmall);
        }
        if block >= self.block_count() {
            return Err(StorageError::InvalidBlock);
        }
        let first_sector = block * SECTORS_PER_BLOCK as u64;
        for index in 0..SECTORS_PER_BLOCK {
            let offset = index * SECTOR_SIZE;
            validate_sector_range(
                self.capacity_sectors,
                first_sector + index as u64,
                1,
                SECTOR_SIZE,
            )?;
            self.device.read_sectors(
                first_sector + index as u64,
                &mut out[offset..offset + SECTOR_SIZE],
            )?;
        }
        self.stats.block_reads += 1;
        Ok(())
    }

    fn write_block(&mut self, block: u64, data: &[u8]) -> Result<(), StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnly);
        }
        if data.len() != BLOCK_SIZE {
            return Err(StorageError::BufferTooSmall);
        }
        if block >= self.block_count() {
            return Err(StorageError::InvalidBlock);
        }
        let first_sector = block * SECTORS_PER_BLOCK as u64;
        for index in 0..SECTORS_PER_BLOCK {
            let offset = index * SECTOR_SIZE;
            validate_sector_range(
                self.capacity_sectors,
                first_sector + index as u64,
                1,
                SECTOR_SIZE,
            )?;
            self.device.write_sectors(
                first_sector + index as u64,
                &data[offset..offset + SECTOR_SIZE],
            )?;
            self.stats.full_sector_writes += 1;
        }
        self.stats.block_writes += 1;
        self.stats.bytes_written += BLOCK_SIZE as u64;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), StorageError> {
        self.device.flush()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    /// In-memory 512-byte-sector device with fault injection and
    /// operation counting, used only by tests.
    struct MemSectorDevice {
        sectors: std::vec::Vec<[u8; SECTOR_SIZE]>,
        fail_flush: bool,
        flushes: u64,
        reads: u64,
        writes: u64,
    }

    impl MemSectorDevice {
        fn new(count: usize) -> Self {
            Self {
                sectors: std::vec![ [0u8; SECTOR_SIZE]; count ],
                fail_flush: false,
                flushes: 0,
                reads: 0,
                writes: 0,
            }
        }
    }

    impl SectorDevice for MemSectorDevice {
        fn capacity_sectors(&self) -> u64 {
            self.sectors.len() as u64
        }
        fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), StorageError> {
            validate_sector_range(
                self.capacity_sectors(),
                sector,
                out.len() / SECTOR_SIZE,
                out.len(),
            )?;
            let base = sector as usize;
            for (index, chunk) in out.chunks_mut(SECTOR_SIZE).enumerate() {
                chunk.copy_from_slice(&self.sectors[base + index]);
            }
            self.reads += 1;
            Ok(())
        }
        fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), StorageError> {
            validate_sector_range(
                self.capacity_sectors(),
                sector,
                data.len() / SECTOR_SIZE,
                data.len(),
            )?;
            let base = sector as usize;
            for (index, chunk) in data.chunks(SECTOR_SIZE).enumerate() {
                self.sectors[base + index].copy_from_slice(chunk);
            }
            self.writes += 1;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), StorageError> {
            if self.fail_flush {
                return Err(StorageError::Io);
            }
            self.flushes += 1;
            Ok(())
        }
    }

    fn adapter(count: usize) -> SectorBlockAdapter<MemSectorDevice> {
        SectorBlockAdapter::new(MemSectorDevice::new(count), false).expect("valid adapter")
    }

    #[test]
    fn refuses_zero_and_unaligned_capacity() {
        assert_eq!(
            SectorBlockAdapter::new(MemSectorDevice::new(0), false).map(|_| ()),
            Err(StorageError::InvalidBlock)
        );
        // 9 sectors is not a whole number of 4096-byte blocks.
        assert_eq!(
            SectorBlockAdapter::new(MemSectorDevice::new(9), false).map(|_| ()),
            Err(StorageError::InvalidBlock)
        );
        assert_eq!(SECTORS_PER_BLOCK, 8);
    }

    #[test]
    fn block_round_trip_uses_eight_sectors() {
        let mut adapter = adapter(16);
        assert_eq!(adapter.block_count(), 2);
        let mut block = [0u8; BLOCK_SIZE];
        for (index, byte) in block.iter_mut().enumerate() {
            *byte = (index % 251) as u8;
        }
        adapter.write_block(1, &block).expect("write block");
        let mut back = [0u8; BLOCK_SIZE];
        adapter.read_block(1, &mut back).expect("read block");
        assert_eq!(block, back);
        let stats = adapter.stats();
        assert_eq!((stats.block_reads, stats.block_writes), (1, 1));
        assert_eq!(stats.full_sector_writes, 8);
    }

    #[test]
    fn partial_write_preserves_neighbouring_bytes_across_sectors() {
        let mut adapter = adapter(8);
        // Fill the whole device with a known pattern.
        let block = [0xA5u8; BLOCK_SIZE];
        adapter.write_block(0, &block).expect("fill");
        // Patch three bytes straddling the sector 0/1 boundary.
        adapter.write_bytes(510, &[0x11, 0x22, 0x33]).expect("rmw");
        let mut back = [0u8; BLOCK_SIZE];
        adapter.read_block(0, &mut back).expect("read");
        assert_eq!(back[509], 0xA5);
        assert_eq!(&back[510..513], &[0x11, 0x22, 0x33]);
        assert_eq!(back[513], 0xA5);
        assert_eq!(adapter.stats().read_modify_writes, 2);
        // Unaligned start inside a sector: also RMW, never clobbers.
        adapter.write_bytes(1000, &[0x77]).expect("rmw2");
        adapter.read_block(0, &mut back).expect("read2");
        assert_eq!(back[999], 0xA5);
        assert_eq!(back[1000], 0x77);
        assert_eq!(back[1001], 0xA5);
    }

    #[test]
    fn whole_sector_coverage_skips_rmw() {
        let mut adapter = adapter(8);
        adapter
            .write_bytes(0, &[0x5Au8; SECTOR_SIZE])
            .expect("one full sector");
        let stats = adapter.stats();
        assert_eq!(stats.full_sector_writes, 1);
        assert_eq!(stats.read_modify_writes, 0);
    }

    #[test]
    fn refuses_out_of_range_blocks_and_bad_buffers() {
        let mut adapter = adapter(8);
        let mut block = [0u8; BLOCK_SIZE];
        assert_eq!(
            adapter.read_block(1, &mut block),
            Err(StorageError::InvalidBlock)
        );
        assert_eq!(
            adapter.write_block(0, &block[..100]),
            Err(StorageError::BufferTooSmall)
        );
        let mut short = [0u8; SECTOR_SIZE];
        assert_eq!(
            adapter.read_block(0, &mut short),
            Err(StorageError::BufferTooSmall)
        );
        assert_eq!(adapter.write_bytes(0, &[]), Err(StorageError::InvalidBlock));
        assert_eq!(
            adapter.write_bytes(4096 * 8, &[0x01]),
            Err(StorageError::InvalidBlock)
        );
    }

    #[test]
    fn read_only_device_refuses_writes_but_reads_work() {
        let device = MemSectorDevice::new(8);
        let mut adapter = SectorBlockAdapter::new(device, true).expect("adapter");
        assert!(adapter.read_only());
        let mut block = [0u8; BLOCK_SIZE];
        assert_eq!(adapter.write_block(0, &block), Err(StorageError::ReadOnly));
        assert_eq!(adapter.write_bytes(0, &[1]), Err(StorageError::ReadOnly));
        assert_eq!(adapter.read_block(0, &mut block), Ok(()));
    }

    #[test]
    fn flush_forwards_and_propagates_device_errors() {
        let mut first = adapter(8);
        first.flush().expect("flush ok");
        assert_eq!(first.stats().read_modify_writes, 0);
        let mut failing = adapter(8);
        failing.device.fail_flush = true;
        assert_eq!(failing.flush(), Err(StorageError::Io));
    }

    #[test]
    fn write_through_means_flush_ordering_is_total() {
        // Every write is on the device before the call returns, so a
        // flush after any sequence of writes orders all of them.
        let mut adapter = adapter(16);
        adapter.write_bytes(0, &[0x01]).expect("w1");
        adapter.write_bytes(5000, &[0x02]).expect("w2");
        adapter.write_block(1, &[0x03; BLOCK_SIZE]).expect("w3");
        adapter.flush().expect("flush");
        assert_eq!(adapter.stats().bytes_written, 1 + 1 + BLOCK_SIZE as u64);
    }
}
