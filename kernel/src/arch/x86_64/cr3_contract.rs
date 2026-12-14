#![no_std]

//! CR3 and TLB activation contract for CellKernel on x86_64.
//!
//! This module is the fail-closed gate every future CR3 switch must pass
//! before it may write CR3 or rely on a TLB flush. It exists because of a
//! structural finding, not a missing feature:
//!
//! The current kernel image executes at user-half identity virtual
//! addresses (the bootstrap identity map, memory::x86_64). A root built
//! by KernelPageTableBuilder is kernel-half-only by design and contains
//! no user-half mappings, so the instruction fetch immediately after a
//! mov cr3, <kernel-half-root> would fault: the running code, its stack
//! and its serial/MMIO output all live in the user half, which the target
//! root does not map. Activating such a root from this image would
//! triple-fault before any new mapping could be used.
//!
//! Consequences, enforced here:
//!
//! - identity_image_can_activate_kernel_half_root() is const false.
//!   A CR3 switch becomes legal only after the kernel itself executes from
//!   kernel-half virtual addresses (higher-half kernel loading), which is
//!   a separate, QEMU-proven milestone.
//! - Root validation requires the CPU's detected MAXPHYADDR value from
//!   CPUID leaf 0x80000008, EAX[7:0]. There is no 52-bit fallback.
//! - The only supported flush policy is PCID-disabled (CR4.PCIDE = 0)
//!   with CR3 no-flush clear. This makes the non-global flush guarantee
//!   explicit; global entries still require PGE management or invlpg.
//! - No function in this module writes CR3, changes CR4, or invalidates TLBs.

use crate::memory::paging::PageFlags;

/// Bits of a CR3 value that carry the root physical address (bits 12..51).
pub const CR3_PHYSICAL_MASK: u64 = 0x000f_ffff_ffff_f000;

/// First address past the four-level physical address space (bit 51 is the
/// highest usable bit).
pub const MAX_PHYSICAL_LIMIT: u64 = 1 << 52;

/// Architectural minimum physical-address width for x86_64.
///
/// This is the CPU-reported MAXPHYADDR floor, not the 12-bit page offset
/// or the page-table root alignment. x86_64 CPUs report at least 32 bits.
pub const MIN_PHYSICAL_ADDRESS_BITS: u8 = 32;

/// Maximum physical-address width representable by this four-level CR3 mask.
pub const MAX_PHYSICAL_ADDRESS_BITS: u8 = 52;

/// CR4.PCIDE: enabling PCID changes CR3 invalidation semantics.
pub const CR4_PCIDE: u64 = 1 << 17;

/// CR3 PWT and PCD flags, the only low CR3 bits accepted with PCID disabled.
pub const CR3_PWT: u64 = 1 << 3;
pub const CR3_PCD: u64 = 1 << 4;
pub const CR3_ALLOWED_LOW_FLAGS: u64 = CR3_PWT | CR3_PCD;

/// CR3 no-flush bit. It is rejected by this contract.
pub const CR3_NO_FLUSH: u64 = 1 << 63;

/// Failure modes of page-table root validation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RootValidationError {
    /// The zero root is never a valid page-table root.
    ZeroRoot,
    /// A root must be 4 KiB aligned.
    Misaligned,
    /// The reported physical-address width is outside this contract.
    InvalidPhysicalAddressWidth,
    /// The root exceeds either MAXPHYADDR or the four-level CR3 field.
    BeyondPhysicalAddressSpace,
}

