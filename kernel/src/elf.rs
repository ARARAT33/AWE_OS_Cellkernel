#![no_std]

//! ELF64 user-program loader: parse + validate, fail-closed.
//!
//! [`parse_elf64`] turns an untrusted byte slice into an
//! [`ElfLoadPlan`] the Ring 3 cell launcher can map into a
//! per-process address space, or refuses it with a specific
//! [`ElfError`]. Nothing is mapped or copied by this module; it is
//! the pure decision layer, host-tested against both the real
//! hello-elf program (`kernel/user/hello-elf/`, assembled by
//! `kernel/build.rs`) and synthetic malformed images.
//!
//! Accepted images (anything else is refused, never "best effort"):
//! - ELF64, little-endian, `ET_EXEC` or `ET_DYN`, `EM_X86_64`,
//!   System V / GNU/Linux OSABI, no `e_flags`.
//! - Static only: `PT_INTERP`, `PT_DYNAMIC`, and `PT_TLS` are
//!   refused (no dynamic linker, no relocations are applied; an
//!   `ET_DYN` image must therefore be relocation-free). Unknown
//!   program-header types are refused; `PT_NULL`/`PT_NOTE`/`PT_PHDR`/
//!   `PT_GNU_EH_FRAME`/`PT_GNU_RELRO`/`PT_GNU_PROPERTY` are ignored,
//!   and an executable `PT_GNU_STACK` is refused (the loader stack
//!   is always NX).
//! - `PT_LOAD` segments land inside the user window
//!   [`ELF_USER_BASE`]..[`ELF_SEGMENT_END`]; the top window page is
//!   reserved for the loader-provided stack, so a segment can never
//!   alias it. `ET_DYN` images are relocated by a page-aligned load
//!   bias that puts their lowest segment page at [`ELF_USER_BASE`].
//! - W^X per segment (never writable+executable), every segment
//!   readable (x86-64 user pages cannot be execute/write-only),
//!   `p_vaddr`/`p_offset` page-congruent, file range inside the
//!   image, `p_memsz >= p_filesz` (the tail is zero-filled BSS),
//!   no address/size wraparound anywhere.
//! - Segment page ranges must be pairwise disjoint. This is
//!   stricter than the ELF spec (which allows two segments to share
//!   a page); sharing would force one page to carry two permission
//!   sets, so it is refused instead of merged. Link with page-sized
//!   segment separation (as `hello.ld` does).
//! - The entry point must lie inside the file-backed part of an
//!   executable segment (entering BSS zeros is refused).
//!
//! Bounds: image <= [`MAX_IMAGE_BYTES`], <=
//! [`MAX_PROGRAM_HEADERS`] program headers, <= [`MAX_LOAD_SEGMENTS`]
//! load segments, <= [`ELF_USER_PAGES`]-1 segment pages.

/// User window base: first VA a loaded segment may occupy. Must
/// match `memory::x86_64::USER_WINDOW_BASE` (host-tested); spelled
/// out so this decision layer stays arch-independent.
pub const ELF_USER_BASE: u64 = 0x4000_0000;
/// User window size in 4 KiB pages, including the stack page.
pub const ELF_USER_PAGES: usize = 64;
/// Exclusive end of the user window (== initial stack top).
pub const ELF_USER_END: u64 = ELF_USER_BASE + (ELF_USER_PAGES as u64) * 4096;
/// VA of the loader-provided stack page (top window page, RW+NX).
pub const ELF_STACK_VA: u64 = ELF_USER_END - 4096;
/// Exclusive end of the region segments may occupy (below stack).
pub const ELF_SEGMENT_END: u64 = ELF_STACK_VA;

pub const MAX_IMAGE_BYTES: usize = 1024 * 1024;
pub const MAX_PROGRAM_HEADERS: usize = 32;
pub const MAX_LOAD_SEGMENTS: usize = 16;

const PAGE_SIZE: u64 = 4096;
const ELF_HEADER_SIZE: usize = 64;
const PROGRAM_HEADER_SIZE: usize = 56;

const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const EM_X86_64: u16 = 62;

const PT_NULL: u32 = 0;
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const PT_NOTE: u32 = 4;
const PT_PHDR: u32 = 6;
const PT_TLS: u32 = 7;
const PT_GNU_EH_FRAME: u32 = 0x6474_e550;
const PT_GNU_STACK: u32 = 0x6474_e551;
const PT_GNU_RELRO: u32 = 0x6474_e552;
const PT_GNU_PROPERTY: u32 = 0x6474_e553;

/// `p_flags` bits.
pub const PF_X: u32 = 1;
pub const PF_W: u32 = 2;
pub const PF_R: u32 = 4;

/// Why an image was refused. Every variant is a hard stop: no plan,
/// no mapping, no partial load.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ElfError {
    /// Shorter than an ELF64 header.
    TooSmall,
    /// Larger than [`MAX_IMAGE_BYTES`].
    ImageTooLarge,
    /// `e_ident` magic is not `\x7fELF`.
    BadMagic,
    /// Not ELFCLASS64.
    UnsupportedClass,
    /// Not little-endian (ELFDATA2LSB).
    UnsupportedDataEncoding,
    /// EI_VERSION / e_version is not EV_CURRENT (1).
    UnsupportedVersion,
    /// EI_OSABI is not System V (0) or GNU/Linux (3).
    UnsupportedOsAbi,
    /// e_type is not ET_EXEC or ET_DYN.
    UnsupportedType,
    /// e_machine is not EM_X86_64.
    UnsupportedMachine,
    /// e_flags is non-zero (undefined for x86-64).
    UnsupportedFlags,
    /// e_ehsize is not 64.
    BadHeaderSize,
    /// e_phentsize is not 56.
    BadProgramHeaderSize,
    /// No program headers at all.
    NoProgramHeaders,
    /// More than [`MAX_PROGRAM_HEADERS`] (incl. PN_XNUM).
    TooManyProgramHeaders,
    /// Program-header table wraps or leaves the image.
    ProgramHeadersOutOfBounds,
    /// PT_INTERP / PT_DYNAMIC present: dynamic linking unsupported.
    DynamicLinkingUnsupported,
    /// PT_TLS present: thread-local storage unsupported.
    TlsUnsupported,
    /// PT_GNU_STACK asks for an executable stack.
    ExecutableStackUnsupported,
    /// A program-header type this loader does not understand.
    UnsupportedProgramHeader,
    /// No non-empty PT_LOAD segment.
    NoLoadSegments,
    /// More than [`MAX_LOAD_SEGMENTS`] non-empty PT_LOAD segments.
    TooManyLoadSegments,
    /// p_flags has bits outside R/W/X, or the segment is not readable.
    InvalidSegmentFlags,
    /// Segment is both writable and executable (W^X).
    SegmentWritableExecutable,
    /// p_memsz < p_filesz.
    SegmentMemSmallerThanFile,
    /// p_offset + p_filesz wraps or leaves the image.
    SegmentFileOutOfBounds,
    /// p_align is not a power of two, or p_vaddr/p_offset are not
    /// congruent modulo the page size (or modulo p_align).
    SegmentMisaligned,
    /// p_vaddr + p_memsz (or the ET_DYN bias) wraps.
    SegmentAddressOverflow,
    /// Segment lands outside the user window segment region.
    SegmentOutsideWindow,
    /// Two segments claim the same page (see module docs).
    OverlappingSegments,
    /// Segments need more pages than the window holds.
    TooManyPages,
    /// Entry point is not inside an executable segment's file part.
    EntryOutsideExecutableSegment,
}

/// One validated `PT_LOAD` segment, at its final (biased) VA.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ElfSegment {
    /// Final virtual address of the first byte.
    pub va: u64,
    /// Offset of the file-backed bytes inside the image.
    pub file_offset: usize,
    /// File-backed byte count (copied verbatim).
    pub file_size: usize,
    /// Total in-memory byte count; `mem_size - file_size` is BSS
    /// and must be zero-filled by the mapper.
    pub mem_size: u64,
    /// Raw `p_flags` (subset of PF_R|PF_W|PF_X, PF_R always set).
    pub flags: u32,
}

impl ElfSegment {
    pub const fn readable(&self) -> bool {
        self.flags & PF_R != 0
    }
    pub const fn writable(&self) -> bool {
        self.flags & PF_W != 0
    }
    pub const fn executable(&self) -> bool {
        self.flags & PF_X != 0
    }
    /// First page VA covered by this segment.
    pub const fn page_start_va(&self) -> u64 {
        self.va & !(PAGE_SIZE - 1)
    }
    /// Exclusive page-aligned end VA. Cannot wrap: the segment was
    /// validated inside the window before the plan was built.
    pub const fn page_end_va(&self) -> u64 {
        (self.va + self.mem_size + PAGE_SIZE - 1) & !(PAGE_SIZE - 1)
    }
    /// Number of 4 KiB pages this segment occupies.
    pub const fn page_count(&self) -> usize {
        ((self.page_end_va() - self.page_start_va()) / PAGE_SIZE) as usize
    }
}

const EMPTY_SEGMENT: ElfSegment = ElfSegment {
    va: 0,
    file_offset: 0,
    file_size: 0,
    mem_size: 0,
    flags: 0,
};

