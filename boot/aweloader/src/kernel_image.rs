
//! Bounded ELF64 PT_LOAD kernel-image planning for the AWEOS boot path.
//!
//! This module turns a loaded kernel image into a validated load plan: the
//! set of PT_LOAD segments, their permissions and the kernel entry point.
//! It is the parsing and validation half of the UEFI-to-kernel handoff
//! contract; it performs no memory writes, no page-table changes and no
//! control transfer. The UEFI entry consumes it via transfer_plan behind
//! the signed-image verifier; the actual copy, mapping and jump remain
//! future work.
//!
//! The contract is fail closed: an image is either fully planned or rejected
//! with a typed error, and no partial plan is ever returned. Relocations are
//! intentionally unsupported: only ET_EXEC images are accepted, so the plan
//! is exact and no loader relocation policy can silently move the kernel.

/// Page size assumed by the placement contract.
pub const PAGE_SIZE: u64 = 0x1000;

/// Maximum number of loadable segments accepted in one image.
pub const MAX_LOADABLE_SEGMENTS: usize = 16;

/// Hard upper bound on the total in-memory footprint of the kernel image.
pub const MAX_KERNEL_MEMORY: u64 = 512 * 1024 * 1024;

pub const PF_X: u32 = 1;
pub const PF_W: u32 = 2;
pub const PF_R: u32 = 4;

const ET_EXEC: u16 = 2;
const EM_X86_64: u16 = 62;
const PT_LOAD: u32 = 1;
const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ELF_HEADER_SIZE: usize = 64;
const PROGRAM_HEADER_SIZE: usize = 56;

/// Every way a kernel image can fail load planning. Each variant aborts
/// the boot path; none is recoverable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelImageError {
    /// The image is shorter than the fixed ELF64 header.
    TooShort,
    /// The ELF magic is wrong.
    BadMagic,
    /// The image is not a 64-bit little-endian ELF.
    NotElf64LittleEndian,
    /// The machine is not x86_64.
    UnsupportedMachine,
    /// The image is not ET_EXEC; relocations are not supported.
    UnsupportedImageType,
    /// The declared entry point is zero.
    EntryMissing,
    /// The program header table lies outside the image.
    ProgramHeaderTableOutOfBounds,
    /// The declared program-header entry size is not the ELF64 size.
    ProgramHeaderSizeInvalid,
    /// The image has more loadable segments than the plan accepts.
    TooManyLoadableSegments,
    /// The image has no loadable segments.
    NoLoadableSegments,
    /// A segment reads outside the image bytes.
    SegmentOutOfBounds,
    /// A segment's memory size is smaller than its file size.
    MemSizeBelowFileSize,
    /// A segment declares zero memory.
    EmptySegment,
    /// A segment alignment is not zero or a page-size-or-larger power of two.
    UnalignedSegment,
    /// The segment's file offset is not congruent with its virtual address.
    CongruenceViolation,
    /// Segment arithmetic overflowed the bounded address space.
    SegmentOverflow,
    /// A segment is both writable and executable.
    WritableExecutableSegment,
    /// A segment is not readable.
    NotReadableSegment,
    /// Two loadable segments overlap in virtual memory.
    SegmentOverlap,
    /// The total memory footprint exceeds the kernel bound.
    KernelMemoryExceeded,
    /// The entry point does not fall inside the file-backed part of an
    /// executable segment (an entry in the zero-filled BSS tail would
    /// execute zeroes, not kernel code).
    EntryOutsideExecutableSegment,
}

/// One validated PT_LOAD segment of the kernel image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadableSegment {
    /// Byte offset of the segment contents inside the image.
    pub file_offset: u64,
    /// Number of bytes to copy from the image.
    pub file_size: u64,
    /// Target virtual address of the segment start.
    pub virtual_address: u64,
    /// Target physical address of the segment start.
    pub physical_address: u64,
    /// Bytes in memory; larger than the file size for zero-filled tails.
    pub memory_size: u64,
    /// The segment may be written.
    pub writable: bool,
    /// The segment may be executed.
    pub executable: bool,
}

impl LoadableSegment {
    const PLACEHOLDER: LoadableSegment = LoadableSegment {
        file_offset: 0,
        file_size: 0,
        virtual_address: 0,
        physical_address: 0,
        memory_size: 0,
        writable: false,
        executable: false,
    };

