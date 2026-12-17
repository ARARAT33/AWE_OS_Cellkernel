# file-reader: ELF64 user program spawned BY PATH from the ramfs
# (/bin/file-reader) proving Open/Read/Close over the read-only
# in-memory filesystem.
#
# Launched by spawn-parent via SpawnPath("/bin/file-reader", argv)
# with argv = {"file-reader", "/etc/motd"}. It verifies its argv,
# proves the filesystem syscalls refuse a traversal path
# (ERR_INVALID_ARGUMENT), an unknown path (ERR_NOT_FOUND), a kernel
# path pointer (ERR_PERMISSION), and Read/Close on a bogus fd, then
# opens /etc/motd (expecting fd 3) and /etc/awe-release (fd 4) at
# the same time, proves Read refuses a kernel buffer, a read-only
# (.rodata) buffer, and an oversized length without advancing the
# offset, reads /etc/awe-release fully (verifying the exact bytes,
# then EOF = 0, then Close), reads /etc/motd in two chunks
# (16 + 28 bytes, verifying the exact contents), proves EOF on the
# next read, Writes both files' contents to the console, Closes,
# and proves Read/Close after Close are refused. Public CELL ABI
# only: Exit=1, Read=7, Write=8, Open=10, Close=11; number in RAX,
# args in RDI/RSI/RDX. Every self-check failure exits with a
# distinct non-zero status.

    .intel_syntax noprefix

    .section .text, "ax"
    .global _start
