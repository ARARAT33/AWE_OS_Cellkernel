# ELF64 user-program loader

Status: implemented and boot-verified under QEMU (kernel-direct,
BIOS image, ISO) on 2026-12-17. First loaded program: `hello-elf`
(`kernel/user/hello-elf/`), a real static ELF64 executable assembled
from source by GNU `as`/`ld` during the kernel build
(`kernel/build.rs`); no prebuilt binary is checked in.

## How it works

1. `kernel::elf::parse_elf64` validates the untrusted image
   fail-closed and returns a load plan (entry, segments, page
   count) or a specific `ElfError`. It maps/copies nothing.
2. The Ring 3 cell launcher (`kernel/src/ring3_cell.rs`, phase
   `elf64-hello`, after the public-ABI and isolation-probe phases)
   copies each `PT_LOAD` segment into dedicated frames
   (zero-filling BSS and page gaps), builds the per-process page
   tables with exactly the segment pages plus one RW+NX stack page
   mapped (`memory::x86_64::build_process_address_space_with_user_pages`),
   loads the process CR3, and `iretq`s to CPL3 at the ELF entry.
3. The program uses the public syscall ABI (`Write=8`, `Exit=1`).
   `Write` buffers must be inside the user window **and** actually
   mapped in the process tables (page-table walk in the dispatch),
   so a buffer in an unmapped hole between segments is refused with
   `ERR_PERMISSION`, never dereferenced by the kernel.
4. Clean `Exit(0)` (or a CPL3 page fault) lands in the exit
   continuation, which restores the bootstrap CR3, destroys the
   process tables, and reports the outcome on serial. A faulting
   program is reaped; the kernel and heartbeat continue.

## Address-space layout

User window: `0x40000000..0x40040000` (64 pages, PDPT slot 1, one
PT). Segments may occupy the first 63 pages; the top page
(`0x4003f000`) is the loader-provided stack. Holes stay unmapped.
Kernel identity branch (0..1 GiB) remains supervisor-only in the
process root.

## Acceptance rules (all fail-closed)

- ELF64, little-endian, `ET_EXEC` or `ET_DYN`, `EM_X86_64`,
  System V/GNU OSABI, `e_flags == 0`, exact header/phdr sizes.
- Static only: `PT_INTERP`, `PT_DYNAMIC`, `PT_TLS` refused; unknown
  phdr types refused; executable `PT_GNU_STACK` refused. No
  relocations are applied, so `ET_DYN` images must be
  relocation-free; they are biased so their lowest segment page
  lands at the window base.
- Segments: readable, never W+X, `p_memsz >= p_filesz`, file range
  inside the image, page-congruent `p_vaddr`/`p_offset`, no
  wraparound, fully inside the segment region (never the stack
  page), pairwise page-disjoint (stricter than the ELF spec:
  sharing a page would merge two permission sets).
- Entry point inside the file-backed part of an executable segment.
- Bounds: image ≤ 1 MiB, ≤ 32 program headers, ≤ 16 load segments,
  ≤ 63 segment pages.
- The page-table layer re-validates every user leaf (present+user,
  valid frame, no W+X, no duplicate page) before publishing it.

## Evidence

- Host tests: `cargo +nightly test -p aweos-kernel` — 700 passed,
  including 10 loader tests (real hello-elf plan + synthetic
  malformed images: bad magic, 32-bit, big-endian, wrong machine,
  W+X, overlapping/wrapping/out-of-window segments, entry in
  data/BSS, dynamic/TLS/exec-stack, ET_DYN relocation) and 3
  page-table tests (exact leaves, holes, mapped-range walk,
  fail-closed fills).
- QEMU: `scripts/qemu-boot-smoke.sh` — 5/5 PASS. Serial shows the
  loader refusing a bad-magic copy, segment lines
  (`R-X`/`R--`/`RW-`), the program's rodata and data writes
  (`data counter=42, bss zeroed, stack ok`), the refused hole
  write, clean exit, final CPL0 PASS, heartbeat continuing.

## Honest limits

- The image is embedded in the kernel; there is no filesystem,
  spawn syscall, or argv/envp/auxv yet. One process slot, one
  global syscall-entry state, no capability checks.
- No dynamic linking, relocations, TLS, or demand paging; the
  whole image is copied eagerly into a fixed 64-page frame pool.
- Only `Write`/`Exit` syscalls exist for loaded programs.
- Kernel identity leaves are still RW+X (W^X applies to the user
  window only).
- Building the kernel now requires GNU binutils (`as`/`ld`) for
  the embedded user program; `kernel/build.rs` fails loudly if
  they are missing (`AS`/`LD` override the tool paths).
