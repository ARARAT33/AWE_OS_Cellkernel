/* AWEOS 16-bit BIOS Stage1 / El Torito / MBR Boot Sector */
.code16
.text
.global _start
_start:
    jmp $0x0000, $real_start

real_start:
    cli
    xor %ax, %ax
    mov %ax, %ds
    mov %ax, %es
    mov %ax, %ss
    mov $0x7C00, %sp
    sti

    /* Save BIOS boot drive number passed in DL */
    mov %dl, boot_drive

    /*
     * El Torito no-emulation CD boot (SeaBIOS/Bochs report DL >= 0xE0)
     * addresses INT 13h extended reads in 2048-byte sectors, unlike
     * hard disks (512-byte sectors). The image builder patches
     * dap_lba/dap_sectors in the matching units for each medium;
     * here only the chunk cap and buffer advance differ.
     */
    cmp $0xE0, %dl
    jb 6f
    movb $7, para_shift    /* 2048 / 16 = 128 paragraphs per sector */
    movw $16, chunk_max    /* 16 * 2048 = 32 KiB per read */
6:

    /*
     * Init COM1 (38400 8N1, same divisor the kernel uses; the
     * kernel re-inits it later) so stage1 progress is visible on
     * serial, not only VGA: a pre-kernel failure otherwise leaves
     * an empty serial log with no way to tell how far boot got.
     * Table pairs are (port low byte, value); DH stays 0x03.
     * Markers: msg_boot, then 'L' = kernel loaded, 'J' = jumping
     * to kernel entry, 'E' = disk read error, '!' = bad ELF.
     */
    mov $0x03, %dh
    mov $serial_cfg, %si
    mov $5, %cx
7:
    lodsb
    mov %al, %dl
    lodsb
    out %al, %dx
    loop 7b

    /* Print boot message (VGA + serial) */
    mov $msg_boot, %si
    call print_str

    /*
     * Load the kernel with Extended Read (INT 13h, AH=0x42) in chunks
     * of at most 64 sectors: BIOS implementations reject the single
     * 570-sector request the image builder patches into dap_sectors.
     * Advance the DAP LBA and buffer segment after each chunk.
     */
    mov dap_sectors, %ax
    mov %ax, remaining
load_loop:
    cmpw $0, remaining
    je 3f
    mov remaining, %ax
    cmp chunk_max, %ax
    jbe 4f
    mov chunk_max, %ax
4:
    mov %ax, dap_count
    mov %ax, chunk
    mov $dap, %si
    mov boot_drive, %dl
    mov $0x42, %ah
    int $0x13
    jnc 5f

    /* If AH=0x42 fails, print 'E' (serial + VGA) and halt */
    mov $'E', %al
    call serial_putc
    mov $0x0E45, %ax
    int $0x10
halt_loop:
    cli
    hlt
    jmp halt_loop

/* Write AL to COM1, waiting for THR empty. Preserves AX and DX. */
serial_putc:
    push %dx
    push %ax
serial_wait:
    mov $0x3FD, %dx
    in %dx, %al
    test $0x20, %al
    jz serial_wait
    pop %ax
    mov $0x3F8, %dx
    out %al, %dx
    pop %dx
    ret

/* Print NUL-terminated string at SI to serial and VGA. */
print_str:
    lodsb
    orb %al, %al
    jz print_done
    call serial_putc
    mov $0x0E, %ah
    mov $0x07, %bx
    int $0x10
    jmp print_str
print_done:
    ret

5:
    mov chunk, %ax
    sub %ax, remaining
    add %ax, dap_lba
    adcw $0, dap_lba+2
    mov para_shift, %cl
    shl %cl, %ax           /* sectors * sector_size / 16 = paragraphs */
    add %ax, dap_buffer+2  /* advance buffer segment */
    jmp load_loop

3:
    mov $'L', %al
    call serial_putc

    /*
     * Interrupts off from here to kernel entry. They were enabled
     * for the BIOS disk reads above, but there is no IDT yet:
     * IDTR still describes the real-mode IVT, so a timer IRQ
     * delivered during the protected-mode segment copy below is
     * dispatched through a garbage gate and triple-faults before
     * the kernel can print anything (observed 2026-12-17: QEMU
     * -d int showed vector 8 / error 0x42 mid-copy, IF=1, empty
     * serial log; it became deterministic once the kernel copy
     * outgrew the 55 ms PIT period). The kernel entry does its
     * own cli and installs IDT/PIC before re-enabling.
     */
    cli

    /* Enable A20 line via Fast A20 port 0x92; never set bit 0,
     * which is the fast-reset line, not part of A20 gating. */
    in $0x92, %al
    and $0xFE, %al
    or $0x02, %al
    out %al, $0x92

    /* Load 32-bit GDT */
    lgdt gdt_descriptor

    /* Enable Protected Mode in CR0 */
    mov %cr0, %eax
    or $0x00000001, %eax
    mov %eax, %cr0

    /* Far jump to 32-bit code segment */
    ljmp $0x08, $pm_start

