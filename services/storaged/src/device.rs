//! Exclusive, capability-checked block-device ownership for storaged.
//!
//! This is the device-ownership contract behind the service boundary: the
//! boot path hands a real block device to storaged exactly once, bounded to
//! validated GPT partition bounds, and every later access is checked
//! against (a) the single owner token, (b) the granted capabilities and
//! (c) the partition bounds before any byte reaches hardware.
//!
//! Honest limits: the owner token is a plain identifier supplied at
//! handoff, not a kernel-authenticated capability; a future trusted
//! IPC/supervisor boundary must derive it from kernel-owned caller
//! context. Fixed 512-byte sectors, no scatter/gather, no queueing.

/// Fixed logical sector size of the devices this interface models.
pub const SECTOR_SIZE: usize = 512;

/// Typed device-layer error. Every failure is reported, never guessed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceError {
    /// The requested sector range lies outside the partition bounds.
    OutOfBounds,
    /// The caller does not own this device handle.
    NotOwner,
    /// The granted capabilities do not include the requested operation.
    NotPermitted,
    /// The underlying device is read-only.
    ReadOnly,
    /// The buffer length does not match the requested sector count.
    BufferTooSmall,
    /// The underlying device reported an I/O failure.
    Io,
    /// The device does not support the operation (for example flush).
    Unsupported,
    /// The request is structurally too large for the device contract.
    TooLarge,
}

/// 512-byte-sector block I/O contract implemented by device backends.
///
/// This mirrors the kernel storage layer's `SectorDevice` shape so a
/// backend can implement both; storaged depends only on this trait.
pub trait SectorIo {
    /// Total 512-byte sectors of the underlying device (not the partition).
    fn capacity_sectors(&self) -> u64;
    /// Read exactly `out.len() / SECTOR_SIZE` consecutive sectors.
    fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), DeviceError>;
    /// Write exactly `data.len() / SECTOR_SIZE` consecutive sectors.
    fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), DeviceError>;
    /// Durably flush previously written sectors, or `Unsupported`.
    fn flush(&mut self) -> Result<(), DeviceError>;
}

/// Validated contiguous sector range a device handle may access.
///
/// `sector_count` is never zero and `start_lba + sector_count` never
/// exceeds the underlying device capacity; construction fails closed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PartitionBounds {
    start_lba: u64,
    sector_count: u64,
}

impl PartitionBounds {
    /// Validate and construct bounds. Fails closed on zero counts, an
    /// empty range, or a range that reaches past the device capacity.
    pub fn new(
        start_lba: u64,
        sector_count: u64,
        capacity_sectors: u64,
    ) -> Result<Self, DeviceError> {
        if capacity_sectors == 0 || sector_count == 0 {
            return Err(DeviceError::OutOfBounds);
        }
        let end = start_lba
            .checked_add(sector_count)
            .ok_or(DeviceError::OutOfBounds)?;
        if end > capacity_sectors {
            return Err(DeviceError::OutOfBounds);
        }
        Ok(Self {
            start_lba,
            sector_count,
        })
    }

    /// Bounds from an already-validated GPT partition entry
    /// (`first_lba` and `last_lba` are inclusive, as in the GPT spec).
    pub fn from_gpt_partition(
        first_lba: u64,
        last_lba: u64,
        capacity_sectors: u64,
    ) -> Result<Self, DeviceError> {
        if last_lba < first_lba {
            return Err(DeviceError::OutOfBounds);
        }
        let count = (last_lba - first_lba)
            .checked_add(1)
            .ok_or(DeviceError::OutOfBounds)?;
        Self::new(first_lba, count, capacity_sectors)
    }

    pub const fn start_lba(&self) -> u64 {
        self.start_lba
    }

    pub const fn sector_count(&self) -> u64 {
        self.sector_count
    }

    /// Exclusive end LBA (`start_lba + sector_count`).
    pub const fn end_lba(&self) -> u64 {
        self.start_lba + self.sector_count
    }
}

/// Operation capabilities granted to one device-handle owner.
///
/// Zero capabilities are a valid, useless grant: every operation is denied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceCapabilities(u8);

impl DeviceCapabilities {
    pub const READ: Self = Self(1);
    pub const WRITE: Self = Self(2);
    pub const FLUSH: Self = Self(4);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// A read-only grant reads and (if granted) flushes, never writes.
    pub const fn read_only(self) -> bool {
        self.contains(Self::READ) && !self.contains(Self::WRITE)
    }
}

/// Plain ownership identifier for one device-handle holder.
///
/// storaged does not authenticate this value; a trusted service boundary
/// must supply it from kernel-owned caller context.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OwnerToken(u64);

impl OwnerToken {
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    pub const fn id(self) -> u64 {
        self.0
    }
}

