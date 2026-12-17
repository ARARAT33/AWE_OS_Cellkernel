/* Linker script for spawn-parent, the ELF64 spawn parent program.
 *
 * Static ET_EXEC at the Cellkernel user-window base 0x40000000
 * (kernel::elf::ELF_USER_BASE) with three page-disjoint PT_LOAD
 * segments, matching the loader's W^X and page-overlap rules:
 *   .text   R+X   0x40000000
 *   .rodata R     0x40001000
 *   .data/.bss R+W 0x40002000 (.bss is the memsz > filesz tail)
 * The ELF header/program headers are not part of any load segment.
 */
ENTRY(_start)

PHDRS {
    text   PT_LOAD FLAGS(5); /* R+X */
    rodata PT_LOAD FLAGS(4); /* R   */
    data   PT_LOAD FLAGS(6); /* R+W */
}

SECTIONS {
    . = 0x40000000;
    .text : { *(.text) } :text

    . = ALIGN(0x1000);
    .rodata : { *(.rodata) } :rodata

    . = ALIGN(0x1000);
    .data : { *(.data) } :data
    .bss  : { *(.bss) } :data

    /DISCARD/ : { *(.note*) *(.eh_frame*) *(.comment) }
}