/// Validate a page-table root against the CPU's reported MAXPHYADDR.
///
/// The caller must pass CPUID leaf 0x80000008, EAX[7:0], after confirming
/// that the extended CPUID leaf is supported. Values above 52 are rejected
/// because this contract currently describes four-level CR3 roots only.
pub const fn validate_root_physical(
    physical: u64,
    physical_address_bits: u8,
) -> Result<(), RootValidationError> {
    if physical == 0 {
        return Err(RootValidationError::ZeroRoot);
    }
    if physical & 0xfff != 0 {
        return Err(RootValidationError::Misaligned);
    }
    if physical_address_bits < MIN_PHYSICAL_ADDRESS_BITS
        || physical_address_bits > MAX_PHYSICAL_ADDRESS_BITS
    {
        return Err(RootValidationError::InvalidPhysicalAddressWidth);
    }
    let physical_limit = 1u64 << physical_address_bits;
    if physical >= physical_limit || physical & !CR3_PHYSICAL_MASK != 0 {
        return Err(RootValidationError::BeyondPhysicalAddressSpace);
    }
    Ok(())
}

/// Extract the root physical address from a CR3 value, ignoring the low
/// control flags (PWT/PCD under the supported PCID-disabled policy).
pub const fn cr3_root_of(value: u64) -> u64 {
    value & CR3_PHYSICAL_MASK
}

/// The CR3 control bits below bit 12. They are legal for the hardware under
/// the PCID-disabled policy only where the architecture defines them.
pub const fn cr3_low_flags(value: u64) -> u64 {
    value & 0x0fff
}

/// Failure modes of the supported CR3/TLB invalidation policy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TlbPolicyError {
    /// PCID changes CR3 invalidation to be scoped to the selected PCID.
    PcideEnabled,
    /// The no-flush request can preserve stale non-global translations.
    NoFlushRequested,
    /// Reserved CR3 bits are set outside the root, PWT and PCD fields.
    ReservedCr3Bits,
}

/// Validate the only CR3 flush policy currently supported by CellKernel.
///
/// This contract deliberately requires CR4.PCIDE=0 and CR3[63]=0. With
/// PCID disabled, only the root, PWT and PCD fields are accepted. It does
/// not attempt to manage PCID reuse, INVPCID, or per-PCID shootdowns.
pub const fn validate_tlb_flush_policy(cr4: u64, target_cr3: u64) -> Result<(), TlbPolicyError> {
    if cr4 & CR4_PCIDE != 0 {
        return Err(TlbPolicyError::PcideEnabled);
    }
    if target_cr3 & CR3_NO_FLUSH != 0 {
        return Err(TlbPolicyError::NoFlushRequested);
    }
    let allowed = CR3_PHYSICAL_MASK | CR3_ALLOWED_LOW_FLAGS;
    if target_cr3 & !allowed != 0 {
        return Err(TlbPolicyError::ReservedCr3Bits);
    }
    Ok(())
}

/// Failure modes of the activation precondition check.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActivationPreconditionError {
    /// The target root failed root validation.
    InvalidTargetRoot(RootValidationError),
    /// The requested CR3 value violates the supported flush policy.
    InvalidTlbPolicy(TlbPolicyError),
    /// Writing the same root would be a no-op, not an activation.
    TargetEqualsCurrent,
    /// The running image cannot prove that the target root maps its
    /// instruction stream, stack and device windows. True for the current
    /// identity-mapped image by construction.
    IdentityImageCannotSwitch,
}

/// Structural precondition of any CR3 switch from the current image.
///
/// const false on purpose: the kernel executes at user-half identity
/// addresses, and a kernel-half-only root cannot map them. A future
/// higher-half kernel image must replace this predicate with a real,
/// QEMU-proven proof before any switch is wired.
pub const fn identity_image_can_activate_kernel_half_root() -> bool {
    false
}

