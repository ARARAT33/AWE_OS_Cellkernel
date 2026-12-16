
//! Transfer-plan validation behind the signed-image verifier.
//!
//! `secure_handoff` proves the payload bytes are the signed bytes, and
//! `kernel_image::plan_kernel_load` proves the payload is a bounded,
//! W^X-clean ELF64 image. Neither alone proves the image can be placed:
//! the planner checks virtual overlap only, so two segments could share a
//! physical range and clobber each other when copied, a segment could be
//! copied over loader-owned memory (BootInfo state, the verified image
//! buffer itself, the ExitBootServices map buffer), and the ELF entry
//! could disagree with the entry authenticated by the signed manifest.
//!
//! This module closes that gap as pure logic. It performs no memory
//! writes, no page-table changes, no ExitBootServices call and no control
//! transfer; it only decides whether a verified image has a placement
//! plan that is safe to execute later, and computes the physical entry
//! address and (when supplied) the validated initial stack top.

use crate::handoff::VerifiedImage;
use crate::kernel_image::{
    KernelImageError, KernelLoadPlan, MAX_LOADABLE_SEGMENTS, PAGE_SIZE, plan_kernel_load,
};

/// Smallest accepted initial kernel stack.
pub const MIN_STACK_BYTES: u64 = 16 * 1024;
/// Largest accepted initial kernel stack.
pub const MAX_STACK_BYTES: u64 = 1024 * 1024;

/// First physical address a kernel segment or the initial stack may
/// occupy. Everything below 1 MiB is legacy low memory (interrupt
/// vectors, BIOS data area, VGA framebuffer aperture at 0xA0000, option
/// ROMs and the system BIOS at 0xF0000): copying a segment there would
/// clobber firmware/legacy state and, for the VGA/ROM apertures, write
/// into device memory. The kernel image itself is linked at 1 MiB
/// (kernel-bin/linker.ld), so no legitimate placement is excluded.
pub const MIN_PHYSICAL_PLACEMENT: u64 = 0x0010_0000;

/// A candidate initial kernel stack region (physical, identity-mapped
/// during the transfer window).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackRegion {
    pub base: u64,
    pub size: u64,
    /// Base of the one-page guard immediately below `base`, when the
    /// region was selected from a loader-owned buffer. The guard page
    /// is not usable stack: transfer planning rejects any segment or
    /// reserved range overlapping it, so the copy step can never be
    /// planned over the page meant to catch a stack overflow. (It is
    /// not yet unmapped in page tables; no fault-on-overflow is
    /// claimed until the mapping step exists.)
    pub guard_base: Option<u64>,
}

impl StackRegion {
    pub const fn new(base: u64, size: u64) -> Self {
        Self {
            base,
            size,
            guard_base: None,
        }
    }

    /// Exclusive guard-page range `[guard_base, base)`, when present.
    pub const fn guard_range(&self) -> Option<(u64, u64)> {
        match self.guard_base {
            Some(guard) => Some((guard, self.base)),
            None => None,
        }
    }

    /// Initial stack pointer for a direct jump (not a call) to a
    /// System V x86_64 entry point: `top - 8`, so `rsp % 16 == 8` as
    /// at a function entry after a call pushed the return address.
    /// The 8-byte slot at the returned address is where the transfer
    /// step must write a return/halt address before jumping; nothing
    /// is written by this planning code. None when the top is not
    /// 16-byte aligned or too small to hold the slot.
    pub const fn initial_stack_pointer(&self) -> Option<u64> {
        match self.top() {
            Some(top) if top % 16 == 0 && self.size >= 8 => Some(top - 8),
            _ => None,
        }
    }

    /// Exclusive top of the stack, or None on overflow. The stack grows
    /// down from this address.
    pub const fn top(&self) -> Option<u64> {
        self.base.checked_add(self.size)
    }

