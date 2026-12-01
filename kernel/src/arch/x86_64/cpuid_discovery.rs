#![no_std]

//! CPUID discovery of the physical-address width (MAXPHYADDR) on x86_64.
//!
//! The CR3/TLB activation contract (cr3_contract) requires the CPU's own
//! reported MAXPHYADDR value from CPUID leaf 0x80000008, EAX[7:0]. Until
//! this module, no CPUID discovery routine existed in the kernel, so every
//! future activation caller would have had to guess the width.
//!
//! Fail-closed rules enforced here:
//!
//! - Extended CPUID support is detected through leaf 0x80000000. If the
//!   extended maximum leaf is below 0x80000008, the width is unknown and
//!   the caller receives an error instead of a fallback value.
//! - A MAXPHYADDR below 32 or above 52 is rejected. The architecture
//!   guarantees at least 32 bits, and this kernel's four-level CR3 root
//!   mask cannot represent more than 52.
//! - The raw CPUID read is available only where the x86_64 cpuid
//!   instruction exists; host tests exercise the pure parsing logic.

/// Failure modes of CPUID-based physical-address discovery.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MaxPhysAddrError {
    /// CPUID leaf 0x80000000 is unsupported, so nothing is known.
    ExtendedCpuIdUnsupported,
    /// The extended maximum leaf is below 0x80000008.
    ExtendedLeafMissing,
    /// EAX[7:0] of leaf 0x80000008 was zero.
    ZeroWidth,
    /// The reported width is below the architectural minimum of 32.
    WidthBelowArchitecturalMinimum,
    /// The reported width exceeds the four-level CR3 root field.
    WidthBeyondFourLevelLimit,
}

/// Architectural minimum physical-address width on x86_64.
pub const MIN_ARCH_PHYSICAL_ADDRESS_BITS: u8 = 32;

/// Highest physical-address width the four-level CR3 root mask can carry.
pub const MAX_FOUR_LEVEL_PHYSICAL_ADDRESS_BITS: u8 = 52;

/// The extended CPUID maximum-leaf query.
pub const CPUID_EXTENDED_MAXIMUM_LEAF: u32 = 0x8000_0000;

/// The extended processor-address-size leaf.
pub const CPUID_ADDRESS_SIZE_LEAF: u32 = 0x8000_0008;

/// Parse MAXPHYADDR from the EAX value of CPUID leaf 0x80000008.
///
/// EAX[7:0] is the physical-address width, EAX[15:8] the linear-address
/// width. Only the physical width is extracted and validated here.
pub const fn maxphyaddr_from_address_size_eax(eax: u32) -> Result<u8, MaxPhysAddrError> {
    let width = (eax & 0xff) as u8;
    if width == 0 {
        return Err(MaxPhysAddrError::ZeroWidth);
    }
    if width < MIN_ARCH_PHYSICAL_ADDRESS_BITS {
        return Err(MaxPhysAddrError::WidthBelowArchitecturalMinimum);
    }
    if width > MAX_FOUR_LEVEL_PHYSICAL_ADDRESS_BITS {
        return Err(MaxPhysAddrError::WidthBeyondFourLevelLimit);
    }
    Ok(width)
}

/// Parse the linear-address width from the EAX value of CPUID leaf
/// 0x80000008, EAX[15:8]. Zero means the field is absent.
pub const fn linear_address_bits_from_address_size_eax(eax: u32) -> u8 {
    ((eax >> 8) & 0xff) as u8
}

/// The result of a successful CPUID discovery of the address widths.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AddressSizes {
    /// Physical-address width (MAXPHYADDR), CPUID leaf 0x80000008 EAX[7:0].
    pub physical_address_bits: u8,
    /// Linear-address width, CPUID leaf 0x80000008 EAX[15:8].
    pub linear_address_bits: u8,
}

/// Discover the CPU's address sizes from raw CPUID leaf values.
///
/// The caller passes the raw EAX values of leaves 0x80000000 and
/// 0x80000008, so this function is pure and host-testable. The width is
/// only accepted when the extended maximum leaf really covers
/// 0x80000008; there is no fallback width.
pub const fn discover_address_sizes(
    extended_maximum_leaf_eax: u32,
    address_size_leaf_eax: u32,
) -> Result<AddressSizes, MaxPhysAddrError> {
    if extended_maximum_leaf_eax < CPUID_ADDRESS_SIZE_LEAF {
        return Err(MaxPhysAddrError::ExtendedLeafMissing);
    }
    let physical_address_bits = match maxphyaddr_from_address_size_eax(address_size_leaf_eax) {
        Ok(width) => width,
        Err(error) => return Err(error),
    };
    Ok(AddressSizes {
        physical_address_bits,
        linear_address_bits: linear_address_bits_from_address_size_eax(address_size_leaf_eax),
    })
}

