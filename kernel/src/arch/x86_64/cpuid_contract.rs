#![no_std]

//! Safe CPUID MAXPHYADDR discovery for CellKernel on x86_64.
//!
//! This module is the fail-closed discovery half of the CR3/TLB activation
//! contract (see the cr3_contract module). Run 23 made
//! cr3_contract::validate_root_physical require the caller to supply the
//! CPU's detected physical-address width from CPUID leaf 0x80000008; this
//! module provides that detection without a 52-bit fallback:
//!
//! - The extended CPUID leaf range (leaf 0x80000000) is probed first, and
//!   leaf 0x80000008 is queried only when it is actually reported.
//! - The parsed width is validated strictly: physical bits in [32, 52],
//!   virtual bits in [32, 48] (four-level paging only, no 5-level/LA57
//!   claim), and physical bits must not exceed virtual bits.
//! - No global state is kept, nothing is written to model-specific
//!   registers, and no boot decision is changed by detection alone.
//!
//! Detection is a pure query: it never enables paging changes, TLB
//! invalidation, or Ring 3. A future activation caller must pass the
//! detected PhysicalAddressWidth into
//! cr3_contract::check_activation_preconditions and
//! cr3_contract::validate_root_physical.

use super::cr3_contract::{MAX_PHYSICAL_ADDRESS_BITS, MIN_PHYSICAL_ADDRESS_BITS};

/// Minimum physical-address width this discovery path accepts from a CPU.
///
/// Real x86_64 CPUs report at least 36 physical-address bits; anything
/// narrower is treated as a firmware or virtualization defect and rejected
/// instead of being clamped.
pub const MIN_DETECT_PHYSICAL_BITS: u8 = 32;

/// Maximum physical-address width representable by the four-level CR3
/// root field. Detection never accepts a wider CPU report.
pub const MAX_DETECT_PHYSICAL_BITS: u8 = MAX_PHYSICAL_ADDRESS_BITS;

/// Maximum virtual-address width accepted by this four-level contract.
/// 5-level paging (LA57) reports 57 and is deliberately rejected.
pub const MAX_DETECT_VIRTUAL_BITS: u8 = 48;

/// Minimum virtual-address width accepted by this discovery path.
pub const MIN_DETECT_VIRTUAL_BITS: u8 = 32;

/// The CPUID-reported address widths relevant to page-table roots.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PhysicalAddressWidth {
    /// MAXPHYADDR: CPUID leaf 0x80000008, EAX[7:0].
    pub physical_bits: u8,
    /// Virtual-address width: CPUID leaf 0x80000008, EAX[15:8].
    pub virtual_bits: u8,
}

impl PhysicalAddressWidth {
    /// Largest valid physical address under this CPU-reported width.
    pub const fn physical_limit(&self) -> u64 {
        1u64 << self.physical_bits
    }

    /// Validate that a proposed page-table root fits this exact CPU.
    /// Thin wrapper over the CR3 activation contract so every caller of
    /// discovery uses the same fail-closed root gate.
    pub const fn validate_root(
        &self,
        root: u64,
    ) -> Result<(), super::cr3_contract::RootValidationError> {
        super::cr3_contract::validate_root_physical(root, self.physical_bits)
    }
}

/// Failure modes of CPUID MAXPHYADDR discovery.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DiscoveryError {
    /// The extended CPUID range (leaf 0x80000000) is unavailable.
    ExtendedLeafUnsupported,
    /// The CPU reports the extended range but not leaf 0x80000008.
    AddressSizeLeafUnsupported,
    /// The reported physical width is outside this contract.
    InvalidPhysicalBits,
    /// The reported virtual width is outside this four-level contract.
    InvalidVirtualBits,
    /// The CPU reports more physical than virtual address bits.
    PhysicalExceedsVirtual,
}