    /// Select the usable stack region inside a loader-owned buffer.
    ///
    /// The buffer base is aligned up to a page boundary and the first
    /// usable page is left as a guard page below the stack, so a stack
    /// overflow faults into the guard instead of silently corrupting
    /// whatever precedes the buffer. The returned region is page aligned
    /// in base and size and within [MIN_STACK_BYTES, MAX_STACK_BYTES];
    /// anything else fails closed with the matching error. This selects
    /// and validates only — it writes no memory and switches no stack.
    pub fn from_loader_buffer(
        buffer_base: u64,
        buffer_len: u64,
    ) -> Result<StackRegion, TransferPlanError> {
        let buffer_end = buffer_base
            .checked_add(buffer_len)
            .ok_or(TransferPlanError::StackOverlap)?;
        let aligned_base = buffer_base
            .checked_add(PAGE_SIZE - 1)
            .map(|value| value & !(PAGE_SIZE - 1))
            .ok_or(TransferPlanError::StackOverlap)?;
        // Guard page below the usable stack.
        let stack_base = aligned_base
            .checked_add(PAGE_SIZE)
            .ok_or(TransferPlanError::StackOverlap)?;
        if stack_base >= buffer_end {
            return Err(TransferPlanError::StackTooSmall);
        }
        let size = (buffer_end - stack_base) & !(PAGE_SIZE - 1);
        if size < MIN_STACK_BYTES {
            return Err(TransferPlanError::StackTooSmall);
        }
        if size > MAX_STACK_BYTES {
            return Err(TransferPlanError::StackTooLarge);
        }
        if stack_base < MIN_PHYSICAL_PLACEMENT {
            return Err(TransferPlanError::StackLowMemory);
        }
        // The guard page itself must not sit in legacy low memory:
        // a stack at exactly 1 MiB would put its guard over the
        // system BIOS area, where it can neither fault nor be owned.
        if aligned_base < MIN_PHYSICAL_PLACEMENT {
            return Err(TransferPlanError::StackLowMemory);
        }
        Ok(StackRegion {
            base: stack_base,
            size,
            guard_base: Some(aligned_base),
        })
    }
}

/// Every way a verified image can fail transfer planning. Each variant
/// aborts the boot path; none is recoverable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferPlanError {
    /// The verified payload slice could not be recovered.
    PayloadMissing,
    /// The verified payload is not a plannable ELF64 kernel image.
    Elf(KernelImageError),
    /// The ELF entry point differs from the manifest-authenticated entry.
    EntryMismatch,
    /// A segment physical range overflows the address space.
    PhysicalOverflow,
    /// A segment physical range intersects legacy low memory below
    /// MIN_PHYSICAL_PLACEMENT.
    PhysicalLowMemory,
    /// Two segments overlap in physical memory and would clobber each
    /// other when copied, even though their virtual ranges are disjoint.
    PhysicalOverlap,
    /// A segment's physical and virtual addresses are not congruent
    /// modulo the page size, so it cannot be mapped as planned.
    PhysicalCongruenceViolation,
    /// A reserved (loader-owned) range is empty or overflows.
    ReservedRangeInvalid,
    /// A segment physical range overlaps loader-owned memory.
    ReservedOverlap,
    /// The stack is smaller than MIN_STACK_BYTES.
    StackTooSmall,
    /// The stack is larger than MAX_STACK_BYTES.
    StackTooLarge,
    /// The stack base or size is not page aligned.
    StackUnaligned,
    /// The stack overlaps a segment or a reserved range.
    StackOverlap,
    /// The stack intersects legacy low memory below
    /// MIN_PHYSICAL_PLACEMENT.
    StackLowMemory,
    /// A segment copy source lies outside the supplied payload, so the
    /// payload presented at copy time is not the payload that was planned.
    CopySourceOutOfBounds,
}

impl TransferPlanError {
    /// Stable serial marker suffix for each failure, for boot diagnosis.
    pub const fn reason(self) -> &'static str {
        match self {
            TransferPlanError::PayloadMissing => "PAYLOAD_MISSING",
            TransferPlanError::Elf(_) => "ELF_PLAN",
            TransferPlanError::EntryMismatch => "ENTRY_MISMATCH",
            TransferPlanError::PhysicalOverflow => "PHYSICAL_OVERFLOW",
            TransferPlanError::PhysicalLowMemory => "PHYSICAL_LOW_MEMORY",
            TransferPlanError::PhysicalOverlap => "PHYSICAL_OVERLAP",
            TransferPlanError::PhysicalCongruenceViolation => "PHYSICAL_CONGRUENCE",
            TransferPlanError::ReservedRangeInvalid => "RESERVED_INVALID",
            TransferPlanError::ReservedOverlap => "RESERVED_OVERLAP",
            TransferPlanError::StackTooSmall => "STACK_TOO_SMALL",
            TransferPlanError::StackTooLarge => "STACK_TOO_LARGE",
            TransferPlanError::StackUnaligned => "STACK_UNALIGNED",
            TransferPlanError::StackOverlap => "STACK_OVERLAP",
            TransferPlanError::StackLowMemory => "STACK_LOW_MEMORY",
            TransferPlanError::CopySourceOutOfBounds => "COPY_SOURCE_OOB",
        }
    }
}

