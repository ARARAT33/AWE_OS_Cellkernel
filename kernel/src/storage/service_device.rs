//! Bridge from the exclusive storaged partition handle to the kernel
//! `SectorDevice` contract.
//!
//! The boot path publishes an `ExclusivePartitionDevice` bounded to the
//! validated AWEOS data partition. This wrapper is what the future
//! storaged service loop consumes: it drives the handle with its fixed
//! owner token, exposes partition-relative addressing (capacity is the
//! granted sector count), and maps owner/capability denial to the explicit
//! `Permission` error instead of a generic I/O failure.
//!
//! Honest limits: the owner token is still the plain identifier supplied
//! at handoff, not kernel-authenticated caller identity; a trusted
//! supervisor/IPC boundary must exist before this type is reachable from
//! untrusted processes.

use super::StorageError;
use super::sector_device::{SECTOR_SIZE, SectorDevice, validate_sector_range};
use awe_storaged::{
    DeviceCapabilities, DeviceError, ExclusivePartitionDevice, OwnerToken, PartitionBounds,
    SectorIo,
};

/// Map a typed storaged device error onto the kernel storage error.
/// Ownership and capability denials stay explicit as `Permission`.
fn map_device_error(error: DeviceError) -> StorageError {
    match error {
        DeviceError::OutOfBounds => StorageError::InvalidBlock,
        DeviceError::NotOwner | DeviceError::NotPermitted => StorageError::Permission,
        DeviceError::ReadOnly => StorageError::ReadOnly,
        DeviceError::BufferTooSmall => StorageError::BufferTooSmall,
        DeviceError::Io => StorageError::Io,
        DeviceError::Unsupported => StorageError::Unsupported,
        DeviceError::TooLarge => StorageError::TooLarge,
    }
}

/// Kernel `SectorDevice` view of one exclusive, capability-checked storaged
/// partition handle. All addressing is partition-relative: capacity is the
/// granted sector count, and every operation re-checks owner, capability
/// and bounds inside the handle before the backend device is touched.
pub struct ServiceBlockDevice<S: SectorIo> {
    handle: ExclusivePartitionDevice<S>,
    owner: OwnerToken,
}

impl<S: SectorIo> ServiceBlockDevice<S> {
    /// Wrap a handle for use by the single owning service. The owner token
    /// must be the one the handle was granted to; any mismatch is denied
    /// by the handle on first use.
    pub fn new(handle: ExclusivePartitionDevice<S>, owner: OwnerToken) -> Self {
        Self { handle, owner }
    }

    pub fn owner(&self) -> OwnerToken {
        self.owner
    }

    pub fn handle_bounds(&self) -> PartitionBounds {
        self.handle.bounds()
    }

    pub fn handle_capabilities(&self) -> DeviceCapabilities {
        self.handle.capabilities()
    }

    /// Consume the bridge and hand the exclusive handle back.
    pub fn into_handle(self) -> ExclusivePartitionDevice<S> {
        self.handle
    }
}

impl<S: SectorIo> SectorDevice for ServiceBlockDevice<S> {
    fn capacity_sectors(&self) -> u64 {
        self.handle.bounds().sector_count()
    }

    fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), StorageError> {
        validate_sector_range(
            self.capacity_sectors(),
            sector,
            out.len().div_ceil(SECTOR_SIZE),
            out.len(),
        )?;
        self.handle
            .read(self.owner, sector, out)
            .map_err(map_device_error)
    }

    fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), StorageError> {
        validate_sector_range(
            self.capacity_sectors(),
            sector,
            data.len().div_ceil(SECTOR_SIZE),
            data.len(),
        )?;
        self.handle
            .write(self.owner, sector, data)
            .map_err(map_device_error)
    }

    fn flush(&mut self) -> Result<(), StorageError> {
        self.handle.flush(self.owner).map_err(map_device_error)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    use std::vec::Vec;

    /// Recording 512-byte-sector backend; tests place sentinel sectors
    /// immediately before and after the granted partition range.
    struct FakeDevice {
        data: Vec<u8>,
        fail_flush: bool,
    }

    impl FakeDevice {
        const SECTORS: u64 = 64;
        const START: u64 = 8;
        const COUNT: u64 = 32;

        fn new() -> Self {
            Self {
                data: std::vec![0u8; (Self::SECTORS as usize) * SECTOR_SIZE],
                fail_flush: false,
            }
        }

        fn word(&self, sector: u64) -> u64 {
            let base = (sector as usize) * SECTOR_SIZE;
            let mut value = [0u8; 8];
            value.copy_from_slice(&self.data[base..base + 8]);
            u64::from_le_bytes(value)
        }

        fn set_word(&mut self, sector: u64, value: u64) {
            let base = (sector as usize) * SECTOR_SIZE;
            self.data[base..base + 8].copy_from_slice(&value.to_le_bytes());
        }
    }

    impl SectorIo for FakeDevice {
        fn capacity_sectors(&self) -> u64 {
            Self::SECTORS
        }

        fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), DeviceError> {
            if out.is_empty()
                || !out.len().is_multiple_of(SECTOR_SIZE)
                || (sector as usize) * SECTOR_SIZE + out.len() > self.data.len()
            {
                return Err(DeviceError::OutOfBounds);
            }
            let base = (sector as usize) * SECTOR_SIZE;
            out.copy_from_slice(&self.data[base..base + out.len()]);
            Ok(())
        }

        fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), DeviceError> {
            if data.is_empty()
                || !data.len().is_multiple_of(SECTOR_SIZE)
                || (sector as usize) * SECTOR_SIZE + data.len() > self.data.len()
            {
                return Err(DeviceError::OutOfBounds);
            }
            let base = (sector as usize) * SECTOR_SIZE;
            self.data[base..base + data.len()].copy_from_slice(data);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), DeviceError> {
            if self.fail_flush {
                return Err(DeviceError::Io);
            }
            Ok(())
        }
    }

    const OWNER: OwnerToken = OwnerToken::new(0x5354_4F52);

    fn full_capabilities() -> DeviceCapabilities {
        DeviceCapabilities::READ
            .union(DeviceCapabilities::WRITE)
            .union(DeviceCapabilities::FLUSH)
    }

    fn bounds() -> PartitionBounds {
        PartitionBounds::new(FakeDevice::START, FakeDevice::COUNT, FakeDevice::SECTORS)
            .expect("valid bounds")
    }

    fn bridged(device: FakeDevice) -> ServiceBlockDevice<FakeDevice> {
        let handle = ExclusivePartitionDevice::new(device, bounds(), full_capabilities(), OWNER)
            .expect("handle");
        ServiceBlockDevice::new(handle, OWNER)
    }

    #[test]
    fn bridge_capacity_is_the_partition_sector_count() {
        let bridge = bridged(FakeDevice::new());
        assert_eq!(bridge.capacity_sectors(), FakeDevice::COUNT);
        assert_eq!(bridge.handle_bounds().start_lba(), FakeDevice::START);
        assert_eq!(bridge.owner(), OWNER);
    }

    #[test]
    fn bridge_io_is_partition_relative_and_never_leaves_the_grant() {
        let mut device = FakeDevice::new();
        device.set_word(8, 0x1111); // first partition sector
        device.set_word(7, 0xAAAA); // sentinel before the partition
        device.set_word(40, 0xBBBB); // first sector after the partition
        let mut bridge = bridged(device);
        let mut out = [0u8; SECTOR_SIZE];
        bridge.read_sectors(0, &mut out).expect("relative read");
        assert_eq!(u64::from_le_bytes(out[0..8].try_into().unwrap()), 0x1111);
        let mut data = [0u8; SECTOR_SIZE];
        data[0..8].copy_from_slice(&0xABCDu64.to_le_bytes());
        bridge
            .write_sectors(FakeDevice::COUNT - 1, &data)
            .expect("last sector write");
        let device = bridge.into_handle().into_device();
        assert_eq!(device.word(39), 0xABCD); // absolute = start + relative
        assert_eq!(device.word(7), 0xAAAA); // sentinel untouched
        assert_eq!(device.word(40), 0xBBBB); // sentinel untouched
    }

    #[test]
    fn bridge_maps_owner_denial_to_permission_not_io() {
        let handle =
            ExclusivePartitionDevice::new(FakeDevice::new(), bounds(), full_capabilities(), OWNER)
                .expect("handle");
        // The bridge presents a different owner than the handle grants:
        // every operation must fail with the explicit Permission error.
        let mut bridge = ServiceBlockDevice::new(handle, OwnerToken::new(OWNER.id() + 1));
        let mut buffer = [0u8; SECTOR_SIZE];
        assert_eq!(
            bridge.read_sectors(0, &mut buffer),
            Err(StorageError::Permission)
        );
        assert_eq!(
            bridge.write_sectors(0, &buffer),
            Err(StorageError::Permission)
        );
        assert_eq!(bridge.flush(), Err(StorageError::Permission));
    }

    #[test]
    fn bridge_maps_capability_denial_to_permission() {
        let read_only = DeviceCapabilities::READ.union(DeviceCapabilities::FLUSH);
        let handle = ExclusivePartitionDevice::new(FakeDevice::new(), bounds(), read_only, OWNER)
            .expect("handle");
        let mut bridge = ServiceBlockDevice::new(handle, OWNER);
        let buffer = [0u8; SECTOR_SIZE];
        assert_eq!(
            bridge.write_sectors(0, &buffer),
            Err(StorageError::Permission)
        );
        bridge.flush().expect("flush still permitted");
    }

    #[test]
    fn bridge_out_of_bounds_and_bad_buffers_fail_closed() {
        let mut bridge = bridged(FakeDevice::new());
        let mut buffer = [0u8; SECTOR_SIZE];
        assert_eq!(
            bridge.read_sectors(FakeDevice::COUNT, &mut buffer),
            Err(StorageError::InvalidBlock)
        );
        assert_eq!(
            bridge.read_sectors(0, &mut buffer[..SECTOR_SIZE / 2]),
            Err(StorageError::BufferTooSmall)
        );
        assert_eq!(
            bridge.write_sectors(0, &buffer[..SECTOR_SIZE / 2]),
            Err(StorageError::BufferTooSmall)
        );
        assert_eq!(
            bridge.write_sectors(0, &[]),
            Err(StorageError::InvalidBlock)
        );
    }

    #[test]
    fn bridge_propagates_backend_io_and_flush_errors() {
        let mut device = FakeDevice::new();
        device.fail_flush = true;
        let mut bridge = bridged(device);
        let buffer = [0u8; SECTOR_SIZE];
        assert_eq!(bridge.flush(), Err(StorageError::Io));
        bridge.write_sectors(0, &buffer).expect("write still works");
    }
}