/// Execute CPUID with no subleaf. Callers must verify leaf support first.
#[inline(always)]
fn cpuid(leaf: u32) -> (u32, u32, u32, u32) {
    let eax: u32;
    let ebx: u32;
    let ecx: u32;
    let edx: u32;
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

/// Parse CPUID leaf 0x80000008 EAX into validated address widths.
///
/// Pure and testable: the CPUID instruction itself is only executed by
/// detect, while all policy lives here. Values are rejected, never
/// clamped: a width below 32 physical bits cannot describe a real x86_64
/// CPU, a width above 52 cannot fit the four-level CR3 field, and a
/// virtual width above 48 would imply 5-level paging which this contract
/// does not support.
pub const fn parse_maxphyaddr_eax(eax: u32) -> Result<PhysicalAddressWidth, DiscoveryError> {
    let physical_bits = (eax & 0xff) as u8;
    let virtual_bits = ((eax >> 8) & 0xff) as u8;
    if physical_bits < MIN_DETECT_PHYSICAL_BITS || physical_bits > MAX_DETECT_PHYSICAL_BITS {
        return Err(DiscoveryError::InvalidPhysicalBits);
    }
    if virtual_bits < MIN_DETECT_VIRTUAL_BITS || virtual_bits > MAX_DETECT_VIRTUAL_BITS {
        return Err(DiscoveryError::InvalidVirtualBits);
    }
    if physical_bits > virtual_bits {
        return Err(DiscoveryError::PhysicalExceedsVirtual);
    }
    Ok(PhysicalAddressWidth {
        physical_bits,
        virtual_bits,
    })
}

/// Detect the running CPU address widths, fail-closed.
///
/// Reads CPUID leaf 0x80000000 to confirm the extended range, then leaf
/// 0x80000008. The MIN_PHYSICAL_ADDRESS_BITS floor from the CR3 contract
/// (12) is intentionally stricter here: discovery is the point where a
/// nonsense report must stop the boot path, not be carried into root
/// validation.
pub fn detect() -> Result<PhysicalAddressWidth, DiscoveryError> {
    let (max_extended_leaf, _, _, _) = cpuid(0x8000_0000);
    if max_extended_leaf < 0x8000_0000 {
        return Err(DiscoveryError::ExtendedLeafUnsupported);
    }
    if max_extended_leaf < 0x8000_0008 {
        return Err(DiscoveryError::AddressSizeLeafUnsupported);
    }
    let (eax, _, _, _) = cpuid(0x8000_0008);
    parse_maxphyaddr_eax(eax)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_typical_qemu_report() {
        // QEMU/TCG reports 39 physical and 48 virtual address bits.
        let width = parse_maxphyaddr_eax(0x3027).expect("QEMU report must parse");
        assert_eq!(width.physical_bits, 39);
        assert_eq!(width.virtual_bits, 48);
        assert_eq!(width.physical_limit(), 1u64 << 39);
    }

    #[test]
    fn parse_intel_style_report() {
        let width = parse_maxphyaddr_eax(0x3024).expect("39/36 report must parse");
        assert_eq!(width.physical_bits, 36);
        assert_eq!(width.virtual_bits, 48);
    }

    #[test]
    fn parse_amd_style_report() {
        let width = parse_maxphyaddr_eax(0x3030).expect("48/48 report must parse");
        assert_eq!(width.physical_bits, 48);
        assert_eq!(width.virtual_bits, 48);
    }

    #[test]
    fn parse_rejects_physical_below_floor() {
        // 31 physical bits is below the discovery floor even though the
        // CR3 contract alone would accept it.
        assert_eq!(
            parse_maxphyaddr_eax(0x301f),
            Err(DiscoveryError::InvalidPhysicalBits)
        );
    }

    #[test]
    fn parse_rejects_zero_and_garbage() {
        assert_eq!(
            parse_maxphyaddr_eax(0),
            Err(DiscoveryError::InvalidPhysicalBits)
        );
        assert_eq!(
            parse_maxphyaddr_eax(0xffff_ffff),
            Err(DiscoveryError::InvalidPhysicalBits)
        );
    }

    #[test]
    fn parse_rejects_physical_above_four_level_field() {
        // 53 physical bits: above MAX_PHYSICAL_ADDRESS_BITS.
        assert_eq!(
            parse_maxphyaddr_eax(0x3035),
            Err(DiscoveryError::InvalidPhysicalBits)
        );
    }

    #[test]
    fn parse_rejects_virtual_above_four_level() {
        // 57 virtual bits implies 5-level paging (LA57), unsupported here.
        assert_eq!(
            parse_maxphyaddr_eax(0x3927),
            Err(DiscoveryError::InvalidVirtualBits)
        );
    }

    #[test]
    fn parse_rejects_physical_exceeding_virtual() {
        // 48 physical with 32 virtual: width inversion is rejected.
        assert_eq!(
            parse_maxphyaddr_eax(0x2030),
            Err(DiscoveryError::PhysicalExceedsVirtual)
        );
    }

    #[test]
    fn parse_rejects_virtual_below_floor() {
        // 39 physical with 32 virtual: virtual floor violation, and the
        // inversion check must not mask it.
        assert_eq!(
            parse_maxphyaddr_eax(0x2027),
            Err(DiscoveryError::InvalidVirtualBits)
        );
    }

    #[test]
    fn boundary_widths_accepted() {
        assert!(parse_maxphyaddr_eax(0x3020).is_ok()); // 32/48
        assert!(parse_maxphyaddr_eax(0x3034).is_ok()); // 52/48
        let low = parse_maxphyaddr_eax(0x2020).expect("32/32 must parse");
        assert_eq!(low.physical_bits, 32);
        assert_eq!(low.virtual_bits, 32);
    }

    #[test]
    fn validate_root_delegates_to_cr3_contract() {
        let width = parse_maxphyaddr_eax(0x3027).expect("39/48 must parse");
        // Root beyond MAXPHYADDR=39 must be rejected through this CPU.
        assert_eq!(
            width.validate_root(1u64 << 40),
            Err(super::super::cr3_contract::RootValidationError::BeyondPhysicalAddressSpace)
        );
        // Root inside the detected width is accepted.
        assert!(width.validate_root(0x1000).is_ok());
    }

    #[test]
    fn detect_matches_contract_bounds_on_host_cpu() {
        // On x86_64 hosts and QEMU, CPUID is legal in ring 0 and ring 3.
        // The result must satisfy the CR3 contract own width bounds and
        // be self-consistent; discovery must never panic.
        if let Ok(width) = detect() {
            assert!(width.physical_bits >= MIN_PHYSICAL_ADDRESS_BITS);
            assert!(width.physical_bits <= MAX_PHYSICAL_ADDRESS_BITS);
            assert!(width.physical_bits <= width.virtual_bits);
            assert!(width.validate_root(0x1000).is_ok());
        }
    }
}
