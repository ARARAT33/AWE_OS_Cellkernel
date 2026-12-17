//! Bounded VFS contracts for the storage service.
//! The kernel exposes only metadata/handle primitives; concrete filesystem
//! persistence remains in a userspace storage service.

use super::{BLOCK_SIZE, BlockDevice, StorageError};

pub const MAX_NAME: usize = 63;
pub const MAX_INODES: usize = 128;
pub const MAX_JOURNAL: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FsError {
    InvalidName,
    NotFound,
    Exists,
    NotDirectory,
    IsDirectory,
    NoSpace,
    InvalidHandle,
    Corrupt,
    ReadOnly,
    RecoverySourceUnavailable,
    Storage(StorageError),
}

impl From<StorageError> for FsError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileName {
    bytes: [u8; MAX_NAME],
    len: u8,
}

impl FileName {
    pub fn new(input: &[u8]) -> Result<Self, FsError> {
        if input.is_empty() || input.len() > MAX_NAME || input.iter().any(|b| *b == b'/' || *b == 0)
        {
            return Err(FsError::InvalidName);
        }
        let mut bytes = [0u8; MAX_NAME];
        bytes[..input.len()].copy_from_slice(input);
        Ok(Self {
            bytes,
            len: input.len() as u8,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeKind {
    File,
    Directory,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Inode {
    pub id: u32,
    pub parent: u32,
    pub kind: NodeKind,
    pub size: u64,
    pub generation: u64,
    pub allocated_blocks: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JournalRecord {
    pub sequence: u64,
    pub inode: u32,
    pub block: u64,
    pub old_crc: u32,
    pub new_crc: u32,
    pub committed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryAction {
    Clean,
    Replay,
    Rollback,
}

#[derive(Debug)]
pub struct Vfs<const N: usize = MAX_INODES, const J: usize = MAX_JOURNAL> {
    inodes: [Option<Inode>; N],
    names: [Option<(u32, FileName)>; N],
    journal: [Option<JournalRecord>; J],
    next_inode: u32,
    sequence: u64,
}

impl<const N: usize, const J: usize> Vfs<N, J> {
    pub const fn new() -> Self {
        Self {
            inodes: [None; N],
            names: [None; N],
            journal: [None; J],
            next_inode: 1,
            sequence: 1,
        }
    }

    pub fn format(&mut self) -> Result<(), FsError> {
        if N == 0 || J == 0 {
            return Err(FsError::NoSpace);
        }
        self.inodes = [None; N];
        self.names = [None; N];
        self.journal = [None; J];
        self.next_inode = 2;
        self.sequence = 1;
        self.inodes[0] = Some(Inode {
            id: 1,
            parent: 1,
            kind: NodeKind::Directory,
            size: 0,
            generation: 1,
            allocated_blocks: 0,
        });
        Ok(())
    }

    pub fn root(&self) -> Result<Inode, FsError> {
        self.inodes[0].ok_or(FsError::Corrupt)
    }

    pub fn create(&mut self, parent: u32, name: &[u8], kind: NodeKind) -> Result<Inode, FsError> {
        let name = FileName::new(name)?;
        let p = self.find_inode(parent).ok_or(FsError::NotFound)?;
        if p.kind != NodeKind::Directory {
            return Err(FsError::NotDirectory);
        }
        if self
            .names
            .iter()
            .flatten()
            .any(|(pid, n)| *pid == parent && n.as_bytes() == name.as_bytes())
        {
            return Err(FsError::Exists);
        }
        let slot = self
            .inodes
            .iter()
            .position(Option::is_none)
            .ok_or(FsError::NoSpace)?;
        let id = self.next_inode;
        self.next_inode = self.next_inode.checked_add(1).ok_or(FsError::NoSpace)?;
        let inode = Inode {
            id,
            parent,
            kind,
            size: 0,
            generation: 1,
            allocated_blocks: 0,
        };
        self.inodes[slot] = Some(inode);
        self.names[slot] = Some((parent, name));
        Ok(inode)
    }

    pub fn lookup(&self, parent: u32, name: &[u8]) -> Result<Inode, FsError> {
        let name = FileName::new(name)?;
        for i in 0..N {
            if let (Some(inode), Some((pid, stored))) = (self.inodes[i], self.names[i])
                && pid == parent
                && stored.as_bytes() == name.as_bytes()
            {
                return Ok(inode);
            }
        }
        Err(FsError::NotFound)
    }

    pub fn begin_write(
        &mut self,
        inode: u32,
        block: u64,
        old_crc: u32,
        new_crc: u32,
    ) -> Result<u64, FsError> {
        if self.find_inode(inode).is_none() {
            return Err(FsError::NotFound);
        }
        let slot = self
            .journal
            .iter()
            .position(Option::is_none)
            .ok_or(FsError::NoSpace)?;
        let seq = self.sequence;
        self.sequence = self.sequence.checked_add(1).ok_or(FsError::NoSpace)?;
        self.journal[slot] = Some(JournalRecord {
            sequence: seq,
            inode,
            block,
            old_crc,
            new_crc,
            committed: false,
        });
        Ok(seq)
    }

    /// Mark a volatile in-memory journal record committed. This does not flush
    /// a block device or make the record durable.
    pub fn commit(&mut self, sequence: u64) -> Result<(), FsError> {
        for record in self.journal.iter_mut().flatten() {
            if record.sequence == sequence {
                record.committed = true;
                return Ok(());
            }
        }
        Err(FsError::NotFound)
    }

    /// Return a policy hint from the in-memory journal only. This method does
    /// not replay or roll back blocks and is not crash-recovery evidence.
    pub fn recovery_action(&self) -> RecoveryAction {
        if self.journal.iter().all(Option::is_none) {
            return RecoveryAction::Clean;
        }
        if self.journal.iter().flatten().any(|r| !r.committed) {
            RecoveryAction::Rollback
        } else {
            RecoveryAction::Replay
        }
    }

    pub fn fsck(&self) -> Result<(), FsError> {
        let root = self.root()?;
        if root.kind != NodeKind::Directory || root.id != root.parent {
            return Err(FsError::Corrupt);
        }
        for inode in self.inodes.iter().flatten() {
            if inode.id != 1 && self.find_inode(inode.parent).is_none() {
                return Err(FsError::Corrupt);
            }
        }
        Ok(())
    }

    fn find_inode(&self, id: u32) -> Option<Inode> {
        self.inodes.iter().flatten().find(|i| i.id == id).copied()
    }
}

impl<const N: usize, const J: usize> Default for Vfs<N, J> {
    fn default() -> Self {
        Self::new()
    }
}

/// Result of comparing caller-supplied file bytes with the in-memory checksum
/// baseline. A checksum mismatch is detection only; this model has no durable
/// backup from which it could repair file contents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataIntegrity {
    NoBaseline,
    Match {
        crc32: u32,
        length: u64,
    },
    Mismatch {
        expected_crc32: u32,
        actual_crc32: u32,
        expected_length: u64,
        actual_length: u64,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileChecksum {
    inode_id: u32,
    crc32: u32,
    length: u64,
}

/// In-memory AWEFS metadata/checksum model.
///
/// This type does not write file bytes to a BlockDevice, persist inode metadata,
/// or provide crash recovery. Its journal is an in-memory policy/test model only.
#[derive(Debug)]
pub struct AweFs<const N: usize = MAX_INODES, const J: usize = MAX_JOURNAL> {
    pub vfs: Vfs<N, J>,
    checksums: [Option<FileChecksum>; N],
}

impl<const N: usize, const J: usize> AweFs<N, J> {
    pub const fn new() -> Self {
        Self {
            vfs: Vfs::new(),
            checksums: [None; N],
        }
    }

    pub fn format(&mut self) -> Result<(), FsError> {
        self.vfs.format()?;
        self.checksums = [None; N];
        Ok(())
    }

    pub fn calculate_crc32(data: &[u8]) -> u32 {
        super::gpt::crc32(data)
    }

    /// Record an in-memory checksum and inode length/generation.
    ///
    /// This is not a file-data write: `data` is not sent to a block device,
    /// and the VFS journal record remains volatile. The returned sequence is
    /// an in-memory bookkeeping identifier, not a durable transaction ID.
    pub fn record_file_data_checksum(
        &mut self,
        inode_id: u32,
        data: &[u8],
    ) -> Result<u64, FsError> {
        let inode_slot = self
            .vfs
            .inodes
            .iter()
            .position(|entry| matches!(entry, Some(inode) if inode.id == inode_id))
            .ok_or(FsError::NotFound)?;
        let mut inode = self.vfs.inodes[inode_slot].ok_or(FsError::NotFound)?;
        if inode.kind != NodeKind::File {
            return Err(FsError::IsDirectory);
        }
        let next_generation = inode.generation.checked_add(1).ok_or(FsError::NoSpace)?;
        let checksum_slot = self
            .checksums
            .iter()
            .position(|entry| matches!(entry, Some(record) if record.inode_id == inode_id))
            .or_else(|| self.checksums.iter().position(Option::is_none))
            .ok_or(FsError::NoSpace)?;
        let checksum = Self::calculate_crc32(data);

        // This JournalRecord is volatile bookkeeping; no BlockDevice is
        // available to this metadata-only API, so it must not be described as
        // a durable write or a recovery point.
        let sequence = self.vfs.begin_write(inode_id, 0, 0, checksum)?;
        self.vfs.commit(sequence)?;

        self.checksums[checksum_slot] = Some(FileChecksum {
            inode_id,
            crc32: checksum,
            length: data.len() as u64,
        });
        inode.size = data.len() as u64;
        inode.generation = next_generation;
        self.vfs.inodes[inode_slot] = Some(inode);
        Ok(sequence)
    }

    /// Compare bytes with the recorded in-memory baseline.
    ///
    /// CRC32 is used only for accidental-corruption detection, not
    /// authentication. A mismatch is never treated as a successful repair.
    pub fn verify_file_data(
        &self,
        inode_id: u32,
        current_data: &[u8],
    ) -> Result<DataIntegrity, FsError> {
        let inode = self.vfs.find_inode(inode_id).ok_or(FsError::NotFound)?;
        if inode.kind != NodeKind::File {
            return Err(FsError::IsDirectory);
        }
        let Some(expected) = self
            .checksums
            .iter()
            .flatten()
            .find(|record| record.inode_id == inode_id)
        else {
            return Ok(DataIntegrity::NoBaseline);
        };
        let actual_crc32 = Self::calculate_crc32(current_data);
        let actual_length = current_data.len() as u64;
        if actual_crc32 == expected.crc32 && actual_length == expected.length {
            Ok(DataIntegrity::Match {
                crc32: expected.crc32,
                length: expected.length,
            })
        } else {
            Ok(DataIntegrity::Mismatch {
                expected_crc32: expected.crc32,
                actual_crc32,
                expected_length: expected.length,
                actual_length,
            })
        }
    }

    /// Compatibility wrapper for older callers. It records only metadata and
    /// checksum state; it does not persist file contents.
    #[deprecated(note = "metadata-only; use record_file_data_checksum")]
    pub fn write_file_data(&mut self, inode_id: u32, data: &[u8]) -> Result<u64, FsError> {
        self.record_file_data_checksum(inode_id, data)
    }

    /// Compatibility wrapper for the former fake self-healing API.
    ///
    /// A mismatch now fails closed because this in-memory model has no
    /// independent durable recovery source. Use verify_file_data to inspect
    /// integrity state; never interpret a mismatch as repaired.
    #[deprecated(note = "does not repair data; use verify_file_data")]
    pub fn detect_and_self_heal(
        &mut self,
        inode_id: u32,
        current_data: &[u8],
    ) -> Result<bool, FsError> {
        match self.verify_file_data(inode_id, current_data)? {
            DataIntegrity::NoBaseline | DataIntegrity::Match { .. } => Ok(false),
            DataIntegrity::Mismatch { .. } => Err(FsError::RecoverySourceUnavailable),
        }
    }

    pub fn delete_file(&mut self, parent: u32, name: &[u8]) -> Result<(), FsError> {
        let inode = self.vfs.lookup(parent, name)?;
        if inode.kind != NodeKind::File {
            return Err(FsError::IsDirectory);
        }
        let name_obj = FileName::new(name)?;
        for i in 0..N {
            if let (Some(in_node), Some((pid, stored))) = (self.vfs.inodes[i], self.vfs.names[i])
                && pid == parent
                && stored.as_bytes() == name_obj.as_bytes()
                && in_node.id == inode.id
            {
                self.vfs.inodes[i] = None;
                self.vfs.names[i] = None;
                for checksum in &mut self.checksums {
                    if matches!(checksum, Some(record) if record.inode_id == inode.id) {
                        *checksum = None;
                    }
                }
                return Ok(());
            }
        }
        Err(FsError::NotFound)
    }
}

impl<const N: usize, const J: usize> Default for AweFs<N, J> {
    fn default() -> Self {
        Self::new()
    }
}

/// Validate a bounded filesystem block transfer without allocating.
pub fn validate_io<D: BlockDevice>(
    device: &D,
    block: u64,
    offset: usize,
    len: usize,
) -> Result<(), FsError> {
    if offset > BLOCK_SIZE || len > BLOCK_SIZE.saturating_sub(offset) {
        return Err(FsError::Storage(StorageError::BufferTooSmall));
    }
    if block >= device.block_count() {
        return Err(FsError::Storage(StorageError::InvalidBlock));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::storage::{RAMDISK_BYTES, RamBlockDevice};

    #[test]
    fn vfs_is_bounded_and_recoverable() {
        let mut fs = Vfs::<8, 4>::new();
        fs.format().unwrap();
        let file = fs.create(1, b"hello", NodeKind::File).unwrap();
        assert_eq!(fs.lookup(1, b"hello").unwrap(), file);
        let seq = fs.begin_write(file.id, 3, 1, 2).unwrap();
        assert_eq!(fs.recovery_action(), RecoveryAction::Rollback);
        fs.commit(seq).unwrap();
        assert_eq!(fs.recovery_action(), RecoveryAction::Replay);
        assert!(fs.fsck().is_ok());
    }

    #[test]
    fn io_bounds_fail_closed() {
        let mut backing = std::vec![0u8; RAMDISK_BYTES];
        let storage: &mut [u8; RAMDISK_BYTES] = backing
            .as_mut_slice()
            .try_into()
            .expect("exact ramdisk size");
        let disk = RamBlockDevice::new(storage, false);
        assert!(validate_io(&disk, 0, BLOCK_SIZE - 8, 8).is_ok());
        assert!(validate_io(&disk, 0, BLOCK_SIZE - 7, 8).is_err());
        assert!(validate_io(&disk, disk.block_count(), 0, 1).is_err());
    }

    #[test]
    #[allow(deprecated)]
    fn awefs_detects_corruption_without_claiming_repair() {
        let mut fs = AweFs::<16, 8>::new();
        fs.format().unwrap();
        let file = fs.vfs.create(1, b"app.awos", NodeKind::File).unwrap();
        let data = b"AWEOS Binary Package Payload";
        fs.record_file_data_checksum(file.id, data).unwrap();
        assert_eq!(
            fs.verify_file_data(file.id, data),
            Ok(DataIntegrity::Match {
                crc32: AweFs::<16, 8>::calculate_crc32(data),
                length: data.len() as u64,
            })
        );

        let corrupt_data = b"Corrupted Data Payload";
        assert_eq!(
            fs.verify_file_data(file.id, corrupt_data),
            Ok(DataIntegrity::Mismatch {
                expected_crc32: AweFs::<16, 8>::calculate_crc32(data),
                actual_crc32: AweFs::<16, 8>::calculate_crc32(corrupt_data),
                expected_length: data.len() as u64,
                actual_length: corrupt_data.len() as u64,
            })
        );
        assert_eq!(
            fs.detect_and_self_heal(file.id, corrupt_data),
            Err(FsError::RecoverySourceUnavailable)
        );
        assert_eq!(
            fs.verify_file_data(file.id, data),
            Ok(DataIntegrity::Match {
                crc32: AweFs::<16, 8>::calculate_crc32(data),
                length: data.len() as u64,
            })
        );

        fs.delete_file(1, b"app.awos").unwrap();
        assert_eq!(fs.verify_file_data(file.id, data), Err(FsError::NotFound));
    }

    #[test]
    fn checksum_records_use_inode_identity_not_modulo_slots() {
        let mut fs = AweFs::<8, 16>::new();
        fs.format().unwrap();
        let first = fs.vfs.create(1, b"first", NodeKind::File).unwrap();
        let first_data = b"first inode data";
        fs.record_file_data_checksum(first.id, first_data).unwrap();

        let names = [*b"t0", *b"t1", *b"t2", *b"t3", *b"t4", *b"t5"];
        for name in names {
            fs.vfs.create(1, &name, NodeKind::File).unwrap();
        }
        for name in names {
            fs.delete_file(1, &name).unwrap();
        }
        fs.vfs.create(1, b"filler", NodeKind::File).unwrap();
        let second = fs.vfs.create(1, b"second", NodeKind::File).unwrap();
        assert_eq!(first.id % 8, second.id % 8);

        let second_data = b"second inode data";
        fs.record_file_data_checksum(second.id, second_data)
            .unwrap();
        assert_eq!(
            fs.verify_file_data(first.id, first_data),
            Ok(DataIntegrity::Match {
                crc32: AweFs::<8, 16>::calculate_crc32(first_data),
                length: first_data.len() as u64,
            })
        );
        assert_eq!(
            fs.verify_file_data(second.id, second_data),
            Ok(DataIntegrity::Match {
                crc32: AweFs::<8, 16>::calculate_crc32(second_data),
                length: second_data.len() as u64,
            })
        );
    }

    #[test]
    fn checksum_recording_rejects_generation_overflow_without_partial_state() {
        let mut fs = AweFs::<8, 8>::new();
        fs.format().unwrap();
        let file = fs.vfs.create(1, b"overflow", NodeKind::File).unwrap();
        let inode = fs
            .vfs
            .inodes
            .iter_mut()
            .flatten()
            .find(|inode| inode.id == file.id)
            .unwrap();
        inode.generation = u64::MAX;

        assert_eq!(
            fs.record_file_data_checksum(file.id, b"payload"),
            Err(FsError::NoSpace)
        );
        assert_eq!(
            fs.verify_file_data(file.id, b"payload"),
            Ok(DataIntegrity::NoBaseline)
        );
        assert!(fs.vfs.journal.iter().all(Option::is_none));
    }
}