    /// Exclusive end of the in-memory range, or None on overflow.
    pub fn memory_end(&self) -> Option<u64> {
        self.virtual_address.checked_add(self.memory_size)
    }

    /// Whether the byte at the given virtual address belongs to this segment.
    pub fn contains_virtual(&self, address: u64) -> bool {
        match self.memory_end() {
            Some(end) => address >= self.virtual_address && address < end,
            None => false,
        }
    }

    /// Whether the byte at the given virtual address is backed by file
    /// contents, as opposed to the zero-filled BSS tail between
    /// `file_size` and `memory_size`.
    pub fn contains_file_backed(&self, address: u64) -> bool {
        match self.virtual_address.checked_add(self.file_size) {
            Some(end) => address >= self.virtual_address && address < end,
            None => false,
        }
    }
}

/// A fully validated load plan for a kernel image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelLoadPlan {
    entry: u64,
    segments: [LoadableSegment; MAX_LOADABLE_SEGMENTS],
    segment_count: usize,
    total_memory: u64,
}

impl KernelLoadPlan {
    /// The validated entry point.
    pub const fn entry(&self) -> u64 {
        self.entry
    }

    /// The validated loadable segments, ordered by virtual address.
    pub fn segments(&self) -> &[LoadableSegment] {
        &self.segments[..self.segment_count]
    }

    /// Total bytes the kernel occupies in memory across all segments.
    pub const fn total_memory(&self) -> u64 {
        self.total_memory
    }
}