/// Fail-closed preconditions for a CR3 switch.
///
/// physical_address_bits must be the CPU's CPUID MAXPHYADDR value.
/// cr4 is the current CR4 value and target_cr3 is the exact value proposed
/// for the future CR3 write. The function validates the root and flush
/// policy, rejects no-op switches, and refuses activation while the
/// structural identity-image precondition fails. It never writes CR3 and
/// never mutates anything. A caller must additionally prove that the target
/// root maps everything the running code touches (instruction stream,
/// stack, serial/MMIO windows) once the structural precondition is unlocked.
pub const fn check_activation_preconditions(
    current_cr3: u64,
    target_cr3: u64,
    physical_address_bits: u8,
    cr4: u64,
) -> Result<(), ActivationPreconditionError> {
    let target_root = cr3_root_of(target_cr3);
    match validate_root_physical(target_root, physical_address_bits) {
        Ok(()) => {}
        Err(error) => {
            return Err(ActivationPreconditionError::InvalidTargetRoot(error));
        }
    }
    match validate_tlb_flush_policy(cr4, target_cr3) {
        Ok(()) => {}
        Err(error) => {
            return Err(ActivationPreconditionError::InvalidTlbPolicy(error));
        }
    }
    if target_root == cr3_root_of(current_cr3) {
        return Err(ActivationPreconditionError::TargetEqualsCurrent);
    }
    if !identity_image_can_activate_kernel_half_root() {
        return Err(ActivationPreconditionError::IdentityImageCannotSwitch);
    }
    Ok(())
}