/// A fully validated load plan: map `segments[..segment_count]`,
/// add the stack page at [`ELF_STACK_VA`], enter at `entry`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ElfLoadPlan {
    pub entry: u64,
    /// Bias applied to ET_DYN vaddrs (0 for ET_EXEC); signed
    /// because a DYN image linked above the window biases down.
    pub load_bias: i64,
    pub segments: [ElfSegment; MAX_LOAD_SEGMENTS],
    pub segment_count: usize,
    /// Total segment pages (excluding the stack page).
    pub page_count: usize,
}

impl ElfLoadPlan {
    pub fn segments(&self) -> &[ElfSegment] {
        &self.segments[..self.segment_count]
    }
}

fn read_u16(image: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([image[offset], image[offset + 1]])
}
fn read_u32(image: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        image[offset],
        image[offset + 1],
        image[offset + 2],
        image[offset + 3],
    ])
}
fn read_u64(image: &[u8], offset: usize) -> u64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&image[offset..offset + 8]);
    u64::from_le_bytes(bytes)
}

/// Parse and validate an ELF64 user program. See module docs for
/// the exact acceptance rules; every refusal is fail-closed.
pub fn parse_elf64(image: &[u8]) -> Result<ElfLoadPlan, ElfError> {
    if image.len() > MAX_IMAGE_BYTES {
        return Err(ElfError::ImageTooLarge);
    }
    if image.len() < ELF_HEADER_SIZE {
        return Err(ElfError::TooSmall);
    }
    if image[0..4] != *b"\x7fELF" {
        return Err(ElfError::BadMagic);
    }
    if image[4] != 2 {
        return Err(ElfError::UnsupportedClass);
    }
    if image[5] != 1 {
        return Err(ElfError::UnsupportedDataEncoding);
    }
    if image[6] != 1 {
        return Err(ElfError::UnsupportedVersion);
    }
    if image[7] != 0 && image[7] != 3 {
        return Err(ElfError::UnsupportedOsAbi);
    }
    let e_type = read_u16(image, 16);
    if e_type != ET_EXEC && e_type != ET_DYN {
        return Err(ElfError::UnsupportedType);
    }
    if read_u16(image, 18) != EM_X86_64 {
        return Err(ElfError::UnsupportedMachine);
    }
    if read_u32(image, 20) != 1 {
        return Err(ElfError::UnsupportedVersion);
    }
    let raw_entry = read_u64(image, 24);
    let phoff = read_u64(image, 32);
    if read_u32(image, 48) != 0 {
        return Err(ElfError::UnsupportedFlags);
    }
    if read_u16(image, 52) as usize != ELF_HEADER_SIZE {
        return Err(ElfError::BadHeaderSize);
    }
    if read_u16(image, 54) as usize != PROGRAM_HEADER_SIZE {
        return Err(ElfError::BadProgramHeaderSize);
    }
    let phnum = read_u16(image, 56) as usize;
    if phnum == 0 {
        return Err(ElfError::NoProgramHeaders);
    }
    if phnum > MAX_PROGRAM_HEADERS {
        return Err(ElfError::TooManyProgramHeaders);
    }
    // Program-header table must lie entirely inside the image.
    let ph_table_bytes = (phnum * PROGRAM_HEADER_SIZE) as u64;
    let ph_end = phoff
        .checked_add(ph_table_bytes)
        .ok_or(ElfError::ProgramHeadersOutOfBounds)?;
    if phoff == 0 || ph_end > image.len() as u64 {
        return Err(ElfError::ProgramHeadersOutOfBounds);
    }
    let phoff = phoff as usize;

    // First pass: collect raw PT_LOAD segments, refuse everything
    // this loader cannot honor exactly.
    let mut raw = [EMPTY_SEGMENT; MAX_LOAD_SEGMENTS];
    let mut raw_count = 0usize;
    for index in 0..phnum {
        let ph = phoff + index * PROGRAM_HEADER_SIZE;
        let p_type = read_u32(image, ph);
        let p_flags = read_u32(image, ph + 4);
        match p_type {
            PT_LOAD => {}
            PT_DYNAMIC | PT_INTERP => return Err(ElfError::DynamicLinkingUnsupported),
            PT_TLS => return Err(ElfError::TlsUnsupported),
            PT_GNU_STACK => {
                if p_flags & PF_X != 0 {
                    return Err(ElfError::ExecutableStackUnsupported);
                }
                continue;
            }
            PT_NULL | PT_NOTE | PT_PHDR | PT_GNU_EH_FRAME | PT_GNU_RELRO | PT_GNU_PROPERTY => {
                continue;
            }
            _ => return Err(ElfError::UnsupportedProgramHeader),
        }
        let p_offset = read_u64(image, ph + 8);
        let p_vaddr = read_u64(image, ph + 16);
        let p_filesz = read_u64(image, ph + 32);
        let p_memsz = read_u64(image, ph + 40);
        let p_align = read_u64(image, ph + 48);

        if p_memsz == 0 {
            // An empty load segment maps nothing; a non-zero file
            // size with zero memory size is contradictory.
            if p_filesz != 0 {
                return Err(ElfError::SegmentMemSmallerThanFile);
            }
            continue;
        }
        if raw_count >= MAX_LOAD_SEGMENTS {
            return Err(ElfError::TooManyLoadSegments);
        }
        if p_flags & !(PF_R | PF_W | PF_X) != 0 || p_flags & PF_R == 0 {
            return Err(ElfError::InvalidSegmentFlags);
        }
        if p_flags & PF_W != 0 && p_flags & PF_X != 0 {
            return Err(ElfError::SegmentWritableExecutable);
        }
        if p_memsz < p_filesz {
            return Err(ElfError::SegmentMemSmallerThanFile);
        }
        let file_end = p_offset
            .checked_add(p_filesz)
            .ok_or(ElfError::SegmentFileOutOfBounds)?;
        if file_end > image.len() as u64 {
            return Err(ElfError::SegmentFileOutOfBounds);
        }
        if p_align > 1 && !p_align.is_power_of_two() {
            return Err(ElfError::SegmentMisaligned);
        }
        // Page congruence is what makes page-granular mapping exact:
        // the byte offset inside the first page must match between
        // the file and memory views.
        if p_vaddr % PAGE_SIZE != p_offset % PAGE_SIZE {
            return Err(ElfError::SegmentMisaligned);
        }
        if p_align > PAGE_SIZE && p_vaddr % p_align != p_offset % p_align {
            return Err(ElfError::SegmentMisaligned);
        }
        if p_vaddr.checked_add(p_memsz).is_none() {
            return Err(ElfError::SegmentAddressOverflow);
        }
        raw[raw_count] = ElfSegment {
            va: p_vaddr,
            file_offset: p_offset as usize,
            file_size: p_filesz as usize,
            mem_size: p_memsz,
            flags: p_flags,
        };
        raw_count += 1;
    }
    if raw_count == 0 {
        return Err(ElfError::NoLoadSegments);
    }

    // Load bias: ET_EXEC loads where linked; ET_DYN is relocated so
    // its lowest segment page lands at the window base.
    let load_bias: i64 = if e_type == ET_DYN {
        let lowest_page = raw[..raw_count]
            .iter()
            .map(|segment| segment.page_start_va())
            .min()
            .unwrap_or(0);
        let bias = ELF_USER_BASE as i128 - lowest_page as i128;
        i64::try_from(bias).map_err(|_| ElfError::SegmentAddressOverflow)?
    } else {
        0
    };
    let apply_bias = |va: u64| -> Result<u64, ElfError> {
        va.checked_add_signed(load_bias)
            .ok_or(ElfError::SegmentAddressOverflow)
    };

    // Second pass: bias, window bounds, page disjointness, budget.
    let mut segments = [EMPTY_SEGMENT; MAX_LOAD_SEGMENTS];
    let mut page_count = 0usize;
    for (index, segment) in raw[..raw_count].iter().enumerate() {
        let va = apply_bias(segment.va)?;
        let end = va
            .checked_add(segment.mem_size)
            .ok_or(ElfError::SegmentAddressOverflow)?;
        if va < ELF_USER_BASE || end > ELF_SEGMENT_END {
            return Err(ElfError::SegmentOutsideWindow);
        }
        let placed = ElfSegment { va, ..*segment };
        for other in &segments[..index] {
            if placed.page_start_va() < other.page_end_va()
                && other.page_start_va() < placed.page_end_va()
            {
                return Err(ElfError::OverlappingSegments);
            }
        }
        page_count += placed.page_count();
        if page_count > ELF_USER_PAGES - 1 {
            return Err(ElfError::TooManyPages);
        }
        segments[index] = placed;
    }

    // Entry must be inside the file-backed part of an executable
    // segment: never BSS, never data, never outside the image.
    let entry = apply_bias(raw_entry)?;
    let entry_ok = segments[..raw_count].iter().any(|segment| {
        segment.executable() && entry >= segment.va && entry < segment.va + segment.file_size as u64
    });
    if !entry_ok {
        return Err(ElfError::EntryOutsideExecutableSegment);
    }

    Ok(ElfLoadPlan {
        entry,
        load_bias,
        segments,
        segment_count: raw_count,
        page_count,
    })
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    /// The real hello-elf program, assembled from source by
    /// `kernel/build.rs` — not a synthetic fixture.
    const HELLO_ELF: &[u8] = include_bytes!(env!("AWE_HELLO_ELF_PATH"));

    #[test]
    fn real_hello_elf_parses_into_expected_plan() {
        let plan = parse_elf64(HELLO_ELF).expect("hello-elf must load");
        assert_eq!(plan.entry, ELF_USER_BASE);
        assert_eq!(plan.load_bias, 0);
        assert_eq!(plan.segment_count, 3);
        assert_eq!(plan.page_count, 3);
        let flags: Vec<u32> = plan.segments().iter().map(|s| s.flags).collect();
        assert_eq!(flags, [PF_R | PF_X, PF_R, PF_R | PF_W]);
        for (index, segment) in plan.segments().iter().enumerate() {
            assert_eq!(segment.va, ELF_USER_BASE + index as u64 * PAGE_SIZE);
            assert_eq!(segment.page_count(), 1);
            assert!(segment.file_size > 0);
            assert!(segment.mem_size >= segment.file_size as u64);
        }
        // .data/.bss segment carries a BSS tail the mapper zeroes.
        let data = plan.segments()[2];
        assert!(data.mem_size > data.file_size as u64);
        // No segment may touch the reserved stack page.
        assert!(
            plan.segments()
                .iter()
                .all(|s| s.page_end_va() <= ELF_STACK_VA)
        );
    }

    #[test]
    fn window_constants_match_memory_module() {
        #[cfg(target_arch = "x86_64")]
        {
            assert_eq!(ELF_USER_BASE, crate::memory::x86_64::USER_WINDOW_BASE);
            assert_eq!(ELF_USER_END, crate::memory::x86_64::USER_WINDOW_END);
            assert_eq!(ELF_STACK_VA, crate::memory::x86_64::USER_STACK_VA);
            assert_eq!(ELF_USER_PAGES, crate::memory::x86_64::USER_WINDOW_PAGES);
        }
        assert_eq!(ELF_SEGMENT_END, ELF_STACK_VA);
        assert_eq!(ELF_USER_END - ELF_USER_BASE, 64 * PAGE_SIZE);
    }

    // --- Synthetic image builder for malformed-input tests. ---

    #[derive(Clone)]
    struct Phdr {
        p_type: u32,
        flags: u32,
        offset: u64,
        vaddr: u64,
        filesz: u64,
        memsz: u64,
        align: u64,
    }

    impl Phdr {
        fn load(flags: u32, offset: u64, vaddr: u64, filesz: u64, memsz: u64) -> Self {
            Self {
                p_type: PT_LOAD,
                flags,
                offset,
                vaddr,
                filesz,
                memsz,
                align: PAGE_SIZE,
            }
        }
        fn typed(p_type: u32, flags: u32) -> Self {
            Self {
                p_type,
                flags,
                offset: 0,
                vaddr: 0,
                filesz: 0,
                memsz: 0,
                align: 0,
            }
        }
    }

    /// Build an image with a valid header (entry = ELF_USER_BASE)
    /// and the given program headers; file size covers all segment
    /// file ranges the caller declares.
    fn build_image(phdrs: &[Phdr], file_len: usize) -> Vec<u8> {
        let mut image =
            std::vec![0u8; file_len.max(ELF_HEADER_SIZE + phdrs.len() * PROGRAM_HEADER_SIZE)];
        image[0..4].copy_from_slice(b"\x7fELF");
        image[4] = 2; // ELFCLASS64
        image[5] = 1; // little-endian
        image[6] = 1; // EV_CURRENT
        image[7] = 0; // System V
        image[16..18].copy_from_slice(&ET_EXEC.to_le_bytes());
        image[18..20].copy_from_slice(&EM_X86_64.to_le_bytes());
        image[20..24].copy_from_slice(&1u32.to_le_bytes());
        image[24..32].copy_from_slice(&ELF_USER_BASE.to_le_bytes());
        image[32..40].copy_from_slice(&(ELF_HEADER_SIZE as u64).to_le_bytes());
        image[52..54].copy_from_slice(&(ELF_HEADER_SIZE as u16).to_le_bytes());
        image[54..56].copy_from_slice(&(PROGRAM_HEADER_SIZE as u16).to_le_bytes());
        image[56..58].copy_from_slice(&(phdrs.len() as u16).to_le_bytes());
        for (index, phdr) in phdrs.iter().enumerate() {
            let ph = ELF_HEADER_SIZE + index * PROGRAM_HEADER_SIZE;
            image[ph..ph + 4].copy_from_slice(&phdr.p_type.to_le_bytes());
            image[ph + 4..ph + 8].copy_from_slice(&phdr.flags.to_le_bytes());
            image[ph + 8..ph + 16].copy_from_slice(&phdr.offset.to_le_bytes());
            image[ph + 16..ph + 24].copy_from_slice(&phdr.vaddr.to_le_bytes());
            image[ph + 24..ph + 32].copy_from_slice(&phdr.vaddr.to_le_bytes());
            image[ph + 32..ph + 40].copy_from_slice(&phdr.filesz.to_le_bytes());
            image[ph + 40..ph + 48].copy_from_slice(&phdr.memsz.to_le_bytes());
            image[ph + 48..ph + 56].copy_from_slice(&phdr.align.to_le_bytes());
        }
        image
    }

    fn text_segment() -> Phdr {
        Phdr::load(PF_R | PF_X, 0x1000, ELF_USER_BASE, 0x40, 0x40)
    }

    #[test]
    fn synthetic_valid_image_loads() {
        let image = build_image(
            &[
                text_segment(),
                Phdr::load(PF_R | PF_W, 0x2000, ELF_USER_BASE + 0x1000, 0x10, 0x80),
                Phdr::typed(PT_GNU_STACK, PF_R | PF_W),
            ],
            0x2010,
        );
        let plan = parse_elf64(&image).expect("valid synthetic image");
        assert_eq!(plan.entry, ELF_USER_BASE);
        assert_eq!(plan.segment_count, 2);
        assert_eq!(plan.page_count, 2);
        assert_eq!(plan.segments()[1].mem_size, 0x80);
    }

    #[test]
    fn header_corruption_fails_closed() {
        let valid = build_image(&[text_segment()], 0x1040);
        assert_eq!(parse_elf64(&[]), Err(ElfError::TooSmall));
        assert_eq!(parse_elf64(&valid[..63]), Err(ElfError::TooSmall));
        let mut huge = valid.clone();
        huge.resize(MAX_IMAGE_BYTES + 1, 0);
        assert_eq!(parse_elf64(&huge), Err(ElfError::ImageTooLarge));

        let mut cases: Vec<(usize, u8, ElfError)> = std::vec![
            (0, 0, ElfError::BadMagic),
            (4, 1, ElfError::UnsupportedClass), // ELFCLASS32
            (5, 2, ElfError::UnsupportedDataEncoding), // big-endian
            (6, 2, ElfError::UnsupportedVersion),
            (7, 9, ElfError::UnsupportedOsAbi),
        ];
        for (offset, value, error) in cases.drain(..) {
            let mut image = valid.clone();
            image[offset] = value;
            assert_eq!(parse_elf64(&image), Err(error), "offset {offset}");
        }
        let mut image = valid.clone();
        image[16..18].copy_from_slice(&1u16.to_le_bytes()); // ET_REL
        assert_eq!(parse_elf64(&image), Err(ElfError::UnsupportedType));
        let mut image = valid.clone();
        image[18..20].copy_from_slice(&0x28u16.to_le_bytes()); // EM_AARCH64
        assert_eq!(parse_elf64(&image), Err(ElfError::UnsupportedMachine));
        let mut image = valid.clone();
        image[20..24].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(parse_elf64(&image), Err(ElfError::UnsupportedVersion));
        let mut image = valid.clone();
        image[48..52].copy_from_slice(&1u32.to_le_bytes()); // e_flags
        assert_eq!(parse_elf64(&image), Err(ElfError::UnsupportedFlags));
        let mut image = valid.clone();
        image[52..54].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(parse_elf64(&image), Err(ElfError::BadHeaderSize));
        let mut image = valid.clone();
        image[54..56].copy_from_slice(&32u16.to_le_bytes());
        assert_eq!(parse_elf64(&image), Err(ElfError::BadProgramHeaderSize));
        let mut image = valid.clone();
        image[56..58].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(parse_elf64(&image), Err(ElfError::NoProgramHeaders));
        let mut image = valid.clone();
        image[56..58].copy_from_slice(&0xffffu16.to_le_bytes()); // PN_XNUM
        assert_eq!(parse_elf64(&image), Err(ElfError::TooManyProgramHeaders));
        // phoff past EOF, and phoff+table wrapping u64.
        let mut image = valid.clone();
        image[32..40].copy_from_slice(&0x9000u64.to_le_bytes());
        assert_eq!(
            parse_elf64(&image),
            Err(ElfError::ProgramHeadersOutOfBounds)
        );
        let mut image = valid;
        image[32..40].copy_from_slice(&(u64::MAX - 8).to_le_bytes());
        assert_eq!(
            parse_elf64(&image),
            Err(ElfError::ProgramHeadersOutOfBounds)
        );
    }

    #[test]
    fn unsupported_program_headers_fail_closed() {
        for (p_type, flags, error) in [
            (PT_INTERP, PF_R, ElfError::DynamicLinkingUnsupported),
            (PT_DYNAMIC, PF_R | PF_W, ElfError::DynamicLinkingUnsupported),
            (PT_TLS, PF_R, ElfError::TlsUnsupported),
            (
                PT_GNU_STACK,
                PF_R | PF_W | PF_X,
                ElfError::ExecutableStackUnsupported,
            ),
            (0x7000_0001, PF_R, ElfError::UnsupportedProgramHeader),
        ] {
            let image = build_image(&[text_segment(), Phdr::typed(p_type, flags)], 0x1040);
            assert_eq!(parse_elf64(&image), Err(error), "p_type {p_type:#x}");
        }
        // No load segment at all.
        let image = build_image(&[Phdr::typed(PT_NOTE, PF_R)], 0x100);
        assert_eq!(parse_elf64(&image), Err(ElfError::NoLoadSegments));
        // Empty load segment is ignored, not counted.
        let image = build_image(
            &[
                text_segment(),
                Phdr::load(PF_R, 0, ELF_USER_BASE + 0x9000, 0, 0),
            ],
            0x1040,
        );
        assert_eq!(
            parse_elf64(&image)
                .expect("empty segment ignored")
                .segment_count,
            1
        );
    }

    #[test]
    fn segment_validation_fails_closed() {
        let cases: Vec<(Phdr, ElfError)> = std::vec![
            // W+X and non-readable / unknown flag bits.
            (
                Phdr::load(PF_R | PF_W | PF_X, 0x1000, ELF_USER_BASE, 0x40, 0x40),
                ElfError::SegmentWritableExecutable,
            ),
            (
                Phdr::load(PF_X, 0x1000, ELF_USER_BASE, 0x40, 0x40),
                ElfError::InvalidSegmentFlags,
            ),
            (
                Phdr::load(PF_R | PF_X | 0x8, 0x1000, ELF_USER_BASE, 0x40, 0x40),
                ElfError::InvalidSegmentFlags,
            ),
            // memsz < filesz.
            (
                Phdr::load(PF_R | PF_X, 0x1000, ELF_USER_BASE, 0x80, 0x40),
                ElfError::SegmentMemSmallerThanFile,
            ),
            // File range past EOF; file range wrapping.
            (
                Phdr::load(PF_R | PF_X, 0x1000, ELF_USER_BASE, 0x4000, 0x4000),
                ElfError::SegmentFileOutOfBounds,
            ),
            (
                Phdr::load(PF_R | PF_X, u64::MAX - 8, ELF_USER_BASE, 0x40, 0x40),
                ElfError::SegmentFileOutOfBounds,
            ),
            // vaddr/offset page-incongruent; non-power-of-two align.
            (
                Phdr::load(PF_R | PF_X, 0x804, ELF_USER_BASE, 0x40, 0x40),
                ElfError::SegmentMisaligned,
            ),
            (
                Phdr {
                    align: 0x3000,
                    ..text_segment()
                },
                ElfError::SegmentMisaligned,
            ),
            // vaddr + memsz wraps u64.
            (
                Phdr::load(PF_R | PF_X, 0x1000, u64::MAX - 0xfff, 0, 0x2000),
                ElfError::SegmentAddressOverflow,
            ),
            // Below the window (kernel branch), above the window,
            // and into the reserved stack page.
            (
                Phdr::load(PF_R | PF_X, 0x1000, 0x10_0000, 0x40, 0x40),
                ElfError::SegmentOutsideWindow,
            ),
            (
                Phdr::load(PF_R | PF_X, 0x1000, ELF_USER_END, 0x40, 0x40),
                ElfError::SegmentOutsideWindow,
            ),
            (
                Phdr::load(PF_R | PF_X, 0x1000, ELF_STACK_VA, 0x40, 0x40),
                ElfError::SegmentOutsideWindow,
            ),
            (
                Phdr::load(PF_R | PF_X, 0x800, ELF_STACK_VA - 0x800, 0x40, 0x1000),
                ElfError::SegmentOutsideWindow,
            ),
        ];
        for (segment, error) in cases {
            let image = build_image(&[segment], 0x1040);
            assert_eq!(parse_elf64(&image), Err(error));
        }
    }

    #[test]
    fn overlapping_and_oversized_segments_fail_closed() {
        // Two segments sharing one page (different permissions):
        // refused rather than merged into a W+X page.
        let image = build_image(
            &[
                text_segment(),
                Phdr::load(PF_R | PF_W, 0x1040, ELF_USER_BASE + 0x40, 0x10, 0x10),
            ],
            0x1050,
        );
        assert_eq!(parse_elf64(&image), Err(ElfError::OverlappingSegments));
        // Distinct pages but overlapping byte ranges across a page
        // boundary.
        let image = build_image(
            &[
                Phdr::load(PF_R | PF_X, 0x1000, ELF_USER_BASE, 0x40, 0x1800),
                Phdr::load(PF_R, 0x2000, ELF_USER_BASE + 0x1000, 0x10, 0x10),
            ],
            0x2010,
        );
        assert_eq!(parse_elf64(&image), Err(ElfError::OverlappingSegments));
        // One segment spanning the whole segment region plus the
        // stack page is outside the window; spanning exactly the
        // segment region (63 pages) is the maximum that loads.
        let image = build_image(
            &[Phdr::load(
                PF_R | PF_X,
                0x1000,
                ELF_USER_BASE,
                0x40,
                (ELF_USER_PAGES as u64) * PAGE_SIZE,
            )],
            0x1040,
        );
        assert_eq!(parse_elf64(&image), Err(ElfError::SegmentOutsideWindow));
        let image = build_image(
            &[Phdr::load(
                PF_R | PF_X,
                0x1000,
                ELF_USER_BASE,
                0x40,
                (ELF_USER_PAGES as u64 - 1) * PAGE_SIZE,
            )],
            0x1040,
        );
        let plan = parse_elf64(&image).expect("63-page segment fits");
        assert_eq!(plan.page_count, ELF_USER_PAGES - 1);
    }

    #[test]
    fn entry_point_must_be_in_executable_file_bytes() {
        // Entry in the data segment.
        let mut image = build_image(
            &[
                text_segment(),
                Phdr::load(PF_R | PF_W, 0x2000, ELF_USER_BASE + 0x1000, 0x10, 0x10),
            ],
            0x2010,
        );
        image[24..32].copy_from_slice(&(ELF_USER_BASE + 0x1000).to_le_bytes());
        assert_eq!(
            parse_elf64(&image),
            Err(ElfError::EntryOutsideExecutableSegment)
        );
        // Entry in the executable segment's BSS tail (past filesz).
        let mut image = build_image(
            &[Phdr::load(PF_R | PF_X, 0x1000, ELF_USER_BASE, 0x40, 0x100)],
            0x1040,
        );
        image[24..32].copy_from_slice(&(ELF_USER_BASE + 0x80).to_le_bytes());
        assert_eq!(
            parse_elf64(&image),
            Err(ElfError::EntryOutsideExecutableSegment)
        );
        // Entry outside the window entirely.
        let mut image = build_image(&[text_segment()], 0x1040);
        image[24..32].copy_from_slice(&0x10_0000u64.to_le_bytes());
        assert_eq!(
            parse_elf64(&image),
            Err(ElfError::EntryOutsideExecutableSegment)
        );
        // No executable segment at all.
        let image = build_image(
            &[Phdr::load(PF_R | PF_W, 0x1000, ELF_USER_BASE, 0x40, 0x40)],
            0x1040,
        );
        assert_eq!(
            parse_elf64(&image),
            Err(ElfError::EntryOutsideExecutableSegment)
        );
    }

    #[test]
    fn et_dyn_is_relocated_to_window_base() {
        // ET_DYN linked at 0: text at 0, data one page up.
        let mut image = build_image(
            &[
                Phdr::load(PF_R | PF_X, 0x1000, 0, 0x40, 0x40),
                Phdr::load(PF_R | PF_W, 0x2000, 0x1000, 0x10, 0x10),
            ],
            0x2010,
        );
        image[16..18].copy_from_slice(&ET_DYN.to_le_bytes());
        image[24..32].copy_from_slice(&0u64.to_le_bytes());
        let plan = parse_elf64(&image).expect("ET_DYN relocates");
        assert_eq!(plan.load_bias, ELF_USER_BASE as i64);
        assert_eq!(plan.entry, ELF_USER_BASE);
        assert_eq!(plan.segments()[1].va, ELF_USER_BASE + 0x1000);

        // ET_DYN linked above the window biases down; a segment
        // that still lands outside after biasing is refused.
        let mut image = build_image(
            &[
                Phdr::load(PF_R | PF_X, 0x1000, 0x10_0000_0000, 0x40, 0x40),
                Phdr::load(
                    PF_R,
                    0x2000,
                    0x10_0000_0000 + ELF_USER_PAGES as u64 * PAGE_SIZE,
                    0x10,
                    0x10,
                ),
            ],
            0x2010,
        );
        image[16..18].copy_from_slice(&ET_DYN.to_le_bytes());
        image[24..32].copy_from_slice(&0x10_0000_0000u64.to_le_bytes());
        assert_eq!(parse_elf64(&image), Err(ElfError::SegmentOutsideWindow));
    }

    #[test]
    fn segment_page_math() {
        let segment = ElfSegment {
            va: ELF_USER_BASE + 0x800,
            file_offset: 0,
            file_size: 0,
            mem_size: 0x1000,
            flags: PF_R,
        };
        assert_eq!(segment.page_start_va(), ELF_USER_BASE);
        assert_eq!(segment.page_end_va(), ELF_USER_BASE + 0x2000);
        assert_eq!(segment.page_count(), 2);
        assert!(segment.readable() && !segment.writable() && !segment.executable());
    }
}
