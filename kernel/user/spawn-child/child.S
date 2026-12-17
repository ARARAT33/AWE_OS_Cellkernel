# spawn-child: ELF64 user program created by the Spawn syscall.
#
# The kernel builds its initial stack as [argc][argv[0..argc-1]][NULL]
# [strings...] from the argv the parent passed to Spawn, expected
# here as {"spawn-child", "hello-from-parent", "42"}. It verifies
# argc/argv exactly (including the NULL terminator), then alternates
# Write/Yield so its output interleaves with the parent's under the
# scheduler, proving both processes are dispatched. Public CELL ABI
# only: Yield=0, Exit=1, Write=8. Every self-check failure exits
# with a distinct non-zero status.

    .intel_syntax noprefix

    .section .text, "ax"
    .global _start
_start:
    mov ax, cs
    and eax, 3
    cmp eax, 3
    jne .Lfail_cpl

    mov rbp, rsp                # rbp = &argc for the whole program
    cmp qword ptr [rbp], 3      # argc
    jne .Lfail_argc
    cmp qword ptr [rbp + 32], 0 # argv[3] must be NULL
    jne .Lfail_argv_null

    mov rsi, qword ptr [rbp + 8]        # argv[0]
    lea rdi, [rip + expect_argv0]
    mov edx, 11
    call streq
    test rax, rax
    jz .Lfail_argv0
    mov rsi, qword ptr [rbp + 16]       # argv[1]
    lea rdi, [rip + expect_argv1]
    mov edx, 17
    call streq
    test rax, rax
    jz .Lfail_argv1
    mov rsi, qword ptr [rbp + 24]       # argv[2]
    lea rdi, [rip + expect_argv2]
    mov edx, 2
    call streq
    test rax, rax
    jz .Lfail_argv2

    lea rsi, [rip + msg_argv]
    lea rdx, [rip + msg_argv_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_argv

    # Interleave with the parent: write a tick, yield a quantum, repeat.
    xor r12d, r12d
.Ltick_loop:
    mov rax, r12
    add al, 0x30
    mov byte ptr [rip + tick_digit], al
    lea rsi, [rip + tick_msg]
    lea rdx, [rip + tick_msg_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_tick
    call do_yield
    test rax, rax
    jnz .Lfail_yield
    inc r12
    cmp r12, 4
    jne .Ltick_loop

    lea rsi, [rip + msg_done]
    lea rdx, [rip + msg_done_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_done

    xor edi, edi                # Exit(0)
    jmp do_exit

# streq(rsi=str, rdi=expected, rdx=len) -> rax: 1 iff str == expected
# and str[len] is the NUL terminator.
streq:
    xor ecx, ecx
.Lstreq_loop:
    cmp rcx, rdx
    je .Lstreq_end
    mov al, byte ptr [rsi + rcx]
    cmp al, byte ptr [rdi + rcx]
    jne .Lstreq_no
    inc rcx
    jmp .Lstreq_loop
.Lstreq_end:
    cmp byte ptr [rsi + rdx], 0
    jne .Lstreq_no
    mov eax, 1
    ret
.Lstreq_no:
    xor eax, eax
    ret

# do_write(rsi=buf, rdx=len) -> rax: public Write(1, buf, len).
do_write:
    mov edi, 1
    mov eax, 8
    syscall
    ret

# do_yield() -> rax: public Yield.
do_yield:
    xor edi, edi
    xor esi, esi
    xor edx, edx
    xor eax, eax
    syscall
    ret

.Lfail_cpl:
    mov edi, 3
    jmp do_exit
.Lfail_argc:
    mov edi, 11
    jmp do_exit
.Lfail_argv_null:
    mov edi, 12
    jmp do_exit
.Lfail_argv0:
    mov edi, 13
    jmp do_exit
.Lfail_argv1:
    mov edi, 14
    jmp do_exit
.Lfail_argv2:
    mov edi, 15
    jmp do_exit
.Lfail_write_argv:
    mov edi, 16
    jmp do_exit
.Lfail_write_tick:
    mov edi, 17
    jmp do_exit
.Lfail_yield:
    mov edi, 18
    jmp do_exit
.Lfail_write_done:
    mov edi, 19
    jmp do_exit

# do_exit(edi=status) -> !: public Exit(status).
do_exit:
    mov eax, 1
    syscall
.Lpark:
    jmp .Lpark

    .section .rodata, "a"
expect_argv0:
    .ascii "spawn-child"
expect_argv1:
    .ascii "hello-from-parent"
expect_argv2:
    .ascii "42"
msg_argv:
    .ascii "child: argv verified argc=3 argv1=hello-from-parent argv2=42\r\n"
msg_argv_end:
msg_done:
    .ascii "child done\r\n"
msg_done_end:

    .section .data, "aw"
tick_msg:
    .ascii "child tick "
tick_digit:
    .ascii "?"
    .ascii "\r\n"
tick_msg_end:
