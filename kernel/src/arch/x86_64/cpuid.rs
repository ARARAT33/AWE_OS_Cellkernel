#![no_std]

//! Safe CPUID discovery of the CPU physical-address width (MAXPHYADDR).

//! This module closes the first gap recorded after Run 23: the CR3/TLB
//! activation contract requires a caller-supplied MAXPHYADDR from CPUID
//! leaf 0x80000008, EAX[7:0], but nothing in the tree performed that
//! detection. This module provides the fail-closed discovery primitive.

//! Contract:

//! - The extended CPUID limit (leaf 0x80000000, EAX) is checked before
//!   leaf 0x80000008 is read. A CPU that does not report the extended
//!   leaf is an error, never a silent fallback to a fixed width.
//! - The detected width must lie inside the four-level CR3 contract
//!   range (12..=52 bits). Anything outside fails closed.
//! - On non-x86_64 targets this module fails closed with
//!   `CpuIdError::Unsupported`; it never invents a width.
//! - No CR3 write, CR4 change or TLB invalidation happens here.

use super::cr3_contract::{
    MAX_PHYSICAL_ADDRESS_BITS, MIN_PHYSICAL_ADDRESS_BITS, validate_root_physical,
};

/// CPUID leaf reporting the extended-function limit.
pub const CPUID_EXTENDED_LIMIT_LEAF: u32 = 0x8000_0000;
/// CPUID leaf reporting MAXPHYADDR in EAX[7:0].
pub const CPUID_PHYSICAL_ADDRESS_LEAF: u32 = 0x8000_0008;

/// Failure modes of CPUID MAXPHYADDR discovery.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CpuIdError {
    /// Extended CPUID leaves are not available on this CPU or target.
    Unsupported,
    /// The CPU reports the extended limit but not leaf 0x80000008.
    MissingPhysicalAddressLeaf,
    /// EAX[7:0] of leaf 0x80000008 was zero.
    ZeroWidth,
    /// The reported width is outside the four-level CR3 contract range.
    InvalidWidth,
}

/// Validate a raw EAX[7:0] value from leaf 0x80000008.
///
/// Pure function so the acceptance boundaries are unit-testable on any
/// host, including CI hosts that are not the target CPU.
pub const fn validate_detected_width(raw: u8) -> Result<u8, CpuIdError> {
    if raw == 0 {
        return Err(CpuIdError::ZeroWidth);
    }
    if raw < MIN_PHYSICAL_ADDRESS_BITS || raw > MAX_PHYSICAL_ADDRESS_BITS {
        return Err(CpuIdError::InvalidWidth);
    }
    Ok(raw)
}

/// Discover MAXPHYADDR on the running x86_64 CPU.
///
/// Returns the validated width from CPUID leaf 0x80000008, EAX[7:0].
/// On non-x86_64 targets this fails closed. The result is intended to be
/// passed to `cr3_contract::validate_root_physical` and
/// `cr3_contract::check_activation_preconditions` by a future CR3
/// activation caller; this module does not activate anything.
#[cfg(target_arch = "x86_64")]
pub fn detect_physical_address_bits() -> Result<u8, CpuIdError> {
    // SAFETY: CPUID is a non-privileged instruction; it reads CPU state
    // only and writes only the provided output arrays.
    let limit = unsafe { core::arch::x86_64::__cpuid_count(CPUID_EXTENDED_LIMIT_LEAF, 0) };
    if limit.eax < CPUID_PHYSICAL_ADDRESS_LEAF {
        return Err(CpuIdError::MissingPhysicalAddressLeaf);
    }
    let leaf = unsafe { core::arch::x86_64::__cpuid_count(CPUID_PHYSICAL_ADDRESS_LEAF, 0) };
    validate_detected_width((leaf.eax & 0xff) as u8)
}

/// Non-x86_64 targets fail closed: no width is invented.
#[cfg(not(target_arch = "x86_64"))]
pub fn detect_physical_address_bits() -> Result<u8, CpuIdError> {
    Err(CpuIdError::Unsupported)
}