/// Entries carrying GLOBAL survive a CR3 write; a switch involving them
/// needs CR4.PGE management or an explicit invlpg, or stale translations
/// persist across the switch.
pub const fn requires_pge_or_explicit_invalidation(flags: PageFlags) -> bool {
    flags.contains(PageFlags::GLOBAL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::x86_64::{BOOTSTRAP_LEAF_FLAGS, BOOTSTRAP_TABLE_FLAGS};

    #[test]
    fn valid_roots_pass_cpu_width_validation() {
        assert_eq!(validate_root_physical(0x1000, 48), Ok(()));
        assert_eq!(validate_root_physical(0x4000_0000, 48), Ok(()));
        assert_eq!(validate_root_physical(0x0000_ffff_ffff_f000, 48), Ok(()));
        assert_eq!(
            validate_root_physical(MAX_PHYSICAL_LIMIT - 0x1000, 52),
            Ok(())
        );
    }

    #[test]
    fn invalid_roots_fail_with_distinct_errors() {
        assert_eq!(
            validate_root_physical(0, 48),
            Err(RootValidationError::ZeroRoot)
        );
        assert_eq!(
            validate_root_physical(0x1001, 48),
            Err(RootValidationError::Misaligned)
        );
        assert_eq!(
            validate_root_physical(1 << 48, 48),
            Err(RootValidationError::BeyondPhysicalAddressSpace)
        );
        assert_eq!(
            validate_root_physical(MAX_PHYSICAL_LIMIT, 52),
            Err(RootValidationError::BeyondPhysicalAddressSpace)
        );
        assert_eq!(
            validate_root_physical(0xffff_f000_0000_0000, 52),
            Err(RootValidationError::BeyondPhysicalAddressSpace)
        );
    }

    #[test]
    fn x86_64_architectural_maxphyaddr_floor_is_enforced() {
        assert_eq!(
            validate_root_physical(0x1000, 31),
            Err(RootValidationError::InvalidPhysicalAddressWidth)
        );
        assert_eq!(validate_root_physical(0x1000, 32), Ok(()));
    }

    #[test]
    fn unsupported_physical_address_width_fails_closed() {
        assert_eq!(
            validate_root_physical(0x1000, MIN_PHYSICAL_ADDRESS_BITS - 1),
            Err(RootValidationError::InvalidPhysicalAddressWidth)
        );
        assert_eq!(
            validate_root_physical(0x1000, MAX_PHYSICAL_ADDRESS_BITS + 1),
            Err(RootValidationError::InvalidPhysicalAddressWidth)
        );
    }

    #[test]
    fn cr3_value_is_split_into_root_and_low_flags() {
        assert_eq!(cr3_root_of(0x1000 | 0x8), 0x1000);
        assert_eq!(cr3_low_flags(0x1000 | 0x8), 0x8);
        assert_eq!(cr3_low_flags(0x1000), 0);
        // Reserved high bits are not part of the low CR3 control field.
        assert_eq!(cr3_low_flags(0x1000 | 0x8 | (1 << 60)), 0x8);
    }

    #[test]
    fn pcid_disabled_no_flush_clear_is_the_only_supported_policy() {
        assert_eq!(validate_tlb_flush_policy(0, 0x2000), Ok(()));
        assert_eq!(
            validate_tlb_flush_policy(0, 0x2000 | CR3_PWT | CR3_PCD),
            Ok(())
        );
        assert_eq!(
            validate_tlb_flush_policy(CR4_PCIDE, 0x2000),
            Err(TlbPolicyError::PcideEnabled)
        );
        assert_eq!(
            validate_tlb_flush_policy(0, 0x2000 | CR3_NO_FLUSH),
            Err(TlbPolicyError::NoFlushRequested)
        );
        // Reserved low and high fields must not reach a future CR3 write.
        assert_eq!(
            validate_tlb_flush_policy(0, 0x2000 | 1),
            Err(TlbPolicyError::ReservedCr3Bits)
        );
        assert_eq!(
            validate_tlb_flush_policy(0, 0x2000 | (1 << 52)),
            Err(TlbPolicyError::ReservedCr3Bits)
        );
        // PCIDE rejection is deterministic even if the no-flush bit is set.
        assert_eq!(
            validate_tlb_flush_policy(CR4_PCIDE, 0x2000 | CR3_NO_FLUSH),
            Err(TlbPolicyError::PcideEnabled)
        );
    }

    #[test]
    fn preconditions_reject_zero_and_noop_switches() {
        assert_eq!(
            check_activation_preconditions(0x1000, 0, 48, 0),
            Err(ActivationPreconditionError::InvalidTargetRoot(
                RootValidationError::ZeroRoot
            ))
        );
        // The current value may carry low flags; the no-op check uses roots.
        assert_eq!(
            check_activation_preconditions(0x1000 | 0x8, 0x1000, 48, 0),
            Err(ActivationPreconditionError::TargetEqualsCurrent)
        );
    }

    #[test]
    fn activation_preconditions_reject_unsupported_tlb_modes() {
        assert_eq!(
            check_activation_preconditions(0x1000, 0x2000, 48, CR4_PCIDE),
            Err(ActivationPreconditionError::InvalidTlbPolicy(
                TlbPolicyError::PcideEnabled
            ))
        );
        assert_eq!(
            check_activation_preconditions(0x1000, 0x2000 | CR3_NO_FLUSH, 48, 0),
            Err(ActivationPreconditionError::InvalidTlbPolicy(
                TlbPolicyError::NoFlushRequested
            ))
        );
    }

    #[test]
    fn activation_is_structurally_blocked_from_the_identity_image() {
        assert!(!identity_image_can_activate_kernel_half_root());
        assert_eq!(
            check_activation_preconditions(0x1000, 0x2000, 48, 0),
            Err(ActivationPreconditionError::IdentityImageCannotSwitch)
        );
    }

    #[test]
    fn bootstrap_flags_carry_no_global_bit() {
        let table_flags = PageFlags(BOOTSTRAP_TABLE_FLAGS);
        let leaf_flags = PageFlags(BOOTSTRAP_LEAF_FLAGS);
        assert!(!requires_pge_or_explicit_invalidation(table_flags));
        assert!(!requires_pge_or_explicit_invalidation(leaf_flags));
        assert_eq!(BOOTSTRAP_TABLE_FLAGS & PageFlags::GLOBAL.0, 0);
        assert_eq!(BOOTSTRAP_LEAF_FLAGS & PageFlags::GLOBAL.0, 0);
    }

    #[test]
    fn global_entries_are_flagged_as_requiring_explicit_invalidation() {
        assert!(requires_pge_or_explicit_invalidation(
            PageFlags::PRESENT.union(PageFlags::GLOBAL)
        ));
    }
}