/// A verified image with a validated placement plan. Holding this value
/// proves signature, ELF structure, entry binding, physical placement
/// and (when a stack was supplied) stack placement were all checked;
/// it still authorizes no memory write or jump by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferPlan {
    load_plan: KernelLoadPlan,
    entry_physical: u64,
    stack: Option<StackRegion>,
}

impl TransferPlan {
    /// The validated ELF load plan.
    pub const fn load_plan(&self) -> &KernelLoadPlan {
        &self.load_plan
    }

    /// Entry point as authenticated by the manifest and confirmed in ELF.
    pub const fn entry_virtual(&self) -> u64 {
        self.load_plan.entry()
    }

    /// Physical address of the entry point under the placement plan.
    pub const fn entry_physical(&self) -> u64 {
        self.entry_physical
    }

    /// Validated initial stack region, when one was supplied. Callers
    /// must include this range in the ExitBootServices required ranges
    /// so firmware memory-map coverage proves it survives the transition.
    pub const fn stack_region(&self) -> Option<StackRegion> {
        self.stack
    }

    /// Validated initial stack top, when a stack region was supplied.
    pub const fn stack_top(&self) -> Option<u64> {
        match self.stack {
            Some(stack) => stack.top(),
            None => None,
        }
    }

    /// Initial stack pointer for the eventual direct jump to the
    /// entry point (see `StackRegion::initial_stack_pointer`), when
    /// a stack region was supplied. Planning only: no stack switch,
    /// return-slot write or jump is performed or claimed here.
    pub const fn initial_stack_pointer(&self) -> Option<u64> {
        match self.stack {
            Some(stack) => stack.initial_stack_pointer(),
            None => None,
        }
    }

    /// Derive the bounded segment-copy steps for this validated plan.
    ///
    /// Each step copies `copy_bytes` from `source_offset` in the verified
    /// payload to `destination_physical`, then zeroes `zero_bytes` of BSS
    /// immediately after it. The payload length is re-checked here so a
    /// payload swapped between planning and copying fails closed instead
    /// of reading out of bounds. This only computes the steps; it performs
    /// no memory writes. Executing them (after ExitBootServices, with the
    /// destination ranges known free) is a later, separately gated step.
    pub fn copy_steps(
        &self,
        payload_len: u64,
    ) -> Result<([SegmentCopy; MAX_LOADABLE_SEGMENTS], usize), TransferPlanError> {
        let mut steps = [SegmentCopy::EMPTY; MAX_LOADABLE_SEGMENTS];
        let segments = self.load_plan.segments();
        for (index, segment) in segments.iter().enumerate() {
            let source_end = segment
                .file_offset
                .checked_add(segment.file_size)
                .ok_or(TransferPlanError::CopySourceOutOfBounds)?;
            if source_end > payload_len || segment.memory_size < segment.file_size {
                return Err(TransferPlanError::CopySourceOutOfBounds);
            }
            segment
                .physical_address
                .checked_add(segment.memory_size)
                .ok_or(TransferPlanError::PhysicalOverflow)?;
            steps[index] = SegmentCopy {
                source_offset: segment.file_offset,
                destination_physical: segment.physical_address,
                copy_bytes: segment.file_size,
                zero_bytes: segment.memory_size - segment.file_size,
            };
        }
        Ok((steps, segments.len()))
    }
}

/// One validated segment-copy step: copy, then zero-fill the BSS tail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentCopy {
    pub source_offset: u64,
    pub destination_physical: u64,
    pub copy_bytes: u64,
    pub zero_bytes: u64,
}

impl SegmentCopy {
    pub const EMPTY: Self = Self {
        source_offset: 0,
        destination_physical: 0,
        copy_bytes: 0,
        zero_bytes: 0,
    };

