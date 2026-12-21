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
    capacity_sectors: u64,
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
            capacity_sectors,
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

    pub const fn capacity_sectors(&self) -> u64 {
        self.capacity_sectors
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
    pub const fn new(
        device: S,
        bounds: PartitionBounds,
        capabilities: DeviceCapabilities,
        owner: OwnerToken,
    ) -> Self {
        Self {
            device,
            bounds,
            capabilities,
            owner,
        }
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

    /// Validate one relative sector range against the partition bounds.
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
        if out.is_empty() || out.len() % SECTOR_SIZE != 0 {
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
        if data.is_empty() || data.len() % SECTOR_SIZE != 0 {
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