/// The single owner of a real block device, bounded to partition bounds.
///
/// The wrapped device is owned exclusively: the handle is neither `Clone`
/// nor `Copy`, and ownership moves out only through [`Self::into_device`].
/// Every I/O method checks owner, capability and bounds, in that order,
/// before touching the backend device.
#[derive(Debug)]
pub struct ExclusivePartitionDevice<S: SectorIo> {
    device: S,
    bounds: PartitionBounds,
    capabilities: DeviceCapabilities,
    owner: OwnerToken,
}

impl<S: SectorIo> ExclusivePartitionDevice<S> {
    pub fn new(
        device: S,
        bounds: PartitionBounds,
        capabilities: DeviceCapabilities,
        owner: OwnerToken,
    ) -> Result<Self, DeviceError> {
        if bounds.end_lba() > device.capacity_sectors() {
            return Err(DeviceError::OutOfBounds);
        }

        Ok(Self {
            device,
            bounds,
            capabilities,
            owner,
        })
    }

    pub const fn owner(&self) -> OwnerToken {
        self.owner
    }

    pub const fn bounds(&self) -> PartitionBounds {
        self.bounds
    }

    pub const fn capabilities(&self) -> DeviceCapabilities {
        self.capabilities
    }

    /// Common admission checks shared by read/write/flush.
    fn admit(
        &self,
        requester: OwnerToken,
        capability: DeviceCapabilities,
    ) -> Result<(), DeviceError> {
        if requester != self.owner {
            return Err(DeviceError::NotOwner);
        }
        if !self.capabilities.contains(capability) {
            return Err(DeviceError::NotPermitted);
        }
        Ok(())
    }

    /// Validate one relative sector range against the partition bounds and
    /// return the absolute start sector on the backend device.
    fn admit_range(&self, relative_sector: u64, len_sectors: usize) -> Result<u64, DeviceError> {
        if len_sectors == 0 {
            return Err(DeviceError::BufferTooSmall);
        }
        let count = u64::try_from(len_sectors).map_err(|_| DeviceError::TooLarge)?;
        let end = relative_sector
            .checked_add(count)
            .ok_or(DeviceError::OutOfBounds)?;
        if end > self.bounds.sector_count {
            return Err(DeviceError::OutOfBounds);
        }
        self.bounds
            .start_lba
            .checked_add(relative_sector)
            .ok_or(DeviceError::OutOfBounds)
    }

    fn check_buffer(len_sectors: usize, buffer_len: usize) -> Result<(), DeviceError> {
        let byte_len = len_sectors
            .checked_mul(SECTOR_SIZE)
            .ok_or(DeviceError::TooLarge)?;
        if buffer_len != byte_len {
            return Err(DeviceError::BufferTooSmall);
        }
        Ok(())
    }

    /// Read sectors relative to the partition start.
    pub fn read(
        &mut self,
        requester: OwnerToken,
        relative_sector: u64,
        out: &mut [u8],
    ) -> Result<(), DeviceError> {
        self.admit(requester, DeviceCapabilities::READ)?;
        if out.is_empty() || !out.len().is_multiple_of(SECTOR_SIZE) {
            return Err(DeviceError::BufferTooSmall);
        }
        Self::check_buffer(out.len() / SECTOR_SIZE, out.len())?;
        let absolute = self.admit_range(relative_sector, out.len() / SECTOR_SIZE)?;
        self.device.read_sectors(absolute, out)
    }

    /// Write sectors relative to the partition start.
    pub fn write(
        &mut self,
        requester: OwnerToken,
        relative_sector: u64,
        data: &[u8],
    ) -> Result<(), DeviceError> {
        self.admit(requester, DeviceCapabilities::WRITE)?;
        if data.is_empty() || !data.len().is_multiple_of(SECTOR_SIZE) {
            return Err(DeviceError::BufferTooSmall);
        }
        Self::check_buffer(data.len() / SECTOR_SIZE, data.len())?;
        let absolute = self.admit_range(relative_sector, data.len() / SECTOR_SIZE)?;
        self.device.write_sectors(absolute, data)
    }

    /// Durably flush previously written sectors.
    pub fn flush(&mut self, requester: OwnerToken) -> Result<(), DeviceError> {
        self.admit(requester, DeviceCapabilities::FLUSH)?;
        self.device.flush()
    }