/// Execute CPUID for `leaf` and return EAX, EBX, ECX and EDX.
///
/// This is the only privileged-free hardware read in this module and is
/// safe on any x86_64 CPU that supports CPUID, which the 64-bit long
/// mode itself requires.
#[inline(always)]
pub fn raw_cpuid(leaf: u32) -> (u32, u32, u32, u32) {
    let eax: u32;
    let ebx: u32;
    let ecx: u32;
    let edx: u32;
    // SAFETY: CPUID is a serializing, read-only instruction with no
    // memory or stack effect. Leaf 0x80000000 and 0x80000008 never fault.
    unsafe {
        core::arch::asm!(
            "cpuid",
            inlateout("eax") leaf => eax,
            lateout("ebx") ebx,
            lateout("ecx") ecx,
            lateout("edx") edx,
            options(nomem, nostack, preserves_flags)
        );
    }
    (eax, ebx, ecx, edx)
}

/// Discover the CPU's address sizes with the real CPUID instruction.
///
/// Returns the same fail-closed errors as `discover_address_sizes`.
pub fn discover_address_sizes_on_cpu() -> Result<AddressSizes, MaxPhysAddrError> {
    let (extended_max, _ebx, _ecx, _edx) = raw_cpuid(CPUID_EXTENDED_MAXIMUM_LEAF);
    discover_address_sizes(extended_max, raw_cpuid(CPUID_ADDRESS_SIZE_LEAF).0)
}

/// Stable short serial codes for discovery failures. The QEMU evidence
/// probe prints these so CI logs fail with a greppable reason instead of
/// an opaque numeric error.
pub const fn error_code(error: MaxPhysAddrError) -> &'static str {
    match error {
        MaxPhysAddrError::ExtendedCpuIdUnsupported => "extended-cpuid-unsupported",
        MaxPhysAddrError::ExtendedLeafMissing => "extended-leaf-missing",
        MaxPhysAddrError::ZeroWidth => "zero-width",
        MaxPhysAddrError::WidthBelowArchitecturalMinimum => "width-below-minimum",
        MaxPhysAddrError::WidthBeyondFourLevelLimit => "width-beyond-limit",
    }
}

#[cfg(all(
    feature = "kernel-selftest",
    target_arch = "x86_64",
    target_os = "none"
))]
mod live_probe {
    use super::{
        MAX_FOUR_LEVEL_PHYSICAL_ADDRESS_BITS, MIN_ARCH_PHYSICAL_ADDRESS_BITS,
        discover_address_sizes_on_cpu, error_code,
    };
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};

    /// QEMU evidence probe (kernel-selftest builds only, production boot is
    /// unchanged): discover the CPU's real address widths with the live
    /// CPUID instruction and prove that the discovered MAXPHYADDR falls
    /// inside the CR3 contract's accepted range. This is a read-only CPUID
    /// probe: no CR3 write, no CR4 mutation, no TLB invalidation, no Ring 3.
    pub fn boot_cpuid_probe() {
        let accepted = match discover_address_sizes_on_cpu() {
            Ok(sizes) => {
                serial_write_str("AWEOS: [cell:cpuid] phys=");
                serial_write_u64(u64::from(sizes.physical_address_bits));
                serial_write_str(" linear=");
                serial_write_u64(u64::from(sizes.linear_address_bits));
                serial_write_str("\n");
                let parse_bounds = sizes.physical_address_bits >= MIN_ARCH_PHYSICAL_ADDRESS_BITS
                    && sizes.physical_address_bits <= MAX_FOUR_LEVEL_PHYSICAL_ADDRESS_BITS;
                let cr3_bounds = sizes.physical_address_bits
                    >= crate::arch::x86_64::cr3_contract::MIN_PHYSICAL_ADDRESS_BITS
                    && sizes.physical_address_bits
                        <= crate::arch::x86_64::cr3_contract::MAX_PHYSICAL_ADDRESS_BITS;
                parse_bounds && cr3_bounds
            }
            Err(error) => {
                serial_write_str("AWEOS: [cell:cpuid] FAIL: ");
                serial_write_str(error_code(error));
                serial_write_str("\n");
                false
            }
        };
        if accepted {
            serial_write_str("AWEOS: [cell:cpuid] probe result: PASS\n");
        } else {
            serial_write_str("AWEOS: [cell:cpuid] probe result: FAIL\n");
        }
    }
}

