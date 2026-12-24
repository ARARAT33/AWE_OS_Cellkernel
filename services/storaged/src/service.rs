//! Supervised single-owner storage service on top of the exclusive
//! partition handle.
//!
//! This is the supervised storaged owner between the boot path's
//! single-shot handle publish (`take_service_storage()`) and the bounded
//! metadata layer (`StorageDaemon`): the service takes the exclusive
//! device handle once, registers the granted partition as the service
//! volume, mounts it under a fixed service path, and then mediates every
//! sector access through the handle's owner/capability/bounds checks.
//! The device handle is never re-exported; `take_device` teardown is the
//! only way ownership leaves the service.
//!
//! Honest limits: the owner is still a plain token supplied by the boot
//! path, not a kernel-authenticated capability; a trusted supervisor/IPC
//! boundary must exist before untrusted callers can reach this type.
//! The daemon's cache and snapshot records are not wired here: device
//! I/O stays authoritative and unbuffered.

use crate::device::{DeviceError, ExclusivePartitionDevice, OwnerToken, SectorIo};
use crate::{StorageDaemon, VolumeType};

/// Mount path hash under which the supervised service mounts the
/// granted AWEOS data volume in the daemon metadata.
pub const SERVICE_MOUNT_PATH_HASH: u64 = 0x5354_4F52_564F_4C31;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceError {
    /// The exclusive device handle denied the operation.
    Device(DeviceError),
    /// Bounded daemon metadata rejected the registration.
    Daemon(&'static str),
}

/// The supervised owner of exactly one AWEOS data volume: one exclusive
/// partition handle plus one daemon volume/mount registration, both
/// bound to the same owner token. Every operation re-checks owner,
/// capability and partition bounds inside the handle before the backend
/// device is touched.
pub struct SupervisedStorageService<S: SectorIo> {
    device: ExclusivePartitionDevice<S>,
    daemon: StorageDaemon,
    owner: OwnerToken,
    path_hash: u64,
    volume_id: u32,
    mount_id: u32,
    read_only: bool,
}

impl<S: SectorIo> SupervisedStorageService<S> {
    /// Take ownership of `device`, register its partition as the
    /// service volume and mount it under `path_hash`. Fails closed on a
    /// zero owner or any daemon registration failure; the device is
    /// then dropped and stays unreachable.
    pub fn new(
        device: ExclusivePartitionDevice<S>,
        owner: OwnerToken,
        path_hash: u64,
    ) -> Result<Self, ServiceError> {
        if owner.id() == 0 {
            return Err(ServiceError::Daemon("Supervised owner must be non-zero"));
        }
        let read_only = device.capabilities().read_only();
        let bounds = device.bounds();
        let mut daemon = StorageDaemon::new();
        let volume_id = daemon
            .register_volume(
                owner.id(),
                VolumeType::GptPartition,
                bounds.sector_count(),
                bounds.start_lba(),
                read_only,
            )
            .map_err(ServiceError::Daemon)?;
        let mount_id = daemon
            .mount_volume(owner.id(), volume_id, path_hash)
            .map_err(ServiceError::Daemon)?;
        Ok(Self {
            device,
            daemon,
            owner,
            path_hash,
            volume_id,
            mount_id,
            read_only,
        })
    }

    pub const fn owner(&self) -> OwnerToken {
        self.owner
    }

    pub const fn volume_id(&self) -> u32 {
        self.volume_id
    }

    pub const fn mount_id(&self) -> u32 {
        self.mount_id
    }

    pub const fn path_hash(&self) -> u64 {
        self.path_hash
    }

    pub const fn read_only(&self) -> bool {
        self.read_only
    }

    pub const fn device_bounds(&self) -> crate::device::PartitionBounds {
        self.device.bounds()
    }

    pub const fn capabilities(&self) -> crate::device::DeviceCapabilities {
        self.device.capabilities()
    }

    /// Daemon metadata view. Volume/mount children remain
    /// owner-checked inside the daemon against `self.owner.id()`.
    pub const fn daemon(&self) -> &StorageDaemon {
        &self.daemon
    }

    /// Owner-checked partition-relative read through the handle.
    pub fn read(
        &mut self,
        requester: OwnerToken,
        relative_sector: u64,
        out: &mut [u8],
    ) -> Result<(), ServiceError> {
        self.device
            .read(requester, relative_sector, out)
            .map_err(ServiceError::Device)
    }

    /// Owner-checked partition-relative write through the handle.
    pub fn write(
        &mut self,
        requester: OwnerToken,
        relative_sector: u64,
        data: &[u8],
    ) -> Result<(), ServiceError> {
        self.device
            .write(requester, relative_sector, data)
            .map_err(ServiceError::Device)
    }

    /// Owner-checked durable flush through the handle.
    pub fn flush(&mut self, requester: OwnerToken) -> Result<(), ServiceError> {
        self.device.flush(requester).map_err(ServiceError::Device)
    }

    /// Consume the service and hand the daemon plus the exclusive
    /// device handle back to the caller (supervised teardown).
    pub fn take_device(self) -> (StorageDaemon, ExclusivePartitionDevice<S>) {
        (self.daemon, self.device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{DeviceCapabilities, PartitionBounds, SECTOR_SIZE};

    /// 64-sector fake backend backed by an in-memory buffer.
    struct FakeDevice {
        data: [u8; 64 * SECTOR_SIZE],
    }

    impl FakeDevice {
        fn new() -> Self {
            Self {
                data: [0u8; 64 * SECTOR_SIZE],
            }
        }

        fn word(&self, sector: u64) -> u64 {
            let base = sector as usize * SECTOR_SIZE;
            let mut value = [0u8; 8];
            value.copy_from_slice(&self.data[base..base + 8]);
            u64::from_le_bytes(value)
        }
    }

    impl SectorIo for FakeDevice {
        fn capacity_sectors(&self) -> u64 {
            64
        }

        fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), DeviceError> {
            if out.is_empty()
                || !out.len().is_multiple_of(SECTOR_SIZE)
                || sector * SECTOR_SIZE as u64 + out.len() as u64 > self.data.len() as u64
            {
                return Err(DeviceError::OutOfBounds);
            }
            let base = sector as usize * SECTOR_SIZE;
            out.copy_from_slice(&self.data[base..base + out.len()]);
            Ok(())
        }

        fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), DeviceError> {
            if data.is_empty()
                || !data.len().is_multiple_of(SECTOR_SIZE)
                || sector * SECTOR_SIZE as u64 + data.len() as u64 > self.data.len() as u64
            {
                return Err(DeviceError::OutOfBounds);
            }
            let base = sector as usize * SECTOR_SIZE;
            self.data[base..base + data.len()].copy_from_slice(data);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), DeviceError> {
            Ok(())
        }
    }

    const SERVICE_OWNER: OwnerToken = OwnerToken::new(0x5354_4F52);

    fn full_caps() -> DeviceCapabilities {
        DeviceCapabilities::READ
            .union(DeviceCapabilities::WRITE)
            .union(DeviceCapabilities::FLUSH)
    }

    fn bounds() -> PartitionBounds {
        PartitionBounds::new(8, 32, 64).expect("valid bounds")
    }

    fn service() -> SupervisedStorageService<FakeDevice> {
        let handle =
            ExclusivePartitionDevice::new(FakeDevice::new(), bounds(), full_caps(), SERVICE_OWNER)
                .expect("handle");
        SupervisedStorageService::new(handle, SERVICE_OWNER, SERVICE_MOUNT_PATH_HASH)
            .expect("supervised service starts")
    }

    #[test]
    fn supervised_service_registers_the_volume_and_mount() {
        let service = service();
        assert_eq!(service.volume_id(), 1);
        assert_eq!(service.mount_id(), 1);
        assert_eq!(service.owner(), SERVICE_OWNER);
        assert_eq!(service.path_hash(), SERVICE_MOUNT_PATH_HASH);
        assert_eq!(service.device_bounds(), bounds());
        assert!(!service.read_only());
    }

    #[test]
    fn supervised_service_gates_io_by_owner_and_bounds() {
        let mut service = service();
        let mut data = [0u8; SECTOR_SIZE];
        data[0..8].copy_from_slice(&0x51E5u64.to_le_bytes());
        service
            .write(SERVICE_OWNER, 4, &data)
            .expect("service write");
        service.flush(SERVICE_OWNER).expect("service flush");
        let mut out = [0u8; SECTOR_SIZE];
        service
            .read(SERVICE_OWNER, 4, &mut out)
            .expect("service read");
        assert_eq!(
            u64::from_le_bytes(out[0..8].try_into().expect("8 bytes")),
            0x51E5
        );

        let foreign = OwnerToken::new(SERVICE_OWNER.id() + 1);
        assert_eq!(
            service.read(foreign, 0, &mut out),
            Err(ServiceError::Device(DeviceError::NotOwner))
        );
        assert_eq!(
            service.write(foreign, 0, &out),
            Err(ServiceError::Device(DeviceError::NotOwner))
        );
        assert_eq!(
            service.flush(foreign),
            Err(ServiceError::Device(DeviceError::NotOwner))
        );
        assert_eq!(
            service.read(SERVICE_OWNER, 32, &mut out),
            Err(ServiceError::Device(DeviceError::OutOfBounds))
        );
        assert_eq!(
            service.write(SERVICE_OWNER, 31, &data),
            Ok(()),
            "last partition sector stays writable"
        );

        let (daemon, device) = service.take_device();
        assert_eq!(device.owner(), SERVICE_OWNER);
        let device = device.into_device();
        assert_eq!(device.word(12), 0x51E5);
        assert_eq!(device.word(39), 0x51E5);
        assert_eq!(device.word(7), 0);
        assert_eq!(device.word(40), 0);
        let _ = daemon;
    }

    #[test]
    fn read_only_service_grant_refuses_writes_but_reads_and_flushes() {
        let caps = DeviceCapabilities::READ.union(DeviceCapabilities::FLUSH);
        let handle =
            ExclusivePartitionDevice::new(FakeDevice::new(), bounds(), caps, SERVICE_OWNER)
                .expect("handle");
        let mut service =
            SupervisedStorageService::new(handle, SERVICE_OWNER, SERVICE_MOUNT_PATH_HASH)
                .expect("supervised service starts");
        assert!(service.read_only());
        let buffer = [0u8; SECTOR_SIZE];
        assert_eq!(
            service.write(SERVICE_OWNER, 0, &buffer),
            Err(ServiceError::Device(DeviceError::NotPermitted))
        );
        service.flush(SERVICE_OWNER).expect("flush allowed");
    }

    #[test]
    fn zero_supervised_owner_is_refused_fail_closed() {
        let handle =
            ExclusivePartitionDevice::new(FakeDevice::new(), bounds(), full_caps(), SERVICE_OWNER)
                .expect("handle");
        assert!(matches!(
            SupervisedStorageService::new(handle, OwnerToken::new(0), SERVICE_MOUNT_PATH_HASH),
            Err(ServiceError::Daemon("Supervised owner must be non-zero"))
        ));
    }

    #[test]
    fn daemon_metadata_children_stay_owner_checked() {
        let mut service = service();
        let foreign = OwnerToken::new(SERVICE_OWNER.id() + 1);
        let volume_id = service.volume_id();
        let (mut daemon, _device) = service.take_device();
        assert!(daemon.mount_volume(foreign.id(), volume_id, 2).is_err());
        assert!(
            daemon
                .mount_volume(SERVICE_OWNER.id(), volume_id, 2)
                .is_ok()
        );
    }
}
