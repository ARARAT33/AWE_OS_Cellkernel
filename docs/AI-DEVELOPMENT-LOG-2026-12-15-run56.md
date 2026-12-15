# Run 56 engineering report — 2026-12-15

## Scope

Run 55's priority list item 4 (bounded ELF64 PT_LOAD loading, segment
permissions, alignment/overlap validation) was taken as this run's source
change. This run implements the parsing and validation half of that priority:
a new fail-closed kernel-image load planner in the aweloader library. No
memory writes, page-table changes or control transfer are performed or claimed.

## Implementation

- New module boot/aweloader/src/kernel_image.rs, registered in lib.rs:
  - plan_kernel_load parses a 64-bit little-endian ELF image with safe byte
    reads only (no unsafe pointer casts, no allocation in the no_std path).
  - Accepts only ET_EXEC images: relocations are intentionally unsupported,
    so the plan is exact and no relocation policy can silently move the kernel.
  - Validates per segment: PT_LOAD type, non-zero memory size, memory size at
    least file size, file range inside the image, address arithmetic without
    overflow, alignment of zero or a power of two at least one page, ELF
    file-offset/virtual-address congruence, read permission, and rejection of
    writable+executable segments.
  - Validates the whole image: program-header table bounds and entry size, at
    least one and at most MAX_LOADABLE_SEGMENTS (16) loadable segments, no
    virtual overlap between ordered segments, a cumulative memory footprint
    bounded by MAX_KERNEL_MEMORY (512 MiB), and an entry point that falls
    inside an executable segment.
  - Produces KernelLoadPlan: entry, segments ordered by virtual address with
    permissions, and total memory footprint.
- The previously orphaned elf64.rs parsing remains untouched; the new module
  is self-contained and uses only safe reads, so it cannot repeat the unsafe
  pointer-cast pattern of the orphan module.

## Tests

Sixteen host unit tests cover: exact planning of a two-segment image, bss-only
tails, magic/class/endianness/version rejection, ET_DYN and wrong-machine
rejection, zero entry, program-header table bounds and entry-size rejection,
segment file ranges outside the image, memory size below file size, empty
segments, writable-executable and non-readable permission rejection,
sub-page and non-power-of-two alignment, congruence violations, overlapping
segments, adjacent-but-touching acceptance, entry outside an executable
segment, capacity overflow, zero loadable segments, header-order-independent
ordering, cumulative footprint bounding, and a hand-built minimal image that
plans successfully.

## Validation boundary

No local cargo, rustc or QEMU was available in the execution container, so no
local compile or emulator claim is made. Validation of this run is: GitHub
Actions CI on the exact main head after this commit (Quality Gate workspace
tests, Clippy, rustfmt, UEFI-target check/Clippy). This module is compiled and
unit-tested on the host test target only; it is not yet called from the UEFI
entry path, so no emulator-boot claim is made.

## Next priorities

1. Wire plan_kernel_load into the UEFI entry path after secure_handoff()
   succeeds, with the QEMU fail-closed assertions that a bad image aborts
   before any segment copy.
2. Implement the bounded segment copy and page-table mapping that consumes
   KernelLoadPlan, then the control transfer and kernel-side BootInfo marker.
3. Continue Run 55 priorities 1-3 (CI-only signed KERNEL.EWI, ephemeral test
   trust root, OVMF positive/negative verification) and the separate
   durable-storage and NIC-networking milestones.
