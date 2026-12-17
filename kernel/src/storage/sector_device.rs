//! Reusable bounded sector-device interface for real block hardware.
//!
//! This is the device-side contract extracted from the boot-time VirtIO
//! block path so the storage layer can be driven by any 512-byte-sector
//! device (VirtIO blk today, AHCI/NVMe/USB mass storage later) without
//! filesystem code knowing the transport. It is intentionally tiny:
//! capacity, bounded sector reads/writes and one flush operation with
//! typed, fail-closed validation helpers.
//!
//! Honest limits: fixed 512-byte sectors, no scatter/gather, no async
//! completion, no queue semantics (see `drivers::block_layer` for the
//! bounded request queue), and no built-in caching. Callers validate
//! ranges with `validate_sector_range`; every implementation must also
//! refuse out-of-bounds access itself rather than trusting callers.

use super::StorageError;

/// Fixed logical sector size of the devices this interface models.
pub const SECTOR_SIZE: usize = 512;

/// A 512-byte-sector block device with bounded, fail-closed I/O.
pub trait SectorDevice {
    /// Total number of 512-byte sectors; zero-capacity devices are
    /// rejected by adapter constructors and are never usable.
    fn capacity_sectors(&self) -> u64;
    /// Read exactly `out.len() / SECTOR_SIZE` consecutive sectors.
    fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), StorageError>;
    /// Write exactly `data.len() / SECTOR_SIZE` consecutive sectors.
    fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), StorageError>;
    /// Durably flush previously written sectors, or `Unsupported`.
    fn flush(&mut self) -> Result<(), StorageError>;
}

/// Fail-closed validation of one bounded sector operation.
///
/// * zero-length operations are refused (`InvalidBlock`),
/// * the buffer must match the operation size exactly (`BufferTooSmall`),
/// * `sector + len` must not overflow and must stay within capacity
///   (`InvalidBlock`).
pub fn validate_sector_range(
    capacity_sectors: u64,
    sector: u64,
    len_sectors: usize,
    buffer_len: usize,
) -> Result<(), StorageError> {
    if len_sectors == 0 {
        return Err(StorageError::InvalidBlock);
    }
    let byte_len = len_sectors
        .checked_mul(SECTOR_SIZE)
        .ok_or(StorageError::TooLarge)?;
    if buffer_len != byte_len {
        return Err(StorageError::BufferTooSmall);
    }
    let end = sector
        .checked_add(len_sectors as u64)
        .ok_or(StorageError::InvalidBlock)?;
    if end > capacity_sectors {
        return Err(StorageError::InvalidBlock);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    #[test]
    fn accepts_exact_in_bounds_ranges() {
        assert_eq!(validate_sector_range(100, 0, 1, SECTOR_SIZE), Ok(()));
        assert_eq!(validate_sector_range(100, 92, 8, 8 * SECTOR_SIZE), Ok(()));
    }

    #[test]
    fn refuses_zero_length_and_buffer_mismatch() {
        assert_eq!(
            validate_sector_range(100, 0, 0, 0),
            Err(StorageError::InvalidBlock)
        );
        assert_eq!(
            validate_sector_range(100, 0, 2, SECTOR_SIZE),
            Err(StorageError::BufferTooSmall)
        );
        assert_eq!(
            validate_sector_range(100, 0, 1, 2 * SECTOR_SIZE),
            Err(StorageError::BufferTooSmall)
        );
    }

    #[test]
    fn refuses_overflow_and_past_end() {
        assert_eq!(
            validate_sector_range(100, u64::MAX, 1, SECTOR_SIZE),
            Err(StorageError::InvalidBlock)
        );
        assert_eq!(
            validate_sector_range(100, 100, 1, SECTOR_SIZE),
            Err(StorageError::InvalidBlock)
        );
        assert_eq!(
            validate_sector_range(100, 93, 8, 8 * SECTOR_SIZE),
            Err(StorageError::InvalidBlock)
        );
    }
}