fn read_u16(image: &[u8], at: usize) -> Option<u16> {
    let bytes = image.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(image: &[u8], at: usize) -> Option<u32> {
    let bytes = image.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(image: &[u8], at: usize) -> Option<u64> {
    let bytes = image.get(at..at.checked_add(8)?)?;
    let mut raw = [0u8; 8];
    raw.copy_from_slice(bytes);
    Some(u64::from_le_bytes(raw))
}

fn is_power_of_two(value: u64) -> bool {
    value != 0 && (value & (value - 1)) == 0
}

/// Validate one PT_LOAD entry and convert it into a plan segment.
fn plan_segment(image: &[u8], ph: &[u8]) -> Result<LoadableSegment, KernelImageError> {
    let typ = read_u32(ph, 0).ok_or(KernelImageError::TooShort)?;
    let flags = read_u32(ph, 4).ok_or(KernelImageError::TooShort)?;
    let file_offset = read_u64(ph, 8).ok_or(KernelImageError::TooShort)?;
    let virtual_address = read_u64(ph, 16).ok_or(KernelImageError::TooShort)?;
    let physical_address = read_u64(ph, 24).ok_or(KernelImageError::TooShort)?;
    let file_size = read_u64(ph, 32).ok_or(KernelImageError::TooShort)?;
    let memory_size = read_u64(ph, 40).ok_or(KernelImageError::TooShort)?;
    let align = read_u64(ph, 48).ok_or(KernelImageError::TooShort)?;

    if typ != PT_LOAD {
        // The caller only hands over loadable entries; reaching this arm
        // means the table walk desynchronized, so fail closed.
        return Err(KernelImageError::NoLoadableSegments);
    }

    if memory_size == 0 {
        return Err(KernelImageError::EmptySegment);
    }
    if memory_size < file_size {
        return Err(KernelImageError::MemSizeBelowFileSize);
    }

    let file_end = file_offset
        .checked_add(file_size)
        .ok_or(KernelImageError::SegmentOutOfBounds)?;
    if file_end > image.len() as u64 {
        return Err(KernelImageError::SegmentOutOfBounds);
    }
    virtual_address
        .checked_add(memory_size)
        .ok_or(KernelImageError::SegmentOverflow)?;

    if align != 0 && (!is_power_of_two(align) || align < PAGE_SIZE) {
        return Err(KernelImageError::UnalignedSegment);
    }
    if align >= PAGE_SIZE && (virtual_address & (align - 1)) != (file_offset & (align - 1)) {
        return Err(KernelImageError::CongruenceViolation);
    }

    if (flags & PF_R) == 0 {
        return Err(KernelImageError::NotReadableSegment);
    }
    if (flags & PF_W) != 0 && (flags & PF_X) != 0 {
        return Err(KernelImageError::WritableExecutableSegment);
    }

    Ok(LoadableSegment {
        file_offset,
        file_size,
        virtual_address,
        physical_address,
        memory_size,
        writable: (flags & PF_W) != 0,
        executable: (flags & PF_X) != 0,
    })
}

/// Sort the accepted segments by virtual address with a bounded insertion
/// sort; the capacity is MAX_LOADABLE_SEGMENTS, so this is constant work.
fn sort_by_virtual(segments: &mut [LoadableSegment]) {
    for index in 1..segments.len() {
        let mut cursor = index;
        while cursor > 0 && segments[cursor - 1].virtual_address > segments[cursor].virtual_address
        {
            segments.swap(cursor - 1, cursor);
            cursor -= 1;
        }
    }
}

/// Plan the load of an ELF64 kernel image, or fail closed with a typed error.
///
/// The returned plan is the only artifact of this function; the image bytes
/// are never modified and no firmware or memory operation is performed.
pub fn plan_kernel_load(image: &[u8]) -> Result<KernelLoadPlan, KernelImageError> {
    if image.len() < ELF_HEADER_SIZE {
        return Err(KernelImageError::TooShort);
    }
    if image[0..4] != ELF_MAGIC {
        return Err(KernelImageError::BadMagic);
    }
    if image[4] != 2 || image[5] != 1 || image[6] != 1 {
        return Err(KernelImageError::NotElf64LittleEndian);
    }

    let image_type = read_u16(image, 16).ok_or(KernelImageError::TooShort)?;
    if image_type != ET_EXEC {
        return Err(KernelImageError::UnsupportedImageType);
    }
    let machine = read_u16(image, 18).ok_or(KernelImageError::TooShort)?;
    if machine != EM_X86_64 {
        return Err(KernelImageError::UnsupportedMachine);
    }

    let entry = read_u64(image, 24).ok_or(KernelImageError::TooShort)?;
    if entry == 0 {
        return Err(KernelImageError::EntryMissing);
    }

    let phoff = read_u64(image, 32).ok_or(KernelImageError::TooShort)?;
    let phentsize = read_u16(image, 54).ok_or(KernelImageError::TooShort)?;
    let phnum = read_u16(image, 56).ok_or(KernelImageError::TooShort)?;

    if phentsize as usize != PROGRAM_HEADER_SIZE {
        return Err(KernelImageError::ProgramHeaderSizeInvalid);
    }
    let table_bytes = (phentsize as u64)
        .checked_mul(phnum as u64)
        .ok_or(KernelImageError::ProgramHeaderTableOutOfBounds)?;
    let table_end = phoff
        .checked_add(table_bytes)
        .ok_or(KernelImageError::ProgramHeaderTableOutOfBounds)?;
    if table_end > image.len() as u64 {
        return Err(KernelImageError::ProgramHeaderTableOutOfBounds);
    }

    let mut accepted = [LoadableSegment::PLACEHOLDER; MAX_LOADABLE_SEGMENTS];
    let mut count = 0usize;
    let mut total_memory = 0u64;

    for index in 0..phnum as usize {
        let start = phoff as usize + index * PROGRAM_HEADER_SIZE;
        let ph = image
            .get(start..start + PROGRAM_HEADER_SIZE)
            .ok_or(KernelImageError::ProgramHeaderTableOutOfBounds)?;
        if read_u32(ph, 0).ok_or(KernelImageError::TooShort)? != PT_LOAD {
            continue;
        }
        if count == MAX_LOADABLE_SEGMENTS {
            return Err(KernelImageError::TooManyLoadableSegments);
        }
        let segment = plan_segment(image, ph)?;
        total_memory = total_memory
            .checked_add(segment.memory_size)
            .ok_or(KernelImageError::SegmentOverflow)?;
        if total_memory > MAX_KERNEL_MEMORY {
            return Err(KernelImageError::KernelMemoryExceeded);
        }
        accepted[count] = segment;
        count += 1;
    }

    if count == 0 {
        return Err(KernelImageError::NoLoadableSegments);
    }

    let live = &mut accepted[..count];
    sort_by_virtual(live);
    for pair in live.windows(2) {
        let previous_end = pair[0]
            .memory_end()
            .ok_or(KernelImageError::SegmentOverflow)?;
        if previous_end > pair[1].virtual_address {
            return Err(KernelImageError::SegmentOverlap);
        }
    }

    // The entry must land on actual file bytes: contains_virtual alone
    // would accept an entry in an executable segment's BSS tail, where
    // the copy step zero-fills and the CPU would execute zeroes.
    if !live
        .iter()
        .any(|segment| segment.executable && segment.contains_file_backed(entry))
    {
        return Err(KernelImageError::EntryOutsideExecutableSegment);
    }

    Ok(KernelLoadPlan {
        entry,
        segments: accepted,
        segment_count: count,
        total_memory,
    })
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    // The low 12 bits (0x0b0) match the default fixture file offset of
    // ELF_HEADER_SIZE + 2 * PROGRAM_HEADER_SIZE = 176 = 0x0b0, so every
    // page-aligned fixture satisfies the ELF congruence rule.
    const TEST_ENTRY: u64 = 0xffff_ffff_8010_00b0;
    const FIXTURE_OFFSET: u64 = (ELF_HEADER_SIZE + 2 * PROGRAM_HEADER_SIZE) as u64;

    struct SegmentSpec {
        file_offset: u64,
        file_size: u64,
        virtual_address: u64,
        physical_address: u64,
        memory_size: u64,
        align: u64,
        flags: u32,
    }

    impl SegmentSpec {
        fn text(file_offset: u64, size: u64, vaddr: u64) -> Self {
            Self {
                file_offset,
                file_size: size,
                virtual_address: vaddr,
                physical_address: vaddr,
                memory_size: size,
                align: PAGE_SIZE,
                flags: PF_R | PF_X,
            }
        }

        fn data(file_offset: u64, size: u64, vaddr: u64) -> Self {
            Self {
                file_offset,
                file_size: size,
                virtual_address: vaddr,
                physical_address: vaddr,
                memory_size: size,
                align: PAGE_SIZE,
                flags: PF_R | PF_W,
            }
        }
    }

    fn encode_header(entry: u64, phoff: u64, phnum: u16) -> [u8; 64] {
        let mut header = [0u8; 64];
        header[..4].copy_from_slice(&ELF_MAGIC);
        header[4] = 2; // ELFCLASS64
        header[5] = 1; // little-endian
        header[6] = 1; // ELF version
        header[16..18].copy_from_slice(&ET_EXEC.to_le_bytes());
        header[18..20].copy_from_slice(&EM_X86_64.to_le_bytes());
        header[24..32].copy_from_slice(&entry.to_le_bytes());
        header[32..40].copy_from_slice(&phoff.to_le_bytes());
        header[54..56].copy_from_slice(&(PROGRAM_HEADER_SIZE as u16).to_le_bytes());
        header[56..58].copy_from_slice(&phnum.to_le_bytes());
        header
    }

    fn encode_segment(spec: &SegmentSpec) -> [u8; 56] {
        let mut ph = [0u8; 56];
        ph[0..4].copy_from_slice(&PT_LOAD.to_le_bytes());
        ph[4..8].copy_from_slice(&spec.flags.to_le_bytes());
        ph[8..16].copy_from_slice(&spec.file_offset.to_le_bytes());
        ph[16..24].copy_from_slice(&spec.virtual_address.to_le_bytes());
        ph[24..32].copy_from_slice(&spec.physical_address.to_le_bytes());
        ph[32..40].copy_from_slice(&spec.file_size.to_le_bytes());
        ph[40..48].copy_from_slice(&spec.memory_size.to_le_bytes());
        ph[48..56].copy_from_slice(&spec.align.to_le_bytes());
        ph
    }

    fn build_image(entry: u64, specs: &[SegmentSpec], extra_tail: usize) -> Vec<u8> {
        let mut image = Vec::new();
        image.extend_from_slice(&encode_header(
            entry,
            ELF_HEADER_SIZE as u64,
            specs.len() as u16,
        ));
        for spec in specs {
            image.extend_from_slice(&encode_segment(spec));
        }
        image.resize(image.len() + extra_tail, 0xAB);
        image
    }

    fn valid_two_segment_image() -> Vec<u8> {
        build_image(
            TEST_ENTRY,
            &[
                SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY),
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000),
            ],
            0x1000,
        )
    }

    #[test]
    fn a_well_formed_two_segment_image_plans_exactly() {
        let image = valid_two_segment_image();
        let plan = plan_kernel_load(&image).unwrap();
        assert_eq!(plan.entry(), TEST_ENTRY);
        assert_eq!(plan.segments().len(), 2);
        assert_eq!(plan.total_memory(), 0x1000 + 0x40);

        let text = &plan.segments()[0];
        assert!(text.executable);
        assert!(!text.writable);
        assert_eq!(text.virtual_address, TEST_ENTRY);
        let data = &plan.segments()[1];
        assert!(data.writable);
        assert!(!data.executable);
        assert_eq!(data.virtual_address, TEST_ENTRY + 0x2000);
    }

    #[test]
    fn a_bss_only_segment_keeps_memory_size_above_file_size() {
        let mut bss = SegmentSpec::data(FIXTURE_OFFSET, 0, TEST_ENTRY + 0x2000);
        bss.memory_size = 0x1000;
        let image = build_image(
            TEST_ENTRY,
            &[SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY), bss],
            0x1000,
        );
        let plan = plan_kernel_load(&image).unwrap();
        assert_eq!(plan.total_memory(), 0x1000 + 0x1000);
    }

    #[test]
    fn entry_in_bss_tail_of_executable_segment_is_rejected() {
        // Text segment: 0x100 file bytes, 0x1000 memory bytes. An entry
        // at +0x800 is inside the segment but in zero-filled BSS.
        let mut text = SegmentSpec::text(FIXTURE_OFFSET, 0x100, TEST_ENTRY);
        text.memory_size = 0x1000;
        let image = build_image(
            TEST_ENTRY + 0x800,
            &[
                text,
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000),
            ],
            0x1000,
        );
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::EntryOutsideExecutableSegment)
        );
        // Entry exactly at the end of the file-backed part is BSS too;
        // the last file byte is accepted.
        let mut text = SegmentSpec::text(FIXTURE_OFFSET, 0x100, TEST_ENTRY);
        text.memory_size = 0x1000;
        let image = build_image(TEST_ENTRY + 0x100, &[text], 0x1000);
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::EntryOutsideExecutableSegment)
        );
        let mut text = SegmentSpec::text(FIXTURE_OFFSET, 0x100, TEST_ENTRY);
        text.memory_size = 0x1000;
        let image = build_image(TEST_ENTRY + 0xff, &[text], 0x1000);
        assert!(plan_kernel_load(&image).is_ok());
    }

    #[test]
    fn bad_magic_class_endianness_and_version_are_rejected() {
        let image = valid_two_segment_image();

        let mut bad = image.clone();
        bad[0] = 0;
        assert_eq!(plan_kernel_load(&bad), Err(KernelImageError::BadMagic));

        let mut bad = image.clone();
        bad[4] = 1; // ELFCLASS32
        assert_eq!(
            plan_kernel_load(&bad),
            Err(KernelImageError::NotElf64LittleEndian)
        );

        let mut bad = image.clone();
        bad[5] = 2; // big-endian
        assert_eq!(
            plan_kernel_load(&bad),
            Err(KernelImageError::NotElf64LittleEndian)
        );

        let mut bad = image.clone();
        bad[6] = 0;
        assert_eq!(
            plan_kernel_load(&bad),
            Err(KernelImageError::NotElf64LittleEndian)
        );

        assert_eq!(
            plan_kernel_load(&image[..32]),
            Err(KernelImageError::TooShort)
        );
    }

    #[test]
    fn non_exec_and_wrong_machines_are_rejected() {
        let image = valid_two_segment_image();

        let mut shared_object = image.clone();
        shared_object[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        assert_eq!(
            plan_kernel_load(&shared_object),
            Err(KernelImageError::UnsupportedImageType)
        );

        let mut arm = image.clone();
        arm[18..20].copy_from_slice(&40u16.to_le_bytes()); // EM_ARM
        assert_eq!(
            plan_kernel_load(&arm),
            Err(KernelImageError::UnsupportedMachine)
        );

        let mut zero_entry = image.clone();
        zero_entry[24..32].copy_from_slice(&0u64.to_le_bytes());
        assert_eq!(
            plan_kernel_load(&zero_entry),
            Err(KernelImageError::EntryMissing)
        );
    }

    #[test]
    fn program_header_table_bounds_and_sizes_are_enforced() {
        let image = valid_two_segment_image();

        let mut bad_phentsize = image.clone();
        bad_phentsize[54..56].copy_from_slice(&64u16.to_le_bytes());
        assert_eq!(
            plan_kernel_load(&bad_phentsize),
            Err(KernelImageError::ProgramHeaderSizeInvalid)
        );

        // Move the table past the end of the image.
        let mut bad_phoff = image.clone();
        bad_phoff[32..40].copy_from_slice(&(image.len() as u64 + 64).to_le_bytes());
        assert_eq!(
            plan_kernel_load(&bad_phoff),
            Err(KernelImageError::ProgramHeaderTableOutOfBounds)
        );

        // Declare two headers but build only one: with no tail bytes the
        // table genuinely reads past the end of the image.
        let mut truncated = build_image(
            TEST_ENTRY,
            &[SegmentSpec::text(FIXTURE_OFFSET - 56, 0x100, TEST_ENTRY)],
            0,
        );
        truncated[56..58].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(
            plan_kernel_load(&truncated),
            Err(KernelImageError::ProgramHeaderTableOutOfBounds)
        );
    }

    #[test]
    fn segment_file_ranges_must_lie_inside_the_image() {
        let mut beyond = SegmentSpec::text(FIXTURE_OFFSET + 0x1000, 0x1000, TEST_ENTRY);
        beyond.align = 0;
        let image = build_image(
            TEST_ENTRY,
            &[
                beyond,
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000),
            ],
            0x100,
        );
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::SegmentOutOfBounds)
        );
    }

    #[test]
    fn memory_size_below_file_size_and_empty_segments_are_rejected() {
        let mut small = SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY);
        small.memory_size = 0x100;
        let image = build_image(
            TEST_ENTRY,
            &[
                small,
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000),
            ],
            0x1000,
        );
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::MemSizeBelowFileSize)
        );

        let mut empty = SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000);
        empty.memory_size = 0;
        let image = build_image(
            TEST_ENTRY,
            &[SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY), empty],
            0x1000,
        );
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::EmptySegment)
        );
    }

    #[test]
    fn writable_executable_and_non_readable_segments_are_rejected() {
        let mut wx = SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000);
        wx.flags = PF_R | PF_W | PF_X;
        let image = build_image(
            TEST_ENTRY,
            &[SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY), wx],
            0x1000,
        );
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::WritableExecutableSegment)
        );

        let mut no_read = SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY);
        no_read.flags = PF_X;
        // Tail must cover FIXTURE_OFFSET..FIXTURE_OFFSET+0x1000 so the
        // readability check, not the bounds check, is what rejects it.
        let image = build_image(TEST_ENTRY, &[no_read], 0x1100);
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::NotReadableSegment)
        );
    }

    #[test]
    fn alignment_and_congruence_are_enforced() {
        let mut bad_align = SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY);
        bad_align.align = 3;
        let image = build_image(
            TEST_ENTRY,
            &[
                bad_align,
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000),
            ],
            0x1000,
        );
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::UnalignedSegment)
        );

        let mut sub_page = SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY);
        sub_page.align = 256;
        let image = build_image(
            TEST_ENTRY,
            &[
                sub_page,
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000),
            ],
            0x1000,
        );
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::UnalignedSegment)
        );

        // A large alignment whose file offset is not congruent with vaddr.
        let entry = TEST_ENTRY + 0x100;
        let mut incongruent = SegmentSpec::text(FIXTURE_OFFSET, 0x1000, entry);
        incongruent.align = 0x2000;
        let image = build_image(
            entry,
            &[
                incongruent,
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000),
            ],
            0x1000,
        );
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::CongruenceViolation)
        );
    }

    #[test]
    fn overlapping_segments_are_rejected() {
        // The text segment spans two pages in memory; the data segment starts
        // on its second page, which is a real overlap.
        let mut spanning = SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY);
        spanning.memory_size = 0x2000;
        let image = build_image(
            TEST_ENTRY,
            &[
                spanning,
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x1000),
            ],
            0x1000,
        );
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::SegmentOverlap)
        );
    }

    #[test]
    fn adjacent_segments_touching_but_not_overlapping_are_accepted() {
        let image = build_image(
            TEST_ENTRY,
            &[
                SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY),
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x1000),
            ],
            0x1000,
        );
        let plan = plan_kernel_load(&image).unwrap();
        assert_eq!(plan.segments().len(), 2);
    }

    #[test]
    fn the_entry_point_must_land_inside_an_executable_segment() {
        // Entry points into the writable data segment.
        let image = build_image(
            TEST_ENTRY + 0x2000,
            &[
                SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY),
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000),
            ],
            0x1000,
        );
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::EntryOutsideExecutableSegment)
        );
    }

    #[test]
    fn segments_beyond_the_bounded_capacity_are_rejected() {
        let mut specs = Vec::new();
        for index in 0..(MAX_LOADABLE_SEGMENTS + 1) {
            let mut spec = SegmentSpec::text(
                FIXTURE_OFFSET,
                0x10,
                TEST_ENTRY + (index as u64) * 2 * PAGE_SIZE,
            );
            // Unaligned fixtures: the capacity gate, not congruence, must fail.
            spec.align = 0;
            specs.push(spec);
        }
        let image = build_image(TEST_ENTRY, &specs, 0x1000);
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::TooManyLoadableSegments)
        );
    }

    #[test]
    fn zero_loadable_segments_are_rejected() {
        let mut image = Vec::new();
        image.extend_from_slice(&encode_header(TEST_ENTRY, ELF_HEADER_SIZE as u64, 1));
        let mut ph = [0u8; 56];
        ph[0..4].copy_from_slice(&4u32.to_le_bytes()); // PT_NOTE
        ph[4..8].copy_from_slice(&PF_R.to_le_bytes());
        ph[16..24].copy_from_slice(&TEST_ENTRY.to_le_bytes());
        ph[40..48].copy_from_slice(&0x10u64.to_le_bytes());
        image.extend_from_slice(&ph);
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::NoLoadableSegments)
        );
    }

    #[test]
    fn plan_segments_are_ordered_by_virtual_address_regardless_of_header_order() {
        let image = build_image(
            TEST_ENTRY,
            &[
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000),
                SegmentSpec::text(FIXTURE_OFFSET, 0x1000, TEST_ENTRY),
            ],
            0x1000,
        );
        let plan = plan_kernel_load(&image).unwrap();
        assert_eq!(plan.segments()[0].virtual_address, TEST_ENTRY);
        assert!(plan.segments()[0].executable);
        assert_eq!(plan.segments()[1].virtual_address, TEST_ENTRY + 0x2000);
        assert!(plan.segments()[1].writable);
    }

    #[test]
    fn total_memory_is_bounded() {
        // One giant segment passes per-segment checks but trips the
        // cumulative footprint bound before the overlap or entry checks.
        let mut giant = SegmentSpec::text(FIXTURE_OFFSET, 0x1000, 0x1000);
        giant.memory_size = MAX_KERNEL_MEMORY + PAGE_SIZE;
        giant.align = 0;
        let image = build_image(
            TEST_ENTRY,
            &[
                giant,
                SegmentSpec::data(FIXTURE_OFFSET, 0x40, TEST_ENTRY + 0x2000),
            ],
            0x1000,
        );
        assert_eq!(
            plan_kernel_load(&image),
            Err(KernelImageError::KernelMemoryExceeded)
        );
    }

    #[test]
    fn a_hand_built_minimal_kernel_image_plans_successfully() {
        let mut image = Vec::new();
        image.extend_from_slice(&encode_header(TEST_ENTRY, ELF_HEADER_SIZE as u64, 1));
        let mut ph = [0u8; 56];
        ph[0..4].copy_from_slice(&PT_LOAD.to_le_bytes());
        ph[4..8].copy_from_slice(&(PF_R | PF_X).to_le_bytes());
        // Offset must be congruent with TEST_ENTRY (…00b0) modulo PAGE_SIZE.
        ph[8..16].copy_from_slice(&FIXTURE_OFFSET.to_le_bytes());
        ph[16..24].copy_from_slice(&TEST_ENTRY.to_le_bytes());
        ph[24..32].copy_from_slice(&TEST_ENTRY.to_le_bytes());
        ph[32..40].copy_from_slice(&0x1000u64.to_le_bytes());
        ph[40..48].copy_from_slice(&0x1000u64.to_le_bytes());
        ph[48..56].copy_from_slice(&PAGE_SIZE.to_le_bytes());
        image.extend_from_slice(&ph);
        image.resize(image.len() + 0x2000, 0);
        let plan = plan_kernel_load(&image).unwrap();
        assert_eq!(plan.segments().len(), 1);
        assert!(plan.segments()[0].executable);
        assert_eq!(plan.entry(), TEST_ENTRY);
    }
}
