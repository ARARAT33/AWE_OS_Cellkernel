#![no_std]

//! Real virtio-blk device path (modern virtio 1.x PCI transport).
//!
//! Unlike the planning layers in `virtio_pci`/`pci_virtio_probe`
//! (capability parsing, BAR/MSI-X plans over fake backends), this
//! module touches real hardware: it scans PCI bus 0 through the
//! 0xCF8/0xCFC config mechanism, resolves the common/notify/device
//! config regions from the device's own vendor capabilities,
//! identity-maps their BAR windows into the bootstrap tables
//! (supervisor-only, cache-disabled, NX — see
//! `memory::x86_64::map_bootstrap_mmio`), negotiates
//! `VIRTIO_F_VERSION_1`, programs split virtqueue 0 over a static
//! DMA page (identity-mapped kernel memory, so VA == PA), issues a
//! real `VIRTIO_BLK_T_IN` read of sector 0, polls the used ring
//! (no IRQ/MSI-X path yet), and reports the bytes the device
//! actually returned on serial. On top of that read path sits
//! the minimal block layer (`super::block_layer`): every request
//! below is admitted through its bounded FIFO queue with
//! capacity bounds checking, then the driver proves the write
//! path end to end — read the last sector (scratch), write a
//! known pattern there (`VIRTIO_BLK_T_OUT`), flush
//! (`VIRTIO_BLK_T_FLUSH`) when the device offered
//! `VIRTIO_BLK_F_FLUSH`, read back and verify byte-for-byte,
//! then restore the original sector contents, flush again, and
//! verify the restore, so the exercise is net non-destructive.
//!
//! Fail-closed: every stage that cannot be proven from device
//! readback aborts with the FAILED status bit set and a serial
//! `FAILED stage=...` line; success is printed only after the used
//! ring, the request status byte, and the transferred length all
//! check out. Absence of a virtio-blk device is not an error: it
//! prints one `skipped` line and boot continues, so diskless boots
//! (BIOS/ISO/UEFI smoke paths) are unaffected.
//!
//! Limits, honestly: bus 0 function 0 only, one queue, one
//! outstanding request at a time (the block-layer queue admits
//! more than the driver drains), polling completion, bootstrap
//! CR3 only (the MMIO mapping is not inherited by per-process
//! roots), one sector per request, boot-time exercise plus a published
//! runtime SectorDevice handle: scan_boot_gpt() takes the device,
//! wraps it in the 512→4096 storage adapter, runs the storage
//! layer's GPT scan against real device sectors and publishes an
//! exclusive storaged handle only for exactly one partition with the
//! AWEOS data type GUID. ESP-only, unknown-only, unpartitioned and
//! ambiguous disks are refused; there is no whole-disk fallback.
//! The supervised service is stored separately for a future trusted
//! dispatch loop; no untrusted IPC is exposed yet. A crash between
//! the pattern write and the restore would leave the last sector
//! holding the pattern.

#[cfg(any(
    all(
        feature = "qemu-storage-format-test",
        feature = "qemu-storage-remount-test"
    ),
    all(
        feature = "qemu-storage-format-test",
        feature = "qemu-storage-crash-write-test"
    ),
    all(
        feature = "qemu-storage-format-test",
        feature = "qemu-storage-crash-recovery-test"
    ),
    all(
        feature = "qemu-storage-format-test",
        feature = "qemu-storage-crash-dataflush-test"
    ),
    all(
        feature = "qemu-storage-format-test",
        feature = "qemu-storage-crash-clearflush-test"
    ),
    all(
        feature = "qemu-storage-format-test",
        feature = "qemu-storage-crash-clearflush-recovery-test"
    ),
    all(
        feature = "qemu-storage-remount-test",
        feature = "qemu-storage-crash-write-test"
    ),
    all(
        feature = "qemu-storage-remount-test",
        feature = "qemu-storage-crash-recovery-test"
    ),
    all(
        feature = "qemu-storage-remount-test",
        feature = "qemu-storage-crash-dataflush-test"
    ),
    all(
        feature = "qemu-storage-remount-test",
        feature = "qemu-storage-crash-clearflush-test"
    ),
    all(
        feature = "qemu-storage-remount-test",
        feature = "qemu-storage-crash-clearflush-recovery-test"
    ),
    all(
        feature = "qemu-storage-crash-write-test",
        feature = "qemu-storage-crash-recovery-test"
    ),
    all(
        feature = "qemu-storage-crash-write-test",
        feature = "qemu-storage-crash-dataflush-test"
    ),
    all(
        feature = "qemu-storage-crash-write-test",
        feature = "qemu-storage-crash-clearflush-test"
    ),
    all(
        feature = "qemu-storage-crash-write-test",
        feature = "qemu-storage-crash-clearflush-recovery-test"
    ),
    all(
        feature = "qemu-storage-crash-recovery-test",
        feature = "qemu-storage-crash-dataflush-test"
    ),
    all(
        feature = "qemu-storage-crash-recovery-test",
        feature = "qemu-storage-crash-clearflush-test"
    ),
    all(
        feature = "qemu-storage-crash-recovery-test",
        feature = "qemu-storage-crash-clearflush-recovery-test"
    ),
    all(
        feature = "qemu-storage-crash-dataflush-test",
        feature = "qemu-storage-crash-clearflush-test"
    ),
    all(
        feature = "qemu-storage-crash-dataflush-test",
        feature = "qemu-storage-crash-clearflush-recovery-test"
    ),
    all(
        feature = "qemu-storage-crash-clearflush-test",
        feature = "qemu-storage-crash-clearflush-recovery-test"
    )
))]
compile_error!("select only one AWEFS QEMU storage test mode");

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
use super::pci::{ConfigSpace, Enumerator, PortConfigSpace};
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
use super::virtio::{DESC_NEXT, DESC_WRITE, VirtioDescriptor};
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
use super::virtio_pci::{VIRTIO_VENDOR_ID, VirtioPciCapabilityPlan};

/// Transitional virtio-blk device id (modern caps still advertised).
pub const VIRTIO_BLK_TRANSITIONAL_ID: u16 = 0x1001;
/// Modern-only virtio-blk device id (0x1040 + virtio device type 2).
pub const VIRTIO_BLK_MODERN_ID: u16 = 0x1042;

/// Descriptors in our static split queue (queue_size is clamped to
/// this; the device-reported size is a power of two).
pub const QUEUE_DESCRIPTORS: u16 = 16;
pub const SECTOR_BYTES: usize = 512;

// virtio_pci_common_cfg field offsets (virtio spec 4.1.4.3).
const COMMON_DEVICE_FEATURE_SELECT: u64 = 0;
const COMMON_DEVICE_FEATURE: u64 = 4;
const COMMON_DRIVER_FEATURE_SELECT: u64 = 8;
const COMMON_DRIVER_FEATURE: u64 = 12;
const COMMON_NUM_QUEUES: u64 = 18;
const COMMON_DEVICE_STATUS: u64 = 20;
const COMMON_QUEUE_SELECT: u64 = 22;
const COMMON_QUEUE_SIZE: u64 = 24;
const COMMON_QUEUE_MSIX_VECTOR: u64 = 26;
const COMMON_QUEUE_ENABLE: u64 = 28;
const COMMON_QUEUE_NOTIFY_OFF: u64 = 30;
const COMMON_QUEUE_DESC: u64 = 32;
const COMMON_QUEUE_DRIVER: u64 = 40;
const COMMON_QUEUE_DEVICE: u64 = 48;

// Device status bits (virtio spec 2.1).
const STATUS_ACKNOWLEDGE: u8 = 1;
const STATUS_DRIVER: u8 = 2;
const STATUS_DRIVER_OK: u8 = 4;
const STATUS_FEATURES_OK: u8 = 8;
const STATUS_FAILED: u8 = 0x80;

/// VIRTIO_F_VERSION_1 is feature bit 32 (high feature word bit 0).
const FEATURE_VERSION_1_HI: u32 = 1;
/// VIRTIO_BLK_T_IN (read).
const BLK_T_IN: u32 = 0;
/// VIRTIO_BLK_T_OUT (write).
const BLK_T_OUT: u32 = 1;
/// VIRTIO_BLK_T_FLUSH.
const BLK_T_FLUSH: u32 = 4;
/// VIRTIO_BLK_F_RO is feature bit 5 (low feature word).
const FEATURE_RO_LO: u32 = 1 << 5;
/// VIRTIO_BLK_F_FLUSH is feature bit 9 (low feature word).
const FEATURE_FLUSH_LO: u32 = 1 << 9;
/// Bounded polling: generous for TCG, finite so a wedged device
/// fails closed instead of hanging boot forever.
const POLL_LIMIT: u32 = 20_000_000;

/// Resolve the base address of memory BAR `index` from the raw BAR
/// registers. Returns `None` for an I/O BAR, a reserved type, an
/// unassigned (zero) BAR, or a 64-bit BAR whose upper half is the
/// last register. Pure: host-tested.
pub const fn memory_bar_base(bars: &[u32; 6], index: u8) -> Option<u64> {
    if index >= 6 {
        return None;
    }
    let bar = bars[index as usize];
    if bar & 0x1 != 0 {
        return None; // I/O BAR: virtio config regions are MMIO.
    }
    let base_low = (bar & !0xf) as u64;
    match (bar >> 1) & 0x3 {
        0 => {
            if base_low == 0 {
                None
            } else {
                Some(base_low)
            }
        }
        2 => {
            if index >= 5 {
                return None;
            }
            let base = base_low | ((bars[index as usize + 1] as u64) << 32);
            if base == 0 { None } else { Some(base) }
        }
        _ => None,
    }
}

/// Queue size to program: the device-reported size clamped to our
/// static ring, never below the 3 descriptors one blk request
/// needs. `None` if the device reports no usable queue.
pub const fn choose_queue_size(device_size: u16) -> Option<u16> {
    if device_size < 3 || !device_size.is_power_of_two() {
        return None;
    }
    Some(if device_size > QUEUE_DESCRIPTORS {
        QUEUE_DESCRIPTORS
    } else {
        device_size
    })
}