    /// Consume the handle and hand the backend device back to the caller.
    /// This is the only way ownership leaves the handle.
    pub fn into_device(self) -> S {
        self.device
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    use std::vec::Vec;

    /// Recording fake backend: 512-byte sectors backed by a byte vector,
    /// recording the last absolute sector touched by each operation.
    struct FakeDevice {
        data: Vec<u8>,
        last_read_sector: Option<u64>,
        last_write_sector: Option<u64>,
        flushes: u32,
        fail_writes: bool,
    }

    impl FakeDevice {
        const SECTORS: u64 = 64;

        fn new() -> Self {
            Self {
                data: std::vec![0u8; (Self::SECTORS as usize) * SECTOR_SIZE],
                last_read_sector: None,
                last_write_sector: None,
                flushes: 0,
                fail_writes: false,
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
            if !out.len().is_multiple_of(SECTOR_SIZE)
                || (sector as usize) * SECTOR_SIZE + out.len() > self.data.len()
            {
                return Err(DeviceError::OutOfBounds);
            }
            self.last_read_sector = Some(sector);
            let base = (sector as usize) * SECTOR_SIZE;
            out.copy_from_slice(&self.data[base..base + out.len()]);
            Ok(())
        }

        fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), DeviceError> {
            if self.fail_writes {
                return Err(DeviceError::Io);
            }
            if !data.len().is_multiple_of(SECTOR_SIZE)
                || (sector as usize) * SECTOR_SIZE + data.len() > self.data.len()
            {
                return Err(DeviceError::OutOfBounds);
            }
            self.last_write_sector = Some(sector);
            let base = (sector as usize) * SECTOR_SIZE;
            self.data[base..base + data.len()].copy_from_slice(data);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), DeviceError> {
            self.flushes += 1;
            Ok(())
        }
    }

    const OWNER: OwnerToken = OwnerToken::new(0xA9E);

    fn full_bounds() -> PartitionBounds {
        PartitionBounds::new(8, 32, 64).expect("valid bounds")
    }

    fn full_capabilities() -> DeviceCapabilities {
        DeviceCapabilities::READ
            .union(DeviceCapabilities::WRITE)
            .union(DeviceCapabilities::FLUSH)
    }

    fn handle(device: FakeDevice) -> ExclusivePartitionDevice<FakeDevice> {
        ExclusivePartitionDevice::new(device, full_bounds(), full_capabilities(), OWNER)
            .expect("partition bounds fit the backend")
    }

    #[test]
    fn bounds_reject_zero_counts_and_empty_capacity() {
        assert_eq!(
            PartitionBounds::new(0, 0, 64),
            Err(DeviceError::OutOfBounds)
        );
        assert_eq!(PartitionBounds::new(0, 8, 0), Err(DeviceError::OutOfBounds));
    }

    #[test]
    fn bounds_reject_ranges_past_capacity_and_overflow() {
        assert_eq!(
            PartitionBounds::new(56, 9, 64),
            Err(DeviceError::OutOfBounds)
        );
        assert_eq!(
            PartitionBounds::new(u64::MAX, 1, u64::MAX),
            Err(DeviceError::OutOfBounds)
        );
        assert_eq!(PartitionBounds::new(56, 8, 64).map(|b| b.end_lba()), Ok(64));
    }

    #[test]
    fn exclusive_device_rejects_bounds_larger_than_backend() {
        // Bounds are valid against a 65-sector disk, but the fake backend
        // exposes only 64 sectors. The device constructor must revalidate.
        let bounds = PartitionBounds::new(60, 5, 65).expect("valid larger-disk bounds");
        let result = ExclusivePartitionDevice::new(
            FakeDevice::new(),
            bounds,
            full_capabilities(),
            OWNER,
        );

        assert_eq!(result.err(), Some(DeviceError::OutOfBounds));
    }

    #[test]
    fn gpt_partition_bounds_accept_valid_and_refuse_inverted() {
        assert_eq!(
            PartitionBounds::from_gpt_partition(34, 100, 200).map(|b| b.sector_count()),
            Ok(67)
        );
        assert_eq!(
            PartitionBounds::from_gpt_partition(101, 100, 200),
            Err(DeviceError::OutOfBounds)
        );
        assert_eq!(
            PartitionBounds::from_gpt_partition(150, 200, 200),
            Err(DeviceError::OutOfBounds)
        );
    }

    #[test]
    fn read_translates_relative_sectors_to_absolute_partition_sectors() {
        let mut device = FakeDevice::new();
        device.set_word(8, 0x1111);
        device.set_word(9, 0x2222);
        let mut storage = handle(device);
        let mut out = [0u8; 2 * SECTOR_SIZE];
        storage.read(OWNER, 0, &mut out).expect("in-bounds read");
        let first = u64::from_le_bytes(out[0..8].try_into().expect("8 bytes"));
        let second = u64::from_le_bytes(out[SECTOR_SIZE..SECTOR_SIZE + 8].try_into().expect("8"));
        assert_eq!(first, 0x1111);
        assert_eq!(second, 0x2222);
        assert_eq!(storage.into_device().last_read_sector, Some(8));
    }

    #[test]
    fn write_lands_inside_the_partition_not_outside_it() {
        let mut storage = handle(FakeDevice::new());
        let mut data = [0u8; SECTOR_SIZE];
        data[0..8].copy_from_slice(&0xABCDu64.to_le_bytes());
        // Relative sector 31 is the last partition sector (absolute 39);
        // absolute sector 40 is outside the grant and must stay untouched.
        storage.write(OWNER, 31, &data).expect("in-bounds write");
        let device = storage.into_device();
        assert_eq!(device.last_write_sector, Some(39));
        assert_eq!(device.word(39), 0xABCD);
        assert_eq!(device.word(40), 0);
        assert_eq!(device.word(7), 0);
    }

    #[test]
    fn access_outside_partition_bounds_fails_even_within_disk() {
        let mut storage = handle(FakeDevice::new());
        let mut out = [0u8; SECTOR_SIZE];
        // Partition covers relative 0..32; relative 32 is the first sector
        // after it (still far inside the 64-sector disk).
        assert_eq!(
            storage.read(OWNER, 32, &mut out),
            Err(DeviceError::OutOfBounds)
        );
        assert_eq!(
            storage.write(OWNER, 32, &out),
            Err(DeviceError::OutOfBounds)
        );
    }

    #[test]
    fn wrong_owner_is_denied_before_any_io() {
        let other = OwnerToken::new(OWNER.id() + 1);
        let mut storage = handle(FakeDevice::new());
        let mut out = [0u8; SECTOR_SIZE];
        assert_eq!(storage.read(other, 0, &mut out), Err(DeviceError::NotOwner));
        assert_eq!(storage.write(other, 0, &out), Err(DeviceError::NotOwner));
        assert_eq!(storage.flush(other), Err(DeviceError::NotOwner));
        assert_eq!(storage.into_device().last_read_sector, None);
    }

    #[test]
    fn capabilities_gate_each_operation() {
        let read_only_caps = DeviceCapabilities::READ.union(DeviceCapabilities::FLUSH);
        assert!(read_only_caps.read_only());
        let mut read_only =
            ExclusivePartitionDevice::new(FakeDevice::new(), full_bounds(), read_only_caps, OWNER)
                .expect("partition bounds fit the backend");
        let mut out = [0u8; SECTOR_SIZE];
        assert_eq!(
            read_only.write(OWNER, 0, &out),
            Err(DeviceError::NotPermitted)
        );
        read_only.read(OWNER, 0, &mut out).expect("read allowed");
        read_only.flush(OWNER).expect("flush allowed");

        let mut write_only = ExclusivePartitionDevice::new(
            FakeDevice::new(),
            full_bounds(),
            DeviceCapabilities::WRITE,
            OWNER,
        )
        .expect("partition bounds fit the backend");
        assert_eq!(
            write_only.read(OWNER, 0, &mut out),
            Err(DeviceError::NotPermitted)
        );
        assert_eq!(write_only.flush(OWNER), Err(DeviceError::NotPermitted));
        write_only.write(OWNER, 0, &out).expect("write allowed");
    }

    #[test]
    fn zero_length_and_misaligned_buffers_fail_closed() {
        let mut storage = handle(FakeDevice::new());
        let mut out = [0u8; SECTOR_SIZE];
        assert_eq!(
            storage.read(OWNER, 0, &mut []),
            Err(DeviceError::BufferTooSmall)
        );
        assert_eq!(
            storage.read(OWNER, 0, &mut out[..SECTOR_SIZE - 1]),
            Err(DeviceError::BufferTooSmall)
        );
        assert_eq!(
            storage.read(OWNER, 0, &mut out[..SECTOR_SIZE / 2]),
            Err(DeviceError::BufferTooSmall)
        );
        assert_eq!(
            storage.write(OWNER, 0, &[]),
            Err(DeviceError::BufferTooSmall)
        );
    }

    #[test]
    fn io_errors_propagate_from_the_backend_device() {
        let mut device = FakeDevice::new();
        device.fail_writes = true;
        let mut storage = handle(device);
        let data = [0u8; SECTOR_SIZE];
        assert_eq!(storage.write(OWNER, 0, &data), Err(DeviceError::Io));
    }

    #[test]
    fn into_device_hands_back_a_working_exclusive_device() {
        let mut storage = handle(FakeDevice::new());
        let data = [0u8; SECTOR_SIZE];
        storage
            .write(OWNER, 4, &data)
            .expect("write through handle");
        let mut device = storage.into_device();
        device.flush().expect("flush directly on device");
        assert_eq!(device.flushes, 1);
        assert_eq!(device.last_write_sector, Some(12));
    }

    #[test]
    fn flush_is_capability_and_owner_checked() {
        let mut storage = handle(FakeDevice::new());
        storage.flush(OWNER).expect("owner flush allowed");
        assert_eq!(storage.into_device().flushes, 1);
    }
}