/// Convenience gate: validate a page-table root against the width
/// discovered on the running CPU.
///
/// On x86_64 this runs real CPUID discovery; on other targets it fails
/// closed, so a caller cannot reach a root decision without a
/// CPU-derived width.
pub fn validate_root_against_detected_cpu(physical: u64) -> Result<(), RootGateError> {
    let width = detect_physical_address_bits()?;
    validate_root_physical(physical, width).map_err(RootGateError::InvalidRoot)
}

/// Combined failure modes of the convenience gate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RootGateError {
    /// CPUID discovery failed; no width is available.
    Detection(CpuIdError),
    /// The root failed the CR3 contract for the detected width.
    InvalidRoot(crate::arch::x86_64::cr3_contract::RootValidationError),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_width_is_rejected() {
        assert_eq!(validate_detected_width(0), Err(CpuIdError::ZeroWidth));
    }

    #[test]
    fn widths_below_the_contract_minimum_are_rejected() {
        assert_eq!(
            validate_detected_width(MIN_PHYSICAL_ADDRESS_BITS - 1),
            Err(CpuIdError::InvalidWidth)
        );
        assert_eq!(validate_detected_width(11), Err(CpuIdError::InvalidWidth));
    }

    #[test]
    fn widths_above_the_four_level_limit_are_rejected() {
        assert_eq!(
            validate_detected_width(MAX_PHYSICAL_ADDRESS_BITS + 1),
            Err(CpuIdError::InvalidWidth)
        );
        assert_eq!(
            validate_detected_width(u8::MAX),
            Err(CpuIdError::InvalidWidth)
        );
    }

    #[test]
    fn contract_boundary_widths_are_accepted() {
        assert_eq!(validate_detected_width(36), Ok(36));
        assert_eq!(
            validate_detected_width(MIN_PHYSICAL_ADDRESS_BITS),
            Ok(MIN_PHYSICAL_ADDRESS_BITS)
        );
        assert_eq!(
            validate_detected_width(MAX_PHYSICAL_ADDRESS_BITS),
            Ok(MAX_PHYSICAL_ADDRESS_BITS)
        );
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn host_cpu_reports_a_contract_valid_width() {
        // On an x86_64 CI host the real CPUID path must either produce a
        // width inside the contract range or fail closed explicitly.
        match detect_physical_address_bits() {
            Ok(width) => {
                assert!(width >= MIN_PHYSICAL_ADDRESS_BITS);
                assert!(width <= MAX_PHYSICAL_ADDRESS_BITS);
            }
            Err(CpuIdError::MissingPhysicalAddressLeaf) => {}
            Err(other) => panic!("unexpected CPUID failure: {other:?}"),
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn root_gate_fails_closed_on_impossible_roots() {
        // A root beyond bit 52 can never pass, whatever the host CPU
        // reports, because the contract clamps at 52 bits.
        let huge = 1u64 << 53;
        match validate_root_against_detected_cpu(huge) {
            Err(RootGateError::InvalidRoot(
                crate::arch::x86_64::cr3_contract::RootValidationError::BeyondPhysicalAddressSpace,
            )) => {}
            Err(RootGateError::Detection(CpuIdError::MissingPhysicalAddressLeaf)) => {}
            other => panic!("unexpected gate result: {other:?}"),
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn root_gate_accepts_a_low_identity_frame_on_a_real_cpu() {
        // 0x1000 is inside every contract-legal width, so on any real
        // x86_64 host the gate must pass once discovery succeeds.
        match detect_physical_address_bits() {
            Ok(_) => assert_eq!(validate_root_against_detected_cpu(0x1000), Ok(())),
            Err(CpuIdError::MissingPhysicalAddressLeaf) => {}
            Err(other) => panic!("unexpected CPUID failure: {other:?}"),
        }
    }
}
