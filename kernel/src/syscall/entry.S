.intel_syntax noprefix
.section .text
.global awe_syscall_entry
.type awe_syscall_entry, @function

# Single-CPU syscall entry for the two cell processes (slot 0 =
# bootstrap/parent, slot 1 = Spawn-created child).
#
# SYSCALL does not switch stacks, so save the user RSP and move to a
# kernel stack. Which slot is calling is decided here, from the
# loaded CR3 compared against AWE_PROC_CR3[0..2] -- never from a user
# argument -- and each slot gets its own user-RSP save slot, syscall
# kernel stack, and exit continuation. Separate syscall stacks are
# load-bearing: Yield parks a process inside its syscall handler
# with interrupts enabled, so the other process's syscalls (and CPL3
# timer IRQ frames at TSS rsp0) must not overwrite the parked frame.
# Interrupts are masked by FMASK on entry; only the Yield handler
# re-enables them, and it masks them again before returning here.
# A syscall from any other root (or with no stack/continuation
# installed) halts fail-closed. Per-CPU state is still required
# before SMP or untrusted applications.
awe_syscall_entry:
    # Park the registers slot selection needs to clobber. Scratch is
    # only live until the frame below is pushed onto the per-slot
    # kernel stack (IF masked throughout), so the other process
    # reusing it during a yield cannot corrupt a parked syscall.
    mov qword ptr [rip + AWE_SYSCALL_SCRATCH], rax
    mov qword ptr [rip + AWE_SYSCALL_SCRATCH + 8], r10
    mov qword ptr [rip + AWE_SYSCALL_SCRATCH + 16], r11
    mov rax, cr3
    movabs r10, 0x000ffffffffff000
    and rax, r10
    cmp rax, qword ptr [rip + AWE_PROC_CR3]
    je .Lawe_syscall_slot0
    cmp rax, qword ptr [rip + AWE_PROC_CR3 + 8]
    je .Lawe_syscall_slot1
    jmp .Lawe_syscall_no_kernel_stack
.Lawe_syscall_slot0:
    xor r10d, r10d
    jmp .Lawe_syscall_selected
.Lawe_syscall_slot1:
    mov r10, 8
.Lawe_syscall_selected:
    # r10 = slot byte offset (0 or 8) for every per-slot array.
    lea r11, [rip + AWE_SYSCALL_USER_RSP]
    mov qword ptr [r11 + r10], rsp
    lea r11, [rip + AWE_SYSCALL_KERNEL_STACK_TOP]
    mov rsp, qword ptr [r11 + r10]
    # Fail closed: with no validated kernel stack installed, pushing
    # the saved frame would write through address 0. Halt instead.
    test rsp, rsp
    jz .Lawe_syscall_no_kernel_stack
    and rsp, -16

    mov rax, qword ptr [rip + AWE_SYSCALL_SCRATCH]
    mov r11, qword ptr [rip + AWE_SYSCALL_SCRATCH + 16]

    # Save SYSRET return state and preserve user registers across the
    # Rust ABI. The slot offset is pushed last so it sits at [rsp]
    # after the dispatch call returns, on this slot's own stack.
    push r11
    push rcx
    push rbx
    push rbp
    push r12
    push r13
    push r14
    push r15
    push rdi
    push rsi
    push rdx
    push qword ptr [rip + AWE_SYSCALL_SCRATCH + 8]
    push r8
    push r9
    push r10

    # Dispatch(number = RAX, arg0 = RDI, arg1 = RSI, arg2 = RDX) in
    # SysV order (RDI, RSI, RDX, RCX). All user registers are already
    # saved above; RCX held the SYSRET return RIP and is restored
    # from the stack, so it is free to carry arg2 here.
    mov rcx, rdx
    mov rdx, rsi
    mov rsi, rdi
    mov rdi, rax
    call awe_syscall_dispatch_entry

    # EXIT/FAIL: dispatch returns RING3_EXIT_SENTINEL
    # (syscall::RING3_EXIT_SENTINEL, host-tested to match this
    # literal). Do not SYSRET back to Ring 3; jump to this slot's
    # installed kernel exit continuation on its own stack. IF is
    # masked again here (Yield re-masks before returning); the
    # continuation re-enables interrupts. Missing continuation = halt.
    movabs r10, 0xA0E10000000000E1
    cmp rax, r10
    je .Lawe_syscall_exit_to_kernel

    pop r10
    pop r9
    pop r8
    pop qword ptr [rip + AWE_SYSCALL_SCRATCH + 8]
    pop rdx
    pop rsi
    pop rdi
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbp
    pop rbx
    pop rcx
    pop r11

    mov qword ptr [rip + AWE_SYSCALL_SCRATCH], rax
    lea rax, [rip + AWE_SYSCALL_USER_RSP]
    mov rsp, qword ptr [rax + r10]
    mov r10, qword ptr [rip + AWE_SYSCALL_SCRATCH + 8]
    mov rax, qword ptr [rip + AWE_SYSCALL_SCRATCH]
    sysretq

.Lawe_syscall_exit_to_kernel:
    mov r10, qword ptr [rsp]
    lea rax, [rip + AWE_RING3_EXIT_RSP]
    mov rsp, qword ptr [rax + r10]
    test rsp, rsp
    jz .Lawe_syscall_no_kernel_stack
    lea rax, [rip + AWE_RING3_EXIT_RIP]
    mov rax, qword ptr [rax + r10]
    test rax, rax
    jz .Lawe_syscall_no_kernel_stack
    xor rbp, rbp
    cld
    jmp rax

.Lawe_syscall_no_kernel_stack:
    hlt
    jmp .Lawe_syscall_no_kernel_stack

.size awe_syscall_entry, .-awe_syscall_entry
.att_syntax prefix
