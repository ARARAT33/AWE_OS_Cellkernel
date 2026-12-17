# spawn-parent: ELF64 user program proving argv + Spawn + Yield + Wait.
#
# Launched by the kernel (ring3 phase spawn-parent) with the SysV-like
# initial stack [argc][argv[0]][argv[1]][NULL][strings...], argv =
# {"spawn-parent", "phase-d"}. It verifies its own argv, proves the
# Spawn syscall refuses an unknown image / kernel argv array /
# oversized argc / kernel argv string and the Wait syscall refuses
# an unknown pid / kernel status pointer / non-zero reserved arg,
# spawns spawn-child with argv {"spawn-child", "hello-from-parent",
# "42"} (expecting pid 257), proves a second spawn is refused
# ERR_BUSY while the child slot is taken, alternates Write/Yield so
# parent and child output interleaves under the scheduler, then
# Waits the child (blocking; expecting pid 257 and status 0 written
# over a sentinel), proves a double wait is refused ERR_NOT_FOUND,
# spawns a second child into the freed slot (expecting the fresh
# pid 258, never a reused pid), proves spawn is ERR_BUSY again
# while it runs, and Waits it too. It then proves SpawnPath refuses
# an unknown path (ERR_NOT_FOUND), a traversal path and a non-ELF
# ramfs file (ERR_INVALID_ARGUMENT), and a kernel path pointer
# (ERR_PERMISSION), spawns file-reader BY PATH from the ramfs
# ("/bin/file-reader", argv {"file-reader", "/etc/motd"}, expecting
# pid 259), and Waits it (status 0) — file-reader proves the ramfs
# Open/Read/Close syscalls from CPL3. Public CELL ABI only:
# Yield=0, Exit=1, Spawn=2, Write=8, Wait=9, SpawnPath=12; number
# in RAX, args in RDI/RSI/RDX. Every self-check failure exits with
# a distinct non-zero status.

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
    mov edx, 12
    call streq
    test rax, rax
    jz .Lfail_argv0
    mov rsi, qword ptr [rbp + 16]       # argv[1]
    lea rdi, [rip + expect_argv1]
    mov edx, 7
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

    # Spawn(99, child_argv, 3): unknown image -> ERR_NOT_FOUND=3.
    mov edi, 99
    lea rsi, [rip + child_argv]
    mov edx, 3
    call do_spawn
    cmp rax, 3
    jne .Lfail_spawn_image
    # Spawn(1, kernel_ptr, 1): argv array outside window -> ERR_PERMISSION=2.
    mov edi, 1
    mov esi, 0x100000
    mov edx, 1
    call do_spawn
    cmp rax, 2
    jne .Lfail_spawn_array
    # Spawn(1, child_argv, 99): argc over cap -> ERR_INVALID_ARGUMENT=1.
    mov edi, 1
    lea rsi, [rip + child_argv]
    mov edx, 99
    call do_spawn
    cmp rax, 1
    jne .Lfail_spawn_argc
    # Spawn(1, bad_argv, 1): argv[0] is a kernel pointer -> ERR_PERMISSION=2.
    mov edi, 1
    lea rsi, [rip + bad_argv]
    mov edx, 1
    call do_spawn
    cmp rax, 2
    jne .Lfail_spawn_string
    # Wait(257, &wait_status, 0) before any spawn -> ERR_NOT_FOUND=3.
    mov edi, 257
    lea rsi, [rip + wait_status]
    xor edx, edx
    call do_wait
    cmp rax, 3
    jne .Lfail_wait_unknown
    # Wait(257, kernel_ptr, 0): status outside window -> ERR_PERMISSION=2.
    mov edi, 257
    mov esi, 0x100000
    xor edx, edx
    call do_wait
    cmp rax, 2
    jne .Lfail_wait_status_ptr
    # Wait(257, &wait_status, 1): reserved non-zero -> ERR_INVALID_ARGUMENT=1.
    mov edi, 257
    lea rsi, [rip + wait_status]
    mov edx, 1
    call do_wait
    cmp rax, 1
    jne .Lfail_wait_reserved

    lea rsi, [rip + msg_refusals]
    lea rdx, [rip + msg_refusals_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_refusals

    # The real spawn: child argv is copied/validated by the kernel.
    mov edi, 1
    lea rsi, [rip + child_argv]
    mov edx, 3
    call do_spawn
    cmp rax, 257                # CHILD_PID
    jne .Lfail_spawn_child
    # Second spawn while the child slot is taken -> ERR_BUSY=4.
    mov edi, 1
    lea rsi, [rip + child_argv]
    mov edx, 3
    call do_spawn
    cmp rax, 4
    jne .Lfail_spawn_busy

    lea rsi, [rip + msg_spawned]
    lea rdx, [rip + msg_spawned_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_spawned

    # Interleave with the child: write a tick, yield a quantum, repeat.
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

    # Wait(257, &wait_status, 0): blocks until the child exits,
    # returns the pid, writes the exit status over the sentinel.
    movabs rax, 0x5A5A5A5A5A5A5A5A
    mov qword ptr [rip + wait_status], rax
    mov edi, 257
    lea rsi, [rip + wait_status]
    xor edx, edx
    call do_wait
    cmp rax, 257
    jne .Lfail_wait_child
    cmp qword ptr [rip + wait_status], 0
    jne .Lfail_wait_status
    # Double wait: the zombie was consumed, pid is gone -> ERR_NOT_FOUND=3.
    mov edi, 257
    lea rsi, [rip + wait_status]
    xor edx, edx
    call do_wait
    cmp rax, 3
    jne .Lfail_wait_double
    # The slot was freed by Wait: respawn reuses it under a fresh pid.
    mov edi, 1
    lea rsi, [rip + child_argv]
    mov edx, 3
    call do_spawn
    cmp rax, 258                # fresh pid, slot reused
    jne .Lfail_respawn_child
    # Spawn while the second child runs -> ERR_BUSY=4 again.
    mov edi, 1
    lea rsi, [rip + child_argv]
    mov edx, 3
    call do_spawn
    cmp rax, 4
    jne .Lfail_respawn_busy

    lea rsi, [rip + msg_reused]
    lea rdx, [rip + msg_reused_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_reused

    # Wait(258, &wait_status, 0): blocks until the second child exits.
    movabs rax, 0x5A5A5A5A5A5A5A5A
    mov qword ptr [rip + wait_status], rax
    mov edi, 258
    lea rsi, [rip + wait_status]
    xor edx, edx
    call do_wait
    cmp rax, 258
    jne .Lfail_wait_second
    cmp qword ptr [rip + wait_status], 0
    jne .Lfail_wait_second_status

    # SpawnPath("/no/such/program", reader_argv, 2): unknown path
    # -> ERR_NOT_FOUND=3.
    lea rdi, [rip + path_unknown]
    lea rsi, [rip + reader_argv]
    mov edx, 2
    call do_spawn_path
    cmp rax, 3
    jne .Lfail_spawn_path_unknown
    # SpawnPath("/bin/../etc/motd", ...): traversal -> ERR_INVALID_ARGUMENT=1.
    lea rdi, [rip + path_traversal]
    lea rsi, [rip + reader_argv]
    mov edx, 2
    call do_spawn_path
    cmp rax, 1
    jne .Lfail_spawn_path_traversal
    # SpawnPath("/etc/motd", ...): ramfs file but not ELF64
    # -> ERR_INVALID_ARGUMENT=1.
    lea rdi, [rip + path_motd]
    lea rsi, [rip + reader_argv]
    mov edx, 2
    call do_spawn_path
    cmp rax, 1
    jne .Lfail_spawn_path_nonelf
    # SpawnPath(kernel_ptr, ...): path outside window -> ERR_PERMISSION=2.
    mov edi, 0x100000
    lea rsi, [rip + reader_argv]
    mov edx, 2
    call do_spawn_path
    cmp rax, 2
    jne .Lfail_spawn_path_kernel

    lea rsi, [rip + msg_path_refusals]
    lea rdx, [rip + msg_path_refusals_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_path_refusals

    # The real spawn-by-path: file-reader from the ramfs.
    lea rdi, [rip + path_reader]
    lea rsi, [rip + reader_argv]
    mov edx, 2
    call do_spawn_path
    cmp rax, 259                # fresh pid, slot reused again
    jne .Lfail_spawn_path_reader

    lea rsi, [rip + msg_path_spawned]
    lea rdx, [rip + msg_path_spawned_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_path_spawned

    # Wait(259, &wait_status, 0): file-reader reads the ramfs and
    # exits 0 only if every Open/Read/Close check passed.
    movabs rax, 0x5A5A5A5A5A5A5A5A
    mov qword ptr [rip + wait_status], rax
    mov edi, 259
    lea rsi, [rip + wait_status]
    xor edx, edx
    call do_wait
    cmp rax, 259
    jne .Lfail_wait_reader
    cmp qword ptr [rip + wait_status], 0
    jne .Lfail_wait_reader_status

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

# do_spawn(rdi=image, rsi=argv, rdx=argc) -> rax: public Spawn.
do_spawn:
    mov eax, 2
    syscall
    ret

# do_wait(rdi=pid, rsi=status_ptr, rdx=reserved) -> rax: public Wait.
do_wait:
    mov eax, 9
    syscall
    ret

# do_spawn_path(rdi=path, rsi=argv, rdx=argc) -> rax: public SpawnPath.
do_spawn_path:
    mov eax, 12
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
.Lfail_write_argv:
    mov edi, 15
    jmp do_exit
.Lfail_spawn_image:
    mov edi, 16
    jmp do_exit
.Lfail_spawn_array:
    mov edi, 17
    jmp do_exit
.Lfail_spawn_argc:
    mov edi, 18
    jmp do_exit
.Lfail_spawn_string:
    mov edi, 19
    jmp do_exit
.Lfail_write_refusals:
    mov edi, 20
    jmp do_exit
.Lfail_spawn_child:
    mov edi, 21
    jmp do_exit
.Lfail_spawn_busy:
    mov edi, 22
    jmp do_exit
.Lfail_write_spawned:
    mov edi, 23
    jmp do_exit
.Lfail_write_tick:
    mov edi, 24
    jmp do_exit
.Lfail_yield:
    mov edi, 25
    jmp do_exit
.Lfail_write_done:
    mov edi, 26
    jmp do_exit
.Lfail_wait_unknown:
    mov edi, 27
    jmp do_exit
.Lfail_wait_status_ptr:
    mov edi, 28
    jmp do_exit
.Lfail_wait_reserved:
    mov edi, 29
    jmp do_exit
.Lfail_wait_child:
    mov edi, 30
    jmp do_exit
.Lfail_wait_status:
    mov edi, 31
    jmp do_exit
.Lfail_wait_double:
    mov edi, 32
    jmp do_exit
.Lfail_respawn_child:
    mov edi, 33
    jmp do_exit
.Lfail_respawn_busy:
    mov edi, 34
    jmp do_exit
.Lfail_write_reused:
    mov edi, 35
    jmp do_exit
.Lfail_wait_second:
    mov edi, 36
    jmp do_exit
.Lfail_wait_second_status:
    mov edi, 37
    jmp do_exit
.Lfail_spawn_path_unknown:
    mov edi, 38
    jmp do_exit
.Lfail_spawn_path_traversal:
    mov edi, 39
    jmp do_exit
.Lfail_spawn_path_nonelf:
    mov edi, 40
    jmp do_exit
.Lfail_spawn_path_kernel:
    mov edi, 41
    jmp do_exit
.Lfail_write_path_refusals:
    mov edi, 42
    jmp do_exit
.Lfail_spawn_path_reader:
    mov edi, 43
    jmp do_exit
.Lfail_write_path_spawned:
    mov edi, 44
    jmp do_exit
.Lfail_wait_reader:
    mov edi, 45
    jmp do_exit
.Lfail_wait_reader_status:
    mov edi, 46
    jmp do_exit

# do_exit(edi=status) -> !: public Exit(status).
do_exit:
    mov eax, 1
    syscall
.Lpark:
    jmp .Lpark

    .section .rodata, "a"
expect_argv0:
    .ascii "spawn-parent"
expect_argv1:
    .ascii "phase-d"
msg_argv:
    .ascii "parent: argv verified argc=2 argv0=spawn-parent argv1=phase-d\r\n"
msg_argv_end:
msg_refusals:
    .ascii "parent: spawn+wait refusals verified (not-found/permission/invalid)\r\n"
msg_refusals_end:
msg_spawned:
    .ascii "parent: spawned child pid=257, second spawn refused busy\r\n"
msg_spawned_end:
msg_reused:
    .ascii "parent: waited child pid=257 status=0, double wait refused, slot reused pid=258\r\n"
msg_reused_end:
msg_path_refusals:
    .ascii "parent: spawn-path refusals verified (not-found/traversal/non-elf/permission)\r\n"
msg_path_refusals_end:
msg_path_spawned:
    .ascii "parent: spawned file-reader by path /bin/file-reader pid=259\r\n"
msg_path_spawned_end:
msg_done:
    .ascii "parent done\r\n"
msg_done_end:
child_arg0:
    .asciz "spawn-child"
child_arg1:
    .asciz "hello-from-parent"
child_arg2:
    .asciz "42"
reader_arg0:
    .asciz "file-reader"
reader_arg1:
    .asciz "/etc/motd"
path_reader:
    .asciz "/bin/file-reader"
path_unknown:
    .asciz "/no/such/program"
path_traversal:
    .asciz "/bin/../etc/motd"
path_motd:
    .asciz "/etc/motd"

    .section .data, "aw"
child_argv:
    .quad child_arg0
    .quad child_arg1
    .quad child_arg2
reader_argv:
    .quad reader_arg0
    .quad reader_arg1
bad_argv:
    .quad 0x100000
wait_status:
    .quad 0
tick_msg:
    .ascii "parent tick "
tick_digit:
    .ascii "?"
    .ascii "\r\n"
tick_msg_end:
