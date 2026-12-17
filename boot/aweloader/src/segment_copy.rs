//! Segment-copy execution over an abstract physical-memory sink.
//!
//! `transfer_plan::TransferPlan::copy_steps` derives validated copy+BSS
//! steps; this module executes them against a `PhysicalMemory`
//! abstraction so the logic is testable without hardware. The UEFI
//! entry executes it against identity-mapped physical memory only
//! after ExitBootServices, with destination ranges proven conventional
//! in the final firmware map.
//!
//! Safety contract: every step is re-validated (source bounds against
//! the actual payload, destination overflow, pairwise destination
//! overlap including BSS tails, nonempty) BEFORE the first write, so a
//! rejected plan writes nothing. A memory fault mid-execution can
//! leave earlier steps written; the error names the failing step and
//! the caller must not transfer control after any error.

use crate::kernel_image::MAX_LOADABLE_SEGMENTS;
use crate::transfer_plan::{MIN_PHYSICAL_PLACEMENT, SegmentCopy};

/// Destination physical memory. Implementations must write exactly
/// `bytes.len()` bytes at `physical` or fail without partial writes
/// for that call, and zero exactly `length` bytes likewise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicalMemoryError {
    /// The physical address or extent could not be safely accessed.
    AccessFailed,
}

pub trait PhysicalMemory {
    fn write(&mut self, physical: u64, bytes: &[u8]) -> Result<(), PhysicalMemoryError>;
    fn zero(&mut self, physical: u64, length: u64) -> Result<(), PhysicalMemoryError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyExecError {
    /// No steps were supplied; an empty kernel image is never valid.
    EmptyPlan,
    /// More steps than the load planner can ever produce; the pairwise
    /// overlap check is only bounded work under this cap.
    TooManySteps,
    /// A step's destination intersects legacy low memory below
    /// MIN_PHYSICAL_PLACEMENT.
    DestinationLowMemory { step: usize },
    /// Copy/zero totals overflowed u64 accounting.
    ReportOverflow,
    /// A step's source range lies outside the payload.
    SourceOutOfBounds { step: usize },
    /// A step's destination range overflows the address space.
    DestinationOverflow { step: usize },
    /// A step copies and zeroes nothing.
    EmptyStep { step: usize },
    /// Two steps' destination ranges (copy + BSS) overlap.
    OverlappingSteps { first: usize, second: usize },
    /// The memory sink faulted during this step; earlier steps may
    /// already be written. Control must not transfer.
    MemoryFault { step: usize },
}

impl CopyExecError {
    pub const fn reason(self) -> &'static str {
        match self {
            CopyExecError::EmptyPlan => "COPY_EMPTY_PLAN",
            CopyExecError::TooManySteps => "COPY_TOO_MANY_STEPS",
            CopyExecError::DestinationLowMemory { .. } => "COPY_DEST_LOW_MEMORY",
            CopyExecError::ReportOverflow => "COPY_REPORT_OVERFLOW",
            CopyExecError::SourceOutOfBounds { .. } => "COPY_SOURCE_OOB",
            CopyExecError::DestinationOverflow { .. } => "COPY_DEST_OVERFLOW",
            CopyExecError::EmptyStep { .. } => "COPY_EMPTY_STEP",
            CopyExecError::OverlappingSteps { .. } => "COPY_OVERLAP",
            CopyExecError::MemoryFault { .. } => "COPY_MEMORY_FAULT",
        }
    }
}

/// What a successful execution actually wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyReport {
    pub steps_executed: usize,
    pub bytes_copied: u64,
    pub bytes_zeroed: u64,
}