_start:
    mov ax, cs
    and eax, 3
    cmp eax, 3
    jne .Lfail_cpl

    mov rbp, rsp                # rbp = &argc for the whole program
    cmp qword ptr [rbp], 2      # argc
    jne .Lfail_argc
    cmp qword ptr [rbp + 24], 0 # argv[2] must be NULL
    jne .Lfail_argv_null
    mov rsi, qword ptr [rbp + 8]        # argv[0]
    lea rdi, [rip + expect_argv0]
    mov edx, 11
    call streq
    test rax, rax
    jz .Lfail_argv0
    mov rsi, qword ptr [rbp + 16]       # argv[1]
    lea rdi, [rip + expect_argv1]
    mov edx, 9
    call streq
    test rax, rax
    jz .Lfail_argv1

    lea rsi, [rip + msg_argv]
    lea rdx, [rip + msg_argv_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_argv

    # Open("/etc/../etc/motd"): traversal -> ERR_INVALID_ARGUMENT=1.
    lea rdi, [rip + path_traversal]
    call do_open
    cmp rax, 1
    jne .Lfail_open_traversal
    # Open("/no/such/file"): unknown -> ERR_NOT_FOUND=3.
    lea rdi, [rip + path_unknown]
    call do_open
    cmp rax, 3
    jne .Lfail_open_unknown
    # Open(kernel_ptr): outside the user window -> ERR_PERMISSION=2.
    mov edi, 0x100000
    call do_open
    cmp rax, 2
    jne .Lfail_open_kernel
    # Read(99, buf, 16) / Close(99): bogus fd -> ERR_INVALID_ARGUMENT=1.
    mov edi, 99
    lea rsi, [rip + read_buf]
    mov edx, 16
    call do_read
    cmp rax, 1
    jne .Lfail_read_bad_fd
    mov edi, 99
    call do_close
    cmp rax, 1
    jne .Lfail_close_bad_fd

    # Open both files; fds are allocated from 3 upward per process.
    lea rdi, [rip + path_motd]
    call do_open
    cmp rax, 3
    jne .Lfail_open_motd
    lea rdi, [rip + path_release]
    call do_open
    cmp rax, 4
    jne .Lfail_open_release

    # Read refusals on the open motd fd must not advance its offset:
    # kernel buffer -> ERR_PERMISSION=2, read-only .rodata buffer ->
    # ERR_PERMISSION=2 (kernel must not write into RO pages),
    # oversized length -> ERR_INVALID_ARGUMENT=1.
    mov edi, 3
    mov esi, 0x100000
    mov edx, 16
    call do_read
    cmp rax, 2
    jne .Lfail_read_kernel_buf
    mov edi, 3
    lea rsi, [rip + expect_motd]
    mov edx, 16
    call do_read
    cmp rax, 2
    jne .Lfail_read_ro_buf
    mov edi, 3
    lea rsi, [rip + read_buf]
    mov edx, 257
    call do_read
    cmp rax, 1
    jne .Lfail_read_oversize

    # Read /etc/awe-release (fd 4) fully: 32 bytes, exact contents,
    # then EOF (0), then Close (0). Its offset is independent of
    # the still-open motd fd.
    mov edi, 4
    lea rsi, [rip + read_buf]
    mov edx, 64
    call do_read
    cmp rax, 32
    jne .Lfail_read_release_len
    lea rsi, [rip + read_buf]
    lea rdi, [rip + expect_release]
    mov edx, 32
    call memeq
    test rax, rax
    jz .Lfail_read_release_bytes
    lea rsi, [rip + read_buf]
    mov edx, 32
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_release
    mov edi, 4
    lea rsi, [rip + read_buf]
    mov edx, 64
    call do_read
    test rax, rax               # EOF
    jnz .Lfail_read_release_eof
    mov edi, 4
    call do_close
    test rax, rax
    jnz .Lfail_close_release

    # Read /etc/motd (fd 3) in two chunks: 16 bytes, then a 64-byte
    # request returning the remaining 28, verifying exact contents
    # (which also proves the earlier refused reads left the offset
    # at 0), then EOF.
    mov edi, 3
    lea rsi, [rip + read_buf]
    mov edx, 16
    call do_read
    cmp rax, 16
    jne .Lfail_read_motd_chunk1
    mov edi, 3
    lea rsi, [rip + read_buf + 16]
    mov edx, 64
    call do_read
    cmp rax, 28
    jne .Lfail_read_motd_chunk2
    lea rsi, [rip + read_buf]
    lea rdi, [rip + expect_motd]
    mov edx, 44
    call memeq
    test rax, rax
    jz .Lfail_read_motd_bytes
    lea rsi, [rip + read_buf]
    mov edx, 44
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_motd
    mov edi, 3
    lea rsi, [rip + read_buf]
    mov edx, 16
    call do_read
    test rax, rax               # EOF
    jnz .Lfail_read_motd_eof
    mov edi, 3
    call do_close
    test rax, rax
    jnz .Lfail_close_motd
    # After Close the fd is gone: Read/Close -> ERR_INVALID_ARGUMENT=1.
    mov edi, 3
    lea rsi, [rip + read_buf]
    mov edx, 16
    call do_read
    cmp rax, 1
    jne .Lfail_read_after_close
    mov edi, 3
    call do_close
    cmp rax, 1
    jne .Lfail_close_after_close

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

# memeq(rsi=a, rdi=b, rdx=len) -> rax: 1 iff the len bytes match.
memeq:
    xor ecx, ecx
.Lmemeq_loop:
    cmp rcx, rdx
    je .Lmemeq_yes
    mov al, byte ptr [rsi + rcx]
    cmp al, byte ptr [rdi + rcx]
    jne .Lmemeq_no
    inc rcx
    jmp .Lmemeq_loop
.Lmemeq_yes:
    mov eax, 1
    ret
.Lmemeq_no:
    xor eax, eax
    ret

# do_write(rsi=buf, rdx=len) -> rax: public Write(1, buf, len).
do_write:
    mov edi, 1
    mov eax, 8
    syscall
    ret

# do_open(rdi=path) -> rax: public Open(path, 0, 0).
do_open:
    xor esi, esi
    xor edx, edx
    mov eax, 10
    syscall
    ret

# do_read(rdi=fd, rsi=buf, rdx=len) -> rax: public Read.
do_read:
    mov eax, 7
    syscall
    ret

# do_close(rdi=fd) -> rax: public Close(fd, 0, 0).
do_close:
    xor esi, esi
    xor edx, edx
    mov eax, 11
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
.Lfail_write_argv:
    mov edi, 15
    jmp do_exit
.Lfail_open_traversal:
    mov edi, 16
    jmp do_exit
.Lfail_open_unknown:
    mov edi, 17
    jmp do_exit
.Lfail_open_kernel:
    mov edi, 18
    jmp do_exit
.Lfail_read_bad_fd:
    mov edi, 19
    jmp do_exit
.Lfail_close_bad_fd:
    mov edi, 20
    jmp do_exit
.Lfail_open_motd:
    mov edi, 21
    jmp do_exit
.Lfail_open_release:
    mov edi, 22
    jmp do_exit
.Lfail_read_kernel_buf:
    mov edi, 23
    jmp do_exit
.Lfail_read_ro_buf:
    mov edi, 24
    jmp do_exit
.Lfail_read_oversize:
    mov edi, 25
    jmp do_exit
.Lfail_read_release_len:
    mov edi, 26
    jmp do_exit
.Lfail_read_release_bytes:
    mov edi, 27
    jmp do_exit
.Lfail_write_release:
    mov edi, 28
    jmp do_exit
.Lfail_read_release_eof:
    mov edi, 29
    jmp do_exit
.Lfail_close_release:
    mov edi, 30
    jmp do_exit
.Lfail_read_motd_chunk1:
    mov edi, 31
    jmp do_exit
.Lfail_read_motd_chunk2:
    mov edi, 32
    jmp do_exit
.Lfail_read_motd_bytes:
    mov edi, 33
    jmp do_exit
.Lfail_write_motd:
    mov edi, 34
    jmp do_exit
.Lfail_read_motd_eof:
    mov edi, 35
    jmp do_exit
.Lfail_close_motd:
    mov edi, 36
    jmp do_exit
.Lfail_read_after_close:
    mov edi, 37
    jmp do_exit
.Lfail_close_after_close:
    mov edi, 38
    jmp do_exit
.Lfail_write_done:
    mov edi, 39
    jmp do_exit

# do_exit(edi=status) -> !: public Exit(status).
do_exit:
    mov eax, 1
    syscall
.Lpark:
    jmp .Lpark

    .section .rodata, "a"
expect_argv0:
    .ascii "file-reader"
expect_argv1:
    .ascii "/etc/motd"
msg_argv:
    .ascii "file-reader: argv verified argc=2 argv1=/etc/motd, spawned by path\r\n"
msg_argv_end:
msg_done:
    .ascii "file-reader done: ramfs open/read/close + EOF + refusals verified\r\n"
msg_done_end:
path_motd:
    .asciz "/etc/motd"
path_release:
    .asciz "/etc/awe-release"
path_traversal:
    .asciz "/etc/../etc/motd"
path_unknown:
    .asciz "/no/such/file"
expect_motd:
    .ascii "hello from ramfs /etc/motd via read syscall\n"
expect_release:
    .ascii "NAME=Cellkernel\nVERSION=wave-11\n"

    .section .bss, "aw", @nobits
read_buf:
    .skip 256