    /// Exclusive physical end of copy + zero-fill, or None on overflow.
    pub const fn destination_end(&self) -> Option<u64> {
        match self.destination_physical.checked_add(self.copy_bytes) {
            Some(end) => end.checked_add(self.zero_bytes),
            None => None,
        }
    }
}

fn ranges_overlap(a_base: u64, a_end: u64, b_base: u64, b_end: u64) -> bool {
    a_base < b_end && b_base < a_end
}

/// Plan the transfer of a verified image, or fail closed.
///
/// `reserved` lists loader-owned physical ranges (base, length) that the
/// kernel copy must never overwrite. `stack`, when supplied, is validated
/// against every segment and reserved range.
pub fn plan_verified_transfer(
    verified: &VerifiedImage<'_>,
    reserved: &[(u64, u64)],
    stack: Option<StackRegion>,
) -> Result<TransferPlan, TransferPlanError> {
    let payload = verified
        .verified_payload()
        .ok_or(TransferPlanError::PayloadMissing)?;
    plan_transfer_payload(payload, verified.kernel_entry(), reserved, stack)
}

fn plan_transfer_payload(
    payload: &[u8],
    manifest_entry: u64,
    reserved: &[(u64, u64)],
    stack: Option<StackRegion>,
) -> Result<TransferPlan, TransferPlanError> {
    let load_plan = plan_kernel_load(payload).map_err(TransferPlanError::Elf)?;
    if load_plan.entry() != manifest_entry {
        return Err(TransferPlanError::EntryMismatch);
    }

    let mut reserved_ends = [(0u64, 0u64); 16];
    if reserved.len() > reserved_ends.len() {
        return Err(TransferPlanError::ReservedRangeInvalid);
    }
    for (index, &(base, length)) in reserved.iter().enumerate() {
        if length == 0 {
            return Err(TransferPlanError::ReservedRangeInvalid);
        }
        let end = base
            .checked_add(length)
            .ok_or(TransferPlanError::ReservedRangeInvalid)?;
        reserved_ends[index] = (base, end);
    }
    let reserved_ranges = &reserved_ends[..reserved.len()];

    let segments = load_plan.segments();
    for (index, segment) in segments.iter().enumerate() {
        let physical_end = segment
            .physical_address
            .checked_add(segment.memory_size)
            .ok_or(TransferPlanError::PhysicalOverflow)?;
        if segment.physical_address < MIN_PHYSICAL_PLACEMENT {
            return Err(TransferPlanError::PhysicalLowMemory);
        }
        if (segment.virtual_address & (PAGE_SIZE - 1))
            != (segment.physical_address & (PAGE_SIZE - 1))
        {
            return Err(TransferPlanError::PhysicalCongruenceViolation);
        }
        for other in &segments[..index] {
            let other_end = other
                .physical_address
                .checked_add(other.memory_size)
                .ok_or(TransferPlanError::PhysicalOverflow)?;
            if ranges_overlap(
                segment.physical_address,
                physical_end,
                other.physical_address,
                other_end,
            ) {
                return Err(TransferPlanError::PhysicalOverlap);
            }
        }
        for &(base, end) in reserved_ranges {
            if ranges_overlap(segment.physical_address, physical_end, base, end) {
                return Err(TransferPlanError::ReservedOverlap);
            }
        }
    }

    // The planner already proved the entry is inside an executable
    // segment; translate it to its physical address under this plan.
    let entry = load_plan.entry();
    let mut entry_physical = None;
    for segment in segments {
        if segment.executable && segment.contains_virtual(entry) {
            entry_physical = segment
                .physical_address
                .checked_add(entry - segment.virtual_address);
            break;
        }
    }
    let entry_physical = entry_physical.ok_or(TransferPlanError::PhysicalOverflow)?;

    let stack = match stack {
        None => None,
        Some(stack) => {
            if stack.size < MIN_STACK_BYTES {
                return Err(TransferPlanError::StackTooSmall);
            }
            if stack.size > MAX_STACK_BYTES {
                return Err(TransferPlanError::StackTooLarge);
            }
            if stack.base & (PAGE_SIZE - 1) != 0 || stack.size & (PAGE_SIZE - 1) != 0 {
                return Err(TransferPlanError::StackUnaligned);
            }
            if stack.base < MIN_PHYSICAL_PLACEMENT {
                return Err(TransferPlanError::StackLowMemory);
            }
            let top = stack.top().ok_or(TransferPlanError::StackOverlap)?;
            if stack.initial_stack_pointer().is_none() {
                return Err(TransferPlanError::StackUnaligned);
            }
            // A present guard must be exactly the page below the stack,
            // outside legacy low memory, and overlapped by nothing:
            // a segment copied over it would silently remove the
            // overflow guard the selection promised.
            let guard = match stack.guard_base {
                None => None,
                Some(guard) => {
                    if guard.checked_add(PAGE_SIZE) != Some(stack.base) {
                        return Err(TransferPlanError::StackUnaligned);
                    }
                    if guard < MIN_PHYSICAL_PLACEMENT {
                        return Err(TransferPlanError::StackLowMemory);
                    }
                    Some((guard, stack.base))
                }
            };
            for segment in segments {
                let physical_end = segment
                    .physical_address
                    .checked_add(segment.memory_size)
                    .ok_or(TransferPlanError::PhysicalOverflow)?;
                let virtual_end = segment
                    .memory_end()
                    .ok_or(TransferPlanError::PhysicalOverflow)?;
                if ranges_overlap(stack.base, top, segment.physical_address, physical_end)
                    || ranges_overlap(stack.base, top, segment.virtual_address, virtual_end)
                {
                    return Err(TransferPlanError::StackOverlap);
                }
                if let Some((guard_base, guard_end)) = guard {
                    if ranges_overlap(
                        guard_base,
                        guard_end,
                        segment.physical_address,
                        physical_end,
                    ) || ranges_overlap(
                        guard_base,
                        guard_end,
                        segment.virtual_address,
                        virtual_end,
                    ) {
                        return Err(TransferPlanError::StackOverlap);
                    }
                }
            }
            for &(base, end) in reserved_ranges {
                if ranges_overlap(stack.base, top, base, end) {
                    return Err(TransferPlanError::StackOverlap);
                }
                if let Some((guard_base, guard_end)) = guard {
                    if ranges_overlap(guard_base, guard_end, base, end) {
                        return Err(TransferPlanError::StackOverlap);
                    }
                }
            }
            Some(stack)
        }
    };

    Ok(TransferPlan {
        load_plan,
        entry_physical,
        stack,
    })
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::kernel_image::{PF_R, PF_W, PF_X};
    use std::vec;
    use std::vec::Vec;

    const TEXT_VADDR: u64 = 0xffff_ffff_8010_0000;
    const TEXT_PADDR: u64 = 0x0010_0000;
    const ENTRY: u64 = TEXT_VADDR + 0x10;

    struct Seg {
        vaddr: u64,
        paddr: u64,
        flags: u32,
        memory_size: u64,
    }

    fn elf(entry: u64, segments: &[Seg]) -> Vec<u8> {
        let header_size = 64usize;
        let ph_size = 56usize;
        let data_start = header_size + ph_size * segments.len();
        let mut image = vec![0u8; data_start + 0x100 * segments.len()];
        image[..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
        image[4] = 2; // ELFCLASS64
        image[5] = 1; // little-endian
        image[6] = 1; // version
        image[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
        image[18..20].copy_from_slice(&62u16.to_le_bytes()); // EM_X86_64
        image[24..32].copy_from_slice(&entry.to_le_bytes());
        image[32..40].copy_from_slice(&(header_size as u64).to_le_bytes());
        image[54..56].copy_from_slice(&(ph_size as u16).to_le_bytes());
        image[56..58].copy_from_slice(&(segments.len() as u16).to_le_bytes());
        for (index, segment) in segments.iter().enumerate() {
            let at = header_size + index * ph_size;
            let offset = (data_start + index * 0x100) as u64;
            image[at..at + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
            image[at + 4..at + 8].copy_from_slice(&segment.flags.to_le_bytes());
            image[at + 8..at + 16].copy_from_slice(&offset.to_le_bytes());
            image[at + 16..at + 24].copy_from_slice(&segment.vaddr.to_le_bytes());
            image[at + 24..at + 32].copy_from_slice(&segment.paddr.to_le_bytes());
            image[at + 32..at + 40].copy_from_slice(&0x100u64.to_le_bytes());
            image[at + 40..at + 48].copy_from_slice(&segment.memory_size.to_le_bytes());
            // align = 0: planner congruence is exercised in kernel_image
            // tests; here physical/virtual congruence is what matters.
            image[at + 48..at + 56].copy_from_slice(&0u64.to_le_bytes());
        }
        image
    }

    fn default_segments() -> [Seg; 2] {
        [
            Seg {
                vaddr: TEXT_VADDR,
                paddr: TEXT_PADDR,
                flags: PF_R | PF_X,
                memory_size: 0x1000,
            },
            Seg {
                vaddr: TEXT_VADDR + 0x2000,
                paddr: TEXT_PADDR + 0x2000,
                flags: PF_R | PF_W,
                memory_size: 0x1000,
            },
        ]
    }

    #[test]
    fn valid_image_plans_with_physical_entry_and_stack_top() {
        let image = elf(ENTRY, &default_segments());
        let reserved = [(0x0008_0000, 0x1_0000)];
        let stack = StackRegion::new(0x0020_0000, 64 * 1024);
        let plan = plan_transfer_payload(&image, ENTRY, &reserved, Some(stack)).unwrap();
        assert_eq!(plan.entry_virtual(), ENTRY);
        assert_eq!(plan.entry_physical(), TEXT_PADDR + 0x10);
        assert_eq!(plan.stack_top(), Some(0x0020_0000 + 64 * 1024));
        assert_eq!(plan.load_plan().segments().len(), 2);
    }

    #[test]
    fn elf_entry_must_match_manifest_entry() {
        let image = elf(ENTRY, &default_segments());
        assert_eq!(
            plan_transfer_payload(&image, ENTRY + 0x20, &[], None),
            Err(TransferPlanError::EntryMismatch)
        );
    }

    #[test]
    fn physically_overlapping_segments_are_rejected() {
        let mut segments = default_segments();
        // Congruent with its vaddr (page-aligned) yet overlapping segment 0,
        // so PhysicalOverlap — not the congruence check — rejects it.
        segments[1].paddr = TEXT_PADDR;
        let image = elf(ENTRY, &segments);
        assert_eq!(
            plan_transfer_payload(&image, ENTRY, &[], None),
            Err(TransferPlanError::PhysicalOverlap)
        );
    }

    #[test]
    fn segment_over_loader_memory_is_rejected() {
        let image = elf(ENTRY, &default_segments());
        let reserved = [(TEXT_PADDR + 0x2000, 0x1000)];
        assert_eq!(
            plan_transfer_payload(&image, ENTRY, &reserved, None),
            Err(TransferPlanError::ReservedOverlap)
        );
    }

    #[test]
    fn physical_congruence_violation_is_rejected() {
        let mut segments = default_segments();
        segments[0].paddr = TEXT_PADDR + 0x10;
        let image = elf(ENTRY, &segments);
        assert_eq!(
            plan_transfer_payload(&image, ENTRY, &[], None),
            Err(TransferPlanError::PhysicalCongruenceViolation)
        );
    }

    #[test]
    fn invalid_reserved_ranges_are_rejected() {
        let image = elf(ENTRY, &default_segments());
        assert_eq!(
            plan_transfer_payload(&image, ENTRY, &[(0x1000, 0)], None),
            Err(TransferPlanError::ReservedRangeInvalid)
        );
        assert_eq!(
            plan_transfer_payload(&image, ENTRY, &[(u64::MAX - 0x100, 0x1000)], None),
            Err(TransferPlanError::ReservedRangeInvalid)
        );
    }

    #[test]
    fn stack_bounds_alignment_and_overlap_are_enforced() {
        let image = elf(ENTRY, &default_segments());
        assert_eq!(
            plan_transfer_payload(
                &image,
                ENTRY,
                &[],
                Some(StackRegion::new(0x20_0000, 0x1000))
            ),
            Err(TransferPlanError::StackTooSmall)
        );
        assert_eq!(
            plan_transfer_payload(
                &image,
                ENTRY,
                &[],
                Some(StackRegion::new(0x20_0000, MAX_STACK_BYTES + PAGE_SIZE))
            ),
            Err(TransferPlanError::StackTooLarge)
        );
        assert_eq!(
            plan_transfer_payload(
                &image,
                ENTRY,
                &[],
                Some(StackRegion::new(0x20_0010, 0x1_0000))
            ),
            Err(TransferPlanError::StackUnaligned)
        );
        // Stack placed over the data segment's physical range.
        assert_eq!(
            plan_transfer_payload(
                &image,
                ENTRY,
                &[],
                Some(StackRegion::new(TEXT_PADDR, 0x1_0000))
            ),
            Err(TransferPlanError::StackOverlap)
        );
    }

    #[test]
    fn non_elf_payload_is_rejected_as_elf_error() {
        let payload = [0u8; 64];
        assert_eq!(
            plan_transfer_payload(&payload, ENTRY, &[], None),
            Err(TransferPlanError::Elf(KernelImageError::BadMagic))
        );
    }

    #[test]
    fn copy_steps_cover_copy_and_bss_zero_fill() {
        let image = elf(ENTRY, &default_segments());
        let plan = plan_transfer_payload(&image, ENTRY, &[], None).unwrap();
        let (steps, count) = plan.copy_steps(image.len() as u64).unwrap();
        assert_eq!(count, 2);
        // Fixture segments: file_size 0x100, memory_size 0x1000.
        assert_eq!(steps[0].destination_physical, TEXT_PADDR);
        assert_eq!(steps[0].copy_bytes, 0x100);
        assert_eq!(steps[0].zero_bytes, 0xf00);
        assert_eq!(steps[0].destination_end(), Some(TEXT_PADDR + 0x1000));
        assert_eq!(steps[1].destination_physical, TEXT_PADDR + 0x2000);
        assert!(steps[0].source_offset < steps[1].source_offset);
    }

    #[test]
    fn loader_buffer_stack_selection_leaves_guard_page() {
        // Page-aligned 64 KiB buffer: first page is the guard, the rest
        // is the usable stack.
        let stack = StackRegion::from_loader_buffer(0x0020_0000, 64 * 1024).unwrap();
        assert_eq!(stack.base, 0x0020_0000 + PAGE_SIZE);
        assert_eq!(stack.size, 64 * 1024 - PAGE_SIZE);
        assert_eq!(stack.top(), Some(0x0020_0000 + 64 * 1024));
        // Unaligned base is aligned up before the guard page is taken.
        let stack = StackRegion::from_loader_buffer(0x0020_0010, 64 * 1024).unwrap();
        assert_eq!(stack.base, 0x0020_0000 + 2 * PAGE_SIZE);
        assert_eq!(stack.size & (PAGE_SIZE - 1), 0);
    }

    #[test]
    fn loader_buffer_stack_selection_fails_closed() {
        // Guard page + minimum stack does not fit.
        assert_eq!(
            StackRegion::from_loader_buffer(0x0020_0000, MIN_STACK_BYTES),
            Err(TransferPlanError::StackTooSmall)
        );
        assert_eq!(
            StackRegion::from_loader_buffer(0x0020_0000, 0),
            Err(TransferPlanError::StackTooSmall)
        );
        assert_eq!(
            StackRegion::from_loader_buffer(0x0020_0000, MAX_STACK_BYTES + 2 * PAGE_SIZE),
            Err(TransferPlanError::StackTooLarge)
        );
        assert_eq!(
            StackRegion::from_loader_buffer(u64::MAX - 0x100, 0x1_0000),
            Err(TransferPlanError::StackOverlap)
        );
    }

    #[test]
    fn plan_exposes_validated_stack_region_for_ebs_coverage() {
        let image = elf(ENTRY, &default_segments());
        let stack = StackRegion::from_loader_buffer(0x0020_0000, 64 * 1024).unwrap();
        let plan = plan_transfer_payload(&image, ENTRY, &[], Some(stack)).unwrap();
        assert_eq!(plan.stack_region(), Some(stack));
        let plan = plan_transfer_payload(&image, ENTRY, &[], None).unwrap();
        assert_eq!(plan.stack_region(), None);
        assert_eq!(plan.stack_top(), None);
    }

    #[test]
    fn segment_in_legacy_low_memory_is_rejected() {
        // Physical 0 (IVT/BDA) and the VGA aperture are page-congruent
        // with the fixture vaddr, so only the low-memory rule rejects
        // them; placement at exactly 1 MiB (the linker base) is valid
        // and covered by the default fixture.
        for paddr in [
            0,
            0x0008_0000,
            0x000a_0000,
            MIN_PHYSICAL_PLACEMENT - PAGE_SIZE,
        ] {
            let mut segments = default_segments();
            segments[0].paddr = paddr;
            let image = elf(ENTRY, &segments);
            assert_eq!(
                plan_transfer_payload(&image, ENTRY, &[], None),
                Err(TransferPlanError::PhysicalLowMemory),
                "paddr {paddr:#x} must be rejected"
            );
        }
    }

    #[test]
    fn stack_in_legacy_low_memory_is_rejected() {
        let image = elf(ENTRY, &default_segments());
        assert_eq!(
            plan_transfer_payload(
                &image,
                ENTRY,
                &[],
                Some(StackRegion::new(0x0008_0000, 0x1_0000))
            ),
            Err(TransferPlanError::StackLowMemory)
        );
        // Selection from a low loader buffer fails the same way instead
        // of handing back a stack the planner would reject later.
        assert_eq!(
            StackRegion::from_loader_buffer(0x0008_0000, 64 * 1024),
            Err(TransferPlanError::StackLowMemory)
        );
        assert_eq!(
            TransferPlanError::PhysicalLowMemory.reason(),
            "PHYSICAL_LOW_MEMORY"
        );
        assert_eq!(
            TransferPlanError::StackLowMemory.reason(),
            "STACK_LOW_MEMORY"
        );
    }

    #[test]
    fn guard_page_is_protected_from_segments_and_reserved_ranges() {
        let image = elf(ENTRY, &default_segments());
        // Buffer at 0x1ff000: guard page [0x1ff000, 0x200000), stack above.
        let stack = StackRegion::from_loader_buffer(0x001f_f000, 64 * 1024).unwrap();
        assert_eq!(stack.guard_range(), Some((0x001f_f000, 0x0020_0000)));
        assert!(plan_transfer_payload(&image, ENTRY, &[], Some(stack)).is_ok());
        // A reserved range over only the guard page is still rejected.
        assert_eq!(
            plan_transfer_payload(&image, ENTRY, &[(0x001f_f000, PAGE_SIZE)], Some(stack)),
            Err(TransferPlanError::StackOverlap)
        );
        // A segment whose physical range covers the guard page (but not
        // the stack itself) is rejected: data segment moved onto guard.
        let mut segments = default_segments();
        segments[1].paddr = 0x001f_f000;
        let image = elf(ENTRY, &segments);
        assert_eq!(
            plan_transfer_payload(&image, ENTRY, &[], Some(stack)),
            Err(TransferPlanError::StackOverlap)
        );
        // Guard page in legacy low memory (stack at exactly 1 MiB) and
        // a hand-built guard that is not the page below the stack both
        // fail closed.
        assert_eq!(
            StackRegion::from_loader_buffer(MIN_PHYSICAL_PLACEMENT - PAGE_SIZE, 64 * 1024),
            Err(TransferPlanError::StackLowMemory)
        );
        let bogus = StackRegion {
            base: 0x0020_0000,
            size: 64 * 1024,
            guard_base: Some(0x0010_0000),
        };
        let image = elf(ENTRY, &default_segments());
        assert_eq!(
            plan_transfer_payload(&image, ENTRY, &[], Some(bogus)),
            Err(TransferPlanError::StackUnaligned)
        );
    }

    #[test]
    fn initial_stack_pointer_matches_sysv_entry_alignment() {
        let stack = StackRegion::from_loader_buffer(0x0020_0000, 64 * 1024).unwrap();
        let rsp = stack.initial_stack_pointer().unwrap();
        assert_eq!(rsp, 0x0020_0000 + 64 * 1024 - 8);
        assert_eq!(rsp % 16, 8);
        let image = elf(ENTRY, &default_segments());
        let plan = plan_transfer_payload(&image, ENTRY, &[], Some(stack)).unwrap();
        assert_eq!(plan.initial_stack_pointer(), Some(rsp));
        let plan = plan_transfer_payload(&image, ENTRY, &[], None).unwrap();
        assert_eq!(plan.initial_stack_pointer(), None);
    }

    #[test]
    fn copy_steps_reject_swapped_shorter_payload() {
        let image = elf(ENTRY, &default_segments());
        let plan = plan_transfer_payload(&image, ENTRY, &[], None).unwrap();
        assert_eq!(
            plan.copy_steps(64),
            Err(TransferPlanError::CopySourceOutOfBounds)
        );
    }
}
