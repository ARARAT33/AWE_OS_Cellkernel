#![no_std]

/// Maximum number of PCI functions inspected by one bounded scan.
pub const MAX_PCI_FUNCTIONS: usize = 32;
/// Maximum buses inspected by the generic discovery pass.
pub const MAX_PCI_BUSES: usize = 8;
/// PCI configuration mechanism #1 I/O address port.
pub const CONFIG_ADDRESS_PORT: u16 = 0x0cf8;
/// PCI configuration mechanism #1 I/O data port.
pub const CONFIG_DATA_PORT: u16 = 0x0cfc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PciFunction {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
    pub vendor_id: u16,
    pub device_id: u16,
    pub class_code: u8,
    pub subclass: u8,
    pub prog_if: u8,
    /// Header type layout bits (0 = general device, 1 = PCI-PCI bridge,
    /// 2 = CardBus); the multifunction bit is reported separately.
    pub header_type: u8,
    pub multifunction: bool,
    /// BAR0/BAR1 are only decoded for header type 0. For bridges the
    /// same offsets have different meanings, so they are reported as 0
    /// rather than misdecoded as device BARs.
    pub bar0: u32,
    pub bar1: u32,
    /// All six header-type-0 BAR registers (BAR0..BAR5), zero for
    /// other header types. `bar0`/`bar1` mirror `bars[0]`/`bars[1]`
    /// for existing callers; capability-driven drivers must index
    /// this array by the BAR named in each capability instead of
    /// assuming a fixed BAR assignment.
    pub bars: [u32; 6],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PciConfigAddress {
    pub raw: u32,
}

impl PciConfigAddress {
    /// Build a PCI configuration-space address for mechanism #1.
    ///
    /// The returned value is suitable for the 0xCF8/0xCFC access contract;
    /// this layer intentionally does not perform port I/O itself.
    pub const fn new(bus: u8, device: u8, function: u8, offset: u8) -> Result<Self, PciError> {
        if device >= 32 || function >= 8 || offset & 0x03 != 0 {
            return Err(PciError::InvalidFunction);
        }
        let raw = 0x8000_0000u32
            | ((bus as u32) << 16)
            | ((device as u32) << 11)
            | ((function as u32) << 8)
            | offset as u32;
        Ok(Self { raw })
    }

    pub const fn bus(self) -> u8 {
        ((self.raw >> 16) & 0xff) as u8
    }
    pub const fn device(self) -> u8 {
        ((self.raw >> 11) & 0x1f) as u8
    }
    pub const fn function(self) -> u8 {
        ((self.raw >> 8) & 0x07) as u8
    }
    pub const fn offset(self) -> u8 {
        (self.raw & 0xfc) as u8
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PciError {
    InvalidFunction,
    ConfigReadFailed,
    ConfigWriteFailed,
    CapacityExceeded,
}

/// Minimal, testable PCI config-space access contract.
pub trait ConfigSpace {
    fn read32(&mut self, bus: u8, device: u8, function: u8, offset: u8) -> Result<u32, PciError>;

    /// Write one aligned config-space dword. BAR sizing is the
    /// intended caller: it must disable decode, write all-ones,
    /// read the mask back, and restore the original value.
    fn write32(
        &mut self,
        bus: u8,
        device: u8,
        function: u8,
        offset: u8,
        value: u32,
    ) -> Result<(), PciError>;
}

pub struct PortConfigSpace;

impl ConfigSpace for PortConfigSpace {
    fn read32(&mut self, bus: u8, device: u8, function: u8, offset: u8) -> Result<u32, PciError> {
        let addr = PciConfigAddress::new(bus, device, function, offset)?;
        unsafe {
            use crate::arch::x86_64::{io_in32, io_out32};
            io_out32(CONFIG_ADDRESS_PORT, addr.raw);
            Ok(io_in32(CONFIG_DATA_PORT))
        }
    }

    fn write32(
        &mut self,
        bus: u8,
        device: u8,
        function: u8,
        offset: u8,
        value: u32,
    ) -> Result<(), PciError> {
        let addr = PciConfigAddress::new(bus, device, function, offset)?;
        unsafe {
            use crate::arch::x86_64::io_out32;
            io_out32(CONFIG_ADDRESS_PORT, addr.raw);
            io_out32(CONFIG_DATA_PORT, value);
        }
        Ok(())
    }
}

pub struct Enumerator<C> {
    config: C,
}

impl<C: ConfigSpace> Enumerator<C> {
    pub const fn new(config: C) -> Self {
        Self { config }
    }

    pub fn probe_function(
        &mut self,
        bus: u8,
        device: u8,
        function: u8,
    ) -> Result<Option<PciFunction>, PciError> {
        if device >= 32 || function >= 8 {
            return Err(PciError::InvalidFunction);
        }

        let id = self.config.read32(bus, device, function, 0x00)?;
        let vendor_id = (id & 0xffff) as u16;
        // 0xffff is the absent-device response; 0x0000 is reserved and
        // never a real vendor, so both mean "no function here".
        if vendor_id == 0xffff || vendor_id == 0x0000 {
            return Ok(None);
        }
        let device_id = (id >> 16) as u16;

        let class = self.config.read32(bus, device, function, 0x08)?;
        let class_code = (class >> 24) as u8;
        let subclass = (class >> 16) as u8;
        let prog_if = (class >> 8) as u8;
        let header = self.config.read32(bus, device, function, 0x0c)?;
        let header_byte = (header >> 16) as u8;
        let header_type = header_byte & 0x7f;
        let multifunction = header_byte & 0x80 != 0;
        let bars = if header_type == 0 {
            let mut bars = [0u32; 6];
            for (index, bar) in bars.iter_mut().enumerate() {
                *bar = self
                    .config
                    .read32(bus, device, function, 0x10 + 4 * index as u8)?;
            }
            bars
        } else {
            [0; 6]
        };

        Ok(Some(PciFunction {
            bus,
            device,
            function,
            vendor_id,
            device_id,
            class_code,
            subclass,
            prog_if,
            header_type,
            multifunction,
            bar0: bars[0],
            bar1: bars[1],
            bars,
        }))
    }

    pub fn scan_bus<const N: usize>(
        &mut self,
        bus: u8,
        out: &mut [Option<PciFunction>; N],
    ) -> Result<usize, PciError> {
        if N > MAX_PCI_FUNCTIONS {
            return Err(PciError::CapacityExceeded);
        }
        let mut found = 0usize;
        let mut device = 0u8;
        while device < 32 && found < N {
            found = self.scan_device(bus, device, out, found)?;
            device += 1;
        }
        Ok(found)
    }

    /// Probe one device slot honoring the multifunction bit: an absent
    /// function 0 means no functions exist, and a single-function device
    /// must not be probed at functions 1-7 (some hardware aliases
    /// function 0 there, which would duplicate the device).
    fn scan_device<const N: usize>(
        &mut self,
        bus: u8,
        device: u8,
        out: &mut [Option<PciFunction>; N],
        mut found: usize,
    ) -> Result<usize, PciError> {
        let Some(first) = self.probe_function(bus, device, 0)? else {
            return Ok(found);
        };
        let multifunction = first.multifunction;
        if found < N {
            out[found] = Some(first);
            found += 1;
        }
        if multifunction {
            let mut function = 1u8;
            while function < 8 && found < N {
                if let Some(entry) = self.probe_function(bus, device, function)? {
                    out[found] = Some(entry);
                    found += 1;
                }
                function += 1;
            }
        }
        Ok(found)
    }

    /// Scan a bounded bus range into a caller-owned fixed-capacity buffer.
    ///
    /// This is the runtime-neutral discovery primitive: a platform-specific
    /// `ConfigSpace` implementation supplies real config-space reads, while
    /// this layer guarantees deterministic bounds and no dynamic allocation.
    pub fn scan_buses<const N: usize>(
        &mut self,
        first_bus: u8,
        bus_count: u8,
        out: &mut [Option<PciFunction>; N],
    ) -> Result<usize, PciError> {
        if N > MAX_PCI_FUNCTIONS || bus_count as usize > MAX_PCI_BUSES {
            return Err(PciError::CapacityExceeded);
        }
        let end = (first_bus as u16) + (bus_count as u16);
        if end > 256 {
            return Err(PciError::InvalidFunction);
        }

        let mut found = 0usize;
        let mut bus = first_bus;
        while (bus as u16) < end {
            if found == N {
                break;
            }
            let mut device = 0u8;
            while device < 32 && found < N {
                found = self.scan_device(bus, device, out, found)?;
                device += 1;
            }
            bus = bus.wrapping_add(1);
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeConfig {
        present: bool,
        reads: usize,
        writes: usize,
        header_byte: u8,
        vendor_id: u16,
    }

    impl FakeConfig {
        fn present() -> Self {
            Self {
                present: true,
                reads: 0,
                writes: 0,
                header_byte: 0,
                vendor_id: 0x1af4,
            }
        }
    }

    impl ConfigSpace for FakeConfig {
        fn read32(
            &mut self,
            _bus: u8,
            _device: u8,
            _function: u8,
            offset: u8,
        ) -> Result<u32, PciError> {
            self.reads += 1;
            if !self.present {
                return Ok(0xffff_ffff);
            }
            Ok(match offset {
                0x00 => 0x1000_0000 | self.vendor_id as u32,
                0x08 => 0x0200_0000,
                0x0c => (self.header_byte as u32) << 16,
                0x10 => 0x0000_1000,
                0x14 => 0x0000_2000,
                0x18 => 0x0000_3000,
                0x1c => 0x0000_4000,
                0x20 => 0x0000_5000,
                0x24 => 0x0000_6000,
                _ => return Err(PciError::ConfigReadFailed),
            })
        }

        fn write32(
            &mut self,
            _bus: u8,
            _device: u8,
            _function: u8,
            offset: u8,
            _value: u32,
        ) -> Result<(), PciError> {
            if offset & 0x03 != 0 {
                return Err(PciError::InvalidFunction);
            }
            self.writes += 1;
            Ok(())
        }
    }

    #[test]
    fn config_address_round_trips_bdf() {
        let a = PciConfigAddress::new(3, 5, 2, 0x14).unwrap();
        assert_eq!(a.bus(), 3);
        assert_eq!(a.device(), 5);
        assert_eq!(a.function(), 2);
        assert_eq!(a.offset(), 0x14);
        assert_eq!(a.raw, 0x8003_2a14);
    }

    #[test]
    fn config_address_rejects_invalid_alignment_and_fields() {
        assert_eq!(
            PciConfigAddress::new(0, 0, 0, 0x02),
            Err(PciError::InvalidFunction)
        );
        assert_eq!(
            PciConfigAddress::new(0, 32, 0, 0),
            Err(PciError::InvalidFunction)
        );
        assert_eq!(
            PciConfigAddress::new(0, 0, 8, 0),
            Err(PciError::InvalidFunction)
        );
    }

    #[test]
    fn absent_function_is_ignored() {
        let mut e = Enumerator::new(FakeConfig {
            present: false,
            ..FakeConfig::present()
        });
        let mut out = [None; 1];
        assert_eq!(e.scan_bus(0, &mut out).unwrap(), 0);
        assert!(out[0].is_none());
    }

    #[test]
    fn present_function_is_decoded() {
        let mut e = Enumerator::new(FakeConfig::present());
        let mut out = [None; 1];
        assert_eq!(e.scan_bus(0, &mut out).unwrap(), 1);
        let f = out[0].unwrap();
        assert_eq!(f.vendor_id, 0x1af4);
        assert_eq!(f.device_id, 0x1000);
        assert_eq!(f.class_code, 0x02);
        assert_eq!(f.bar0, 0x1000);
        assert_eq!(f.bar1, 0x2000);
        assert_eq!(f.bars, [0x1000, 0x2000, 0x3000, 0x4000, 0x5000, 0x6000]);
    }

    #[test]
    fn multi_bus_scan_is_bounded_and_deterministic() {
        let mut e = Enumerator::new(FakeConfig::present());
        let mut out = [None; 2];
        assert_eq!(e.scan_buses(1, 2, &mut out).unwrap(), 2);
        assert_eq!(out[0].unwrap().bus, 1);
        assert_eq!(out[1].unwrap().bus, 1);
    }

    #[test]
    fn rejects_invalid_function_numbers() {
        let mut e = Enumerator::new(FakeConfig::present());
        assert_eq!(e.probe_function(0, 32, 0), Err(PciError::InvalidFunction));
        assert_eq!(e.probe_function(0, 0, 8), Err(PciError::InvalidFunction));
    }

    #[test]
    fn enforces_bounded_scan_output() {
        let mut e = Enumerator::new(FakeConfig::present());
        let mut out = [None; MAX_PCI_FUNCTIONS + 1];
        assert_eq!(e.scan_bus(0, &mut out), Err(PciError::CapacityExceeded));
    }

    #[test]
    fn rejects_unbounded_bus_scan() {
        let mut e = Enumerator::new(FakeConfig::present());
        let mut out = [None; 1];
        assert_eq!(
            e.scan_buses(0, (MAX_PCI_BUSES + 1) as u8, &mut out),
            Err(PciError::CapacityExceeded)
        );
    }

    #[test]
    fn reserved_vendor_zero_is_absent() {
        let mut e = Enumerator::new(FakeConfig {
            vendor_id: 0,
            ..FakeConfig::present()
        });
        assert_eq!(e.probe_function(0, 0, 0).unwrap(), None);
    }

    #[test]
    fn bridge_header_type_suppresses_bar_decode() {
        let mut e = Enumerator::new(FakeConfig {
            header_byte: 0x81, // multifunction PCI-PCI bridge
            ..FakeConfig::present()
        });
        let f = e.probe_function(0, 0, 0).unwrap().unwrap();
        assert_eq!(f.header_type, 1);
        assert!(f.multifunction);
        assert_eq!(f.bar0, 0);
        assert_eq!(f.bar1, 0);
        assert_eq!(f.bars, [0; 6]);
    }

    #[test]
    fn single_function_device_is_not_probed_beyond_function_zero() {
        // Every slot answers, but header byte 0 means single-function:
        // a 2-entry scan must come from devices 0 and 1, never from
        // aliased functions of device 0.
        let mut e = Enumerator::new(FakeConfig::present());
        let mut out = [None; 2];
        assert_eq!(e.scan_bus(0, &mut out).unwrap(), 2);
        assert_eq!(out[0].unwrap().device, 0);
        assert_eq!(out[1].unwrap().device, 1);
        assert_eq!(out[1].unwrap().function, 0);
    }

    #[test]
    fn multifunction_device_functions_are_probed() {
        let mut e = Enumerator::new(FakeConfig {
            header_byte: 0x80,
            ..FakeConfig::present()
        });
        let mut out = [None; 2];
        assert_eq!(e.scan_bus(0, &mut out).unwrap(), 2);
        assert_eq!(out[0].unwrap().function, 0);
        assert_eq!(out[1].unwrap().device, 0);
        assert_eq!(out[1].unwrap().function, 1);
    }
}
