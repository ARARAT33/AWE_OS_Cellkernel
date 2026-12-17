# hello-elf: first real ELF64 user program for the Cellkernel loader.
#
# Linked as a static ET_EXEC at the user-window base (see hello.ld)
# with three page-disjoint PT_LOAD segments: .text R+X, .rodata R,
# .data/.bss R+W. It runs at CPL3 under its own per-process CR3 and
# uses only the public CELL syscall ABI (Write=8, Exit=1; number in
# RAX, args in RDI/RSI/RDX, result in RAX). Every self-check failure
# exits with a distinct non-zero status so the kernel reap log shows
# exactly which check broke; success is Exit(0).
#
# Checks, in order:
#   3  not running at CPL3 (CS RPL != 3)
#   4  user stack push/pop round-trip broke
#   5  Write(1, rodata_msg) did not return the full length
#   6  .data counter was not 41 on entry / did not become 42
#   7  .bss was not zero-filled by the loader, or is not writable
#   8  Write(1, data_msg) did not return the full length
#   9  Write to an unmapped hole inside the user window not refused
#  10  Write with a kernel buffer not refused (ERR_PERMISSION=2)

    .intel_syntax noprefix

    .section .text, "ax"
    .global _start
_start:
    # Prove CPL3 from our own CS before trusting anything else.
    mov ax, cs
    and eax, 3
    cmp eax, 3
    jne .Lfail_cpl

    # Prove the loader-provided user stack page.
    movabs rax, 0xCE1157AC600D0001
    push rax
    pop rcx
    cmp rcx, rax
    jne .Lfail_stack

    # Write(1, msg, len) with the message in the R-only segment.
    lea rsi, [rip + msg]
    lea rdx, [rip + msg_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_rodata

    # .data must arrive with its file contents and be writable:
    # counter starts at 41, becomes 42.
    mov rax, qword ptr [rip + counter]
    cmp rax, 41
    jne .Lfail_data
    inc rax
    mov qword ptr [rip + counter], rax
    cmp qword ptr [rip + counter], 42
    jne .Lfail_data

    # .bss must arrive zero-filled (memsz > filesz tail) and writable.
    cmp qword ptr [rip + buffer], 0
    jne .Lfail_bss
    movabs rax, 0xB550B550B550B550
    mov qword ptr [rip + buffer], rax
    cmp qword ptr [rip + buffer], rax
    jne .Lfail_bss

    # Patch the counter's units digit into the .data message and
    # Write it from the R+W segment, proving the kernel copies from
    # the same page this program just wrote.
    mov rax, qword ptr [rip + counter]
    xor edx, edx
    mov ecx, 10
    div rcx                     # rdx = counter % 10
    add dl, 0x30                # ASCII digit
    mov byte ptr [rip + data_msg_digit], dl
    lea rsi, [rip + data_msg]
    lea rdx, [rip + data_msg_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_data

    # Write with a buffer in an unmapped hole of the user window
    # (0x40020000: inside the window, no segment/stack page there)
    # must be refused with ERR_PERMISSION=2, never dereferenced.
    mov esi, 0x40020000
    mov edx, 8
    call do_write
    cmp rax, 2
    jne .Lfail_hole

    # Write with a kernel buffer must likewise be refused.
    mov esi, 0x100000
    mov edx, 8
    call do_write
    cmp rax, 2
    jne .Lfail_kernel_buf

    xor edi, edi                # Exit(0)
    jmp do_exit

# do_write(rsi=buf, rdx=len) -> rax: public Write(1, buf, len).
do_write:
    mov edi, 1
    mov eax, 8
    syscall
    ret

.Lfail_cpl:
    mov edi, 3
    jmp do_exit
.Lfail_stack:
    mov edi, 4
    jmp do_exit
.Lfail_write_rodata:
    mov edi, 5
    jmp do_exit
.Lfail_data:
    mov edi, 6
    jmp do_exit
.Lfail_bss:
    mov edi, 7
    jmp do_exit
.Lfail_write_data:
    mov edi, 8
    jmp do_exit
.Lfail_hole:
    mov edi, 9
    jmp do_exit
.Lfail_kernel_buf:
    mov edi, 10
    jmp do_exit

# do_exit(edi=status) -> !: public Exit(status).
do_exit:
    mov eax, 1
    syscall
.Lpark:
    jmp .Lpark

    .section .rodata, "a"
msg:
    .ascii "hello from ELF64 user program (rodata segment)\r\n"
msg_end:

    .section .data, "aw"
counter:
    .quad 41
data_msg:
    .ascii "elf64 user program: data counter=4"
data_msg_digit:
    .ascii "?"
    .ascii ", bss zeroed, stack ok\r\n"
data_msg_end:

    .section .bss, "aw", @nobits
buffer:
    .skip 64
