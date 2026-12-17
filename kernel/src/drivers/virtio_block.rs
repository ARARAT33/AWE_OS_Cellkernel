#![no_std]

use super::virtio::{
    DESC_WRITE, VirtioDescriptor, VirtioError, VirtioMmioRegisters, VirtioSplitQueue,
    VirtioTransportState,
};

pub const SECTOR_SIZE: u64 = 512;
pub const MAX_REQUEST_SECTORS: u32 = 128;
pub const MAX_REQUEST_BYTES: u64 = MAX_REQUEST_SECTORS as u64 * SECTOR_SIZE;
pub const VIRTIO_BLK_S_OK: u8 = 0;
pub const VIRTIO_BLK_S_IOERR: u8 = 1;
pub const VIRTIO_BLK_S_UNSUPP: u8 = 2;
pub const VIRTIO_BLK_HEADER_BYTES: u32 = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlockOp {
    Read,
    Write,
    Flush,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BlockRequest {
    pub op: BlockOp,
    pub sector: u64,
    pub sectors: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlockError {
    ZeroLength,
    TooLarge,
    OutOfRange,
    ArithmeticOverflow,
    Unsupported,
    InvalidDescriptor,
    InvalidCompletion,
    DeviceIoError,
    DeviceUnsupported,
    Queue(VirtioError),
}

impl From<VirtioError> for BlockError {
    fn from(value: VirtioError) -> Self {
        Self::Queue(value)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioBlockConfig {
    pub capacity_sectors: u64,
    pub logical_block_size: u32,
}

impl VirtioBlockConfig {
    pub fn validate(&self) -> Result<(), BlockError> {
        if self.capacity_sectors == 0 || self.logical_block_size == 0 {
            return Err(BlockError::ZeroLength);
        }
        if self.logical_block_size != SECTOR_SIZE as u32 {
            return Err(BlockError::Unsupported);
        }
        Ok(())
    }

    pub fn validate_request(&self, request: BlockRequest) -> Result<u64, BlockError> {
        self.validate()?;
        if request.sectors == 0 {
            return Err(BlockError::ZeroLength);
        }
        if request.sectors > MAX_REQUEST_SECTORS {
            return Err(BlockError::TooLarge);
        }
        if matches!(request.op, BlockOp::Flush) && request.sectors != 1 {
            return Err(BlockError::InvalidCompletion);
        }
        let end = match request.sector.checked_add(request.sectors as u64) {
            Some(value) => value,
            None => return Err(BlockError::ArithmeticOverflow),
        };
        if end > self.capacity_sectors {
            return Err(BlockError::OutOfRange);
        }
        request
            .sectors
            .checked_mul(SECTOR_SIZE as u32)
            .map(|v| v as u64)
            .ok_or(BlockError::ArithmeticOverflow)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BlockCompletion {
    pub request_id: u16,
    pub status: u8,
    pub bytes: u32,
}

impl BlockCompletion {
    pub const fn result(self) -> Result<u32, BlockError> {
        match self.status {
            VIRTIO_BLK_S_OK => Ok(self.bytes),
            VIRTIO_BLK_S_IOERR => Err(BlockError::DeviceIoError),
            VIRTIO_BLK_S_UNSUPP => Err(BlockError::DeviceUnsupported),
            _ => Err(BlockError::InvalidCompletion),
        }
    }
}

pub struct VirtioBlockQueue<const N: usize> {
    queue: VirtioSplitQueue<N>,
    pending_status: [Option<u8>; N],
    pending_bytes: [Option<u32>; N],
}

impl<const N: usize> VirtioBlockQueue<N> {
    pub const fn new() -> Self {
        Self {
            queue: VirtioSplitQueue::new(),
            pending_status: [None; N],
            pending_bytes: [None; N],
        }
    }

    pub fn submit<const DMA_BITS: u8>(
        &mut self,
        request_id: u16,
        request: BlockRequest,
        descriptor: VirtioDescriptor,
        config: VirtioBlockConfig,
        transport: &mut VirtioTransportState,
        mmio: &mut VirtioMmioRegisters,
    ) -> Result<(), BlockError> {
        if request_id as usize >= N {
            return Err(BlockError::Queue(VirtioError::InvalidQueueIndex));
        }
        // Tie enqueue to a validated request, fail-closed before anything
        // reaches the ring: config sanity, nonzero/bounded sector count,
        // and the sector range (checked arithmetic) against the known
        // capacity. Previously submit took no request at all, so an
        // out-of-range sector or an unaligned/oversized payload could be
        // handed to the device unchecked.
        let payload_bytes = config.validate_request(request)?;
        // The single descriptor must cover exactly header + the validated
        // payload. A shorter buffer truncates the transfer, a longer or
        // unaligned one lets the device DMA beyond the sectors the
        // request accounts for, and a header-only buffer is a zero-length
        // transfer masquerading as a sector request.
        if descriptor.len as u64 != VIRTIO_BLK_HEADER_BYTES as u64 + payload_bytes {
            return Err(BlockError::InvalidDescriptor);
        }
        // This queue accounts exactly one descriptor per request.
        // DESC_NEXT would let the device DMA into chained descriptors
        // beyond that accounting, possibly another request's buffer;
        // DESC_INDIRECT and reserved bits are not implemented/negotiated.
        // DESC_WRITE must also match the transfer direction: read data is
        // device-writable, while a write/flush buffer must not be, or the
        // device could overwrite the source data it is meant to persist.
        let expected_flags = match request.op {
            BlockOp::Read => DESC_WRITE,
            BlockOp::Write | BlockOp::Flush => 0,
        };
        if descriptor.flags != expected_flags {
            return Err(BlockError::InvalidDescriptor);
        }
        if self.pending_status[request_id as usize].is_some()
            || self.pending_bytes[request_id as usize].is_some()
        {
            return Err(BlockError::Queue(VirtioError::QueueFull));
        }
        self.queue.submit_and_notify_checked(
            request_id,
            descriptor,
            DMA_BITS,
            (MAX_REQUEST_BYTES as u32).saturating_add(VIRTIO_BLK_HEADER_BYTES),
            transport,
            mmio,
        )?;
        self.pending_status[request_id as usize] = None;
        // Account the validated request payload, not a length re-derived
        // from the descriptor, so completion checks measure against what
        // was actually requested. payload_bytes <= MAX_REQUEST_BYTES by
        // validate_request, so the cast cannot truncate.
        self.pending_bytes[request_id as usize] = Some(payload_bytes as u32);
        Ok(())
    }

    pub fn complete(
        &mut self,
        request_id: u16,
        bytes: u32,
        status: u8,
        mmio: &mut VirtioMmioRegisters,
    ) -> Result<(), BlockError> {
        if request_id as usize >= N {
            return Err(BlockError::Queue(VirtioError::InvalidQueueIndex));
        }
        let index = request_id as usize;
        // Fail closed on a duplicate completion: once a status is recorded
        // for a request, the device must not complete it again before the
        // driver polls it. Without this gate a second completion would
        // overwrite the recorded status (e.g. flip an I/O error to success)
        // and enqueue a phantom used-ring entry for the same request.
        if self.pending_status[index].is_some() {
            return Err(BlockError::InvalidCompletion);
        }
        let submitted = self.pending_bytes[index].ok_or(BlockError::InvalidCompletion)?;
        if bytes as u64 > MAX_REQUEST_BYTES || bytes > submitted {
            return Err(BlockError::InvalidCompletion);
        }
        if !matches!(
            status,
            VIRTIO_BLK_S_OK | VIRTIO_BLK_S_IOERR | VIRTIO_BLK_S_UNSUPP
        ) {
            return Err(BlockError::InvalidCompletion);
        }
        // Reject a short success: VIRTIO_BLK_S_OK with fewer bytes than the
        // submitted payload would let the caller treat the untransferred
        // tail of its buffer as valid read data, or believe a write fully
        // persisted. Error statuses may still report a partial transfer.
        // The request stays pending, so a correct completion can follow.
        if status == VIRTIO_BLK_S_OK && bytes != submitted {
            return Err(BlockError::InvalidCompletion);
        }
        self.queue.complete(request_id, bytes, mmio)?;
        self.pending_status[index] = Some(status);
        Ok(())
    }

    pub fn poll_completion(&mut self) -> Result<Option<BlockCompletion>, BlockError> {
        let Some(entry) = self.queue.pop_completion()? else {
            return Ok(None);
        };
        let index = entry.id as usize;
        if index >= N {
            return Err(BlockError::Queue(VirtioError::InvalidQueueIndex));
        }
        let status = self.pending_status[index]
            .take()
            .ok_or(BlockError::InvalidCompletion)?;
        self.pending_bytes[index] = None;
        Ok(Some(BlockCompletion {
            request_id: entry.id,
            status,
            bytes: entry.len,
        }))
    }
}

impl<const N: usize> Default for VirtioBlockQueue<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::virtio::{VirtioFeatures, VirtioMmioRegisters, VirtioTransportState};

    const CFG: VirtioBlockConfig = VirtioBlockConfig {
        capacity_sectors: 4096,
        logical_block_size: 512,
    };

    #[test]
    fn accepts_bounded_request() {
        assert_eq!(
            CFG.validate_request(BlockRequest {
                op: BlockOp::Read,
                sector: 8,
                sectors: 2
            }),
            Ok(1024)
        );
    }

    #[test]
    fn rejects_end_overflow_and_capacity_escape() {
        assert_eq!(
            CFG.validate_request(BlockRequest {
                op: BlockOp::Read,
                sector: u64::MAX,
                sectors: 1
            }),
            Err(BlockError::ArithmeticOverflow)
        );
        assert_eq!(
            CFG.validate_request(BlockRequest {
                op: BlockOp::Read,
                sector: 4095,
                sectors: 2
            }),
            Err(BlockError::OutOfRange)
        );
    }

    #[test]
    fn rejects_invalid_descriptor_and_completion() {
        let mut transport = VirtioTransportState::new(VirtioFeatures::VERSION_1);
        let mut mmio = VirtioMmioRegisters::new(2, 1, VirtioFeatures::VERSION_1);
        transport.acknowledge().unwrap();
        transport.set_driver().unwrap();
        transport.negotiate(VirtioFeatures::VERSION_1).unwrap();
        transport.configure_queues(1).unwrap();
        transport.driver_ok().unwrap();
        let mut queue: VirtioBlockQueue<1> = VirtioBlockQueue::new();
        assert_eq!(
            queue.submit::<32>(
                0,
                WRITE_ONE_SECTOR,
                VirtioDescriptor {
                    addr: 0x1000,
                    len: 0,
                    flags: 0,
                    next: 0
                },
                CFG,
                &mut transport,
                &mut mmio
            ),
            Err(BlockError::InvalidDescriptor)
        );
        assert_eq!(
            queue.complete(
                0,
                (MAX_REQUEST_BYTES + 1) as u32,
                VIRTIO_BLK_S_OK,
                &mut mmio
            ),
            Err(BlockError::InvalidCompletion)
        );
        assert_eq!(
            BlockCompletion {
                request_id: 0,
                status: VIRTIO_BLK_S_IOERR,
                bytes: 0
            }
            .result(),
            Err(BlockError::DeviceIoError)
        );
        assert_eq!(
            BlockCompletion {
                request_id: 0,
                status: VIRTIO_BLK_S_UNSUPP,
                bytes: 0
            }
            .result(),
            Err(BlockError::DeviceUnsupported)
        );
    }

    #[test]
    fn completion_preserves_device_status() {
        let mut transport = VirtioTransportState::new(VirtioFeatures::VERSION_1);
        let mut mmio = VirtioMmioRegisters::new(2, 1, VirtioFeatures::VERSION_1);
        transport.acknowledge().unwrap();
        transport.set_driver().unwrap();
        transport.negotiate(VirtioFeatures::VERSION_1).unwrap();
        transport.configure_queues(1).unwrap();
        transport.driver_ok().unwrap();
        let mut queue: VirtioBlockQueue<1> = VirtioBlockQueue::new();
        queue
            .submit::<32>(
                0,
                WRITE_ONE_SECTOR,
                VirtioDescriptor {
                    addr: 0x1000,
                    len: 528,
                    flags: 0,
                    next: 0,
                },
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
        queue.complete(0, 0, VIRTIO_BLK_S_IOERR, &mut mmio).unwrap();
        assert_eq!(
            queue.poll_completion().unwrap(),
            Some(BlockCompletion {
                request_id: 0,
                status: VIRTIO_BLK_S_IOERR,
                bytes: 0
            })
        );
    }

    #[test]
    fn rejects_completion_larger_than_submitted_payload() {
        let mut transport = VirtioTransportState::new(VirtioFeatures::VERSION_1);
        let mut mmio = VirtioMmioRegisters::new(2, 1, VirtioFeatures::VERSION_1);
        transport.acknowledge().unwrap();
        transport.set_driver().unwrap();
        transport.negotiate(VirtioFeatures::VERSION_1).unwrap();
        transport.configure_queues(1).unwrap();
        transport.driver_ok().unwrap();
        let mut queue: VirtioBlockQueue<1> = VirtioBlockQueue::new();
        queue
            .submit::<32>(
                0,
                WRITE_ONE_SECTOR,
                VirtioDescriptor {
                    addr: 0x1000,
                    len: 528,
                    flags: 0,
                    next: 0,
                },
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
        assert_eq!(
            queue.complete(513, 0, VIRTIO_BLK_S_OK, &mut mmio),
            Err(BlockError::Queue(VirtioError::InvalidQueueIndex))
        );
        assert_eq!(
            queue.complete(0, 513, VIRTIO_BLK_S_OK, &mut mmio),
            Err(BlockError::InvalidCompletion)
        );
        queue.complete(0, 512, VIRTIO_BLK_S_OK, &mut mmio).unwrap();
    }

    #[test]
    fn queue_submission_is_transport_bound() {
        let mut transport = VirtioTransportState::new(VirtioFeatures::VERSION_1);
        let mut mmio = VirtioMmioRegisters::new(2, 1, VirtioFeatures::VERSION_1);
        transport.acknowledge().unwrap();
        transport.set_driver().unwrap();
        transport.negotiate(VirtioFeatures::VERSION_1).unwrap();
        transport.configure_queues(1).unwrap();
        transport.driver_ok().unwrap();
        let mut queue: VirtioBlockQueue<1> = VirtioBlockQueue::new();
        queue
            .submit::<32>(
                0,
                WRITE_ONE_SECTOR,
                VirtioDescriptor {
                    addr: 0x1000,
                    len: 528,
                    flags: 0,
                    next: 0,
                },
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
        assert_eq!(mmio.queue_notify, 0);
        queue.complete(0, 512, VIRTIO_BLK_S_OK, &mut mmio).unwrap();
        assert_eq!(
            queue.poll_completion().unwrap(),
            Some(BlockCompletion {
                request_id: 0,
                status: VIRTIO_BLK_S_OK,
                bytes: 512
            })
        );
    }

    fn ready<const N: usize>(
        queue_count: u16,
    ) -> (
        VirtioTransportState,
        VirtioMmioRegisters,
        VirtioBlockQueue<N>,
    ) {
        let mut transport = VirtioTransportState::new(VirtioFeatures::VERSION_1);
        let mut mmio = VirtioMmioRegisters::new(2, 1, VirtioFeatures::VERSION_1);
        transport.acknowledge().unwrap();
        transport.set_driver().unwrap();
        transport.negotiate(VirtioFeatures::VERSION_1).unwrap();
        transport.configure_queues(queue_count).unwrap();
        transport.driver_ok().unwrap();
        (transport, mmio, VirtioBlockQueue::new())
    }

    fn one_sector_descriptor() -> VirtioDescriptor {
        VirtioDescriptor {
            addr: 0x1000,
            len: 528,
            flags: 0,
            next: 0,
        }
    }

    #[test]
    fn duplicate_completion_cannot_overwrite_error_status() {
        let (mut transport, mut mmio, mut queue) = ready::<1>(1);
        queue
            .submit::<32>(
                0,
                WRITE_ONE_SECTOR,
                one_sector_descriptor(),
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
        queue.complete(0, 0, VIRTIO_BLK_S_IOERR, &mut mmio).unwrap();
        // A second completion for the same request must be rejected, not
        // allowed to flip the recorded error into a success.
        assert_eq!(
            queue.complete(0, 512, VIRTIO_BLK_S_OK, &mut mmio),
            Err(BlockError::InvalidCompletion)
        );
        assert_eq!(
            queue.poll_completion().unwrap(),
            Some(BlockCompletion {
                request_id: 0,
                status: VIRTIO_BLK_S_IOERR,
                bytes: 0
            })
        );
        // No phantom second used-ring entry was enqueued.
        assert_eq!(queue.poll_completion().unwrap(), None);
        // The slot is reusable after the real completion is polled.
        queue
            .submit::<32>(
                0,
                WRITE_ONE_SECTOR,
                one_sector_descriptor(),
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
        queue.complete(0, 512, VIRTIO_BLK_S_OK, &mut mmio).unwrap();
        assert_eq!(
            queue.poll_completion().unwrap(),
            Some(BlockCompletion {
                request_id: 0,
                status: VIRTIO_BLK_S_OK,
                bytes: 512
            })
        );
    }

    #[test]
    fn short_ok_completion_is_rejected_and_slot_survives() {
        let (mut transport, mut mmio, mut queue) = ready::<1>(1);
        queue
            .submit::<32>(
                0,
                WRITE_ONE_SECTOR,
                one_sector_descriptor(),
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
        // Success with fewer bytes than the submitted 512-byte payload must
        // not be accepted: the caller would treat the untransferred tail of
        // its buffer as valid data (read) or as persisted (write).
        assert_eq!(
            queue.complete(0, 511, VIRTIO_BLK_S_OK, &mut mmio),
            Err(BlockError::InvalidCompletion)
        );
        assert_eq!(
            queue.complete(0, 0, VIRTIO_BLK_S_OK, &mut mmio),
            Err(BlockError::InvalidCompletion)
        );
        // The rejected completions consumed nothing: no used-ring entry and
        // the request is still completable at its full length.
        assert_eq!(queue.poll_completion().unwrap(), None);
        queue.complete(0, 512, VIRTIO_BLK_S_OK, &mut mmio).unwrap();
        assert_eq!(
            queue.poll_completion().unwrap(),
            Some(BlockCompletion {
                request_id: 0,
                status: VIRTIO_BLK_S_OK,
                bytes: 512
            })
        );
    }

    #[test]
    fn short_error_completion_is_still_accepted() {
        let (mut transport, mut mmio, mut queue) = ready::<1>(1);
        queue
            .submit::<32>(
                0,
                WRITE_ONE_SECTOR,
                one_sector_descriptor(),
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
        // A device may legitimately report a partial transfer on error; only
        // a success status must account for the whole payload.
        queue
            .complete(0, 128, VIRTIO_BLK_S_IOERR, &mut mmio)
            .unwrap();
        let completion = queue.poll_completion().unwrap().unwrap();
        assert_eq!(completion.bytes, 128);
        assert_eq!(completion.result(), Err(BlockError::DeviceIoError));
    }

    #[test]
    fn submit_rejects_chained_indirect_and_unknown_descriptor_flags() {
        use crate::drivers::virtio::{DESC_INDIRECT, DESC_NEXT, DESC_WRITE};
        let (mut transport, mut mmio, mut queue) = ready::<2>(2);
        // This queue accounts exactly one descriptor per request. A NEXT
        // chain would let the device DMA into further descriptors (possibly
        // another request's buffer) beyond the accounted payload; indirect
        // tables are not implemented or negotiated; unknown bits are
        // reserved. All must fail closed at submit.
        for flags in [DESC_NEXT, DESC_INDIRECT, DESC_WRITE | DESC_NEXT, 0x8000] {
            let mut descriptor = one_sector_descriptor();
            descriptor.flags = flags;
            descriptor.next = 1;
            assert_eq!(
                queue.submit::<32>(
                    0,
                    READ_ONE_SECTOR,
                    descriptor,
                    CFG,
                    &mut transport,
                    &mut mmio
                ),
                Err(BlockError::InvalidDescriptor),
                "flags {flags:#x} must be rejected"
            );
        }
        // Rejected submissions left the slot untouched, and a plain
        // device-writable (read data) descriptor is still accepted.
        let mut descriptor = one_sector_descriptor();
        descriptor.flags = DESC_WRITE;
        queue
            .submit::<32>(
                0,
                READ_ONE_SECTOR,
                descriptor,
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
        queue.complete(0, 512, VIRTIO_BLK_S_OK, &mut mmio).unwrap();
        assert_eq!(
            queue.poll_completion().unwrap(),
            Some(BlockCompletion {
                request_id: 0,
                status: VIRTIO_BLK_S_OK,
                bytes: 512
            })
        );
    }

    #[test]
    fn duplicate_completion_gate_is_per_request() {
        let (mut transport, mut mmio, mut queue) = ready::<2>(2);
        queue
            .submit::<32>(
                0,
                WRITE_ONE_SECTOR,
                one_sector_descriptor(),
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
        queue
            .submit::<32>(
                1,
                WRITE_ONE_SECTOR,
                one_sector_descriptor(),
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
        queue.complete(0, 512, VIRTIO_BLK_S_OK, &mut mmio).unwrap();
        assert_eq!(
            queue.complete(0, 0, VIRTIO_BLK_S_IOERR, &mut mmio),
            Err(BlockError::InvalidCompletion)
        );
        // The other in-flight request still completes normally.
        queue.complete(1, 512, VIRTIO_BLK_S_OK, &mut mmio).unwrap();
        assert_eq!(
            queue.poll_completion().unwrap(),
            Some(BlockCompletion {
                request_id: 0,
                status: VIRTIO_BLK_S_OK,
                bytes: 512
            })
        );
        assert_eq!(
            queue.poll_completion().unwrap(),
            Some(BlockCompletion {
                request_id: 1,
                status: VIRTIO_BLK_S_OK,
                bytes: 512
            })
        );
        assert_eq!(queue.poll_completion().unwrap(), None);
    }

    const WRITE_ONE_SECTOR: BlockRequest = BlockRequest {
        op: BlockOp::Write,
        sector: 0,
        sectors: 1,
    };
    const READ_ONE_SECTOR: BlockRequest = BlockRequest {
        op: BlockOp::Read,
        sector: 0,
        sectors: 1,
    };

    #[test]
    fn submit_rejects_request_beyond_capacity_and_slot_survives() {
        let (mut transport, mut mmio, mut queue) = ready::<1>(1);
        // Sector range is checked against the known capacity at enqueue,
        // not left to the device: an out-of-range or overflowing request
        // must never reach the ring.
        for (request, expected) in [
            (
                BlockRequest {
                    op: BlockOp::Read,
                    sector: 4096,
                    sectors: 1,
                },
                BlockError::OutOfRange,
            ),
            (
                BlockRequest {
                    op: BlockOp::Write,
                    sector: 4095,
                    sectors: 2,
                },
                BlockError::OutOfRange,
            ),
            (
                BlockRequest {
                    op: BlockOp::Read,
                    sector: u64::MAX,
                    sectors: 1,
                },
                BlockError::ArithmeticOverflow,
            ),
        ] {
            let mut descriptor = one_sector_descriptor();
            descriptor.flags = DESC_WRITE;
            // Two-sector case also has a short buffer; the request error
            // must win because request validation runs first.
            assert_eq!(
                queue.submit::<32>(0, request, descriptor, CFG, &mut transport, &mut mmio),
                Err(expected)
            );
        }
        // Rejected submissions enqueued nothing and left the slot usable;
        // the last in-range sector is accepted.
        assert_eq!(queue.poll_completion().unwrap(), None);
        let mut descriptor = one_sector_descriptor();
        descriptor.flags = DESC_WRITE;
        queue
            .submit::<32>(
                0,
                BlockRequest {
                    op: BlockOp::Read,
                    sector: 4095,
                    sectors: 1,
                },
                descriptor,
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
        queue.complete(0, 512, VIRTIO_BLK_S_OK, &mut mmio).unwrap();
        assert_eq!(
            queue.poll_completion().unwrap(),
            Some(BlockCompletion {
                request_id: 0,
                status: VIRTIO_BLK_S_OK,
                bytes: 512
            })
        );
    }

    #[test]
    fn submit_rejects_zero_oversized_and_malformed_flush_requests() {
        let (mut transport, mut mmio, mut queue) = ready::<1>(1);
        for (request, expected) in [
            (
                BlockRequest {
                    op: BlockOp::Write,
                    sector: 0,
                    sectors: 0,
                },
                BlockError::ZeroLength,
            ),
            (
                BlockRequest {
                    op: BlockOp::Write,
                    sector: 0,
                    sectors: MAX_REQUEST_SECTORS + 1,
                },
                BlockError::TooLarge,
            ),
            (
                BlockRequest {
                    op: BlockOp::Flush,
                    sector: 0,
                    sectors: 2,
                },
                BlockError::InvalidCompletion,
            ),
        ] {
            assert_eq!(
                queue.submit::<32>(
                    0,
                    request,
                    one_sector_descriptor(),
                    CFG,
                    &mut transport,
                    &mut mmio
                ),
                Err(expected)
            );
        }
        assert_eq!(queue.poll_completion().unwrap(), None);
        queue
            .submit::<32>(
                0,
                WRITE_ONE_SECTOR,
                one_sector_descriptor(),
                CFG,
                &mut transport,
                &mut mmio,
            )
            .unwrap();
    }

    #[test]
    fn submit_rejects_buffer_length_mismatched_to_request() {
        let (mut transport, mut mmio, mut queue) = ready::<1>(1);
        let two_sectors = BlockRequest {
            op: BlockOp::Write,
            sector: 0,
            sectors: 2,
        };
        // The single descriptor must cover exactly header + requested
        // payload: header-only, short, unaligned, and oversized buffers
        // would let the device transfer a different amount than the
        // validated request accounts for.
        for len in [0, VIRTIO_BLK_HEADER_BYTES, 528, 1041, 1040 + 512] {
            let descriptor = VirtioDescriptor {
                addr: 0x1000,
                len,
                flags: 0,
                next: 0,
            };
            assert_eq!(
                queue.submit::<32>(0, two_sectors, descriptor, CFG, &mut transport, &mut mmio),
                Err(BlockError::InvalidDescriptor),
                "len {len} must be rejected for a two-sector request"
            );
        }
        assert_eq!(queue.poll_completion().unwrap(), None);
        let descriptor = VirtioDescriptor {
            addr: 0x1000,
            len: VIRTIO_BLK_HEADER_BYTES + 1024,
            flags: 0,
            next: 0,
        };
        queue
            .submit::<32>(0, two_sectors, descriptor, CFG, &mut transport, &mut mmio)
            .unwrap();
        queue.complete(0, 1024, VIRTIO_BLK_S_OK, &mut mmio).unwrap();
        assert_eq!(
            queue.poll_completion().unwrap(),
            Some(BlockCompletion {
                request_id: 0,
                status: VIRTIO_BLK_S_OK,
                bytes: 1024
            })
        );
    }

    #[test]
    fn submit_rejects_direction_write_flag_mismatch() {
        let (mut transport, mut mmio, mut queue) = ready::<1>(1);
        // Read data must be device-writable (DESC_WRITE); a write/flush
        // buffer must not be, or the device could overwrite the source
        // data it is supposed to persist (or a buffer it has no business
        // writing at all).
        for (request, flags) in [
            (READ_ONE_SECTOR, 0),
            (WRITE_ONE_SECTOR, DESC_WRITE),
            (
                BlockRequest {
                    op: BlockOp::Flush,
                    sector: 0,
                    sectors: 1,
                },
                DESC_WRITE,
            ),
        ] {
            let mut descriptor = one_sector_descriptor();
            descriptor.flags = flags;
            assert_eq!(
                queue.submit::<32>(0, request, descriptor, CFG, &mut transport, &mut mmio),
                Err(BlockError::InvalidDescriptor),
                "{request:?} with flags {flags:#x} must be rejected"
            );
        }
        assert_eq!(queue.poll_completion().unwrap(), None);
        // Each direction with its correct flag is accepted in turn.
        for (request, flags) in [
            (READ_ONE_SECTOR, DESC_WRITE),
            (WRITE_ONE_SECTOR, 0),
            (
                BlockRequest {
                    op: BlockOp::Flush,
                    sector: 0,
                    sectors: 1,
                },
                0,
            ),
        ] {
            let mut descriptor = one_sector_descriptor();
            descriptor.flags = flags;
            queue
                .submit::<32>(0, request, descriptor, CFG, &mut transport, &mut mmio)
                .unwrap();
            queue.complete(0, 512, VIRTIO_BLK_S_OK, &mut mmio).unwrap();
            assert_eq!(
                queue.poll_completion().unwrap(),
                Some(BlockCompletion {
                    request_id: 0,
                    status: VIRTIO_BLK_S_OK,
                    bytes: 512
                })
            );
        }
    }
}