#[cfg(all(
    feature = "kernel-selftest",
    target_arch = "x86_64",
    target_os = "none"
))]
pub use live_probe::boot_cpuid_probe;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_codes_are_stable_for_serial_reporting() {
        assert_eq!(
            error_code(MaxPhysAddrError::ExtendedCpuIdUnsupported),
            "extended-cpuid-unsupported"
        );
        assert_eq!(
            error_code(MaxPhysAddrError::ExtendedLeafMissing),
            "extended-leaf-missing"
        );
        assert_eq!(error_code(MaxPhysAddrError::ZeroWidth), "zero-width");
        assert_eq!(
            error_code(MaxPhysAddrError::WidthBelowArchitecturalMinimum),
            "width-below-minimum"
        );
        assert_eq!(
            error_code(MaxPhysAddrError::WidthBeyondFourLevelLimit),
            "width-beyond-limit"
        );
    }

    #[test]
    fn typical_widths_parse_correctly() {
        // QEMU TCG reports 40 physical / 48 linear bits.
        assert_eq!(maxphyaddr_from_address_size_eax(0x0000_3028), Ok(40));
        assert_eq!(linear_address_bits_from_address_size_eax(0x0000_3028), 48);
        // A 36-bit physical width from older 64-bit CPUs.
        assert_eq!(maxphyaddr_from_address_size_eax(0x0000_3024), Ok(36));
        // A full four-level 52-bit width.
        assert_eq!(maxphyaddr_from_address_size_eax(0x0000_3034), Ok(52));
    }

    #[test]
    fn zero_and_narrow_widths_fail_closed() {
        assert_eq!(
            maxphyaddr_from_address_size_eax(0),
            Err(MaxPhysAddrError::ZeroWidth)
        );
        assert_eq!(
            maxphyaddr_from_address_size_eax(0x0000_3018),
            Err(MaxPhysAddrError::WidthBelowArchitecturalMinimum)
        );
    }

    #[test]
    fn widths_beyond_the_four_level_field_fail_closed() {
        assert_eq!(
            maxphyaddr_from_address_size_eax(0x0000_3040),
            Err(MaxPhysAddrError::WidthBeyondFourLevelLimit)
        );
        assert_eq!(
            maxphyaddr_from_address_size_eax(0x0000_30ff),
            Err(MaxPhysAddrError::WidthBeyondFourLevelLimit)
        );
    }

    #[test]
    fn missing_extended_leaf_is_rejected_without_a_fallback() {
        assert_eq!(
            discover_address_sizes(0x8000_0007, 0x0000_3028),
            Err(MaxPhysAddrError::ExtendedLeafMissing)
        );
        // Exactly 0x80000008 is sufficient.
        assert!(discover_address_sizes(0x8000_0008, 0x0000_3028).is_ok());
    }

    #[test]
    fn discovered_sizes_carry_both_widths() {
        let sizes = discover_address_sizes(0x8000_0008, 0x0000_3028).unwrap();
        assert_eq!(sizes.physical_address_bits, 40);
        assert_eq!(sizes.linear_address_bits, 48);
    }

    #[test]
    fn discovery_width_satisfies_the_cr3_contract_minimum() {
        // The CR3 contract accepts 12..=52; discovery rejects below 32,
        // so every successful discovery result is contract-acceptable.
        let sizes = discover_address_sizes(0x8000_0008, 0x0000_3028).unwrap();
        assert!(
            sizes.physical_address_bits
                >= crate::arch::x86_64::cr3_contract::MIN_PHYSICAL_ADDRESS_BITS
        );
        assert!(
            sizes.physical_address_bits
                <= crate::arch::x86_64::cr3_contract::MAX_PHYSICAL_ADDRESS_BITS
        );
    }
}