/// Low driver-feature word to negotiate: `VIRTIO_BLK_F_FLUSH`
/// when the device offers it, nothing else. In particular the
/// read-only bit is a device statement, never driver-selected.
/// Pure: host-tested.
pub const fn driver_features_lo(device_features_lo: u32) -> u32 {
    device_features_lo & FEATURE_FLUSH_LO
}

/// `used_len` a correct completion must report: the device
/// writes the data sector plus the status byte on a read, and
/// only the status byte on a write or flush. Pure: host-tested.
pub const fn expected_used_len(op: super::block_layer::BlockOp) -> u32 {
    match op {
        super::block_layer::BlockOp::Read => SECTOR_BYTES as u32 + 1,
        super::block_layer::BlockOp::Write | super::block_layer::BlockOp::Flush => 1,
    }
}

/// Encode the 16-byte virtio_blk_outhdr for request type `ty`
/// at `sector` (sector ignored by the device for flush).
pub const fn blk_header(ty: u32, sector: u64) -> [u8; 16] {
    let mut header = [0u8; 16];
    let ty = ty.to_le_bytes();
    let sec = sector.to_le_bytes();
    let mut i = 0;
    while i < 4 {
        header[i] = ty[i];
        i += 1;
    }
    // header[4..8] = ioprio = 0
    let mut i = 0;
    while i < 8 {
        header[8 + i] = sec[i];
        i += 1;
    }
    header
}

/// Encode the 16-byte virtio_blk_outhdr for a read of `sector`.
pub const fn blk_read_header(sector: u64) -> [u8; 16] {
    blk_header(BLK_T_IN, sector)
}