/// Validate all steps, then execute copy+zero for each in order.
///
/// Fail-closed and panic-free on caller-supplied steps: the step count
/// is capped at what the load planner can produce (so the pairwise
/// overlap check is bounded work), destinations in legacy low memory
/// are rejected even if a caller bypassed transfer planning, and every
/// arithmetic step (source slicing, zero-fill start, report totals) is
/// checked instead of relying on an earlier validation having made an
/// `expect` or an unchecked `+` unreachable.
pub fn execute_copy_steps<M: PhysicalMemory>(
    steps: &[SegmentCopy],
    payload: &[u8],
    memory: &mut M,
) -> Result<CopyReport, CopyExecError> {
    if steps.is_empty() {
        return Err(CopyExecError::EmptyPlan);
    }
    if steps.len() > MAX_LOADABLE_SEGMENTS {
        return Err(CopyExecError::TooManySteps);
    }
    // Pre-validate everything before the first write.
    let mut ends = [0u64; MAX_LOADABLE_SEGMENTS];
    let mut total_copied = 0u64;
    let mut total_zeroed = 0u64;
    for (index, step) in steps.iter().enumerate() {
        if step.copy_bytes == 0 && step.zero_bytes == 0 {
            return Err(CopyExecError::EmptyStep { step: index });
        }
        if step.destination_physical < MIN_PHYSICAL_PLACEMENT {
            return Err(CopyExecError::DestinationLowMemory { step: index });
        }
        let source_end = step
            .source_offset
            .checked_add(step.copy_bytes)
            .ok_or(CopyExecError::SourceOutOfBounds { step: index })?;
        if source_end > payload.len() as u64 {
            return Err(CopyExecError::SourceOutOfBounds { step: index });
        }
        ends[index] = step
            .destination_end()
            .ok_or(CopyExecError::DestinationOverflow { step: index })?;
        total_copied = total_copied
            .checked_add(step.copy_bytes)
            .ok_or(CopyExecError::ReportOverflow)?;
        total_zeroed = total_zeroed
            .checked_add(step.zero_bytes)
            .ok_or(CopyExecError::ReportOverflow)?;
    }
    for first in 0..steps.len() {
        for second in first + 1..steps.len() {
            if steps[first].destination_physical < ends[second]
                && steps[second].destination_physical < ends[first]
            {
                return Err(CopyExecError::OverlappingSteps { first, second });
            }
        }
    }

    for (index, step) in steps.iter().enumerate() {
        if step.copy_bytes > 0 {
            let start = usize::try_from(step.source_offset)
                .map_err(|_| CopyExecError::SourceOutOfBounds { step: index })?;
            let end = usize::try_from(step.source_offset + step.copy_bytes)
                .map_err(|_| CopyExecError::SourceOutOfBounds { step: index })?;
            let bytes = payload
                .get(start..end)
                .ok_or(CopyExecError::SourceOutOfBounds { step: index })?;
            memory
                .write(step.destination_physical, bytes)
                .map_err(|_| CopyExecError::MemoryFault { step: index })?;
        }
        if step.zero_bytes > 0 {
            let zero_start = step
                .destination_physical
                .checked_add(step.copy_bytes)
                .ok_or(CopyExecError::DestinationOverflow { step: index })?;
            memory
                .zero(zero_start, step.zero_bytes)
                .map_err(|_| CopyExecError::MemoryFault { step: index })?;
        }
    }
    Ok(CopyReport {
        steps_executed: steps.len(),
        bytes_copied: total_copied,
        bytes_zeroed: total_zeroed,
    })
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// Flat test memory based at `base`; faults outside its window or
    /// after `fault_after_writes` successful calls when set.
    struct TestMemory {
        base: u64,
        bytes: Vec<u8>,
        writes: usize,
        fault_after_writes: Option<usize>,
    }

    impl TestMemory {
        fn new(base: u64, size: usize) -> Self {
            Self {
                base,
                bytes: vec![0xee; size],
                writes: 0,
                fault_after_writes: None,
            }
        }
        fn window(
            &mut self,
            physical: u64,
            length: u64,
        ) -> Result<usize, PhysicalMemoryError> {
            if self.fault_after_writes == Some(self.writes) {
                return Err(PhysicalMemoryError::AccessFailed);
            }
            let offset = physical
                .checked_sub(self.base)
                .ok_or(PhysicalMemoryError::AccessFailed)? as usize;
            let end = offset
                .checked_add(length as usize)
                .ok_or(PhysicalMemoryError::AccessFailed)?;
            if end > self.bytes.len() {
                return Err(PhysicalMemoryError::AccessFailed);
            }
            self.writes += 1;
            Ok(offset)
        }
    }

    impl PhysicalMemory for TestMemory {
        fn write(
            &mut self,
            physical: u64,
            bytes: &[u8],
        ) -> Result<(), PhysicalMemoryError> {
            let offset = self.window(physical, bytes.len() as u64)?;
            self.bytes[offset..offset + bytes.len()].copy_from_slice(bytes);
            Ok(())
        }
        fn zero(
            &mut self,
            physical: u64,
            length: u64,
        ) -> Result<(), PhysicalMemoryError> {
            let offset = self.window(physical, length)?;
            for byte in &mut self.bytes[offset..offset + length as usize] {
                *byte = 0;
            }
            Ok(())
        }
    }

    fn step(source: u64, dest: u64, copy: u64, zero: u64) -> SegmentCopy {
        SegmentCopy {
            source_offset: source,
            destination_physical: dest,
            copy_bytes: copy,
            zero_bytes: zero,
        }
    }

    #[test]
    fn executes_copy_and_bss_zero() {
        let payload = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let steps = [step(0, 0x10_0000, 4, 4), step(4, 0x10_1000, 4, 0)];
        let mut memory = TestMemory::new(0x10_0000, 0x2000);
        let report = execute_copy_steps(&steps, &payload, &mut memory).unwrap();
        assert_eq!(report.steps_executed, 2);
        assert_eq!(report.bytes_copied, 8);
        assert_eq!(report.bytes_zeroed, 4);
        assert_eq!(&memory.bytes[0..8], &[1, 2, 3, 4, 0, 0, 0, 0]);
        assert_eq!(&memory.bytes[0x1000..0x1004], &[5, 6, 7, 8]);
    }

    #[test]
    fn invalid_plan_writes_nothing() {
        let payload = [1u8; 8];
        let mut memory = TestMemory::new(0x10_0000, 0x1000);
        // Second step out of bounds: first step must not execute.
        let steps = [step(0, 0x10_0000, 4, 0), step(6, 0x10_0100, 4, 0)];
        assert_eq!(
            execute_copy_steps(&steps, &payload, &mut memory),
            Err(CopyExecError::SourceOutOfBounds { step: 1 })
        );
        assert_eq!(memory.writes, 0);
        // Overlapping destinations including BSS tail.
        let steps = [step(0, 0x10_0000, 4, 8), step(4, 0x10_0008, 4, 0)];
        assert_eq!(
            execute_copy_steps(&steps, &payload, &mut memory),
            Err(CopyExecError::OverlappingSteps {
                first: 0,
                second: 1
            })
        );
        assert_eq!(memory.writes, 0);
        assert_eq!(
            execute_copy_steps(&[], &payload, &mut memory),
            Err(CopyExecError::EmptyPlan)
        );
        assert_eq!(
            execute_copy_steps(&[step(0, 0x10_0000, 0, 0)], &payload, &mut memory),
            Err(CopyExecError::EmptyStep { step: 0 })
        );
        assert_eq!(
            execute_copy_steps(&[step(0, u64::MAX - 2, 4, 0)], &payload, &mut memory),
            Err(CopyExecError::DestinationOverflow { step: 0 })
        );
        assert_eq!(memory.writes, 0);
    }

    #[test]
    fn low_memory_destination_and_unbounded_plan_write_nothing() {
        let payload = [1u8; 8];
        let mut memory = TestMemory::new(0x10_0000, 0x1000);
        // Destination 0 / VGA aperture, bypassing transfer planning.
        for dest in [0, 0x000a_0000, MIN_PHYSICAL_PLACEMENT - 4] {
            assert_eq!(
                execute_copy_steps(&[step(0, dest, 4, 0)], &payload, &mut memory),
                Err(CopyExecError::DestinationLowMemory { step: 0 })
            );
        }
        // More steps than the planner can produce: rejected before the
        // pairwise overlap check, so validation work stays bounded.
        let many = [step(0, 0x10_0000, 1, 0); MAX_LOADABLE_SEGMENTS + 1];
        assert_eq!(
            execute_copy_steps(&many, &payload, &mut memory),
            Err(CopyExecError::TooManySteps)
        );
        assert_eq!(memory.writes, 0);
        assert_eq!(CopyExecError::TooManySteps.reason(), "COPY_TOO_MANY_STEPS");
    }

    #[test]
    fn memory_fault_names_step_and_stops() {
        let payload = [1u8; 8];
        let steps = [step(0, 0x10_0000, 4, 0), step(4, 0x10_0100, 4, 0)];
        let mut memory = TestMemory::new(0x10_0000, 0x1000);
        memory.fault_after_writes = Some(1);
        assert_eq!(
            execute_copy_steps(&steps, &payload, &mut memory),
            Err(CopyExecError::MemoryFault { step: 1 })
        );
        // First step landed, second did not: caller must not transfer.
        assert_eq!(&memory.bytes[0..4], &[1, 1, 1, 1]);
        assert_eq!(&memory.bytes[0x100..0x104], &[0xee, 0xee, 0xee, 0xee]);
    }
}
