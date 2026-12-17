#![no_std]

//! Minimal block layer over a real block device.
//!
//! This is the small, device-independent layer that sits between
//! callers and a concrete driver (`virtio_blk_real` today): a
//! bounded FIFO request queue with fail-closed admission. Every
//! request is validated against the device capacity before it is
//! queued — zero-length transfers, sector ranges that overflow or
//! run past the end of the device, writes to a read-only device,
//! and submissions beyond the queue depth are all refused with a
//! typed error and never reach the hardware. The driver dequeues
//! requests in submission order and reports completion back, so
//! the layer keeps honest submitted/completed/failed/refused
//! accounting.
//!
//! Honest limits: one device, sector-granular requests only (the
//! caller owns the data buffer; this layer moves no bytes), one
//! outstanding hardware request at a time in the current driver
//! (the queue admits more than the driver drains at once, which
//! is the point of having it), no merging/reordering/priorities,
//! no partition or filesystem logic.

/// Maximum requests admitted to the queue at once.
pub const BLOCK_QUEUE_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockOp {
    Read,
    Write,
    /// Flush the device write cache; carries no sector range.
    Flush,
}

impl BlockOp {
    pub const fn name(self) -> &'static str {
        match self {
            BlockOp::Read => "read",
            BlockOp::Write => "write",
            BlockOp::Flush => "flush",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockLayerRequest {
    /// Monotonic submission id assigned by the layer (starts at 1).
    pub id: u64,
    pub op: BlockOp,
    /// First sector; ignored (0) for `Flush`.
    pub sector: u64,
    /// Sector count; 0 for `Flush`, >= 1 for read/write.
    pub len_sectors: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockLayerError {
    /// Read/write with `len_sectors == 0`.
    ZeroLength,
    /// `sector + len_sectors` overflows or exceeds capacity.
    OutOfBounds {
        sector: u64,
        len_sectors: u32,
        capacity_sectors: u64,
    },
    /// Write submitted to a read-only device.
    ReadOnly,
    /// Flush submitted to a device without flush support.
    FlushUnsupported,
    /// Queue already holds `BLOCK_QUEUE_DEPTH` requests.
    QueueFull,
    /// Layer built over a zero-capacity device.
    ZeroCapacity,
}

impl BlockLayerError {
    pub const fn name(self) -> &'static str {
        match self {
            BlockLayerError::ZeroLength => "zero-length",
            BlockLayerError::OutOfBounds { .. } => "out-of-bounds",
            BlockLayerError::ReadOnly => "read-only",
            BlockLayerError::FlushUnsupported => "flush-unsupported",
            BlockLayerError::QueueFull => "queue-full",
            BlockLayerError::ZeroCapacity => "zero-capacity",
        }
    }
}

pub struct BlockLayer {
    capacity_sectors: u64,
    read_only: bool,
    flush_supported: bool,
    queue: [Option<BlockLayerRequest>; BLOCK_QUEUE_DEPTH],
    head: usize,
    queued: usize,
    next_id: u64,
    submitted: u64,
    completed: u64,
    failed: u64,
    refused: u64,
}

impl BlockLayer {
    pub fn new(
        capacity_sectors: u64,
        read_only: bool,
        flush_supported: bool,
    ) -> Result<Self, BlockLayerError> {
        if capacity_sectors == 0 {
            return Err(BlockLayerError::ZeroCapacity);
        }
        Ok(Self {
            capacity_sectors,
            read_only,
            flush_supported,
            queue: [None; BLOCK_QUEUE_DEPTH],
            head: 0,
            queued: 0,
            next_id: 1,
            submitted: 0,
            completed: 0,
            failed: 0,
            refused: 0,
        })
    }

    pub const fn capacity_sectors(&self) -> u64 {
        self.capacity_sectors
    }
    pub const fn read_only(&self) -> bool {
        self.read_only
    }
    pub const fn flush_supported(&self) -> bool {
        self.flush_supported
    }
    pub const fn queued(&self) -> usize {
        self.queued
    }
    pub const fn submitted(&self) -> u64 {
        self.submitted
    }
    pub const fn completed(&self) -> u64 {
        self.completed
    }
    pub const fn failed(&self) -> u64 {
        self.failed
    }
    pub const fn refused(&self) -> u64 {
        self.refused
    }

    /// Validate and enqueue one request. Refusals are counted and
    /// return a typed error; nothing is queued on refusal.
    pub fn submit(
        &mut self,
        op: BlockOp,
        sector: u64,
        len_sectors: u32,
    ) -> Result<u64, BlockLayerError> {
        let result = self.validate(op, sector, len_sectors);
        if let Err(error) = result {
            self.refused += 1;
            return Err(error);
        }
        if self.queued == BLOCK_QUEUE_DEPTH {
            self.refused += 1;
            return Err(BlockLayerError::QueueFull);
        }
        let id = self.next_id;
        self.next_id += 1;
        let tail = (self.head + self.queued) % BLOCK_QUEUE_DEPTH;
        self.queue[tail] = Some(BlockLayerRequest {
            id,
            op,
            sector: if op == BlockOp::Flush { 0 } else { sector },
            len_sectors: if op == BlockOp::Flush { 0 } else { len_sectors },
        });
        self.queued += 1;
        self.submitted += 1;
        Ok(id)
    }

    fn validate(&self, op: BlockOp, sector: u64, len_sectors: u32) -> Result<(), BlockLayerError> {
        match op {
            BlockOp::Flush => {
                if self.flush_supported {
                    Ok(())
                } else {
                    Err(BlockLayerError::FlushUnsupported)
                }
            }
            BlockOp::Read | BlockOp::Write => {
                if len_sectors == 0 {
                    return Err(BlockLayerError::ZeroLength);
                }
                if op == BlockOp::Write && self.read_only {
                    return Err(BlockLayerError::ReadOnly);
                }
                let end = sector.checked_add(len_sectors as u64);
                match end {
                    Some(end) if end <= self.capacity_sectors => Ok(()),
                    _ => Err(BlockLayerError::OutOfBounds {
                        sector,
                        len_sectors,
                        capacity_sectors: self.capacity_sectors,
                    }),
                }
            }
        }
    }

    /// Dequeue the oldest admitted request for the driver to run.
    pub fn dequeue(&mut self) -> Option<BlockLayerRequest> {
        if self.queued == 0 {
            return None;
        }
        let request = self.queue[self.head].take();
        self.head = (self.head + 1) % BLOCK_QUEUE_DEPTH;
        self.queued -= 1;
        request
    }

    /// Record the hardware outcome of a dequeued request.
    pub fn complete(&mut self, success: bool) {
        if success {
            self.completed += 1;
        } else {
            self.failed += 1;
        }
    }
}

/// Deterministic write-test pattern for one sector: an ASCII tag
/// plus a fill byte, so read-back can be verified byte-for-byte
/// and pinned by checksum on serial. Pure: host-tested.
pub fn write_test_pattern() -> [u8; 512] {
    const TAG: &[u8] = b"AWE-CELLKERNEL-VIRTIO-BLK-WRITE-OK!";
    let mut pattern = [0x5au8; 512];
    pattern[..TAG.len()].copy_from_slice(TAG);
    pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admits_in_bounds_and_dequeues_fifo() {
        let mut layer = BlockLayer::new(2048, false, true).unwrap();
        let a = layer.submit(BlockOp::Read, 0, 1).unwrap();
        let b = layer.submit(BlockOp::Write, 2047, 1).unwrap();
        let c = layer.submit(BlockOp::Flush, 0, 0).unwrap();
        assert_eq!((a, b, c), (1, 2, 3));
        assert_eq!(layer.queued(), 3);
        let first = layer.dequeue().unwrap();
        assert_eq!((first.id, first.op, first.sector), (1, BlockOp::Read, 0));
        let second = layer.dequeue().unwrap();
        assert_eq!(
            (second.id, second.op, second.sector),
            (2, BlockOp::Write, 2047)
        );
        let third = layer.dequeue().unwrap();
        assert_eq!(
            (third.id, third.op, third.len_sectors),
            (3, BlockOp::Flush, 0)
        );
        assert_eq!(layer.dequeue(), None);
        layer.complete(true);
        layer.complete(false);
        assert_eq!(
            (layer.submitted(), layer.completed(), layer.failed()),
            (3, 1, 1)
        );
    }

    #[test]
    fn refuses_out_of_bounds_overflow_and_zero_length() {
        let mut layer = BlockLayer::new(2048, false, true).unwrap();
        // Sector == capacity is past the end.
        assert_eq!(
            layer.submit(BlockOp::Read, 2048, 1),
            Err(BlockLayerError::OutOfBounds {
                sector: 2048,
                len_sectors: 1,
                capacity_sectors: 2048
            })
        );
        // Range straddling the end.
        assert!(matches!(
            layer.submit(BlockOp::Write, 2047, 2),
            Err(BlockLayerError::OutOfBounds { .. })
        ));
        // Overflow of sector + len.
        assert!(matches!(
            layer.submit(BlockOp::Read, u64::MAX, 1),
            Err(BlockLayerError::OutOfBounds { .. })
        ));
        assert_eq!(
            layer.submit(BlockOp::Read, 0, 0),
            Err(BlockLayerError::ZeroLength)
        );
        assert_eq!(layer.queued(), 0);
        assert_eq!(layer.refused(), 4);
        assert_eq!(layer.submitted(), 0);
    }

    #[test]
    fn refuses_writes_on_read_only_and_unsupported_flush() {
        let mut layer = BlockLayer::new(16, true, false).unwrap();
        assert_eq!(
            layer.submit(BlockOp::Write, 0, 1),
            Err(BlockLayerError::ReadOnly)
        );
        assert_eq!(
            layer.submit(BlockOp::Flush, 0, 0),
            Err(BlockLayerError::FlushUnsupported)
        );
        assert!(layer.submit(BlockOp::Read, 15, 1).is_ok());
        assert_eq!(layer.refused(), 2);
    }

    #[test]
    fn queue_full_refuses_without_dropping_queued() {
        let mut layer = BlockLayer::new(1024, false, true).unwrap();
        for sector in 0..BLOCK_QUEUE_DEPTH as u64 {
            layer.submit(BlockOp::Read, sector, 1).unwrap();
        }
        assert_eq!(
            layer.submit(BlockOp::Read, 100, 1),
            Err(BlockLayerError::QueueFull)
        );
        // Wrap-around: drain two, admit two more, order preserved.
        assert_eq!(layer.dequeue().unwrap().sector, 0);
        assert_eq!(layer.dequeue().unwrap().sector, 1);
        layer.submit(BlockOp::Write, 500, 1).unwrap();
        layer.submit(BlockOp::Write, 501, 1).unwrap();
        let mut sectors = [0u64; BLOCK_QUEUE_DEPTH];
        for slot in sectors.iter_mut() {
            *slot = layer.dequeue().unwrap().sector;
        }
        assert_eq!(sectors, [2, 3, 4, 5, 6, 7, 500, 501]);
    }

    #[test]
    fn zero_capacity_refused_and_pattern_pinned() {
        assert_eq!(
            BlockLayer::new(0, false, false).map(|_| ()),
            Err(BlockLayerError::ZeroCapacity)
        );
        let pattern = write_test_pattern();
        assert_eq!(&pattern[..35], b"AWE-CELLKERNEL-VIRTIO-BLK-WRITE-OK!");
        assert!(pattern[35..].iter().all(|&b| b == 0x5a));
        assert_eq!(pattern.iter().map(|&b| b as u64).sum::<u64>(), 45389);
    }
}