/// Byte-sum checksum reported on serial so the smoke script can
/// pin the exact sector content the device returned.
pub fn sector_checksum(data: &[u8]) -> u64 {
    data.iter().map(|&b| b as u64).sum()
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
mod hw {
    use super::*;
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::drivers::block_layer::{BlockLayer, BlockOp, write_test_pattern};
    use crate::memory::x86_64::{MmioMapError, map_bootstrap_mmio};
    use crate::storage::sector_block::SectorBlockAdapter;
    use crate::storage::sector_device::{SECTOR_SIZE, SectorDevice, validate_sector_range};
    #[cfg(any(
        feature = "qemu-storage-format-test",
        feature = "qemu-storage-remount-test",
        feature = "qemu-storage-crash-write-test",
        feature = "qemu-storage-crash-recovery-test",
        feature = "qemu-storage-crash-dataflush-test",
        feature = "qemu-storage-crash-clearflush-test",
        feature = "qemu-storage-crash-clearflush-recovery-test"
    ))]
    use crate::storage::{AwefsError, AwefsVolume, BLOCK_SIZE, BlockDevice, ServiceBlockDevice};
    use crate::storage::{GptScanSummary, StorageError, scan_gpt};
    use awe_storaged::device::{
        DeviceCapabilities, DeviceError, ExclusivePartitionDevice, OwnerToken, PartitionBounds,
        SectorIo,
    };
    use awe_storaged::{ServiceError, SupervisedStorageService};
    use core::sync::atomic::{Ordering, fence};

    /// Static DMA page: descriptor table, avail ring, used ring,
    /// request header, sector buffer, status byte. Identity-mapped
    /// kernel BSS below 1 GiB, so every VA here is its PA — the
    /// addresses programmed into the device. One page, page-aligned
    /// so the descriptor table meets its 16-byte alignment with
    /// room to spare.
    #[repr(C, align(4096))]
    struct DmaPage {
        desc: [VirtioDescriptor; QUEUE_DESCRIPTORS as usize],
        avail_flags: u16,
        avail_idx: u16,
        avail_ring: [u16; QUEUE_DESCRIPTORS as usize],
        avail_used_event: u16,
        // 66, not 64: the used ring must be 4-byte aligned
        // (virtio spec); at offset 358 QEMU writes the used
        // element 2 bytes before where this struct reads it
        // (observed used_id=0x02010000, 2026-12-17).
        _pad0: [u8; 66],
        used_flags: u16,
        used_idx: u16,
        used_ring: [(u32, u32); QUEUE_DESCRIPTORS as usize],
        used_avail_event: u16,
        _pad1: [u8; 64],
        header: [u8; 16],
        data: [u8; SECTOR_BYTES],
        status: u8,
    }

    // Split-ring alignment contract (virtio spec 2.6): desc 16,
    // avail 2, used 4. Compile-time, so a layout edit cannot
    // silently reintroduce a misaligned ring.
    const _: () = assert!(core::mem::offset_of!(DmaPage, desc) % 16 == 0);
    const _: () = assert!(core::mem::offset_of!(DmaPage, avail_flags) % 2 == 0);
    const _: () = assert!(core::mem::offset_of!(DmaPage, used_flags) % 4 == 0);

    static mut DMA: DmaPage = DmaPage {
        desc: [VirtioDescriptor {
            addr: 0,
            len: 0,
            flags: 0,
            next: 0,
        }; QUEUE_DESCRIPTORS as usize],
        avail_flags: 0,
        avail_idx: 0,
        avail_ring: [0; QUEUE_DESCRIPTORS as usize],
        avail_used_event: 0,
        _pad0: [0; 66],
        used_flags: 0,
        used_idx: 0,
        used_ring: [(0, 0); QUEUE_DESCRIPTORS as usize],
        used_avail_event: 0,
        _pad1: [0; 64],
        header: [0; 16],
        data: [0; SECTOR_BYTES],
        status: 0xff,
    };

    fn write_hex(value: u64) {
        serial_write_str("0x");
        let mut shift = 60i32;
        let mut started = false;
        while shift >= 0 {
            let digit = ((value >> shift) & 0xf) as u8;
            if digit != 0 || started || shift == 0 {
                started = true;
                let c = if digit < 10 {
                    b'0' + digit
                } else {
                    b'a' + digit - 10
                };
                crate::arch::x86_64::serial_write_byte(c);
            }
            shift -= 4;
        }
    }

    unsafe fn mmio_read8(addr: u64) -> u8 {
        unsafe { core::ptr::read_volatile(addr as *const u8) }
    }
    unsafe fn mmio_read16(addr: u64) -> u16 {
        unsafe { core::ptr::read_volatile(addr as *const u16) }
    }
    unsafe fn mmio_read32(addr: u64) -> u32 {
        unsafe { core::ptr::read_volatile(addr as *const u32) }
    }
    unsafe fn mmio_write8(addr: u64, value: u8) {
        unsafe { core::ptr::write_volatile(addr as *mut u8, value) }
    }
    unsafe fn mmio_write16(addr: u64, value: u16) {
        unsafe { core::ptr::write_volatile(addr as *mut u16, value) }
    }
    unsafe fn mmio_write32(addr: u64, value: u32) {
        unsafe { core::ptr::write_volatile(addr as *mut u32, value) }
    }
    unsafe fn mmio_write64(addr: u64, value: u64) {
        // Two 32-bit writes: the common-cfg queue address fields are
        // defined as pairs of 32-bit registers on the PCI transport.
        unsafe {
            mmio_write32(addr, value as u32);
            mmio_write32(addr + 4, (value >> 32) as u32);
        }
    }

    fn fail(common: u64, stage: &str) {
        if common != 0 {
            unsafe { mmio_write8(common + COMMON_DEVICE_STATUS, STATUS_FAILED) };
        }
        serial_write_str("AWEOS: [virtio-blk] FAILED stage=");
        serial_write_str(stage);
        serial_write_str(" (fail-closed, boot continues)\r\n");
    }

    /// Copy the DMA data sector out byte-wise volatile: DMA-written
    /// memory must not be read through a plain reference.
    #[inline(never)]
    unsafe fn copy_out_data(dma: *mut DmaPage) -> [u8; SECTOR_BYTES] {
        let mut data = [0u8; SECTOR_BYTES];
        for (index, byte) in data.iter_mut().enumerate() {
            *byte = unsafe {
                core::ptr::read_volatile((core::ptr::addr_of!((*dma).data) as *const u8).add(index))
            };
        }
        data
    }

    #[inline(never)]
    unsafe fn copy_in_data(dma: *mut DmaPage, data: &[u8; SECTOR_BYTES]) {
        for (index, &byte) in data.iter().enumerate() {
            unsafe {
                core::ptr::write_volatile(
                    (core::ptr::addr_of_mut!((*dma).data) as *mut u8).add(index),
                    byte,
                );
            }
        }
    }

    /// Admit one request through the block layer, run it on queue 0
    /// (header -> [data] -> status byte; data device-writable only
    /// on read, absent on flush), poll for its used-ring completion,
    /// and verify used_id/used_len/status_byte exactly. Returns the
    /// verified `used_len`, or the fail-closed stage name.
    ///
    /// # Safety
    /// `dma` must point to an exclusively owned, page-aligned DMA page that
    /// remains valid until the used-ring completion is observed. `notify_addr`
    /// must be the writable queue-0 notification register for the negotiated
    /// device, mapped with device memory attributes. The device must be in
    /// `DRIVER_OK`, the queue size must match the negotiated queue, and no
    /// other context may mutate the queue or `avail_idx` during this call.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    unsafe fn run_request(
        layer: &mut BlockLayer,
        dma: *mut DmaPage,
        notify_addr: u64,
        queue_size: u16,
        avail_idx: &mut u16,
        op: BlockOp,
        sector: u64,
    ) -> Result<u32, &'static str> {
        let len_sectors = if op == BlockOp::Flush { 0 } else { 1 };
        if layer.submit(op, sector, len_sectors).is_err() {
            return Err("block-submit");
        }
        let Some(request) = layer.dequeue() else {
            layer.complete(false);
            return Err("block-dequeue");
        };
        if request.op != op || (op != BlockOp::Flush && request.sector != sector) {
            layer.complete(false);
            return Err("block-dequeue-mismatch");
        }
        let ty = match op {
            BlockOp::Read => BLK_T_IN,
            BlockOp::Write => BLK_T_OUT,
            BlockOp::Flush => BLK_T_FLUSH,
        };
        unsafe {
            (*dma).header = blk_header(ty, sector);
            (*dma).status = 0xff;
            (*dma).desc[0] = VirtioDescriptor {
                addr: core::ptr::addr_of!((*dma).header) as u64,
                len: 16,
                flags: DESC_NEXT,
                next: 1,
            };
            if op == BlockOp::Flush {
                (*dma).desc[1] = VirtioDescriptor {
                    addr: core::ptr::addr_of!((*dma).status) as u64,
                    len: 1,
                    flags: DESC_WRITE,
                    next: 0,
                };
            } else {
                (*dma).desc[1] = VirtioDescriptor {
                    addr: core::ptr::addr_of!((*dma).data) as u64,
                    len: SECTOR_BYTES as u32,
                    flags: DESC_NEXT | if op == BlockOp::Read { DESC_WRITE } else { 0 },
                    next: 2,
                };
                (*dma).desc[2] = VirtioDescriptor {
                    addr: core::ptr::addr_of!((*dma).status) as u64,
                    len: 1,
                    flags: DESC_WRITE,
                    next: 0,
                };
            }
            fence(Ordering::SeqCst);
            (*dma).avail_ring[(*avail_idx % queue_size) as usize] = 0;
            fence(Ordering::SeqCst);
            let expected_used = avail_idx.wrapping_add(1);
            core::ptr::write_volatile(core::ptr::addr_of_mut!((*dma).avail_idx), expected_used);
            *avail_idx = expected_used;
            fence(Ordering::SeqCst);
            mmio_write16(notify_addr, 0);

            let mut spins = 0u32;
            loop {
                let used_idx = core::ptr::read_volatile(core::ptr::addr_of!((*dma).used_idx));
                if used_idx == expected_used {
                    break;
                }
                spins += 1;
                if spins > POLL_LIMIT {
                    layer.complete(false);
                    return Err("completion-timeout");
                }
                core::hint::spin_loop();
            }
            fence(Ordering::SeqCst);
            let slot = (expected_used.wrapping_sub(1) % queue_size) as usize;
            let used_id = core::ptr::read_volatile(core::ptr::addr_of!((*dma).used_ring[slot].0));
            let used_len = core::ptr::read_volatile(core::ptr::addr_of!((*dma).used_ring[slot].1));
            let status_byte = core::ptr::read_volatile(core::ptr::addr_of!((*dma).status));
            if used_id != 0 || used_len != expected_used_len(op) || status_byte != 0 {
                serial_write_str("AWEOS: [virtio-blk] bad completion op=");
                serial_write_str(op.name());
                serial_write_str(" used_id=");
                serial_write_u64(used_id as u64);
                serial_write_str(" used_len=");
                serial_write_u64(used_len as u64);
                serial_write_str(" status_byte=");
                serial_write_u64(status_byte as u64);
                serial_write_str("\r\n");
                layer.complete(false);
                return Err("completion-verify");
            }
            layer.complete(true);
            Ok(used_len)
        }
    }

    /// Block-layer exercise after DRIVER_OK: sector-0 read, then
    /// (unless read-only) pattern write + flush + read-back +
    /// restore on the last sector. Out-of-line so the probe's
    /// capability-parse code and this sequence do not inflate one
    /// giant function (BIOS staging window is size-tight).
    /// Returns the fail-closed stage name on error.
    ///
    /// # Safety
    /// The caller must have negotiated queue 0, transitioned the device to
    /// `DRIVER_OK`, and provide an exclusively owned, page-aligned DMA page
    /// plus the device-mapped queue-0 notification register for the entire
    /// request sequence. No other context may access the queue or DMA page.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn exercise_block_layer(runtime: &mut VirtioBlockRuntime) -> Result<(), &'static str> {
        let capacity = runtime.capacity_sectors();
        let read_only = runtime.read_only();
        serial_write_str("AWEOS: [block] layer capacity_sectors=");
        serial_write_u64(capacity);
        serial_write_str(" queue_depth=");
        serial_write_u64(crate::drivers::block_layer::BLOCK_QUEUE_DEPTH as u64);
        serial_write_str(" read_only=");
        serial_write_u64(read_only as u64);
        serial_write_str(" flush_supported=");
        serial_write_u64(runtime.flush_supported() as u64);
        serial_write_str("\r\n");
        // Fail-closed evidence: a read at sector == capacity must
        // be refused by the layer, device untouched.
        match runtime.layer.submit(BlockOp::Read, capacity, 1) {
            Err(error) => {
                serial_write_str("AWEOS: [block] refused op=read sector=");
                serial_write_u64(capacity);
                serial_write_str(" len=1 reason=");
                serial_write_str(error.name());
                serial_write_str(" (fail-closed, device untouched)\r\n");
            }
            Ok(_) => return Err("block-bounds-not-refused"),
        }

        // Sector 0 read (the original bring-up proof).
        let used_len = match unsafe {
            // SAFETY: this function is called only after DRIVER_OK; the probe
            // owns the static DMA page and queue 0 exclusively until completion.
            runtime.request(BlockOp::Read, 0)
        } {
            Ok(used_len) => used_len,
            Err(stage) => return Err(stage),
        };
        let data = unsafe { copy_out_data(runtime.dma) };
        serial_write_str("AWEOS: [virtio-blk] read sector=0 used_id=0 used_len=");
        serial_write_u64(used_len as u64);
        serial_write_str(" status_byte=0 checksum=");
        serial_write_u64(sector_checksum(&data));
        serial_write_str("\r\nAWEOS: [virtio-blk] sector0[0..32]=\"");
        for &byte in data[..32].iter() {
            crate::arch::x86_64::serial_write_byte(if (0x20..0x7f).contains(&byte) {
                byte
            } else {
                b'.'
            });
        }
        serial_write_str("\"\r\n");
        serial_write_str("AWEOS: [virtio-blk] PASS real device read verified\r\n");

        if read_only {
            serial_write_str(
                "AWEOS: [virtio-blk] write skipped: device is read-only (honest, no write claimed)\r\n",
            );
            return Ok(());
        }
        if capacity < 2 {
            return Err("capacity-too-small-for-scratch");
        }
        // Write proof on the last sector, restoring the original
        // contents afterwards so the exercise is net
        // non-destructive.
        let scratch = capacity - 1;
        if let Err(stage) = unsafe { runtime.request(BlockOp::Read, scratch) } {
            return Err(stage);
        }
        let original = unsafe { copy_out_data(runtime.dma) };
        serial_write_str("AWEOS: [virtio-blk] scratch sector=");
        serial_write_u64(scratch);
        serial_write_str(" original_checksum=");
        serial_write_u64(sector_checksum(&original));
        serial_write_str("\r\n");

        let pattern = write_test_pattern();
        unsafe { copy_in_data(runtime.dma, &pattern) };
        let used_len = match unsafe { runtime.request(BlockOp::Write, scratch) } {
            Ok(used_len) => used_len,
            Err(stage) => return Err(stage),
        };
        serial_write_str("AWEOS: [virtio-blk] write sector=");
        serial_write_u64(scratch);
        serial_write_str(" used_len=");
        serial_write_u64(used_len as u64);
        serial_write_str(" status_byte=0 checksum=");
        serial_write_u64(sector_checksum(&pattern));
        serial_write_str("\r\n");

        // Flush after write when negotiated; honest skip otherwise.
        if runtime.flush_supported() {
            if let Err(stage) = unsafe { runtime.request(BlockOp::Flush, 0) } {
                return Err(stage);
            }
            serial_write_str("AWEOS: [virtio-blk] flush status_byte=0\r\n");
        } else {
            serial_write_str(
                "AWEOS: [virtio-blk] flush skipped: device did not offer VIRTIO_BLK_F_FLUSH\r\n",
            );
        }

        // Zero the buffer first so the read-back must refill it.
        unsafe { copy_in_data(runtime.dma, &[0u8; SECTOR_BYTES]) };
        if let Err(stage) = unsafe { runtime.request(BlockOp::Read, scratch) } {
            return Err(stage);
        }
        let readback = unsafe { copy_out_data(runtime.dma) };
        let readback_match = readback == pattern;
        serial_write_str("AWEOS: [virtio-blk] readback sector=");
        serial_write_u64(scratch);
        serial_write_str(" checksum=");
        serial_write_u64(sector_checksum(&readback));
        serial_write_str(" match=");
        serial_write_u64(readback_match as u64);
        serial_write_str("\r\n");

        // Restore the original sector even if read-back mismatched.
        unsafe { copy_in_data(runtime.dma, &original) };
        if let Err(stage) = unsafe { runtime.request(BlockOp::Write, scratch) } {
            return Err(stage);
        }
        if runtime.flush_supported() {
            if let Err(stage) = unsafe { runtime.request(BlockOp::Flush, 0) } {
                return Err(stage);
            }
            serial_write_str("AWEOS: [virtio-blk] flush status_byte=0\r\n");
        }
        unsafe { copy_in_data(runtime.dma, &[0u8; SECTOR_BYTES]) };
        if let Err(stage) = unsafe { runtime.request(BlockOp::Read, scratch) } {
            return Err(stage);
        }
        let restored = unsafe { copy_out_data(runtime.dma) };
        let restore_match = restored == original;
        serial_write_str("AWEOS: [virtio-blk] restore sector=");
        serial_write_u64(scratch);
        serial_write_str(" checksum=");
        serial_write_u64(sector_checksum(&restored));
        serial_write_str(" match=");
        serial_write_u64(restore_match as u64);
        serial_write_str("\r\n");

        serial_write_str("AWEOS: [block] stats submitted=");
        serial_write_u64(runtime.layer.submitted());
        serial_write_str(" completed=");
        serial_write_u64(runtime.layer.completed());
        serial_write_str(" failed=");
        serial_write_u64(runtime.layer.failed());
        serial_write_str(" refused=");
        serial_write_u64(runtime.layer.refused());
        serial_write_str(" queued=");
        serial_write_u64(runtime.layer.queued() as u64);
        serial_write_str("\r\n");
        if !readback_match {
            return Err("readback-verify");
        }
        if !restore_match {
            return Err("restore-verify");
        }
        serial_write_str(
            "AWEOS: [virtio-blk] PASS real device read+write+readback+restore verified\r\n",
        );
        Ok(())
    }

    /// Runtime sector-device handle over the booted virtio-blk
    /// device. Owns the DMA page pointer, the notify address, the
    /// queue size, the avail-ring sequence index and the
    /// block-layer admission state, so requests issued after the
    /// boot probe continue the same queue without resetting the
    /// ring. Storage-facing I/O is one 512-byte sector per
    /// hardware request (the DMA page holds exactly one sector
    /// buffer); multi-sector operations are sequential.
    pub struct VirtioBlockRuntime {
        dma: *mut DmaPage,
        notify_addr: u64,
        queue_size: u16,
        avail_idx: u16,
        layer: BlockLayer,
    }

    impl VirtioBlockRuntime {
        #[allow(clippy::too_many_arguments)]
        pub fn new(
            dma: *mut DmaPage,
            notify_addr: u64,
            queue_size: u16,
            capacity_sectors: u64,
            read_only: bool,
            flush_supported: bool,
        ) -> Result<Self, crate::drivers::block_layer::BlockLayerError> {
            Ok(Self {
                dma,
                notify_addr,
                queue_size,
                avail_idx: 0,
                layer: BlockLayer::new(capacity_sectors, read_only, flush_supported)?,
            })
        }

        pub const fn read_only(&self) -> bool {
            self.layer.read_only()
        }

        pub const fn flush_supported(&self) -> bool {
            self.layer.flush_supported()
        }

        pub const fn capacity_sectors(&self) -> u64 {
            self.layer.capacity_sectors()
        }

        /// Admit one request through the block layer, run it on
        /// queue 0 and verify the completion (shared with the boot
        /// exercise via `run_request`).
        unsafe fn request(&mut self, op: BlockOp, sector: u64) -> Result<u32, &'static str> {
            unsafe {
                run_request(
                    &mut self.layer,
                    self.dma,
                    self.notify_addr,
                    self.queue_size,
                    &mut self.avail_idx,
                    op,
                    sector,
                )
            }
        }
    }

    impl SectorDevice for VirtioBlockRuntime {
        fn capacity_sectors(&self) -> u64 {
            VirtioBlockRuntime::capacity_sectors(self)
        }

        fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), StorageError> {
            validate_sector_range(
                self.capacity_sectors(),
                sector,
                out.len() / SECTOR_SIZE,
                out.len(),
            )?;
            let count = out.len() / SECTOR_SIZE;
            for index in 0..count {
                unsafe { self.request(BlockOp::Read, sector + index as u64) }
                    .map_err(|_| StorageError::Io)?;
                let data = unsafe { copy_out_data(self.dma) };
                out[index * SECTOR_SIZE..(index + 1) * SECTOR_SIZE].copy_from_slice(&data);
            }
            Ok(())
        }

        fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), StorageError> {
            validate_sector_range(
                self.capacity_sectors(),
                sector,
                data.len() / SECTOR_SIZE,
                data.len(),
            )?;
            if self.read_only() {
                return Err(StorageError::ReadOnly);
            }
            let count = data.len() / SECTOR_SIZE;
            for index in 0..count {
                let mut chunk = [0u8; SECTOR_SIZE];
                chunk.copy_from_slice(&data[index * SECTOR_SIZE..(index + 1) * SECTOR_SIZE]);
                unsafe { copy_in_data(self.dma, &chunk) };
                unsafe { self.request(BlockOp::Write, sector + index as u64) }
                    .map_err(|_| StorageError::Io)?;
            }
            Ok(())
        }

        fn flush(&mut self) -> Result<(), StorageError> {
            if self.read_only() {
                // A read-only device never received writes from us;
                // there is nothing to flush, so flush is a no-op.
                return Ok(());
            }
            if !self.flush_supported() {
                return Err(StorageError::Unsupported);
            }
            unsafe { self.request(BlockOp::Flush, 0) }.map_err(|_| StorageError::Io)?;
            Ok(())
        }
    }

    /// Map the kernel storage layer's typed sector errors onto
    /// storaged's device contract. InvalidMetadata is not reachable
    /// from device I/O; it maps to a generic I/O error rather than
    /// inventing a device-side metadata category.
    const fn map_storage_error(error: StorageError) -> DeviceError {
        match error {
            StorageError::InvalidBlock => DeviceError::OutOfBounds,
            StorageError::BufferTooSmall => DeviceError::BufferTooSmall,
            StorageError::ReadOnly => DeviceError::ReadOnly,
            StorageError::Permission => DeviceError::NotPermitted,
            StorageError::Io => DeviceError::Io,
            StorageError::Unsupported => DeviceError::Unsupported,
            StorageError::InvalidMetadata => DeviceError::Io,
            StorageError::TooLarge => DeviceError::TooLarge,
        }
    }

    /// storaged-side `SectorIo` backend over the booted virtio-blk
    /// runtime. Pure delegation: the runtime keeps its own bounded,
    /// fail-closed sector validation, and storaged adds the owner,
    /// capability and partition-bounds checks on top.
    pub struct VirtioSectorIo {
        runtime: VirtioBlockRuntime,
    }

    impl SectorIo for VirtioSectorIo {
        fn capacity_sectors(&self) -> u64 {
            self.runtime.capacity_sectors()
        }

        fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), DeviceError> {
            SectorDevice::read_sectors(&mut self.runtime, sector, out).map_err(map_storage_error)
        }

        fn write_sectors(&mut self, sector: u64, data: &[u8]) -> Result<(), DeviceError> {
            SectorDevice::write_sectors(&mut self.runtime, sector, data).map_err(map_storage_error)
        }

        fn flush(&mut self) -> Result<(), DeviceError> {
            SectorDevice::flush(&mut self.runtime).map_err(map_storage_error)
        }
    }

    /// Runtime device slot published by `probe_block_device` once
    /// the device is initialized, exercised and verified. The probe
    /// runs before the scheduler with interrupts masked, so the
    /// plain `static mut` slot has one exclusive writer (the probe)
    /// and one single-shot consumer (`scan_boot_gpt`).
    static mut RUNTIME_DEVICE: Option<VirtioBlockRuntime> = None;

    /// Take the runtime block device published by the boot probe,
    /// if any. Single-shot: the caller owns the device afterwards.
    fn take_runtime_block_device() -> Option<VirtioBlockRuntime> {
        // SAFETY: the boot probe is the only writer and this take runs
        // before the scheduler starts, with interrupts masked.
        unsafe { core::ptr::replace(core::ptr::addr_of_mut!(RUNTIME_DEVICE), None) }
    }

    /// Owner token storaged presents on every handle operation. A
    /// plain identifier for now: there is no trusted IPC/supervisor
    /// boundary yet, so this is an in-service consistency check, not
    /// caller authentication (see storaged::device docs).
    pub const SERVICE_STORAGE_OWNER: OwnerToken = OwnerToken::new(0x5354_4F52); // "STOR"

    /// Exclusive storaged-owned device handle published by
    /// `scan_boot_gpt` after a validated GPT scan. Written once by the
    /// boot path (before the scheduler, interrupts masked) and taken
    /// single-shot by the storage service.
    static mut SERVICE_STORAGE: Option<ExclusivePartitionDevice<VirtioSectorIo>> = None;

    /// Take the exclusive storaged device handle, if one was published
    /// this boot. Single-shot: the caller owns the device afterwards.
    pub fn take_service_storage() -> Option<ExclusivePartitionDevice<VirtioSectorIo>> {
        // SAFETY: the boot path is the only writer and this take runs
        // before the scheduler starts, with interrupts masked.
        unsafe { core::ptr::replace(core::ptr::addr_of_mut!(SERVICE_STORAGE), None) }
    }

    /// Mount path hash under which the supervised service mounts the
    /// granted AWEOS data volume in the storaged metadata.
    pub const STORAGE_SERVICE_PATH_HASH: u64 = 0x5354_4F52_564F_4C31;

    /// Supervised storaged service slot. Written once by
    /// `boot_supervised_storage` (boot context, interrupts masked) and
    /// taken single-shot by the future service dispatch loop.
    static mut STORAGE_SERVICE: Option<SupervisedStorageService<VirtioSectorIo>> = None;

    /// Take the supervised storaged service, if it was started this
    /// boot. Single-shot: the caller owns the service and its exclusive
    /// device afterwards.
    pub fn take_supervised_storage_service() -> Option<SupervisedStorageService<VirtioSectorIo>> {
        // SAFETY: the boot path is the only writer and this take runs
        // before the scheduler starts, with interrupts masked.
        unsafe { core::ptr::replace(core::ptr::addr_of_mut!(STORAGE_SERVICE), None) }
    }

    #[cfg(any(
        feature = "qemu-storage-format-test",
        feature = "qemu-storage-remount-test",
        feature = "qemu-storage-crash-write-test",
        feature = "qemu-storage-crash-recovery-test",
        feature = "qemu-storage-crash-dataflush-test",
        feature = "qemu-storage-crash-clearflush-test",
        feature = "qemu-storage-crash-clearflush-recovery-test"
    ))]
    const fn qemu_awefs_error_name(error: AwefsError) -> &'static str {
        match error {
            AwefsError::Io(_) => "io",
            AwefsError::VolumeTooSmall => "volume-too-small",
            AwefsError::VolumeTooLarge => "volume-too-large",
            AwefsError::BadSuperblock => "bad-superblock",
            AwefsError::LayoutMismatch => "layout-mismatch",
            AwefsError::BitmapCorrupt => "bitmap-corrupt",
            AwefsError::JournalCorrupt => "journal-corrupt",
            AwefsError::InvalidBlock => "invalid-block",
            AwefsError::OutOfSpace => "out-of-space",
            AwefsError::VolumePoisoned => "volume-poisoned",
        }
    }

    #[cfg(any(
        feature = "qemu-storage-format-test",
        feature = "qemu-storage-remount-test",
        feature = "qemu-storage-crash-write-test",
        feature = "qemu-storage-crash-recovery-test",
        feature = "qemu-storage-crash-dataflush-test",
        feature = "qemu-storage-crash-clearflush-test",
        feature = "qemu-storage-crash-clearflush-recovery-test"
    ))]
    fn qemu_storage_test_adapter(
        service: SupervisedStorageService<VirtioSectorIo>,
    ) -> Option<SectorBlockAdapter<ServiceBlockDevice<VirtioSectorIo>>> {
        let capabilities = service.capabilities();
        if service.read_only()
            || !capabilities.contains(DeviceCapabilities::READ)
            || !capabilities.contains(DeviceCapabilities::WRITE)
            || !capabilities.contains(DeviceCapabilities::FLUSH)
        {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=write-flush-capabilities\r\n");
            return None;
        }
        let (_daemon, handle) = service.take_device();
        match SectorBlockAdapter::new(
            ServiceBlockDevice::new(handle, SERVICE_STORAGE_OWNER),
            false,
        ) {
            Ok(adapter) => Some(adapter),
            Err(_) => {
                serial_write_str("AWEOS: [awefs-qemu] FAIL stage=aligned-partition-adapter\r\n");
                None
            }
        }
    }

    #[cfg(any(
        feature = "qemu-storage-format-test",
        feature = "qemu-storage-remount-test",
        feature = "qemu-storage-crash-write-test",
        feature = "qemu-storage-crash-recovery-test",
        feature = "qemu-storage-crash-dataflush-test",
        feature = "qemu-storage-crash-clearflush-test",
        feature = "qemu-storage-crash-clearflush-recovery-test"
    ))]
    fn qemu_storage_payload() -> [u8; BLOCK_SIZE] {
        let mut payload = [0u8; BLOCK_SIZE];
        payload[..16].copy_from_slice(b"AWEOS-AWEFS-QEMU");
        payload[16..24].copy_from_slice(&0xA0E0_2026_1225_0001u64.to_le_bytes());
        for (index, byte) in payload[24..].iter_mut().enumerate() {
            *byte = (index as u8).wrapping_mul(37).wrapping_add(0x5a);
        }
        payload
    }

    #[cfg(any(
        feature = "qemu-storage-crash-write-test",
        feature = "qemu-storage-crash-recovery-test",
        feature = "qemu-storage-crash-dataflush-test",
        feature = "qemu-storage-crash-clearflush-test",
        feature = "qemu-storage-crash-clearflush-recovery-test"
    ))]
    fn qemu_storage_crash_payload() -> [u8; BLOCK_SIZE] {
        let mut payload = [0u8; BLOCK_SIZE];
        payload[..16].copy_from_slice(b"AWEOS-AWEFS-CRSH");
        payload[16..24].copy_from_slice(&0xA0E0_2026_1227_0001u64.to_le_bytes());
        for (index, byte) in payload[24..].iter_mut().enumerate() {
            *byte = (index as u8).wrapping_mul(53).wrapping_add(0xc3);
        }
        payload
    }

    #[cfg(feature = "qemu-storage-format-test")]
    #[inline(never)]
    fn run_qemu_storage_format_test(service: SupervisedStorageService<VirtioSectorIo>) {
        let Some(mut adapter) = qemu_storage_test_adapter(service) else {
            return;
        };
        let layout = match AwefsVolume::format(&mut adapter) {
            Ok(layout) => layout,
            Err(error) => {
                serial_write_str("AWEOS: [awefs-qemu] FAIL stage=explicit-format error=");
                serial_write_str(qemu_awefs_error_name(error));
                serial_write_str("\r\n");
                return;
            }
        };
        let mut superblock_probe = [0u8; BLOCK_SIZE];
        if crate::storage::BlockDevice::read_block(&mut adapter, 0, &mut superblock_probe).is_err()
            || &superblock_probe[..4] != b"AWE1"
        {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=superblock-readback\r\n");
            return;
        }
        let mut bitmap_probe = [0u8; BLOCK_SIZE];
        if crate::storage::BlockDevice::read_block(
            &mut adapter,
            layout.bitmap_start,
            &mut bitmap_probe,
        )
        .is_err()
        {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=bitmap-readback-io\r\n");
            return;
        }
        if let Some(index) = bitmap_probe.iter().position(|byte| *byte != 0) {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=bitmap-not-zero offset=");
            serial_write_u64(index as u64);
            serial_write_str(" byte=");
            serial_write_u64(bitmap_probe[index] as u64);
            serial_write_str("\r\n");
            return;
        }
        let (mut volume, recovery) = match AwefsVolume::mount(adapter) {
            Ok(volume) => volume,
            Err(error) => {
                serial_write_str("AWEOS: [awefs-qemu] FAIL stage=mount-after-format error=");
                serial_write_str(qemu_awefs_error_name(error));
                serial_write_str("\r\n");
                return;
            }
        };
        if recovery.replayed != 0 || recovery.cleared_invalid != 0 || volume.used_blocks() != 0 {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=empty-volume-check\r\n");
            return;
        }
        let block = match volume.alloc_block() {
            Ok(block) if block == layout.data_start => block,
            _ => {
                serial_write_str("AWEOS: [awefs-qemu] FAIL stage=durable-allocation\r\n");
                return;
            }
        };
        let payload = qemu_storage_payload();
        if volume.write_block(block, &payload).is_err() {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=journaled-write\r\n");
            return;
        }
        if volume.sync().is_err() {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=final-flush\r\n");
            return;
        }
        serial_write_str("AWEOS: [awefs-qemu] FORMAT_WRITE_FLUSH PASS block=");
        serial_write_u64(block);
        serial_write_str(" blocks=");
        serial_write_u64(layout.total_blocks);
        serial_write_str("\r\n");
    }

    #[cfg(feature = "qemu-storage-remount-test")]
    #[inline(never)]
    fn run_qemu_storage_remount_test(service: SupervisedStorageService<VirtioSectorIo>) {
        let Some(adapter) = qemu_storage_test_adapter(service) else {
            return;
        };
        let (mut volume, recovery) = match AwefsVolume::mount(adapter) {
            Ok(volume) => volume,
            Err(error) => {
                serial_write_str("AWEOS: [awefs-qemu] FAIL stage=reboot-remount error=");
                serial_write_str(qemu_awefs_error_name(error));
                serial_write_str("\r\n");
                return;
            }
        };
        if recovery.replayed != 0 || recovery.cleared_invalid != 0 || volume.used_blocks() != 1 {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=persisted-allocation\r\n");
            return;
        }
        let block = volume.layout().data_start;
        let mut actual = [0u8; BLOCK_SIZE];
        if volume.read_block(block, &mut actual).is_err() || actual != qemu_storage_payload() {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=payload-readback\r\n");
            return;
        }
        if volume.sync().is_err() {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=remount-flush\r\n");
            return;
        }
        serial_write_str("AWEOS: [awefs-qemu] REMOUNT_READBACK PASS used_blocks=");
        serial_write_u64(volume.used_blocks());
        serial_write_str(" block=");
        serial_write_u64(block);
        serial_write_str("\r\n");
    }

    #[cfg(any(
        feature = "qemu-storage-crash-write-test",
        feature = "qemu-storage-crash-dataflush-test",
        feature = "qemu-storage-crash-clearflush-test"
    ))]
    struct CrashAtFlush<D> {
        inner: D,
        flush_count: u32,
        trigger_flush: u32,
        complete_trigger_flush: bool,
        stage: &'static str,
    }

    #[cfg(any(
        feature = "qemu-storage-crash-write-test",
        feature = "qemu-storage-crash-dataflush-test",
        feature = "qemu-storage-crash-clearflush-test"
    ))]
    impl<D: BlockDevice> BlockDevice for CrashAtFlush<D> {
        fn block_count(&self) -> u64 {
            self.inner.block_count()
        }

        fn read_block(&mut self, block: u64, out: &mut [u8]) -> Result<(), StorageError> {
            self.inner.read_block(block, out)
        }

        fn write_block(&mut self, block: u64, data: &[u8]) -> Result<(), StorageError> {
            self.inner.write_block(block, data)
        }

        fn flush(&mut self) -> Result<(), StorageError> {
            self.flush_count = self.flush_count.saturating_add(1);
            let trigger = self.flush_count == self.trigger_flush;
            if trigger && !self.complete_trigger_flush {
                serial_write_str("AWEOS: [awefs-qemu] CRASH_BOUNDARY PASS stage=");
                serial_write_str(self.stage);
                serial_write_str("\r\n");
                // The host kills QEMU while the guest is waiting at this
                // flush boundary. The preceding block write may or may not
                // have reached stable media; recovery must converge either way.
                loop {
                    core::hint::spin_loop();
                }
            }
            self.inner.flush()?;
            if trigger {
                serial_write_str("AWEOS: [awefs-qemu] CRASH_BOUNDARY PASS stage=");
                serial_write_str(self.stage);
                serial_write_str("\r\n");
                // The host kills this QEMU process after the flush completed.
                loop {
                    core::hint::spin_loop();
                }
            }
            Ok(())
        }
    }

    #[cfg(feature = "qemu-storage-crash-write-test")]
    #[inline(never)]
    fn run_qemu_storage_crash_write_test(service: SupervisedStorageService<VirtioSectorIo>) {
        let Some(adapter) = qemu_storage_test_adapter(service) else {
            return;
        };
        let device = CrashAtFlush {
            inner: adapter,
            flush_count: 0,
            trigger_flush: 1,
            complete_trigger_flush: true,
            stage: "journal-flush",
        };
        let (mut volume, recovery) = match AwefsVolume::mount(device) {
            Ok(volume) => volume,
            Err(error) => {
                serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-write-mount error=");
                serial_write_str(qemu_awefs_error_name(error));
                serial_write_str("\r\n");
                return;
            }
        };
        if recovery.replayed != 0 || recovery.cleared_invalid != 0 || volume.used_blocks() != 1 {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-write-initial-state\r\n");
            return;
        }
        let block = volume.layout().data_start;
        let mut previous = [0u8; BLOCK_SIZE];
        if volume.read_block(block, &mut previous).is_err() || previous != qemu_storage_payload() {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-write-old-payload\r\n");
            return;
        }
        let payload = qemu_storage_crash_payload();
        if volume.write_block(block, &payload).is_err() {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-write-before-journal-flush\r\n");
            return;
        }
        serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-boundary-not-reached\r\n");
    }

    #[cfg(feature = "qemu-storage-crash-dataflush-test")]
    #[inline(never)]
    fn run_qemu_storage_crash_dataflush_test(service: SupervisedStorageService<VirtioSectorIo>) {
        let Some(adapter) = qemu_storage_test_adapter(service) else {
            return;
        };
        let device = CrashAtFlush {
            inner: adapter,
            flush_count: 0,
            // Flush 1 is the journal commit flush, flush 2 the durable
            // data write: the guest stops with the replacement payload
            // on the media but the journal record still pending.
            trigger_flush: 2,
            complete_trigger_flush: true,
            stage: "data-flush",
        };
        let (mut volume, recovery) = match AwefsVolume::mount(device) {
            Ok(volume) => volume,
            Err(error) => {
                serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-dataflush-mount error=");
                serial_write_str(qemu_awefs_error_name(error));
                serial_write_str("\r\n");
                return;
            }
        };
        if recovery.replayed != 0 || recovery.cleared_invalid != 0 || volume.used_blocks() != 1 {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-dataflush-initial-state\r\n");
            return;
        }
        let block = volume.layout().data_start;
        let mut previous = [0u8; BLOCK_SIZE];
        if volume.read_block(block, &mut previous).is_err() || previous != qemu_storage_payload() {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-dataflush-old-payload\r\n");
            return;
        }
        let payload = qemu_storage_crash_payload();
        if volume.write_block(block, &payload).is_err() {
            serial_write_str(
                "AWEOS: [awefs-qemu] FAIL stage=crash-dataflush-before-data-flush\r\n",
            );
            return;
        }
        serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-dataflush-boundary-not-reached\r\n");
    }

    #[cfg(feature = "qemu-storage-crash-clearflush-test")]
    #[inline(never)]
    fn run_qemu_storage_crash_clearflush_test(service: SupervisedStorageService<VirtioSectorIo>) {
        let Some(adapter) = qemu_storage_test_adapter(service) else {
            return;
        };
        let device = CrashAtFlush {
            inner: adapter,
            flush_count: 0,
            // Recovery flush 1 makes the replayed data durable. The
            // journal-clear block write follows; stop before flush 2
            // completes so the next mount may see either the old pending
            // header or a host-persisted clear, and must converge safely.
            trigger_flush: 2,
            complete_trigger_flush: false,
            stage: "recovery-clear-flush",
        };
        if AwefsVolume::mount(device).is_ok() {
            serial_write_str(
                "AWEOS: [awefs-qemu] FAIL stage=crash-clearflush-boundary-not-reached\r\n",
            );
        }
    }

    #[cfg(feature = "qemu-storage-crash-recovery-test")]
    #[inline(never)]
    fn run_qemu_storage_crash_recovery_test(service: SupervisedStorageService<VirtioSectorIo>) {
        let Some(adapter) = qemu_storage_test_adapter(service) else {
            return;
        };
        let (mut volume, recovery) = match AwefsVolume::mount(adapter) {
            Ok(volume) => volume,
            Err(error) => {
                serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-recovery-mount error=");
                serial_write_str(qemu_awefs_error_name(error));
                serial_write_str("\r\n");
                return;
            }
        };
        if recovery.replayed != 1 || recovery.cleared_invalid != 0 || volume.used_blocks() != 1 {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-recovery-report\r\n");
            return;
        }
        let block = volume.layout().data_start;
        let mut actual = [0u8; BLOCK_SIZE];
        if volume.read_block(block, &mut actual).is_err() || actual != qemu_storage_crash_payload()
        {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-recovery-payload\r\n");
            return;
        }
        if volume.sync().is_err() {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=crash-recovery-final-flush\r\n");
            return;
        }
        serial_write_str("AWEOS: [awefs-qemu] CRASH_RECOVERY PASS replayed=1 block=");
        serial_write_u64(block);
        serial_write_str("\r\n");
    }

    #[cfg(feature = "qemu-storage-crash-clearflush-recovery-test")]
    #[inline(never)]
    fn run_qemu_storage_crash_clearflush_recovery_test(
        service: SupervisedStorageService<VirtioSectorIo>,
    ) {
        let Some(adapter) = qemu_storage_test_adapter(service) else {
            return;
        };
        let (mut volume, recovery) = match AwefsVolume::mount(adapter) {
            Ok(volume) => volume,
            Err(error) => {
                serial_write_str("AWEOS: [awefs-qemu] FAIL stage=clearflush-recovery-mount error=");
                serial_write_str(qemu_awefs_error_name(error));
                serial_write_str("\r\n");
                return;
            }
        };
        // The interrupted clear flush may have persisted zeroes or may
        // have left the valid record pending. A torn header is also
        // recoverable because replayed data was flushed before the clear.
        if recovery.replayed > 1
            || recovery.cleared_invalid > 1
            || recovery.replayed + recovery.cleared_invalid > 1
            || volume.used_blocks() != 1
        {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=clearflush-recovery-report\r\n");
            return;
        }
        let block = volume.layout().data_start;
        let mut actual = [0u8; BLOCK_SIZE];
        if volume.read_block(block, &mut actual).is_err() || actual != qemu_storage_crash_payload()
        {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=clearflush-recovery-payload\r\n");
            return;
        }
        if volume.sync().is_err() {
            serial_write_str("AWEOS: [awefs-qemu] FAIL stage=clearflush-recovery-final-flush\r\n");
            return;
        }
        serial_write_str("AWEOS: [awefs-qemu] CRASH_CLEARFLUSH_RECOVERY PASS replayed=");
        serial_write_u64(recovery.replayed);
        serial_write_str(" cleared_invalid=");
        serial_write_u64(recovery.cleared_invalid);
        serial_write_str(" block=");
        serial_write_u64(block);
        serial_write_str("\r\n");
    }

    /// Boot-time supervised storaged owner: consume the single-shot
    /// exclusive partition handle, register the granted partition as
    /// the service volume and mount it, and keep the device exclusively
    /// inside the service. The plain `OwnerToken` never leaves this
    /// module and there is no IPC surface yet, so untrusted callers
    /// cannot reach the service (see `SupervisedStorageService` docs).
    /// Absence of a published handle prints one skipped line and is not
    /// an error; a service start failure drops the device fail-closed
    /// and reports the reason.
    #[inline(never)]
    pub fn boot_supervised_storage() {
        let Some(handle) = take_service_storage() else {
            serial_write_str("AWEOS: [storage] supervised service skipped: no service handle\r\n");
            return;
        };
        // Single-shot publish: refuse to overwrite an occupied slot
        // rather than silently replacing a live service.
        // SAFETY: boot context, single writer, interrupts masked.
        unsafe {
            if (*core::ptr::addr_of_mut!(STORAGE_SERVICE)).is_some() {
                serial_write_str(
                    "AWEOS: [storage] supervised service slot occupied; start refused\r\n",
                );
                return;
            }
        }
        match SupervisedStorageService::new(
            handle,
            SERVICE_STORAGE_OWNER,
            STORAGE_SERVICE_PATH_HASH,
        ) {
            Ok(service) => {
                serial_write_str("AWEOS: [storage] supervised service ACTIVE volume=");
                serial_write_u64(service.volume_id() as u64);
                serial_write_str(" mount=");
                serial_write_u64(service.mount_id() as u64);
                serial_write_str(" start_lba=");
                serial_write_u64(service.device_bounds().start_lba());
                serial_write_str(" sectors=");
                serial_write_u64(service.device_bounds().sector_count());
                serial_write_str(" read_only=");
                serial_write_u64(service.read_only() as u64);
                serial_write_str(" path_hash=");
                serial_write_u64(service.path_hash());
                serial_write_str("\r\n");
                #[cfg(feature = "qemu-storage-format-test")]
                run_qemu_storage_format_test(service);
                #[cfg(feature = "qemu-storage-remount-test")]
                run_qemu_storage_remount_test(service);
                #[cfg(feature = "qemu-storage-crash-write-test")]
                run_qemu_storage_crash_write_test(service);
                #[cfg(feature = "qemu-storage-crash-recovery-test")]
                run_qemu_storage_crash_recovery_test(service);
                #[cfg(feature = "qemu-storage-crash-dataflush-test")]
                run_qemu_storage_crash_dataflush_test(service);
                #[cfg(feature = "qemu-storage-crash-clearflush-test")]
                run_qemu_storage_crash_clearflush_test(service);
                #[cfg(feature = "qemu-storage-crash-clearflush-recovery-test")]
                run_qemu_storage_crash_clearflush_recovery_test(service);
                #[cfg(not(any(
                    feature = "qemu-storage-format-test",
                    feature = "qemu-storage-remount-test",
                    feature = "qemu-storage-crash-write-test",
                    feature = "qemu-storage-crash-recovery-test",
                    feature = "qemu-storage-crash-dataflush-test",
                    feature = "qemu-storage-crash-clearflush-test",
                    feature = "qemu-storage-crash-clearflush-recovery-test"
                )))]
                {
                    // SAFETY: occupancy was checked above in the same
                    // interrupt-masked boot context; no other writer exists.
                    unsafe {
                        *core::ptr::addr_of_mut!(STORAGE_SERVICE) = Some(service);
                    }
                }
            }
            Err(ServiceError::Device(error)) => {
                serial_write_str("AWEOS: [storage] supervised service refused: device error code=");
                serial_write_u64(error as u64);
                serial_write_str("\r\n");
            }
            Err(ServiceError::Daemon(reason)) => {
                serial_write_str("AWEOS: [storage] supervised service refused: ");
                serial_write_str(reason);
                serial_write_str("\r\n");
            }
        }
    }

    /// Post-probe storage bring-up: wrap the published virtio-blk
    /// runtime device in the 512→4096 sector adapter and run the
    /// storage layer's GPT scan against real device sectors.
    /// Absence of a published device (diskless boot, failed probe)
    /// prints one skipped line and is not an error. A GPT result
    /// that fails validation is reported with its typed error; the
    /// scan never panics and never writes to the device.
    pub fn scan_boot_gpt() {
        let Some(device) = take_runtime_block_device() else {
            serial_write_str("AWEOS: [storage] no runtime virtio-blk device; GPT scan skipped\r\n");
            return;
        };
        let read_only = device.read_only();
        let mut adapter = match SectorBlockAdapter::new(device, read_only) {
            Ok(adapter) => adapter,
            Err(_) => {
                serial_write_str("AWEOS: [storage] sector adapter construction refused\r\n");
                return;
            }
        };
        match scan_gpt(&mut adapter) {
            Ok(summary) => {
                serial_write_str("AWEOS: [storage] GPT scan OK partitions=");
                serial_write_u64(summary.partitions as u64);
                serial_write_str("\r\n");
                let device = adapter.into_inner();
                publish_service_storage(&summary, device);
            }
            Err(error) => {
                serial_write_str("AWEOS: [storage] GPT scan error=");
                serial_write_str(match error {
                    StorageError::InvalidBlock => "invalid-block",
                    StorageError::BufferTooSmall => "buffer-too-small",
                    StorageError::ReadOnly => "read-only",
                    StorageError::Permission => "permission",
                    StorageError::Io => "io",
                    StorageError::Unsupported => "unsupported",
                    StorageError::InvalidMetadata => "invalid-metadata",
                    StorageError::TooLarge => "too-large",
                });
                serial_write_str("\r\n");
            }
        }
    }

    /// Derive validated partition bounds from the GPT scan summary and
    /// publish one exclusive, capability-checked storaged device handle.
    ///
    /// Fail-closed: only the exact AWEOS data-partition type GUID
    /// (`AWEOS_DATA_PARTITION_TYPE_GUID`) is ever granted. An invalid
    /// bounds derivation publishes nothing, and a disk without an AWEOS
    /// data partition — unpartitioned, ESP-only, or holding only unknown
    /// types — publishes nothing either: the device is dropped and stays
    /// unreachable through this path. There is deliberately no whole-disk
    /// fallback: an empty partition table never implies permission to
    /// use, let alone format, the raw disk.
    #[inline(never)]
    fn publish_service_storage(summary: &GptScanSummary, device: VirtioBlockRuntime) {
        let capacity = device.capacity_sectors();
        let Some(partition) = summary.aweos_partition else {
            serial_write_str(
                "AWEOS: [storage] service handle refused: no AWEOS data partition\r\n",
            );
            return;
        };
        let bounds = match PartitionBounds::from_gpt_partition(
            partition.first_lba,
            partition.last_lba,
            capacity,
        ) {
            Ok(bounds) => bounds,
            Err(_) => {
                serial_write_str(
                    "AWEOS: [storage] service handle refused: partition bounds invalid\r\n",
                );
                return;
            }
        };
        let mut capabilities = DeviceCapabilities::READ;
        if !device.read_only() {
            capabilities = capabilities.union(DeviceCapabilities::WRITE);
        }
        if device.flush_supported() {
            capabilities = capabilities.union(DeviceCapabilities::FLUSH);
        }
        // Single-shot publish: refuse to overwrite an occupied slot
        // rather than silently replacing a live owner's device.
        // SAFETY: boot context, single writer, interrupts masked.
        unsafe {
            if (*core::ptr::addr_of_mut!(SERVICE_STORAGE)).is_some() {
                serial_write_str(
                    "AWEOS: [storage] service handle slot occupied; publish refused\r\n",
                );
                return;
            }
        }
        let handle = match ExclusivePartitionDevice::new(
            VirtioSectorIo { runtime: device },
            bounds,
            capabilities,
            SERVICE_STORAGE_OWNER,
        ) {
            Ok(handle) => handle,
            Err(_) => {
                serial_write_str(
                    "AWEOS: [storage] service handle refused: partition exceeds backend capacity\r\n",
                );
                return;
            }
        };
        // SAFETY: slot occupancy was checked above in the same
        // interrupt-masked boot context; no other writer exists.
        unsafe {
            *core::ptr::addr_of_mut!(SERVICE_STORAGE) = Some(handle);
        }
        serial_write_str("AWEOS: [storage] service handle published start_lba=");
        serial_write_u64(bounds.start_lba());
        serial_write_str(" sectors=");
        serial_write_u64(bounds.sector_count());
        serial_write_str(" read_only=");
        serial_write_u64(capabilities.read_only() as u64);
        serial_write_str(" flush=");
        serial_write_u64(capabilities.contains(DeviceCapabilities::FLUSH) as u64);
        serial_write_str(" owner=");
        serial_write_u64(SERVICE_STORAGE_OWNER.id());
        serial_write_str("\r\n");
    }

    #[inline(never)]
    fn parse_capability_plan(
        snapshot: &[u8; 256],
    ) -> Result<VirtioPciCapabilityPlan, crate::drivers::virtio_pci::PciError> {
        VirtioPciCapabilityPlan::parse(snapshot)
    }

    /// Boot-time probe; see module docs. Runs on the bootstrap CR3
    /// before the scheduler starts, interrupts still masked.
    pub fn probe_block_device() {
        let mut enumerator = Enumerator::new(PortConfigSpace);
        let mut found = None;
        for device in 0..32u8 {
            if let Ok(Some(function)) = enumerator.probe_function(0, device, 0)
                && function.vendor_id == VIRTIO_VENDOR_ID
                && (function.device_id == VIRTIO_BLK_TRANSITIONAL_ID
                    || function.device_id == VIRTIO_BLK_MODERN_ID)
            {
                found = Some(function);
                break;
            }
        }
        let Some(function) = found else {
            serial_write_str("AWEOS: [virtio-blk] no virtio-blk PCI device present; skipped\r\n");
            return;
        };

        // Full 256-byte config snapshot for the capability parser.
        let mut config = PortConfigSpace;
        let mut snapshot = [0u8; 256];
        for dword in 0..64u8 {
            match config.read32(0, function.device, 0, dword * 4) {
                Ok(value) => {
                    snapshot[dword as usize * 4..dword as usize * 4 + 4]
                        .copy_from_slice(&value.to_le_bytes());
                }
                Err(_) => return fail(0, "config-read"),
            }
        }
        let plan = match parse_capability_plan(&snapshot) {
            Ok(plan) => plan,
            Err(_) => {
                // Evidence for the rejection: the raw capability
                // chain exactly as the device presented it.
                serial_write_str("AWEOS: [virtio-blk] cap chain:");
                let mut pointer = snapshot[0x34];
                let mut hops = 0;
                while pointer != 0 && hops < 16 {
                    let at = pointer as usize;
                    serial_write_str(" @");
                    write_hex(pointer as u64);
                    serial_write_str(" id=");
                    write_hex(snapshot[at] as u64);
                    serial_write_str(" len=");
                    write_hex(snapshot[at + 2] as u64);
                    serial_write_str(" type=");
                    write_hex(snapshot[at + 3] as u64);
                    if snapshot[at] == 0x9 {
                        serial_write_str(" bar=");
                        write_hex(snapshot[at + 4] as u64);
                        serial_write_str(" off=");
                        write_hex(u32::from_le_bytes([
                            snapshot[at + 8],
                            snapshot[at + 9],
                            snapshot[at + 10],
                            snapshot[at + 11],
                        ]) as u64);
                        serial_write_str(" rlen=");
                        write_hex(u32::from_le_bytes([
                            snapshot[at + 12],
                            snapshot[at + 13],
                            snapshot[at + 14],
                            snapshot[at + 15],
                        ]) as u64);
                    }
                    pointer = snapshot[at + 1];
                    hops += 1;
                }
                serial_write_str("\r\n");
                return fail(0, "capability-parse");
            }
        };
        let regions = plan.regions();
        let Some(device_region) = regions.device else {
            return fail(0, "no-device-cfg-region");
        };
        let region_addr = |bar: u8, offset: u32| -> Option<u64> {
            memory_bar_base(&function.bars, bar).map(|base| base + offset as u64)
        };
        let (Some(common), Some(notify_base), Some(device_cfg)) = (
            region_addr(regions.common.bar, regions.common.offset),
            memory_bar_base(&function.bars, regions.notify.region.bar),
            region_addr(device_region.bar, device_region.offset),
        ) else {
            return fail(0, "bar-resolve");
        };

        serial_write_str("AWEOS: [virtio-blk] found bus=0 device=");
        serial_write_u64(function.device as u64);
        serial_write_str(" function=0 id=");
        write_hex(function.device_id as u64);
        serial_write_str(" common=");
        write_hex(common);
        serial_write_str(" notify_bar=");
        write_hex(notify_base);
        serial_write_str(" device_cfg=");
        write_hex(device_cfg);
        serial_write_str("\r\n");

        // Enable memory-space decode + bus mastering (DMA), verify
        // by readback; without bus mastering the device cannot
        // write the used ring or the sector buffer.
        let command = match config.read32(0, function.device, 0, 0x04) {
            Ok(value) => value,
            Err(_) => return fail(0, "command-read"),
        };
        let wanted = command | (1 << 1) | (1 << 2);
        if config.write32(0, function.device, 0, 0x04, wanted).is_err() {
            return fail(0, "command-write");
        }
        match config.read32(0, function.device, 0, 0x04) {
            Ok(value) if value & 0x6 == 0x6 => {}
            _ => return fail(0, "command-readback"),
        }

        // Map every config window we will touch (start and end-1,
        // in case a region straddles a 2 MiB leaf boundary).
        for (addr, length) in [
            (common, regions.common.length),
            (
                notify_base + regions.notify.region.offset as u64,
                regions.notify.region.length,
            ),
            (device_cfg, device_region.length),
        ] {
            let end = addr + length.saturating_sub(1) as u64;
            for window in [addr, end] {
                // SAFETY: assigned PCI BAR windows of the probed
                // device, bootstrap CR3, interrupts masked, single
                // boot CPU.
                if let Err(error) = unsafe { map_bootstrap_mmio(window) } {
                    serial_write_str("AWEOS: [virtio-blk] mmio-map refused addr=");
                    write_hex(window);
                    serial_write_str(" reason=");
                    serial_write_str(match error {
                        MmioMapError::InvalidAddress => "invalid-address",
                        MmioMapError::SlotOccupied => "slot-occupied",
                        MmioMapError::BootstrapTablesNotActive => "bootstrap-not-active",
                        MmioMapError::NxNotEnabled => "nx-not-enabled",
                    });
                    serial_write_str("\r\n");
                    return fail(0, "mmio-map");
                }
            }
        }

        unsafe {
            // Reset, then ACKNOWLEDGE | DRIVER.
            mmio_write8(common + COMMON_DEVICE_STATUS, 0);
            let mut spins = 0u32;
            while mmio_read8(common + COMMON_DEVICE_STATUS) != 0 {
                spins += 1;
                if spins > POLL_LIMIT {
                    return fail(common, "reset-timeout");
                }
                core::hint::spin_loop();
            }
            mmio_write8(
                common + COMMON_DEVICE_STATUS,
                STATUS_ACKNOWLEDGE | STATUS_DRIVER,
            );

            // Feature negotiation: VERSION_1 plus FLUSH when the
            // device offers it. Anything else (discard, write-zeroes,
            // ...) stays off, so the request format is the plain spec
            // baseline; RO is a device statement we only read.
            mmio_write32(common + COMMON_DEVICE_FEATURE_SELECT, 0);
            let device_features_lo = mmio_read32(common + COMMON_DEVICE_FEATURE);
            mmio_write32(common + COMMON_DEVICE_FEATURE_SELECT, 1);
            let device_features_hi = mmio_read32(common + COMMON_DEVICE_FEATURE);
            serial_write_str("AWEOS: [virtio-blk] device_features lo=");
            write_hex(device_features_lo as u64);
            serial_write_str(" hi=");
            write_hex(device_features_hi as u64);
            serial_write_str(" status_before=");
            write_hex(mmio_read8(common + COMMON_DEVICE_STATUS) as u64);
            serial_write_str("\r\n");
            if device_features_hi & FEATURE_VERSION_1_HI == 0 {
                return fail(common, "no-version-1-feature");
            }
            let read_only = device_features_lo & FEATURE_RO_LO != 0;
            let flush_supported = device_features_lo & FEATURE_FLUSH_LO != 0;
            mmio_write32(common + COMMON_DRIVER_FEATURE_SELECT, 0);
            mmio_write32(
                common + COMMON_DRIVER_FEATURE,
                driver_features_lo(device_features_lo),
            );
            mmio_write32(common + COMMON_DRIVER_FEATURE_SELECT, 1);
            mmio_write32(common + COMMON_DRIVER_FEATURE, FEATURE_VERSION_1_HI);
            let status = mmio_read8(common + COMMON_DEVICE_STATUS) | STATUS_FEATURES_OK;
            mmio_write8(common + COMMON_DEVICE_STATUS, status);
            let status_after = mmio_read8(common + COMMON_DEVICE_STATUS);
            if status_after & STATUS_FEATURES_OK == 0 {
                serial_write_str("AWEOS: [virtio-blk] status_after_features_ok=");
                write_hex(status_after as u64);
                serial_write_str("\r\n");
                return fail(common, "features-rejected");
            }
            serial_write_str("AWEOS: [virtio-blk] negotiated VERSION_1 device_features_hi=");
            write_hex(device_features_hi as u64);
            serial_write_str(" num_queues=");
            serial_write_u64(mmio_read16(common + COMMON_NUM_QUEUES) as u64);
            serial_write_str(" read_only=");
            serial_write_u64(read_only as u64);
            serial_write_str(" flush_supported=");
            serial_write_u64(flush_supported as u64);
            serial_write_str("\r\n");

            // Capacity from the device config region (u64 sectors).
            let capacity =
                (mmio_read32(device_cfg) as u64) | ((mmio_read32(device_cfg + 4) as u64) << 32);
            if capacity == 0 {
                return fail(common, "zero-capacity");
            }

            // Program queue 0 over the static DMA page.
            let dma = core::ptr::addr_of_mut!(DMA);
            (*dma).avail_flags = 0;
            (*dma).avail_idx = 0;
            (*dma).used_flags = 0;
            (*dma).used_idx = 0;
            (*dma).status = 0xff;
            for byte in (*dma).data.iter_mut() {
                *byte = 0;
            }
            mmio_write16(common + COMMON_QUEUE_SELECT, 0);
            let device_queue_size = mmio_read16(common + COMMON_QUEUE_SIZE);
            let Some(queue_size) = choose_queue_size(device_queue_size) else {
                return fail(common, "queue-size");
            };
            mmio_write16(common + COMMON_QUEUE_SIZE, queue_size);
            // No MSI-X vector: completion is polled.
            mmio_write16(common + COMMON_QUEUE_MSIX_VECTOR, 0xffff);
            let desc_addr = core::ptr::addr_of!((*dma).desc) as u64;
            let avail_addr = core::ptr::addr_of!((*dma).avail_flags) as u64;
            let used_addr = core::ptr::addr_of!((*dma).used_flags) as u64;
            mmio_write64(common + COMMON_QUEUE_DESC, desc_addr);
            mmio_write64(common + COMMON_QUEUE_DRIVER, avail_addr);
            mmio_write64(common + COMMON_QUEUE_DEVICE, used_addr);
            mmio_write16(common + COMMON_QUEUE_ENABLE, 1);
            if mmio_read16(common + COMMON_QUEUE_ENABLE) != 1 {
                return fail(common, "queue-enable");
            }
            let queue_notify_off = mmio_read16(common + COMMON_QUEUE_NOTIFY_OFF);
            let Ok(notify_offset) = plan.notify_write_offset(queue_notify_off) else {
                return fail(common, "notify-offset");
            };
            let notify_addr = notify_base + notify_offset as u64;
            serial_write_str("AWEOS: [virtio-blk] capacity_sectors=");
            serial_write_u64(capacity);
            serial_write_str(" queue_size=");
            serial_write_u64(queue_size as u64);
            serial_write_str(" (device ");
            serial_write_u64(device_queue_size as u64);
            serial_write_str(") notify=");
            write_hex(notify_addr);
            serial_write_str("\r\n");

            // DRIVER_OK, then every request goes through the block
            // layer: bounded queue, capacity bounds, read-only and
            // flush-support admission before hardware is touched.
            let status = mmio_read8(common + COMMON_DEVICE_STATUS) | STATUS_DRIVER_OK;
            mmio_write8(common + COMMON_DEVICE_STATUS, status);
            let mut runtime = match VirtioBlockRuntime::new(
                dma,
                notify_addr,
                queue_size,
                capacity,
                read_only,
                flush_supported,
            ) {
                Ok(runtime) => runtime,
                Err(_) => return fail(common, "runtime-init"),
            };
            if let Err(stage) = exercise_block_layer(&mut runtime) {
                return fail(common, stage);
            }
            // Publish the runtime device for post-probe storage
            // bring-up (sector adapter + GPT scan).
            RUNTIME_DEVICE = Some(runtime);
            serial_write_str("AWEOS: [virtio-blk] runtime device published capacity_sectors=");
            serial_write_u64(capacity);
            serial_write_str(" read_only=");
            serial_write_u64(read_only as u64);
            serial_write_str(" flush_supported=");
            serial_write_u64(flush_supported as u64);
            serial_write_str("\r\n");
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub use hw::{
    boot_supervised_storage, probe_block_device, scan_boot_gpt, take_service_storage,
    take_supervised_storage_service,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_bar_base_decodes_32_and_64_bit_bars() {
        // 32-bit memory BAR, prefetchable bit set, base 0xfeb00000.
        let bars = [0xfeb0_0008, 0, 0, 0, 0, 0];
        assert_eq!(memory_bar_base(&bars, 0), Some(0xfeb0_0000));
        // 64-bit BAR in BAR4/BAR5.
        let bars = [0, 0, 0, 0, 0xfeb0_0004, 0x0000_0001];
        assert_eq!(memory_bar_base(&bars, 4), Some(0x1_feb0_0000));
        // I/O BAR, reserved type, unassigned, out of range refuse.
        assert_eq!(memory_bar_base(&[0x0000_c001, 0, 0, 0, 0, 0], 0), None);
        assert_eq!(memory_bar_base(&[0xfeb0_0002, 0, 0, 0, 0, 0], 0), None);
        assert_eq!(memory_bar_base(&[0; 6], 0), None);
        assert_eq!(memory_bar_base(&bars, 6), None);
        // 64-bit BAR starting at the last register cannot resolve.
        assert_eq!(memory_bar_base(&[0, 0, 0, 0, 0, 0xfeb0_0004], 5), None);
    }

    #[test]
    fn queue_size_choice_clamps_and_fails_closed() {
        assert_eq!(choose_queue_size(256), Some(QUEUE_DESCRIPTORS));
        assert_eq!(choose_queue_size(16), Some(16));
        assert_eq!(choose_queue_size(4), Some(4));
        assert_eq!(choose_queue_size(2), None);
        assert_eq!(choose_queue_size(0), None);
        assert_eq!(choose_queue_size(24), None);
    }

    #[test]
    fn blk_read_header_encodes_type_and_sector() {
        let header = blk_read_header(0x0102_0304_0506_0708);
        assert_eq!(&header[0..4], &0u32.to_le_bytes());
        assert_eq!(&header[4..8], &[0, 0, 0, 0]);
        assert_eq!(&header[8..16], &0x0102_0304_0506_0708u64.to_le_bytes());
        assert_eq!(sector_checksum(&[1, 2, 255]), 258);
    }

    #[test]
    fn write_and_flush_headers_and_feature_selection() {
        use crate::drivers::block_layer::BlockOp;
        let write = blk_header(BLK_T_OUT, 2047);
        assert_eq!(&write[0..4], &1u32.to_le_bytes());
        assert_eq!(&write[8..16], &2047u64.to_le_bytes());
        let flush = blk_header(BLK_T_FLUSH, 0);
        assert_eq!(&flush[0..4], &4u32.to_le_bytes());
        // QEMU's observed low feature word offers FLUSH, not RO.
        assert_eq!(driver_features_lo(0x3000_6e54), FEATURE_FLUSH_LO);
        assert_eq!(0x3000_6e54 & FEATURE_RO_LO, 0);
        assert_eq!(driver_features_lo(0), 0);
        assert_eq!(expected_used_len(BlockOp::Read), 513);
        assert_eq!(expected_used_len(BlockOp::Write), 1);
        assert_eq!(expected_used_len(BlockOp::Flush), 1);
    }
}