.code32
pm_start:
    mov $0x10, %ax
    mov %ax, %ds
    mov %ax, %es
    mov %ax, %fs
    mov %ax, %gs
    mov %ax, %ss
    /* Stack below the staging buffer (and below this boot sector
     * at 0x7C00): the old 0x90000 stack sat inside the staged
     * kernel image, so segment-copy pushes corrupted staged
     * .data bytes before they were copied. */
    mov $0x00007C00, %esp

    /*
     * Load the kernel ELF64 image staged at 0x8000 by its program
     * headers: for each PT_LOAD segment copy p_filesz bytes from
     * buffer+p_offset to p_paddr and zero the p_memsz-p_filesz tail
     * (BSS). The previous raw copy of the whole ELF file to 1 MiB put
     * every section one page above its linked address, so the jump
     * target never contained _start and the BIOS/ISO images could not
     * boot. All addresses/sizes are taken from the low 32 bits; the
     * kernel is linked below 4 GiB (see kernel-bin/linker.ld).
     */
    cld
    mov $0x00008000, %ebp          /* ELF image base */
    cmpl $0x464C457F, (%ebp)       /* "\x7fELF" */
    jne pm_halt
    mov 0x20(%ebp), %ebx           /* e_phoff (low 32 bits) */
    add %ebp, %ebx                 /* first program header */
    movzwl 0x36(%ebp), %edx        /* e_phentsize */
    movzwl 0x38(%ebp), %ecx        /* e_phnum */
1:
    test %ecx, %ecx
    jz 4f
    push %ecx
    push %ebx
    cmpl $1, (%ebx)                /* p_type == PT_LOAD */
    jne 3f
    mov 0x08(%ebx), %esi           /* p_offset (low 32 bits) */
    add %ebp, %esi
    mov 0x18(%ebx), %edi           /* p_paddr (low 32 bits) */
    mov 0x20(%ebx), %ecx           /* p_filesz (low 32 bits) */
    rep movsb
    mov 0x28(%ebx), %ecx           /* p_memsz (low 32 bits) */
    sub 0x20(%ebx), %ecx           /* BSS tail length */
    xor %eax, %eax
    rep stosb
3:
    pop %ebx
    pop %ecx
    add %edx, %ebx                 /* next program header */
    dec %ecx
    jmp 1b
4:
    /*
     * Enter the kernel at e_entry. Stage1 provides no Multiboot info
     * structure, so pass EAX=0/EBX=0: kernel-bin treats that as the
     * direct-entry path with its bounded fallback memory region.
     * (Passing the Multiboot2 magic with EBX=0 was rejected by
     * rust_main as an invalid handoff.) Passing a real E820 map is
     * future work; do not claim one here.
     */
    mov $'J', %al
    call pm_serial_putc
    xor %eax, %eax
    xor %ebx, %ebx
    mov 0x18(%ebp), %ecx           /* e_entry (low 32 bits) */
    jmp *%ecx

pm_halt:
    mov $'!', %al
    call pm_serial_putc
    cli
    hlt
    jmp pm_halt

/* 32-bit twin of serial_putc (COM1 already initialised above). */
pm_serial_putc:
    push %edx
    push %eax
pm_serial_wait:
    mov $0x3FD, %dx
    in %dx, %al
    test $0x20, %al
    jz pm_serial_wait
    pop %eax
    mov $0x3F8, %dx
    out %al, %dx
    pop %edx
    ret

.align 4
boot_drive: .byte 0
msg_boot: .asciz "Booting AWEOS...\r\n"
/* COM1 config: IER=0, LCR=DLAB, DLL=3 (38400), DLM=0, LCR=8N1 */
serial_cfg: .byte 0xF9,0x00, 0xFB,0x80, 0xF8,0x03, 0xF9,0x00, 0xFB,0x03

.align 4
.global dap
dap:
    .byte 16        /* DAP size */
    .byte 0         /* Reserved */
dap_count:
    .word 0         /* Sectors in the current chunk (set by load_loop) */
.global dap_buffer
dap_buffer:
    .word 0x0000    /* Buffer offset */
    /*
     * Buffer segment (0x0800:0x0000 = 0x8000). The staging window
     * is 0x8000..0xA0000: above this boot sector/stack (0x7C00)
     * and below the VGA aperture at 0xA0000, which does not store
     * bytes. The previous 0x10000 base gave only 576 KiB, and the
     * kernel PT_LOAD span outgrew it (2026-12-17): the .data tail
     * staged into VGA memory and BIOS/ISO boot crashed in early
     * kernel entry while the direct/PVH path kept working. The
     * image builder loads only the PT_LOAD span and refuses to
     * build if it no longer fits this window (EBDA reserve at
     * 0x9F000), so further growth fails loudly at build time.
     */
    .word 0x0800
.global dap_lba
dap_lba:
    .quad 16        /* Starting LBA sector (patched by image builder) */
/* Total kernel sectors, patched by the image builder (not part of DAP). */
.global dap_sectors
dap_sectors:
    .word 512
remaining:
    .word 0
chunk:
    .word 0
chunk_max:
    .word 64               /* hard disk: 64 * 512 = 32 KiB per read */
para_shift:
    .byte 5                /* hard disk: 512 / 16 = 32 paragraphs */

.align 8
gdt_start:
    .quad 0x0000000000000000               /* Null descriptor */
    .quad 0x00CF9A000000FFFF               /* 32-bit Code: Base 0, Limit 4GB */
    .quad 0x00CF92000000FFFF               /* 32-bit Data: Base 0, Limit 4GB */
gdt_end:

gdt_descriptor:
    .word gdt_end - gdt_start - 1
    .long gdt_start
