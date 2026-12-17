#![no_std]

#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioFeatures(pub u64);
impl VirtioFeatures {
    pub const VERSION_1: Self = Self(1 << 32);
    pub const ACCESS_PLATFORM: Self = Self(1 << 33);
    pub const RING_INDIRECT_DESC: Self = Self(1 << 28);
    pub const RING_EVENT_IDX: Self = Self(1 << 29);
    pub const RING_PACKED: Self = Self(1 << 34);
    pub const fn contains(self, o: Self) -> bool {
        (self.0 & o.0) == o.0
    }
    pub const fn intersection(self, o: Self) -> Self {
        Self(self.0 & o.0)
    }
}
impl core::ops::BitOr for VirtioFeatures {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}
pub const DESC_NEXT: u16 = 1;
pub const DESC_WRITE: u16 = 2;
pub const DESC_INDIRECT: u16 = 4;
pub const MMIO_MAGIC: u32 = 0x7472_6976;
pub const MMIO_VERSION: u32 = 2;
pub const MMIO_QUEUE_NOTIFY: u64 = 0x050;
pub const MMIO_INTERRUPT_STATUS: u64 = 0x060;
pub const MMIO_INTERRUPT_ACK: u64 = 0x064;
pub const IRQ_USED_RING: u32 = 1;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VirtioError {
    MissingVersion,
    AlreadyReady,
    QueueCountZero,
    QueueTooLarge,
    InvalidQueueAlignment,
    DescriptorIndexOutOfBounds,
    DescriptorLengthZero,
    InvalidDescriptorFlags,
    QueueNotReady,
    DescriptorCycle,
    QueueFull,
    InvalidQueueIndex,
    CompletionQueueFull,
    NoCompletion,
    InvalidStatus,
    QueueNotConfigured,
    BadMmioOffset,
    InvalidMmioWrite,
    QueueNotifiedBeforeReady,
    InterruptNotPending,
    DmaAddressOutOfRange,
    DmaLengthOutOfRange,
}
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VirtioStatus {
    Reset = 0,
    Acknowledge = 1,
    Driver = 2,
    DriverOk = 4,
    FeaturesOk = 8,
    Failed = 128,
}
impl VirtioStatus {
    pub const fn has(self, status: u8) -> bool {
        (status & self as u8) == self as u8
    }
}
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioMmioRegisters {
    pub magic: u32,
    pub version: u32,
    pub device_id: u32,
    pub vendor_id: u32,
    pub device_features: u64,
    pub driver_features: u64,
    pub status: u8,
    pub queue_count: u16,
    pub queue_notify: u16,
    pub interrupt_status: u32,
    pub interrupt_ack: u32,
}
impl VirtioMmioRegisters {
    pub const fn new(device_id: u32, vendor_id: u32, features: VirtioFeatures) -> Self {
        Self {
            magic: MMIO_MAGIC,
            version: MMIO_VERSION,
            device_id,
            vendor_id,
            device_features: features.0,
            driver_features: 0,
            status: 0,
            queue_count: 0,
            queue_notify: u16::MAX,
            interrupt_status: 0,
            interrupt_ack: 0,
        }
    }
    pub const fn valid_identity(&self) -> bool {
        self.magic == MMIO_MAGIC
            && self.version == MMIO_VERSION
            && self.device_id != 0
            && self.vendor_id != 0
    }
    pub fn write(&mut self, offset: u64, value: u32) -> Result<(), VirtioError> {
        match offset {
            MMIO_QUEUE_NOTIFY => {
                if value > u16::MAX as u32 {
                    return Err(VirtioError::InvalidMmioWrite);
                }
                self.queue_notify = value as u16;
                Ok(())
            }
            MMIO_INTERRUPT_ACK => {
                self.interrupt_ack = value;
                self.interrupt_status &= !value;
                Ok(())
            }
            _ => Err(VirtioError::BadMmioOffset),
        }
    }
    pub const fn read(&self, offset: u64) -> Result<u32, VirtioError> {
        match offset {
            MMIO_QUEUE_NOTIFY => Ok(self.queue_notify as u32),
            MMIO_INTERRUPT_STATUS => Ok(self.interrupt_status),
            MMIO_INTERRUPT_ACK => Ok(self.interrupt_ack),
            _ => Err(VirtioError::BadMmioOffset),
        }
    }
    pub fn raise_interrupt(&mut self, bits: u32) {
        self.interrupt_status |= bits
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioTransportState {
    status: u8,
    device_features: VirtioFeatures,
    driver_features: VirtioFeatures,
    queue_count: u16,
    notified_queue: u16,
}
impl VirtioTransportState {
    pub const fn new(features: VirtioFeatures) -> Self {
        Self {
            status: 0,
            device_features: features,
            driver_features: VirtioFeatures(0),
            queue_count: 0,
            notified_queue: u16::MAX,
        }
    }
    pub fn acknowledge(&mut self) -> Result<(), VirtioError> {
        if self.status != 0 {
            return Err(VirtioError::InvalidStatus);
        }
        self.status = VirtioStatus::Acknowledge as u8;
        Ok(())
    }
    pub fn set_driver(&mut self) -> Result<(), VirtioError> {
        if !VirtioStatus::has(VirtioStatus::Acknowledge, self.status) {
            return Err(VirtioError::InvalidStatus);
        }
        self.status |= VirtioStatus::Driver as u8;
        Ok(())
    }
    pub fn negotiate(&mut self, driver: VirtioFeatures) -> Result<VirtioFeatures, VirtioError> {
        if !VirtioStatus::has(VirtioStatus::Driver, self.status) {
            return Err(VirtioError::InvalidStatus);
        }
        let n = self.device_features.intersection(driver);
        if !n.contains(VirtioFeatures::VERSION_1) {
            self.status |= VirtioStatus::Failed as u8;
            return Err(VirtioError::MissingVersion);
        }
        self.driver_features = n;
        self.status |= VirtioStatus::FeaturesOk as u8;
        Ok(n)
    }
    pub fn configure_queues(&mut self, count: u16) -> Result<(), VirtioError> {
        if count == 0 || !VirtioStatus::has(VirtioStatus::FeaturesOk, self.status) {
            return Err(VirtioError::QueueNotConfigured);
        }
        self.queue_count = count;
        Ok(())
    }
    pub fn driver_ok(&mut self) -> Result<(), VirtioError> {
        if self.queue_count == 0 || !VirtioStatus::has(VirtioStatus::FeaturesOk, self.status) {
            return Err(VirtioError::QueueNotConfigured);
        }
        self.status |= VirtioStatus::DriverOk as u8;
        Ok(())
    }
    pub fn notify_queue(
        &mut self,
        index: u16,
        mmio: &mut VirtioMmioRegisters,
    ) -> Result<(), VirtioError> {
        if !VirtioStatus::has(VirtioStatus::DriverOk, self.status) {
            return Err(VirtioError::InvalidStatus);
        }
        if index >= self.queue_count {
            return Err(VirtioError::InvalidQueueIndex);
        }
        mmio.write(MMIO_QUEUE_NOTIFY, index as u32)?;
        self.notified_queue = index;
        Ok(())
    }
    pub const fn status(&self) -> u8 {
        self.status
    }
}
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioDescriptor {
    pub addr: u64,
    pub len: u32,
    pub flags: u16,
    pub next: u16,
}
impl VirtioDescriptor {
    pub const fn validate(&self, queue_size: u16) -> Result<(), VirtioError> {
        if self.len == 0 {
            return Err(VirtioError::DescriptorLengthZero);
        }
        // Fail closed on reserved flag bits, and on DESC_INDIRECT: indirect
        // descriptor tables are not implemented anywhere in this driver and
        // RING_INDIRECT_DESC is never negotiated, so accepting the flag
        // would let a device reinterpret this buffer as a descriptor table
        // the driver never validated.
        if self.flags & !(DESC_NEXT | DESC_WRITE) != 0 {
            return Err(VirtioError::InvalidDescriptorFlags);
        }
        if self.next >= queue_size {
            return Err(VirtioError::DescriptorIndexOutOfBounds);
        }
        Ok(())
    }
    pub const fn validate_dma(&self, address_bits: u8, max_len: u32) -> Result<(), VirtioError> {
        if address_bits < 32 || address_bits > 64 {
            return Err(VirtioError::DmaAddressOutOfRange);
        }
        if self.len == 0 || self.len > max_len {
            return Err(VirtioError::DmaLengthOutOfRange);
        }
        let limit = if address_bits == 64 {
            u64::MAX
        } else {
            1u64 << address_bits
        };
        match self.addr.checked_add(self.len as u64) {
            Some(end) if end <= limit => Ok(()),
            _ => Err(VirtioError::DmaAddressOutOfRange),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioQueueConfig {
    pub size: u16,
    pub alignment: u16,
}
impl VirtioQueueConfig {
    pub const fn validate(self, max: u16) -> Result<(), VirtioError> {
        if self.size == 0 {
            return Err(VirtioError::QueueCountZero);
        }
        if self.size > max {
            return Err(VirtioError::QueueTooLarge);
        }
        if self.alignment == 0 || !self.alignment.is_power_of_two() {
            return Err(VirtioError::InvalidQueueAlignment);
        }
        Ok(())
    }
}
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioUsedElem {
    pub id: u16,
    pub len: u32,
}
pub struct VirtioSplitQueue<const N: usize> {
    descriptors: [Option<VirtioDescriptor>; N],
    available: [u16; N],
    used: [VirtioUsedElem; N],
    avail_idx: u16,
    used_idx: u16,
    device_avail_idx: u16,
    device_used_idx: u16,
}
impl<const N: usize> VirtioSplitQueue<N> {
    pub const fn new() -> Self {
        Self {
            descriptors: [None; N],
            available: [0; N],
            used: [VirtioUsedElem { id: 0, len: 0 }; N],
            avail_idx: 0,
            used_idx: 0,
            device_avail_idx: 0,
            device_used_idx: 0,
        }
    }
    pub fn enqueue_checked(
        &mut self,
        index: u16,
        descriptor: VirtioDescriptor,
        address_bits: u8,
        max_len: u32,
    ) -> Result<(), VirtioError> {
        descriptor.validate_dma(address_bits, max_len)?;
        self.enqueue(index, descriptor)
    }
    pub fn enqueue(&mut self, index: u16, descriptor: VirtioDescriptor) -> Result<(), VirtioError> {
        if N == 0 || index >= N as u16 {
            return Err(VirtioError::InvalidQueueIndex);
        }
        if self.avail_idx.wrapping_sub(self.used_idx) >= N as u16 {
            return Err(VirtioError::QueueFull);
        }
        descriptor.validate(N as u16)?;
        self.descriptors[index as usize] = Some(descriptor);
        self.available[(self.avail_idx as usize) % N] = index;
        self.avail_idx = self.avail_idx.wrapping_add(1);
        Ok(())
    }
    pub fn pop_available(&mut self) -> Result<Option<(u16, VirtioDescriptor)>, VirtioError> {
        if self.avail_idx == self.device_avail_idx {
            return Ok(None);
        }
        let index = self.available[(self.device_avail_idx as usize) % N];
        let d = self.descriptors[index as usize].ok_or(VirtioError::InvalidQueueIndex)?;
        self.device_avail_idx = self.device_avail_idx.wrapping_add(1);
        Ok(Some((index, d)))
    }
    pub fn complete(
        &mut self,
        index: u16,
        len: u32,
        mmio: &mut VirtioMmioRegisters,
    ) -> Result<(), VirtioError> {
        if self.used_idx.wrapping_sub(self.device_used_idx) >= N as u16 {
            return Err(VirtioError::CompletionQueueFull);
        }
        if index >= N as u16 {
            return Err(VirtioError::InvalidQueueIndex);
        }
        self.used[(self.used_idx as usize) % N] = VirtioUsedElem { id: index, len };
        self.used_idx = self.used_idx.wrapping_add(1);
        mmio.raise_interrupt(IRQ_USED_RING);
        Ok(())
    }
    pub fn pop_completion(&mut self) -> Result<Option<VirtioUsedElem>, VirtioError> {
        if self.used_idx == self.device_used_idx {
            return Ok(None);
        }
        let e = self.used[(self.device_used_idx as usize) % N];
        self.device_used_idx = self.device_used_idx.wrapping_add(1);
        Ok(Some(e))
    }
    pub fn submit_and_notify_checked(
        &mut self,
        index: u16,
        descriptor: VirtioDescriptor,
        address_bits: u8,
        max_len: u32,
        transport: &mut VirtioTransportState,
        mmio: &mut VirtioMmioRegisters,
    ) -> Result<(), VirtioError> {
        self.enqueue_checked(index, descriptor, address_bits, max_len)?;
        transport.notify_queue(index, mmio)
    }
    pub fn service_interrupt(
        &mut self,
        mmio: &mut VirtioMmioRegisters,
    ) -> Result<Option<VirtioUsedElem>, VirtioError> {
        if mmio.read(MMIO_INTERRUPT_STATUS)? & IRQ_USED_RING == 0 {
            return Err(VirtioError::InterruptNotPending);
        }
        let completion = self.pop_completion()?;
        mmio.write(MMIO_INTERRUPT_ACK, IRQ_USED_RING)?;
        Ok(completion)
    }
}

impl<const N: usize> Default for VirtioSplitQueue<N> {
    fn default() -> Self {
        Self::new()
    }
}

pub type VirtioDevice = VirtioMmioRegisters;
pub fn validate_chain<const N: usize>(queue: &VirtioSplitQueue<N>) -> Result<(), VirtioError> {
    // Validate every descriptor, then actually walk each NEXT chain: a
    // cycle would make the device loop over the same buffers forever, and
    // a NEXT pointing at an empty slot is a dangling chain the device
    // would follow into a descriptor the driver never submitted.
    let mut head = 0usize;
    while head < N {
        if queue.descriptors[head].is_some() {
            let mut visited = [false; N];
            let mut index = head;
            loop {
                if visited[index] {
                    return Err(VirtioError::DescriptorCycle);
                }
                visited[index] = true;
                let descriptor =
                    queue.descriptors[index].ok_or(VirtioError::DescriptorIndexOutOfBounds)?;
                descriptor.validate(N as u16)?;
                if descriptor.flags & DESC_NEXT == 0 {
                    break;
                }
                index = descriptor.next as usize;
                if index >= N {
                    return Err(VirtioError::DescriptorIndexOutOfBounds);
                }
            }
        }
        head += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packed_feature_uses_correct_bit() {
        assert_eq!(VirtioFeatures::RING_PACKED.0, 1u64 << 34);
        assert!(!VirtioFeatures(34).contains(VirtioFeatures::RING_PACKED))
    }
    #[test]
    fn dma_range_is_checked() {
        let d = VirtioDescriptor {
            addr: 0xffff_fff0,
            len: 32,
            flags: 0,
            next: 0,
        };
        assert_eq!(
            d.validate_dma(32, 64),
            Err(VirtioError::DmaAddressOutOfRange)
        );
        assert!(
            VirtioDescriptor {
                addr: 0x1000,
                len: 64,
                flags: 0,
                next: 0
            }
            .validate_dma(32, 128)
            .is_ok()
        )
    }
    fn descriptor(flags: u16, next: u16) -> VirtioDescriptor {
        VirtioDescriptor {
            addr: 0x1000,
            len: 64,
            flags,
            next,
        }
    }

    #[test]
    fn descriptor_validate_rejects_unknown_and_indirect_flags() {
        assert!(descriptor(0, 0).validate(2).is_ok());
        assert!(descriptor(DESC_WRITE, 0).validate(2).is_ok());
        assert!(descriptor(DESC_NEXT, 1).validate(2).is_ok());
        // Reserved/unknown flag bits must fail closed.
        assert_eq!(
            descriptor(0x8000, 0).validate(2),
            Err(VirtioError::InvalidDescriptorFlags)
        );
        assert_eq!(
            descriptor(DESC_WRITE | 0x0008, 0).validate(2),
            Err(VirtioError::InvalidDescriptorFlags)
        );
        // Indirect descriptor tables are not implemented and the feature is
        // never negotiated, so the flag must not be accepted silently.
        assert_eq!(
            descriptor(DESC_INDIRECT, 0).validate(2),
            Err(VirtioError::InvalidDescriptorFlags)
        );
    }

    #[test]
    fn validate_chain_detects_cycles_and_dangling_next() {
        // Well-formed chain 0 -> 1.
        let mut q: VirtioSplitQueue<2> = VirtioSplitQueue::new();
        q.enqueue(0, descriptor(DESC_NEXT, 1)).unwrap();
        q.enqueue(1, descriptor(0, 0)).unwrap();
        assert_eq!(validate_chain(&q), Ok(()));

        // Self-loop.
        let mut q: VirtioSplitQueue<1> = VirtioSplitQueue::new();
        q.enqueue(0, descriptor(DESC_NEXT, 0)).unwrap();
        assert_eq!(validate_chain(&q), Err(VirtioError::DescriptorCycle));

        // Two-descriptor cycle 0 -> 1 -> 0.
        let mut q: VirtioSplitQueue<2> = VirtioSplitQueue::new();
        q.enqueue(0, descriptor(DESC_NEXT, 1)).unwrap();
        q.enqueue(1, descriptor(DESC_NEXT, 0)).unwrap();
        assert_eq!(validate_chain(&q), Err(VirtioError::DescriptorCycle));

        // NEXT pointing at a slot holding no descriptor.
        let mut q: VirtioSplitQueue<2> = VirtioSplitQueue::new();
        q.enqueue(0, descriptor(DESC_NEXT, 1)).unwrap();
        assert_eq!(
            validate_chain(&q),
            Err(VirtioError::DescriptorIndexOutOfBounds)
        );
    }

    #[test]
    fn checked_submit_reaches_notify() {
        let mut t = VirtioTransportState::new(VirtioFeatures::VERSION_1);
        let mut r = VirtioMmioRegisters::new(2, 1, VirtioFeatures::VERSION_1);
        t.acknowledge().unwrap();
        t.set_driver().unwrap();
        t.negotiate(VirtioFeatures::VERSION_1).unwrap();
        t.configure_queues(1).unwrap();
        t.driver_ok().unwrap();
        let mut q: VirtioSplitQueue<1> = VirtioSplitQueue::new();
        q.submit_and_notify_checked(
            0,
            VirtioDescriptor {
                addr: 0x1000,
                len: 64,
                flags: 0,
                next: 0,
            },
            32,
            128,
            &mut t,
            &mut r,
        )
        .unwrap();
        assert_eq!(r.read(MMIO_QUEUE_NOTIFY), Ok(0))
    }
}
