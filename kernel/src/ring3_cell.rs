#![no_std]

//! Ring 3 user cell under its own per-process CR3 (x86_64 bring-up).
//!
//! A dedicated kernel thread builds a per-process address space
//! (`memory::x86_64::build_process_address_space`): its own
//! PML4/PDPT/PD tables mapping the kernel identity branch
//! supervisor-only plus a two-page user window (code RO+X at
//! [`USER_CELL_CODE_VA`], stack RW+NX above it). The scheduler
//! records the process CR3 for this thread, so timer preemption
//! switches CR3 with the thread. Two incarnations run in sequence:
//!
//! 1. **Public ABI cell** — verifies CPL3 via its own CS, round-trips
//!    a magic through its user stack, calls public `Write(1, msg,
//!    len)` (kernel copies the validated user buffer to the serial
//!    console), proves a kernel-buffer write and a bad-fd write are
//!    refused, round-trips the bootstrap HELLO, then calls public
//!    `Exit(0)`. The exit continuation restores the bootstrap CR3,
//!    destroys the process tables, and reaps the incarnation.
//! 2. **Isolation probe cell** — same address-space construction,
//!    writes a line via public `Write`, then deliberately attempts a
//!    CPL3 write to a supervisor kernel page
//!    ([`ISOLATION_KERNEL_PAGE_VA`]). The resulting user page fault is
//!    handled by reaping the cell (frame rewritten to the exit
//!    continuation) instead of halting the kernel.
//! 3. **ELF64 user program** — the real hello-elf executable
//!    (`kernel/user/hello-elf/`, assembled from source at kernel
//!    build time and embedded) is parsed/validated by
//!    [`crate::elf::parse_elf64`], its `PT_LOAD` segments are copied
//!    into dedicated frames (BSS zero-filled) and mapped with their
//!    segment permissions into the 64-page user window plus a RW+NX
//!    stack page, and it runs at CPL3 from its ELF entry point using
//!    public `Write`/`Exit`. A deliberately corrupted header is
//!    refused by the loader first, in-kernel, as fail-closed
//!    evidence. Heartbeat and console continue after the reap.
//! 4. **Spawn + argv + second process** — spawn-parent
//!    (`kernel/user/spawn-parent/`) runs in slot 0 with a
//!    kernel-built argc/argv stack, proves `Spawn` refusals, then
//!    creates spawn-child (`kernel/user/spawn-child/`) in slot 1 via
//!    the public `Spawn` syscall: the kernel validates/copies the
//!    parent's argv strings, loads the child ELF into slot 1's own
//!    frames/tables, builds its argc/argv stack, and starts it on
//!    its own scheduler thread under its own CR3. Parent and child
//!    then alternate `Write`/`Yield` ticks, so both processes'
//!    output interleaves in the serial log with per-slot write/yield
//!    accounting and scheduler switch counts as evidence. The
//!    parent then `Wait`s the child (blocking until it exits,
//!    receiving its exit status, freeing the slot), proves a double
//!    wait is refused, spawns a second child into the reused slot
//!    under a fresh pid, and `Wait`s that one too — slot reuse with
//!    zombie semantics (`crate::process_slots`), including reuse of
//!    the exited child's scheduler thread slot. The parent then
//!    proves `SpawnPath` refusals (unknown path, traversal path,
//!    non-ELF file, kernel path pointer) and spawns
//!    **file-reader** by path from the ramfs
//!    (`crate::ramfs`, `/bin/file-reader`, pid 259), which proves
//!    `Open`/`Read`/`Close` over `/etc/motd` and
//!    `/etc/awe-release` (exact bytes, chunked reads, EOF, refused
//!    kernel/read-only buffers) before the parent `Wait`s it too.
//!    Only after that sequence passes does the serial shell's
//!    `run <path> [args]` become enabled ([`run_shell_program`]):
//!    it spawns a ramfs ELF program into the same child slot under
//!    a shell-owned parent identity, waits for it (bounded), and
//!    reports the real exit status — e.g. `run /bin/fs-tool`,
//!    which proves the writable `/tmp` overlay and the
//!    `Stat`/`ReadDir`/`Create`/`Unlink`/`Truncate` syscalls.
//!
//! Honest scope: two process slots (one spawnable), not general
//! multi-process isolation: the ramfs base is embedded read-only
//! at build time with a bounded writable `/tmp` overlay (no disk,
//! no persistence, directories only as path prefixes), only
//! slot 0 may spawn/wait via syscalls (the shell run path is a
//! separate kernel-side parent, enabled only after the boot
//! sequence, one program at a time),
//! and only its own children, `Wait` is bounded and polls the
//! allocator while parked (no wait queue / blocked state yet),
//! `Yield` waits out a quantum instead of blocking, no dynamic
//! linking/relocations, no capability checks, and the kernel
//! identity leaves remain RW+X (W^X applies to the user window).
//! Timer preemption of a cell works through the IRQ frame path (TSS
//! rsp0) plus the scheduler's per-thread CR3 reload; per-slot
//! syscall stacks keep a `Yield`-parked process's frame intact while
//! the other process runs.

#[cfg(target_arch = "x86_64")]
pub use crate::memory::x86_64::{USER_CELL_CODE_VA, USER_CELL_STACK_TOP, USER_CELL_STACK_VA};

/// Supervisor kernel page the isolation probe tries (and must fail)
/// to write from CPL3: 1 MiB, inside the identity-mapped kernel
/// branch, present + writable + supervisor-only in both roots.
pub const ISOLATION_KERNEL_PAGE_VA: u64 = 0x10_0000;
/// Page-fault error code for that attempt: present | write | user.
pub const ISOLATION_FAULT_ERROR: u64 = 0x07;

/// Payload must fit the single user code page.
pub const fn validate_payload_len(len: usize) -> bool {
    len != 0 && len <= 4096
}

/// Build a SysV-like argc/argv initial stack in `stack` (the
/// process's stack-page frame bytes) and return the initial RSP VA.
///
/// Layout, from RSP upward: `argc`, `argv[0..argc]`, a NULL pointer,
/// alignment padding, then the NUL-terminated argument strings at the
/// top of the page. RSP is 16-byte aligned (the entry contract).
/// Fail-closed: 1..=[`crate::syscall::MAX_ARGC`] arguments, each
/// 1..=[`crate::syscall::MAX_ARG_LEN`] printable-ASCII bytes, and
/// everything must fit the supplied stack slice; on refusal the
/// slice may be partially written but no RSP is returned, so the
/// caller must not enter the process.
pub fn build_argv_stack(stack: &mut [u8], stack_top_va: u64, args: &[&[u8]]) -> Option<u64> {
    use crate::syscall::{MAX_ARG_LEN, MAX_ARGC};
    if args.is_empty() || args.len() as u64 > MAX_ARGC || stack_top_va & 0xF != 0 {
        return None;
    }
    for arg in args {
        if arg.is_empty()
            || arg.len() > MAX_ARG_LEN
            || !arg.iter().all(|byte| (0x20..=0x7e).contains(byte))
        {
            return None;
        }
    }
    let base_va = stack_top_va.checked_sub(stack.len() as u64)?;
    // Strings packed at the top, last argument highest.
    let mut cursor = stack.len();
    let mut string_offsets = [0usize; MAX_ARGC as usize];
    for (index, arg) in args.iter().enumerate().rev() {
        cursor = cursor.checked_sub(arg.len() + 1)?;
        stack[cursor..cursor + arg.len()].copy_from_slice(arg);
        stack[cursor + arg.len()] = 0;
        string_offsets[index] = cursor;
    }
    // Pointer array below the strings, padded so RSP stays 16-aligned.
    let array_bytes = ((args.len() + 2) * 8 + 15) & !15;
    let rsp_offset = (cursor & !15).checked_sub(array_bytes)?;
    let write_word = |offset: usize, value: u64, stack: &mut [u8]| {
        stack[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    };
    write_word(rsp_offset, args.len() as u64, stack);
    for (index, offset) in string_offsets.iter().take(args.len()).enumerate() {
        write_word(
            rsp_offset + (index + 1) * 8,
            base_va + *offset as u64,
            stack,
        );
    }
    write_word(rsp_offset + (args.len() + 1) * 8, 0, stack);
    let rsp_va = base_va + rsp_offset as u64;
    if rsp_va & 0xF != 0 {
        return None;
    }
    Some(rsp_va)
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
mod bare {
    use super::{
        ISOLATION_FAULT_ERROR, ISOLATION_KERNEL_PAGE_VA, USER_CELL_CODE_VA, USER_CELL_STACK_TOP,
        build_argv_stack, validate_payload_len,
    };
    use crate::arch::x86_64::gdt::{KERNEL_CODE_SELECTOR, KERNEL_DATA_SELECTOR};
    use crate::arch::x86_64::isr::InterruptFrame;
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::elf::{ELF_STACK_VA, ELF_USER_BASE, ElfError, parse_elf64};
    use crate::entry::{enter_userspace, validate_user_entry};
    use crate::memory::x86_64::{
        PROCESS_SLOTS, USER_STACK_TOP, USER_WINDOW_PAGES, activate_address_space, bootstrap_cr3,
        build_process_address_space, build_process_address_space_slot, current_cr3,
        destroy_process_address_space_slot, process_cr3, process_cr3_slot, process_slot_of_cr3,
        process_user_range_mapped_slot, user_leaf_flags,
    };
    use crate::process_slots::{ProcessSlotAllocator, SlotState, WaitLookup, wait_status_for_exit};
    use crate::ramfs::{BOOT_RAMFS, MAX_PATH_LEN, RamFsError, global_view};
    use crate::scheduler::preemptive;
    use crate::syscall::{
        ERR_BUSY, ERR_INVALID_ARGUMENT, ERR_NO_MEMORY, ERR_NOT_FOUND, ERR_NOT_IMPLEMENTED,
        ERR_PERMISSION, FIRST_CHILD_PID, MAX_ARG_LEN, MAX_ARGC, ProcessCaps, WAIT_TICKS,
        copy_user_path, record_ring3_fault, reset_ring3_cell_state, ring3_exit_continuation,
        ring3_exit_result, ring3_exit_status, ring3_fault, ring3_read_stats, ring3_write_stats,
        ring3_yield_calls, set_ring3_exit_continuation, set_slot_caps, set_spawn_handler,
        set_spawn_path_handler, set_wait_handler, slot_caps, user_fault_reapable,
    };

    /// The one spawnable process slot (slot 0 is the parent). The
    /// allocator below has one entry, for this slot.
    const CHILD_SLOT: usize = 1;

    #[repr(C, align(4096))]
    struct Page([u8; 4096]);
    #[repr(C, align(16))]
    struct ExitStack([u8; 16384]);

    static mut USER_CODE_PAGE: Page = Page([0; 4096]);
    static mut USER_STACK_PAGE: Page = Page([0; 4096]);
    /// Per-slot exit-continuation stacks: reaping one process must
    /// not disturb the other's parked state.
    static mut EXIT_STACKS: [ExitStack; PROCESS_SLOTS] =
        [const { ExitStack([0; 16384]) }; PROCESS_SLOTS];
    /// Frame pools for loaded ELF programs, per process slot: one
    /// dedicated frame per user-window page index (segment pages +
    /// stack page at the top index). Holes stay unmapped; their
    /// frames stay unused. Parent and child map the same VAs to
    /// different frames under different CR3s.
    static mut ELF_FRAMES: [[Page; USER_WINDOW_PAGES]; PROCESS_SLOTS] =
        [const { [const { Page([0; 4096]) }; USER_WINDOW_PAGES] }; PROCESS_SLOTS];

    /// The real ELF64 user programs, assembled from `kernel/user/*/`
    /// by `kernel/build.rs` and embedded (no checked-in binaries).
    static HELLO_ELF: &[u8] = include_bytes!(env!("AWE_HELLO_ELF_PATH"));
    static PARENT_ELF: &[u8] = include_bytes!(env!("AWE_SPAWN_PARENT_ELF_PATH"));
    static CHILD_ELF: &[u8] = include_bytes!(env!("AWE_SPAWN_CHILD_ELF_PATH"));
    /// Set when incarnation 1 (public write+exit) reaped cleanly.
    static mut PHASE_A_OK: u64 = 0;
    /// Spawn is enabled only while the spawn-parent phase runs, so
    /// the earlier bootstrap cells cannot create a child.
    static mut SPAWN_ENABLED: u64 = 0;
    /// Shell `run` is enabled only after the whole boot cell
    /// sequence passes and the child slot is empty again, so a
    /// shell program can never steal the slot/pids the boot
    /// sequence's accounting depends on.
    static mut SHELL_RUN_ENABLED: u64 = 0;
    /// Allocator parent identity for shell-run programs (not a
    /// process slot: slot 0/1 are the cell processes; only the
    /// shell wait path may consume a shell child's zombie).
    const SHELL_PARENT_SLOT: usize = 2;
    /// Child-slot allocator (Empty/Running/Zombie): `Spawn`
    /// allocates, the child exit continuation zombifies with the
    /// exit status, and the parent's `Wait` consumes the zombie and
    /// frees the slot for the next incarnation under a fresh pid.
    static mut CHILD_ALLOCATOR: ProcessSlotAllocator<1> =
        ProcessSlotAllocator::new(FIRST_CHILD_PID);
    /// Cumulative child write/yield accounting across incarnations
    /// (per-incarnation stats reset on each spawn).
    static mut CHILD_TOTAL_WRITES: u64 = 0;
    static mut CHILD_TOTAL_YIELDS: u64 = 0;
    /// Child entry point / initial RSP recorded by the spawn handler
    /// for the child thread to enter.
    static mut CHILD_ENTRY: u64 = 0;
    static mut CHILD_RSP: u64 = 0;
    /// Scheduler thread indices for dispatch-count evidence
    /// (`u64::MAX` = not recorded).
    static mut PARENT_THREAD: u64 = u64::MAX;
    static mut CHILD_THREAD: u64 = u64::MAX;
    /// Scheduler switch count when the spawn phase launched.
    static mut PHASE_D_SWITCHES: u64 = 0;

    // Position-independent Ring 3 payloads, copied verbatim into the
    // user code page; they must not reference kernel addresses (the
    // isolation target is the fixed supervisor VA above, by design).
    // Syscall numbers: public Exit=1, Write=8 (syscall::abi);
    // bootstrap HELLO=0xA0E0, FAIL=0xA0E2; stack proof magic must
    // match syscall::RING3_STACK_PROOF.
    core::arch::global_asm!(
        r#"
.intel_syntax noprefix
.section .text
.global awe_ring3_payload_start
.global awe_ring3_payload_end
awe_ring3_payload_start:
    # Read own CS; only continue at CPL3 (RPL == 3).
    mov ax, cs
    movzx edi, ax
    mov eax, edi
    and eax, 3
    cmp eax, 3
    jne .Lring3_fail
    # Prove the user stack page: round-trip a magic through push/pop.
    movabs rax, 0xCE1157AC600D0001
    push rax
    pop rcx
    cmp rcx, rax
    jne .Lring3_fail
    # Public Write(1, msg, len): message lives in this RO+X page.
    mov edi, 1
    lea rsi, [rip + .Lring3_msg]
    lea rdx, [rip + .Lring3_msg_end]
    sub rdx, rsi
    mov rbx, rdx
    mov eax, 8
    syscall
    cmp rax, rbx
    jne .Lring3_fail
    # Write with a kernel buffer must be refused (ERR_PERMISSION=2)
    # without the kernel dereferencing it.
    mov edi, 1
    mov esi, 0x100000
    mov edx, 8
    mov eax, 8
    syscall
    cmp rax, 2
    jne .Lring3_fail
    # Write to a nonexistent fd must be refused (ERR_INVALID_ARGUMENT=1).
    mov edi, 9
    lea rsi, [rip + .Lring3_msg]
    mov edx, 1
    mov eax, 8
    syscall
    cmp rax, 1
    jne .Lring3_fail
    # Bootstrap HELLO with RDI = CS selector (kernel logs it).
    mov ax, cs
    movzx edi, ax
    mov eax, 0xA0E0
    syscall
    test rax, rax
    jnz .Lring3_fail
    # Public Exit(0); never returns.
    xor edi, edi
    mov eax, 1
    syscall
    jmp .Lring3_fail
.Lring3_msg:
    .ascii "hello from CPL3 via public write syscall\r\n"
.Lring3_msg_end:
.Lring3_fail:
    mov edi, 1
    mov eax, 0xA0E2
    syscall
.Lring3_park:
    jmp .Lring3_park
awe_ring3_payload_end:

.global awe_ring3_probe_start
.global awe_ring3_probe_end
awe_ring3_probe_start:
    mov ax, cs
    movzx edi, ax
    mov eax, edi
    and eax, 3
    cmp eax, 3
    jne .Lprobe_fail
    movabs rax, 0xCE1157AC600D0001
    push rax
    pop rcx
    cmp rcx, rax
    jne .Lprobe_fail
    # Public Write(1, msg, len) under the rebuilt process CR3.
    mov edi, 1
    lea rsi, [rip + .Lprobe_msg]
    lea rdx, [rip + .Lprobe_msg_end]
    sub rdx, rsi
    mov rbx, rdx
    mov eax, 8
    syscall
    cmp rax, rbx
    jne .Lprobe_fail
    # Isolation probe: write to a supervisor kernel page. This must
    # page-fault (present|write|user) and the kernel must reap this
    # cell; reaching the next instruction means isolation is broken.
    movabs rax, 0xCE1157AC600D0001
    mov qword ptr [0x100000], rax
    jmp .Lprobe_fail
.Lprobe_msg:
    .ascii "isolation probe: attempting CPL3 write to kernel page\r\n"
.Lprobe_msg_end:
.Lprobe_fail:
    mov edi, 1
    mov eax, 0xA0E2
    syscall
.Lprobe_park:
    jmp .Lprobe_park
awe_ring3_probe_end:
.att_syntax prefix
"#
    );

    unsafe extern "C" {
        static awe_ring3_payload_start: u8;
        static awe_ring3_payload_end: u8;
        static awe_ring3_probe_start: u8;
        static awe_ring3_probe_end: u8;
    }

    fn print_line(text: &str) {
        preemptive::interrupt_free(|| serial_write_str(text));
    }

    /// Restore the bootstrap CR3 on this thread, unregister the
    /// process root from it, and destroy `slot`'s process tables.
    /// The other slot is untouched, so the parent can be reaped
    /// while the child keeps running (and vice versa). Caller runs
    /// with IF masked (exit continuation / fault reap path).
    fn reap_process_address_space(slot: usize) {
        // SAFETY: kernel code/stack are identity-mapped in every
        // root; IF masked, single CPU.
        unsafe {
            let _ = activate_address_space(bootstrap_cr3());
        }
        let _ = preemptive::set_current_cr3(bootstrap_cr3());
        // SAFETY: this slot's CR3 no longer loaded (checked inside).
        unsafe {
            let _ = destroy_process_address_space_slot(slot);
        }
    }

    fn exit_stack_top(slot: usize) -> u64 {
        // Each exit stack is 16384 bytes; offset arithmetic avoids
        // indexing the mutable static.
        (core::ptr::addr_of_mut!(EXIT_STACKS) as u64 + (slot as u64 + 1) * 16384) & !0xF
    }

    fn fail_thread(reason: &str) -> ! {
        print_line(reason);
        // SAFETY: restoring the interrupt state for the scheduler.
        unsafe { crate::arch::x86_64::boot::enable_interrupts() };
        preemptive::exit_current()
    }

    /// Build the per-process address space around `payload`, register
    /// and load its CR3, and iretq to CPL3. Returns only on failure
    /// (before entering Ring 3), with the bootstrap CR3 still loaded.
    fn launch_cell(
        payload_start: usize,
        payload_end: usize,
        continuation: extern "C" fn() -> !,
        phase: &str,
    ) -> &'static str {
        let payload_len = payload_end.wrapping_sub(payload_start);
        if !validate_payload_len(payload_len) {
            return "payload does not fit user code page";
        }
        if validate_user_entry(USER_CELL_CODE_VA, USER_CELL_STACK_TOP).is_err() {
            return "user entry validation refused";
        }
        // Identity-mapped kernel branch: static addresses are physical.
        let code_phys = core::ptr::addr_of_mut!(USER_CODE_PAGE) as u64;
        let stack_phys = core::ptr::addr_of_mut!(USER_STACK_PAGE) as u64;
        let exit_stack_top = exit_stack_top(0);

        // Copy payload + zero the user stack, install the exit
        // continuation, build the process tables — all with
        // interrupts masked so no timer switch observes a half-built
        // address space. CR3 is loaded last, below.
        let built = preemptive::interrupt_free(|| {
            // SAFETY: single CPU, IF masked, pages owned by this cell.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    payload_start as *const u8,
                    code_phys as *mut u8,
                    payload_len,
                );
                core::ptr::write_bytes(stack_phys as *mut u8, 0, 4096);
            }
            reset_ring3_cell_state(0);
            // Bootstrap cell (slot 0) caps come from the verified
            // /etc/cap-policy manifest (`bootstrap` entry, ceiling
            // BOOTSTRAP); the reset above cleared caps fail-closed
            // first, and a tampered manifest grants EMPTY here.
            set_slot_caps(
                0,
                crate::cap_policy::granted_caps(b"bootstrap", ProcessCaps::BOOTSTRAP),
            );
            if set_ring3_exit_continuation(
                0,
                exit_stack_top - 8,
                continuation as *const () as usize as u64,
            )
            .is_err()
            {
                return false;
            }
            // SAFETY: a known root other than slot 0 is active
            // (checked inside), NXE was enabled with the syscall MSRs
            // (checked inside), frames are dedicated statics.
            unsafe { build_process_address_space(code_phys, stack_phys).is_ok() }
        });
        if !built {
            return "process address space build refused (tables/NXE/frames)";
        }

        preemptive::interrupt_free(|| {
            serial_write_str("AWEOS: [ring3] entering CPL3 phase=");
            serial_write_str(phase);
            serial_write_str(" rip=");
            serial_write_u64(USER_CELL_CODE_VA);
            serial_write_str(" stack_top=");
            serial_write_u64(USER_CELL_STACK_TOP);
            serial_write_str(" payload_bytes=");
            serial_write_u64(payload_len as u64);
            serial_write_str(" cr3 bootstrap=");
            serial_write_u64(bootstrap_cr3());
            serial_write_str(" process=");
            serial_write_u64(process_cr3());
            serial_write_str(
                " (own page tables; kernel branch supervisor-only, code RO+X, stack RW+NX)\r\n",
            );
        });

        activate_and_enter(0, USER_CELL_CODE_VA, USER_CELL_STACK_TOP)
    }

    /// Register + load `slot`'s built process CR3 and iretq to CPL3
    /// at `entry`/`stack_top`. Returns only on failure, with the
    /// bootstrap CR3 restored and that slot's tables destroyed.
    fn activate_and_enter(slot: usize, entry: u64, stack_top: u64) -> &'static str {
        if validate_user_entry(entry, stack_top).is_err() {
            reap_process_address_space(slot);
            return "user entry validation refused";
        }
        // Register + load the process CR3 atomically (IF masked), so
        // the scheduler's recorded root never diverges from the
        // loaded one across a timer switch.
        let activated = preemptive::interrupt_free(|| {
            // SAFETY: process tables built above map kernel + user
            // window; IF masked.
            let loaded = unsafe { activate_address_space(process_cr3_slot(slot)).is_ok() };
            loaded && preemptive::set_current_cr3(process_cr3_slot(slot))
        });
        if !activated {
            reap_process_address_space(slot);
            return "process CR3 activation refused";
        }

        // SAFETY: the loaded process root maps exactly the user
        // window pages user-accessible; kernel mappings remain
        // supervisor-only; syscall entry, kernel stack, GDT/TSS were
        // installed during boot.
        let error = unsafe { enter_userspace(entry, stack_top) };
        reap_process_address_space(slot);
        error
    }

    /// What [`build_elf_address_space`] built: entry point, initial
    /// RSP (argc/argv stack), and loader plan facts for logging.
    struct BuiltElf {
        entry: u64,
        rsp: u64,
        segments: u64,
        segment_pages: u64,
    }

    /// Parse/validate `image`, copy its segments into `slot`'s
    /// dedicated frames (BSS zero-filled), build the argc/argv stack
    /// in the stack frame, and build `slot`'s process tables mapping
    /// exactly the segment pages + stack page. Does not load CR3 or
    /// enter Ring 3. Caller runs with IF masked (launch path wraps
    /// this in `interrupt_free`; the spawn handler already runs with
    /// IF masked by FMASK), under a known root other than `slot`.
    fn build_elf_address_space(
        slot: usize,
        image: &[u8],
        argv: &[&[u8]],
    ) -> Result<BuiltElf, &'static str> {
        let plan = parse_elf64(image).map_err(|_| "ELF image refused by loader")?;
        let mut leaves = [(0u16, 0u64); USER_WINDOW_PAGES];
        let mut leaf_count = 0usize;
        let rsp;
        // SAFETY: single CPU, IF masked, frames owned by this slot;
        // plan segments are validated page-disjoint inside the
        // window, so indices are in range and unique.
        unsafe {
            let frames = core::ptr::addr_of_mut!(ELF_FRAMES[slot]);
            for segment in plan.segments() {
                let mut page_va = segment.page_start_va();
                while page_va < segment.page_end_va() {
                    let index = ((page_va - ELF_USER_BASE) / 4096) as usize;
                    let frame = core::ptr::addr_of_mut!((*frames)[index]) as u64;
                    core::ptr::write_bytes(frame as *mut u8, 0, 4096);
                    // File-backed overlap of this page, if any;
                    // the rest (BSS tail, gaps) stays zero.
                    let chunk_start = segment.va.max(page_va);
                    let chunk_end = (segment.va + segment.file_size as u64).min(page_va + 4096);
                    if chunk_start < chunk_end {
                        let src = image
                            .as_ptr()
                            .add(segment.file_offset + (chunk_start - segment.va) as usize);
                        let dst = (frame + (chunk_start - page_va)) as *mut u8;
                        core::ptr::copy_nonoverlapping(
                            src,
                            dst,
                            (chunk_end - chunk_start) as usize,
                        );
                    }
                    leaves[leaf_count] = (
                        index as u16,
                        frame | user_leaf_flags(segment.writable(), segment.executable()),
                    );
                    leaf_count += 1;
                    page_va += 4096;
                }
            }
            // Loader-provided stack page: top window page, RW+NX,
            // with the argc/argv block at its top.
            let stack_index = USER_WINDOW_PAGES - 1;
            let stack_frame = core::ptr::addr_of_mut!((*frames)[stack_index]);
            core::ptr::write_bytes(stack_frame as *mut u8, 0, 4096);
            let stack_slice = core::slice::from_raw_parts_mut(stack_frame as *mut u8, 4096);
            rsp = match build_argv_stack(stack_slice, USER_STACK_TOP, argv) {
                Some(rsp) => rsp,
                None => return Err("argv does not fit the user stack page"),
            };
            leaves[leaf_count] = (
                stack_index as u16,
                stack_frame as u64 | user_leaf_flags(true, false),
            );
            leaf_count += 1;
            // SAFETY: known root other than this slot is live and NXE
            // is enabled (both checked inside); leaves validated
            // inside before any table changes.
            build_process_address_space_slot(slot, &leaves[..leaf_count])
                .map_err(|_| "ELF process address space build refused (tables/NXE/leaves)")?;
        }
        Ok(BuiltElf {
            entry: plan.entry,
            rsp,
            segments: plan.segment_count as u64,
            segment_pages: plan.page_count as u64,
        })
    }

    /// Load an embedded ELF64 program into `slot` and enter it at
    /// CPL3 with the given argv. Returns only on failure (before
    /// entering Ring 3), with the bootstrap CR3 still loaded.
    fn launch_elf_program(
        slot: usize,
        image: &[u8],
        name: &str,
        phase: &str,
        argv: &[&[u8]],
        continuation: extern "C" fn() -> !,
    ) -> &'static str {
        let built = preemptive::interrupt_free(|| {
            let built = build_elf_address_space(slot, image, argv)?;
            reset_ring3_cell_state(slot);
            // Direct ELF launches are bootstrap phases in slot 0
            // (hello-elf, spawn-parent, ...): caps are the verified
            // /etc/cap-policy entry for /bin/<name> under the
            // BOOTSTRAP ceiling (hello-elf: none, spawn-parent:
            // all; a tampered manifest grants EMPTY). Spawned
            // children never come through here; create_child
            // installs the policy entry under the parent's
            // child_caps subset instead.
            debug_assert_eq!(slot, 0);
            let mut program = [0u8; 5 + 32];
            program[..5].copy_from_slice(b"/bin/");
            program[5..5 + name.len()].copy_from_slice(name.as_bytes());
            set_slot_caps(
                slot,
                crate::cap_policy::granted_caps(&program[..5 + name.len()], ProcessCaps::BOOTSTRAP),
            );
            set_ring3_exit_continuation(
                slot,
                exit_stack_top(slot) - 8,
                continuation as *const () as usize as u64,
            )
            .map_err(|_| "exit continuation refused")?;
            Ok::<BuiltElf, &'static str>(built)
        });
        let built = match built {
            Ok(built) => built,
            Err(error) => return error,
        };

        preemptive::interrupt_free(|| {
            serial_write_str("AWEOS: [elf] loaded ");
            serial_write_str(name);
            serial_write_str(": entry=");
            serial_write_u64(built.entry);
            serial_write_str(" segments=");
            serial_write_u64(built.segments);
            serial_write_str(" segment_pages=");
            serial_write_u64(built.segment_pages);
            serial_write_str(" image_bytes=");
            serial_write_u64(image.len() as u64);
            serial_write_str(" stack_top=");
            serial_write_u64(USER_STACK_TOP);
            serial_write_str(" argc=");
            serial_write_u64(argv.len() as u64);
            serial_write_str(" argv_rsp=");
            serial_write_u64(built.rsp);
            serial_write_str(" cr3 bootstrap=");
            serial_write_u64(bootstrap_cr3());
            serial_write_str(" process=");
            serial_write_u64(process_cr3_slot(slot));
            serial_write_str("\r\n");
            if let Ok(plan) = parse_elf64(image) {
                for segment in plan.segments() {
                    serial_write_str("AWEOS: [elf] segment va=");
                    serial_write_u64(segment.va);
                    serial_write_str(" memsz=");
                    serial_write_u64(segment.mem_size);
                    serial_write_str(" filesz=");
                    serial_write_u64(segment.file_size as u64);
                    serial_write_str(" flags=");
                    serial_write_str(if segment.readable() { "R" } else { "-" });
                    serial_write_str(if segment.writable() { "W" } else { "-" });
                    serial_write_str(if segment.executable() { "X" } else { "-" });
                    serial_write_str("\r\n");
                }
            }
            serial_write_str("AWEOS: [elf] stack va=");
            serial_write_u64(ELF_STACK_VA);
            serial_write_str(" flags=RW- (NX); entering CPL3 phase=");
            serial_write_str(phase);
            serial_write_str("\r\n");
        });

        activate_and_enter(slot, built.entry, built.rsp)
    }

    /// Load the embedded hello-elf program (phase 3), keeping the
    /// in-kernel fail-closed loader evidence: a corrupted-magic copy
    /// of the real header must be refused before the real load.
    fn launch_elf_cell(continuation: extern "C" fn() -> !) -> &'static str {
        let mut corrupt = [0u8; 64];
        corrupt.copy_from_slice(&HELLO_ELF[..64]);
        corrupt[0] = 0;
        if parse_elf64(&corrupt) != Err(ElfError::BadMagic) {
            return "loader accepted a corrupted-magic image";
        }
        preemptive::interrupt_free(|| {
            serial_write_str(
                "AWEOS: [elf] malformed image (bad magic) refused by loader, not mapped\r\n",
            );
        });
        launch_elf_program(
            0,
            HELLO_ELF,
            "hello-elf",
            "elf64-hello",
            &[b"hello-elf"],
            continuation,
        )
    }

    /// Shared `Spawn`/`SpawnPath` implementation: create the child
    /// process from `image` (already resolved: the registered
    /// spawn-child ELF for `Spawn`, a ramfs `/bin/*` ELF for
    /// `SpawnPath`; `source` is the log descriptor, `image=1` or
    /// `path=/bin/...`). Runs with IF masked on the parent's syscall
    /// stack under the parent's CR3. Validates and copies argv out
    /// of the parent's window (array and every string
    /// page-table-walked, so holes/kernel pointers are refused,
    /// never dereferenced), builds the child in slot 1, and starts
    /// its scheduler thread. Returns the child pid or an `ERR_*`
    /// code. The slot comes from the allocator: spawning while a
    /// child is running or an unwaited zombie is `ERR_BUSY`; after
    /// the parent's `Wait` frees the slot, the next spawn reuses it
    /// under a fresh pid. On any build failure the allocation is
    /// rolled back, no child thread exists, and the slot is empty
    /// again (the burned pid is not recycled).
    fn spawn_child_from_image(
        image: &[u8],
        source: &str,
        program: &[u8],
        argv_ptr: u64,
        argc: u64,
        parent_slot: usize,
    ) -> u64 {
        // SAFETY: IF masked, single CPU; these globals are only
        // touched here and in the exit continuations.
        let enabled = unsafe { SPAWN_ENABLED };
        if enabled == 0 {
            serial_write_str("AWEOS: [spawn] refused: spawn not enabled in this phase\r\n");
            return ERR_NOT_IMPLEMENTED;
        }
        if parent_slot != 0 {
            serial_write_str("AWEOS: [spawn] refused: only slot 0 may spawn\r\n");
            return ERR_BUSY;
        }
        let argc = argc as usize;
        // The argv pointer array must be mapped user memory in the
        // parent (window shape was validated by cell_dispatch).
        // SAFETY: IF masked, parent CR3 loaded, tables stable.
        if !unsafe { process_user_range_mapped_slot(parent_slot, argv_ptr, (argc * 8) as u64) } {
            serial_write_str("AWEOS: [spawn] refused: argv array not mapped user memory\r\n");
            return ERR_PERMISSION;
        }
        let mut arg_bufs = [[0u8; MAX_ARG_LEN]; MAX_ARGC as usize];
        let mut arg_lens = [0usize; MAX_ARGC as usize];
        for index in 0..argc {
            // SAFETY: array range validated mapped above; IF masked.
            let string_ptr = unsafe { ((argv_ptr + (index * 8) as u64) as *const u64).read() };
            let mut len = 0usize;
            loop {
                if len > MAX_ARG_LEN {
                    serial_write_str("AWEOS: [spawn] refused: argv string too long\r\n");
                    return ERR_INVALID_ARGUMENT;
                }
                let byte_va = string_ptr.wrapping_add(len as u64);
                // SAFETY: IF masked, parent CR3 loaded; the walk
                // refuses holes/out-of-window before any dereference.
                if !unsafe { process_user_range_mapped_slot(parent_slot, byte_va, 1) } {
                    serial_write_str(
                        "AWEOS: [spawn] refused: argv string not mapped user memory\r\n",
                    );
                    return ERR_PERMISSION;
                }
                // SAFETY: byte_va just validated mapped user memory.
                let byte = unsafe { (byte_va as *const u8).read() };
                if byte == 0 {
                    break;
                }
                if !(0x20..=0x7e).contains(&byte) || len == MAX_ARG_LEN {
                    serial_write_str(
                        "AWEOS: [spawn] refused: argv string not printable/bounded\r\n",
                    );
                    return ERR_INVALID_ARGUMENT;
                }
                arg_bufs[index][len] = byte;
                len += 1;
            }
            if len == 0 {
                serial_write_str("AWEOS: [spawn] refused: empty argv string\r\n");
                return ERR_INVALID_ARGUMENT;
            }
            arg_lens[index] = len;
        }
        let argv: [&[u8]; MAX_ARGC as usize] = [
            &arg_bufs[0][..arg_lens[0]],
            &arg_bufs[1][..arg_lens[1]],
            &arg_bufs[2][..arg_lens[2]],
            &arg_bufs[3][..arg_lens[3]],
        ];
        create_child(image, source, program, &argv[..argc], parent_slot)
    }

    /// Shared child creation for `Spawn`/`SpawnPath` (argv already
    /// copied/validated out of the parent) and the shell `run`
    /// command (argv from the validated shell request): allocate
    /// the child slot, build the ELF address space, install the
    /// exit continuation, and start the child thread. Caller runs
    /// with IF masked. Returns the child pid or an `ERR_*` code;
    /// on any failure the allocation is rolled back (pid burned,
    /// slot empty again).
    fn create_child(
        image: &[u8],
        source: &str,
        program: &[u8],
        argv: &[&[u8]],
        parent_slot: usize,
    ) -> u64 {
        let argc = argv.len();
        // Allocate the child slot only after argv is validated, so a
        // refused spawn never burns a pid or holds the slot.
        // SAFETY: IF masked, single CPU.
        let Some((alloc_slot, child_pid)) =
            (unsafe { (*core::ptr::addr_of_mut!(CHILD_ALLOCATOR)).allocate(parent_slot) })
        else {
            serial_write_str(
                "AWEOS: [spawn] refused: child slot already taken (running or unwaited zombie)\r\n",
            );
            return ERR_BUSY;
        };
        debug_assert_eq!(alloc_slot, 0);
        // Rollback helper for every failure below: free the slot so
        // a later spawn can reuse it (pid stays burned).
        let rollback = |child_pid: u64| {
            // SAFETY: IF masked; child CR3 was never loaded.
            unsafe {
                (*core::ptr::addr_of_mut!(CHILD_ALLOCATOR)).release_running(alloc_slot, child_pid);
                let _ = destroy_process_address_space_slot(CHILD_SLOT);
            }
        };
        let built = match build_elf_address_space(CHILD_SLOT, image, &argv[..argc]) {
            Ok(built) => built,
            Err(error) => {
                rollback(child_pid);
                serial_write_str("AWEOS: [spawn] refused: child build failed: ");
                serial_write_str(error);
                serial_write_str("\r\n");
                return ERR_NO_MEMORY;
            }
        };
        reset_ring3_cell_state(CHILD_SLOT);
        // Capability inheritance, narrowed by policy: the child
        // gets the verified /etc/cap-policy entry for its program
        // path, intersected with a strict subset of its parent's
        // set (child_caps drops SPAWN), never more. The shell is a
        // kernel console thread whose caps are the policy `shell`
        // entry under the SHELL ceiling; a cell parent contributes
        // its own installed caps. Any other parent identity, a
        // program with no policy entry (e.g. under /tmp), or a
        // tampered manifest fails closed with no capabilities.
        let parent_caps = if parent_slot == 0 {
            slot_caps(0)
        } else if parent_slot == SHELL_PARENT_SLOT {
            crate::cap_policy::granted_caps(b"shell", ProcessCaps::SHELL)
        } else {
            ProcessCaps::EMPTY
        };
        let child_caps = crate::cap_policy::granted_caps(program, parent_caps.child_caps());
        set_slot_caps(CHILD_SLOT, child_caps);
        if set_ring3_exit_continuation(
            CHILD_SLOT,
            exit_stack_top(CHILD_SLOT) - 8,
            child_exit_continuation as *const () as usize as u64,
        )
        .is_err()
        {
            rollback(child_pid);
            serial_write_str("AWEOS: [spawn] refused: child exit continuation refused\r\n");
            return ERR_NO_MEMORY;
        }
        // SAFETY: IF masked; child thread reads these after spawn.
        unsafe {
            CHILD_ENTRY = built.entry;
            CHILD_RSP = built.rsp;
        }
        let Some(thread) = preemptive::spawn(child_process_thread) else {
            rollback(child_pid);
            serial_write_str("AWEOS: [spawn] refused: scheduler thread table full\r\n");
            return ERR_NO_MEMORY;
        };
        // SAFETY: IF masked, single CPU.
        unsafe { CHILD_THREAD = thread as u64 };
        serial_write_str("AWEOS: [spawn] created child pid=");
        serial_write_u64(child_pid);
        serial_write_str(" ");
        serial_write_str(source);
        serial_write_str(" argc=");
        serial_write_u64(argc as u64);
        for (index, arg) in argv[..argc].iter().enumerate() {
            serial_write_str(" argv");
            serial_write_u64(index as u64);
            serial_write_str("=");
            // SAFETY: arg bytes validated printable ASCII above.
            serial_write_str(unsafe { core::str::from_utf8_unchecked(arg) });
        }
        serial_write_str(" parent_slot=");
        serial_write_u64(parent_slot as u64);
        serial_write_str(" child_caps=");
        serial_write_u64(child_caps.bits());
        // Policy provenance beside the numeric grant (ported from
        // the cap-policy-manifest branch): the verified manifest
        // entry for this program, `no-entry`, or `unverified` when
        // the SHA-256 integrity check fails (grant is then none).
        serial_write_str(" policy=");
        serial_write_str(match crate::cap_policy::verified_policy() {
            Ok(policy) => match policy.caps_for(program) {
                Some(caps)
                    if caps.contains(ProcessCaps::SPAWN)
                        && caps.contains(ProcessCaps::FS_WRITE) =>
                {
                    "spawn,fs-write"
                }
                Some(caps) if caps.contains(ProcessCaps::SPAWN) => "spawn",
                Some(caps) if caps.contains(ProcessCaps::FS_WRITE) => "fs-write",
                Some(_) => "none",
                None => "no-entry",
            },
            Err(_) => "unverified",
        });
        serial_write_str(" child_cr3=");
        serial_write_u64(process_cr3_slot(CHILD_SLOT));
        serial_write_str(" child_thread=");
        serial_write_u64(thread as u64);
        serial_write_str(" entry=");
        serial_write_u64(built.entry);
        serial_write_str(" argv_rsp=");
        serial_write_u64(built.rsp);
        serial_write_str("\r\n");
        child_pid
    }

    /// Public `Spawn` implementation (by registered image id; the
    /// pure dispatch already refused unknown ids). The image is the
    /// embedded spawn-child ELF, also stored at `/bin/spawn-child`
    /// in the ramfs.
    fn handle_spawn(_image: u64, argv_ptr: u64, argc: u64, parent_slot: usize) -> u64 {
        spawn_child_from_image(
            CHILD_ELF,
            "image=1",
            b"/bin/spawn-child",
            argv_ptr,
            argc,
            parent_slot,
        )
    }

    /// Public `SpawnPath` implementation, registered with the
    /// syscall dispatch. Resolves the path in the ramfs (base or
    /// writable overlay)
    /// (copying/validating the path string out of the parent's
    /// window first, page-table-walked like argv) and spawns the
    /// ELF program stored there. Fail-closed: a malformed/traversal
    /// path is `ERR_INVALID_ARGUMENT`, an unknown path
    /// `ERR_NOT_FOUND`, and a ramfs file that is not a valid ELF64
    /// program (e.g. `/etc/motd`) is `ERR_INVALID_ARGUMENT` — the
    /// loader parse runs here, before any slot is allocated, so a
    /// refused spawn burns no pid. Everything else (argv copy, slot
    /// allocator, pid, `Wait`) is the shared `Spawn` machinery.
    fn handle_spawn_path(path_ptr: u64, argv_ptr: u64, argc: u64, parent_slot: usize) -> u64 {
        // SAFETY: IF masked, single CPU; spawn enablement is also
        // checked in spawn_child_from_image, but refuse before
        // touching the path so earlier phases cannot probe the fs
        // through this syscall.
        if unsafe { SPAWN_ENABLED } == 0 {
            serial_write_str("AWEOS: [spawn] refused: spawn not enabled in this phase\r\n");
            return ERR_NOT_IMPLEMENTED;
        }
        if parent_slot != 0 {
            serial_write_str("AWEOS: [spawn] refused: only slot 0 may spawn\r\n");
            return ERR_BUSY;
        }
        let mut path_buf = [0u8; MAX_PATH_LEN];
        let path_len = match copy_user_path(parent_slot, path_ptr, &mut path_buf) {
            Ok(len) => len,
            Err(error) => {
                serial_write_str("AWEOS: [spawn] refused: path not mapped user memory\r\n");
                return error;
            }
        };
        let path = &path_buf[..path_len];
        // SAFETY: path bytes validated printable ASCII by the copy.
        let path_str = unsafe { core::str::from_utf8_unchecked(path) };
        // SAFETY: IF masked, single CPU; global overlay contract.
        // The view binding keeps the image slice alive for the
        // spawn below (build copies the segments under IF masked).
        let view = global_view();
        let image = match view.lookup(path) {
            Ok(image) => image,
            Err(RamFsError::InvalidPath) => {
                serial_write_str("AWEOS: [spawn] refused: invalid path=");
                serial_write_str(path_str);
                serial_write_str("\r\n");
                return ERR_INVALID_ARGUMENT;
            }
            Err(_) => {
                serial_write_str("AWEOS: [spawn] refused: path not found path=");
                serial_write_str(path_str);
                serial_write_str("\r\n");
                return ERR_NOT_FOUND;
            }
        };
        if parse_elf64(image).is_err() {
            serial_write_str("AWEOS: [spawn] refused: not an ELF64 program path=");
            serial_write_str(path_str);
            serial_write_str("\r\n");
            return ERR_INVALID_ARGUMENT;
        }
        // Log descriptor "path=<path>" built on the stack.
        let mut source_buf = [0u8; 5 + MAX_PATH_LEN];
        source_buf[..5].copy_from_slice(b"path=");
        source_buf[5..5 + path_len].copy_from_slice(path);
        // SAFETY: "path=" plus printable-ASCII path bytes.
        let source = unsafe { core::str::from_utf8_unchecked(&source_buf[..5 + path_len]) };
        spawn_child_from_image(image, source, path, argv_ptr, argc, parent_slot)
    }

    /// Public `Wait` implementation, registered with the syscall
    /// dispatch. Runs on the parent's per-slot syscall stack with IF
    /// masked on entry (restored before return). Fail-closed:
    /// waiting before the spawn phase is `ERR_NOT_IMPLEMENTED`, a
    /// non-parent caller is `ERR_PERMISSION`, an unknown / already
    /// waited / other-parent pid is `ERR_NOT_FOUND`, and a status
    /// pointer that is not mapped user memory in the parent is
    /// `ERR_PERMISSION` (never written; the zombie is kept so the
    /// parent can retry with a valid pointer). While the child is
    /// running, the parent parks with interrupts enabled (like
    /// `Yield`, on its own syscall stack) and polls the allocator,
    /// bounded by `WAIT_TICKS`; a child still running at the bound
    /// returns `ERR_BUSY`. On success the exit status is written to
    /// `status_ptr`, the slot is freed for reuse, and the pid is
    /// returned.
    fn handle_wait(pid: u64, status_ptr: u64, parent_slot: usize) -> u64 {
        // SAFETY: IF masked, single CPU.
        let enabled = unsafe { SPAWN_ENABLED };
        if enabled == 0 {
            serial_write_str("AWEOS: [wait] refused: wait not enabled in this phase\r\n");
            return ERR_NOT_IMPLEMENTED;
        }
        if parent_slot != 0 {
            serial_write_str("AWEOS: [wait] refused: only the parent slot may wait\r\n");
            return ERR_PERMISSION;
        }
        // The status word must be mapped user memory in the parent
        // (window shape was validated by cell_dispatch); check
        // before blocking so a bad pointer fails fast.
        // SAFETY: IF masked, parent CR3 loaded, tables stable.
        if !unsafe { process_user_range_mapped_slot(parent_slot, status_ptr, 8) } {
            serial_write_str("AWEOS: [wait] refused: status pointer not mapped user memory\r\n");
            return ERR_PERMISSION;
        }
        let deadline = preemptive::ticks().wrapping_add(WAIT_TICKS);
        loop {
            // Volatile copy: the child continuation mutates the
            // allocator from another thread while we park; a plain
            // read could be hoisted out of the wait loop.
            // SAFETY: single CPU; written by spawn/child/wait paths.
            let allocator =
                unsafe { core::ptr::read_volatile(core::ptr::addr_of!(CHILD_ALLOCATOR)) };
            match allocator.lookup(pid, parent_slot) {
                WaitLookup::NotFound => {
                    serial_write_str("AWEOS: [wait] refused: no such child pid=");
                    serial_write_u64(pid);
                    serial_write_str(" (unknown, already waited, or not the caller's)\r\n");
                    return ERR_NOT_FOUND;
                }
                WaitLookup::Zombie(status) => {
                    // Re-validate the status pointer under IF masked
                    // before consuming: if it stopped being mapped,
                    // keep the zombie for a retry.
                    // SAFETY: IF masked, parent CR3 loaded.
                    if !unsafe { process_user_range_mapped_slot(parent_slot, status_ptr, 8) } {
                        serial_write_str(
                            "AWEOS: [wait] refused: status pointer not mapped user memory\r\n",
                        );
                        return ERR_PERMISSION;
                    }
                    // SAFETY: IF masked, single CPU; the zombie was
                    // just observed and only this path consumes it.
                    let consumed = unsafe {
                        (*core::ptr::addr_of_mut!(CHILD_ALLOCATOR)).consume_zombie(pid, parent_slot)
                    };
                    let Some(consumed_status) = consumed else {
                        serial_write_str("AWEOS: [wait] refused: zombie vanished pid=");
                        serial_write_u64(pid);
                        serial_write_str("\r\n");
                        return ERR_NOT_FOUND;
                    };
                    debug_assert_eq!(consumed_status, status);
                    // SAFETY: status_ptr just validated mapped,
                    // 8-aligned user memory in the parent; IF masked.
                    unsafe { (status_ptr as *mut u64).write(status) };
                    serial_write_str("AWEOS: [wait] waited child pid=");
                    serial_write_u64(pid);
                    serial_write_str(" status=");
                    serial_write_u64(status);
                    serial_write_str(", slot freed for reuse\r\n");
                    return pid;
                }
                WaitLookup::Running => {
                    if deadline.wrapping_sub(preemptive::ticks()) as i64 <= 0 {
                        serial_write_str("AWEOS: [wait] child still running pid=");
                        serial_write_u64(pid);
                        serial_write_str(", wait bound reached (retryable)\r\n");
                        return ERR_BUSY;
                    }
                    // Park like Yield: interrupts on, hlt wakes on
                    // the next IRQ (timer dispatches the child), IF
                    // masked again before re-checking. The hlt asm
                    // must not be `nomem` (see dispatch_yield).
                    // SAFETY: per-slot syscall stack; scheduler saves
                    // the full frame + CR3 across switches.
                    unsafe {
                        crate::arch::x86_64::boot::enable_interrupts();
                        core::arch::asm!("hlt", options(nostack, preserves_flags));
                        crate::arch::x86_64::boot::disable_interrupts();
                    }
                }
            }
        }
    }

    /// Outcome of a shell `run` request, reported honestly by the
    /// console thread: the program's real exit status, or why it
    /// was refused / could not be waited on.
    pub enum ShellRunOutcome {
        Exited { pid: u64, status: u64 },
        Refused(&'static str),
    }

    /// Run a ramfs ELF program for the serial shell `run` command:
    /// resolve the path in the unified ramfs view, verify it is an
    /// ELF64 program with the real loader parser, spawn it into
    /// the child slot under the shell parent identity (same
    /// allocator/CR3/thread machinery as `SpawnPath`, fresh
    /// monotonic pid), then wait for it, bounded by `WAIT_TICKS`,
    /// and consume its zombie. Only enabled after the boot cell
    /// sequence passed with the child slot empty; before that (or
    /// while a previous shell child still holds the slot) it
    /// refuses honestly instead of disturbing boot accounting.
    /// Runs on the console kernel thread with interrupts enabled;
    /// the build/spawn step itself is interrupt-masked like the
    /// syscall spawn path.
    pub fn run_shell_program(request: &crate::shell::RunRequest) -> ShellRunOutcome {
        // SAFETY: single CPU; written by the phase D continuation.
        if unsafe { SHELL_RUN_ENABLED } == 0 {
            serial_write_str("AWEOS: [shell] run refused: boot cell sequence not complete yet\r\n");
            return ShellRunOutcome::Refused("boot cell sequence not complete yet");
        }
        // Reap a zombie left by an earlier timed-out shell run so
        // the slot is not held forever.
        // SAFETY: single CPU; allocator touched under interrupt_free
        // or IF masked everywhere.
        let pending = preemptive::interrupt_free(|| {
            let allocator = unsafe { &mut *core::ptr::addr_of_mut!(CHILD_ALLOCATOR) };
            match allocator.pid_in_slot(0) {
                Some(pid)
                    if matches!(
                        allocator.lookup(pid, SHELL_PARENT_SLOT),
                        WaitLookup::Zombie(_)
                    ) =>
                {
                    allocator
                        .consume_zombie(pid, SHELL_PARENT_SLOT)
                        .map(|status| (pid, status))
                }
                _ => None,
            }
        });
        if let Some((pid, status)) = pending {
            preemptive::interrupt_free(|| {
                serial_write_str("AWEOS: [shell] reaped earlier shell child pid=");
                serial_write_u64(pid);
                serial_write_str(" status=");
                serial_write_u64(status);
                serial_write_str("\r\n");
            });
        }

        let path = request.path();
        let argv: [&[u8]; MAX_ARGC as usize] = [
            request.arg(0),
            request.arg(1),
            request.arg(2),
            request.arg(3),
        ];
        let argc = request.argc();
        // Resolve, ELF-check, and spawn in one interrupt-masked
        // section: no overlay mutation (e.g. from a still-running
        // earlier shell child) can interleave with the image read
        // or the segment copy, matching the syscall spawn path.
        let spawned = preemptive::interrupt_free(|| {
            // SAFETY: IF masked, single CPU; global overlay contract.
            let view = global_view();
            let image = match view.lookup(path) {
                Ok(image) => image,
                Err(RamFsError::InvalidPath) => return Err("invalid path"),
                Err(_) => return Err("no such file"),
            };
            if parse_elf64(image).is_err() {
                serial_write_str("AWEOS: [shell] run refused: not an ELF64 program path=");
                // SAFETY: shell-validated ramfs path (ASCII).
                serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
                serial_write_str("\r\n");
                return Err("not an ELF64 program");
            }
            // Log descriptor "path=<path>" built on the stack.
            let mut source_buf = [0u8; 5 + MAX_PATH_LEN];
            source_buf[..5].copy_from_slice(b"path=");
            source_buf[5..5 + path.len()].copy_from_slice(path);
            // SAFETY: "path=" plus the shell-validated ASCII path.
            let source = unsafe { core::str::from_utf8_unchecked(&source_buf[..5 + path.len()]) };
            Ok(create_child(
                image,
                source,
                path,
                &argv[..argc],
                SHELL_PARENT_SLOT,
            ))
        });
        let pid = match spawned {
            Ok(pid) => pid,
            Err(reason) => return ShellRunOutcome::Refused(reason),
        };
        if pid <= crate::syscall::ERR_NOT_IMPLEMENTED {
            return ShellRunOutcome::Refused(match pid {
                ERR_BUSY => "child slot busy (program already running)",
                ERR_NO_MEMORY => "child build failed (loader/thread table)",
                _ => "spawn refused",
            });
        }
        preemptive::interrupt_free(|| {
            serial_write_str("AWEOS: [shell] run path=");
            // SAFETY: shell-validated ramfs path (ASCII).
            serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
            serial_write_str(" pid=");
            serial_write_u64(pid);
            serial_write_str(" argc=");
            serial_write_u64(argc as u64);
            serial_write_str(", waiting for exit\r\n");
        });
        // Bounded wait, polling the allocator like the Wait syscall
        // and phase D do; the child runs on its own thread/CR3.
        let deadline = preemptive::ticks().wrapping_add(WAIT_TICKS);
        loop {
            // Volatile copy: the child continuation mutates the
            // allocator from another thread while we sleep.
            // SAFETY: single CPU; written by spawn/child/wait paths.
            let allocator =
                unsafe { core::ptr::read_volatile(core::ptr::addr_of!(CHILD_ALLOCATOR)) };
            match allocator.lookup(pid, SHELL_PARENT_SLOT) {
                WaitLookup::Zombie(status) => {
                    let consumed = preemptive::interrupt_free(|| {
                        // SAFETY: IF masked, single CPU; only this
                        // path consumes a shell child's zombie.
                        unsafe {
                            (*core::ptr::addr_of_mut!(CHILD_ALLOCATOR))
                                .consume_zombie(pid, SHELL_PARENT_SLOT)
                        }
                    });
                    let status = consumed.unwrap_or(status);
                    preemptive::interrupt_free(|| {
                        serial_write_str("AWEOS: [shell] run complete path=");
                        // SAFETY: shell-validated ramfs path (ASCII).
                        serial_write_str(unsafe { core::str::from_utf8_unchecked(path) });
                        serial_write_str(" pid=");
                        serial_write_u64(pid);
                        serial_write_str(" status=");
                        serial_write_u64(status);
                        serial_write_str(", slot freed for reuse\r\n");
                    });
                    return ShellRunOutcome::Exited { pid, status };
                }
                WaitLookup::Running => {
                    if deadline.wrapping_sub(preemptive::ticks()) as i64 <= 0 {
                        return ShellRunOutcome::Refused(
                            "wait bound reached; program still running, slot held",
                        );
                    }
                    preemptive::sleep_ticks(10);
                }
                WaitLookup::NotFound => {
                    return ShellRunOutcome::Refused("child vanished before exit");
                }
            }
        }
    }

    /// Child process thread: enter slot 1 at CPL3. The spawn handler
    /// already built its address space and argv stack; this thread
    /// registers/loads the child CR3 and iretqs. Returns only on
    /// entry failure, which still reaps the slot and zombifies it
    /// with status 1 so the parent's `Wait` terminates with a
    /// recorded failure instead of blocking to the bound.
    extern "C" fn child_process_thread() -> ! {
        // SAFETY: written by the spawn handler before this thread was
        // spawned; read once here.
        let (entry, rsp) = unsafe { (CHILD_ENTRY, CHILD_RSP) };
        let error = activate_and_enter(CHILD_SLOT, entry, rsp);
        print_line("AWEOS: [spawn] FAIL: child entry: ");
        print_line(error);
        print_line("\r\n");
        // SAFETY: IF state here is the thread's (enabled); the reap
        // already happened inside activate_and_enter. Mask IF for
        // the allocator update, then restore for the scheduler.
        unsafe {
            crate::arch::x86_64::boot::disable_interrupts();
            let allocator = &mut *core::ptr::addr_of_mut!(CHILD_ALLOCATOR);
            if let Some(pid) = allocator.pid_in_slot(0) {
                allocator.mark_zombie(0, pid, 1);
            }
            crate::arch::x86_64::boot::enable_interrupts();
        }
        preemptive::exit_current()
    }

    /// Exit continuation for the spawned child (slot 1), reached by
    /// its public Exit syscall or the page-fault reap path. Reaps
    /// slot 1 only and zombifies it with the exit status for the
    /// parent's `Wait` (the slot stays taken until waited on); the
    /// parent keeps running under its own CR3.
    extern "C" fn child_exit_continuation() -> ! {
        let result = ring3_exit_result(CHILD_SLOT);
        let status = ring3_exit_status(CHILD_SLOT);
        let fault = ring3_fault(CHILD_SLOT);
        let (write_calls, write_bytes) = ring3_write_stats(CHILD_SLOT);
        let yields = ring3_yield_calls(CHILD_SLOT);
        let (read_calls, read_bytes) = ring3_read_stats(CHILD_SLOT);
        reap_process_address_space(CHILD_SLOT);
        let wait_status = wait_status_for_exit(status, fault.is_some());
        // SAFETY: IF masked, single CPU.
        let child_pid = unsafe {
            let allocator = &mut *core::ptr::addr_of_mut!(CHILD_ALLOCATOR);
            let pid = allocator.pid_in_slot(0).unwrap_or(0);
            allocator.mark_zombie(0, pid, wait_status);
            CHILD_TOTAL_WRITES += write_calls;
            CHILD_TOTAL_YIELDS += yields;
            pid
        };
        serial_write_str("AWEOS: [spawn] child reaped pid=");
        serial_write_u64(child_pid);
        serial_write_str(" result=");
        serial_write_u64(result);
        serial_write_str(" status=");
        serial_write_u64(status);
        serial_write_str(" writes=");
        serial_write_u64(write_calls);
        serial_write_str(" write_bytes=");
        serial_write_u64(write_bytes);
        serial_write_str(" yields=");
        serial_write_u64(yields);
        serial_write_str(" reads=");
        serial_write_u64(read_calls);
        serial_write_str(" read_bytes=");
        serial_write_u64(read_bytes);
        serial_write_str(" fault_seen=");
        serial_write_u64(u64::from(fault.is_some()));
        serial_write_str(" wait_status=");
        serial_write_u64(wait_status);
        serial_write_str(
            ", zombie held for parent Wait, bootstrap CR3 restored on child thread\r\n",
        );
        // SAFETY: restoring the interrupt state for the scheduler.
        unsafe { crate::arch::x86_64::boot::enable_interrupts() };
        preemptive::exit_current()
    }

    /// Exit continuation for incarnation 1 (public write+exit).
    /// Entered from the syscall stub with IF masked on slot 0's exit stack.
    /// Reaps the process, then launches the isolation probe cell;
    /// only a launch failure or a failed incarnation exits the thread.
    extern "C" fn phase_a_exit_continuation() -> ! {
        let result = ring3_exit_result(0);
        let status = ring3_exit_status(0);
        let (write_calls, write_bytes) = ring3_write_stats(0);
        reap_process_address_space(0);
        if result == 1 && status == 0 && write_calls >= 1 {
            // SAFETY: IF masked, single CPU.
            unsafe { PHASE_A_OK = 1 };
            serial_write_str("AWEOS: [ring3] reaped cell phase A: public write+exit ok (");
            serial_write_u64(write_calls);
            serial_write_str(" writes, ");
            serial_write_u64(write_bytes);
            serial_write_str(
                " bytes), bootstrap CR3 restored, process tables destroyed; launching isolation probe\r\n",
            );
            let error = launch_cell(
                core::ptr::addr_of!(awe_ring3_probe_start) as usize,
                core::ptr::addr_of!(awe_ring3_probe_end) as usize,
                phase_b_exit_continuation,
                "isolation-probe",
            );
            serial_write_str("AWEOS: [ring3] FAIL: isolation probe launch: ");
            serial_write_str(error);
            serial_write_str("\r\n");
            fail_thread("AWEOS: [ring3] back in kernel CPL0 result=FAIL (2)\r\n");
        }
        serial_write_str("AWEOS: [ring3] FAIL: phase A result=");
        serial_write_u64(result);
        serial_write_str(" status=");
        serial_write_u64(status);
        serial_write_str(" write_calls=");
        serial_write_u64(write_calls);
        serial_write_str("\r\n");
        fail_thread("AWEOS: [ring3] back in kernel CPL0 result=FAIL (2)\r\n")
    }

    /// Exit continuation for incarnation 2 (isolation probe), reached
    /// either by the page-fault reap path or by a FAIL syscall if the
    /// kernel-page write unexpectedly succeeded. On success it
    /// launches incarnation 3, the ELF64 user program.
    extern "C" fn phase_b_exit_continuation() -> ! {
        let fault = ring3_fault(0);
        let (write_calls, _) = ring3_write_stats(0);
        // SAFETY: IF masked, single CPU.
        let phase_a_ok = unsafe { PHASE_A_OK } == 1;
        reap_process_address_space(0);
        let isolation_ok =
            fault == Some((ISOLATION_KERNEL_PAGE_VA, ISOLATION_FAULT_ERROR)) && write_calls >= 1;
        if phase_a_ok && isolation_ok {
            serial_write_str(
                "AWEOS: [ring3] isolation probe reaped: CPL3 kernel-page write faulted as required, bootstrap CR3 restored; launching ELF64 user program\r\n",
            );
            let error = launch_elf_cell(phase_c_exit_continuation);
            serial_write_str("AWEOS: [elf] FAIL: hello-elf launch: ");
            serial_write_str(error);
            serial_write_str("\r\n");
            fail_thread("AWEOS: [ring3] back in kernel CPL0 result=FAIL (2)\r\n");
        }
        serial_write_str("AWEOS: [ring3] FAIL: isolation probe phase_a_ok=");
        serial_write_u64(u64::from(phase_a_ok));
        serial_write_str(" fault_seen=");
        serial_write_u64(u64::from(fault.is_some()));
        serial_write_str(" write_calls=");
        serial_write_u64(write_calls);
        serial_write_str("\r\n");
        fail_thread("AWEOS: [ring3] back in kernel CPL0 result=FAIL (2)\r\n")
    }

    /// Exit continuation for incarnation 3 (ELF64 hello-elf),
    /// reached by its public Exit syscall or by the page-fault reap
    /// path if it touched memory outside its segments. Clean means:
    /// Exit(0), at least the two expected writes, and no fault. On
    /// success it enables Spawn and launches incarnation 4, the
    /// spawn-parent program with a kernel-built argv; the final PASS
    /// line is printed only after parent and child both complete.
    extern "C" fn phase_c_exit_continuation() -> ! {
        let result = ring3_exit_result(0);
        let status = ring3_exit_status(0);
        let fault = ring3_fault(0);
        let (write_calls, write_bytes) = ring3_write_stats(0);
        reap_process_address_space(0);
        if result == 1 && status == 0 && write_calls >= 2 && fault.is_none() {
            serial_write_str("AWEOS: [elf] hello-elf exited cleanly status=0 (");
            serial_write_u64(write_calls);
            serial_write_str(" writes, ");
            serial_write_u64(write_bytes);
            serial_write_str(
                " bytes), bootstrap CR3 restored, process tables destroyed; launching spawn-parent\r\n",
            );
            // SAFETY: IF masked, single CPU; spawn handler reads
            // these only from the parent's Spawn syscall.
            unsafe {
                SPAWN_ENABLED = 1;
                PARENT_THREAD = preemptive::current_thread() as u64;
                PHASE_D_SWITCHES = preemptive::switch_count();
            }
            let error = launch_elf_program(
                0,
                PARENT_ELF,
                "spawn-parent",
                "spawn-parent",
                &[b"spawn-parent", b"phase-d"],
                phase_d_exit_continuation,
            );
            serial_write_str("AWEOS: [spawn] FAIL: spawn-parent launch: ");
            serial_write_str(error);
            serial_write_str("\r\n");
            fail_thread("AWEOS: [ring3] back in kernel CPL0 result=FAIL (2)\r\n");
        }
        serial_write_str("AWEOS: [elf] FAIL: hello-elf result=");
        serial_write_u64(result);
        serial_write_str(" status=");
        serial_write_u64(status);
        serial_write_str(" write_calls=");
        serial_write_u64(write_calls);
        serial_write_str(" fault_seen=");
        serial_write_u64(u64::from(fault.is_some()));
        serial_write_str("\r\n");
        fail_thread("AWEOS: [ring3] back in kernel CPL0 result=FAIL (2)\r\n")
    }

    /// Exit continuation for incarnation 4 (spawn-parent, slot 0).
    /// The parent has already `Wait`ed all three child incarnations
    /// (two spawn-child by image id, then file-reader spawned by
    /// ramfs path) before exiting; this reaps the parent, waits
    /// (bounded, interrupts enabled) only if a failed parent left a
    /// child still running, and verifies the accounting: clean
    /// Exit(0), no faults, parent 11 writes / 4 yields, three
    /// children spawned and waited with the slot empty again,
    /// cumulative child 16 writes / 8 yields across the
    /// incarnations, the last child (file-reader) 4 writes and
    /// 5 reads / 76 read bytes, plus scheduler switch/dispatch
    /// evidence. Only then is the final PASS line printed.
    extern "C" fn phase_d_exit_continuation() -> ! {
        let parent_result = ring3_exit_result(0);
        let parent_status = ring3_exit_status(0);
        let parent_fault = ring3_fault(0);
        let (parent_writes, _) = ring3_write_stats(0);
        let parent_yields = ring3_yield_calls(0);
        reap_process_address_space(0);
        serial_write_str("AWEOS: [spawn] parent reaped pid=");
        serial_write_u64(crate::syscall::PARENT_PID);
        serial_write_str(" result=");
        serial_write_u64(parent_result);
        serial_write_str(" status=");
        serial_write_u64(parent_status);
        serial_write_str(" writes=");
        serial_write_u64(parent_writes);
        serial_write_str(" yields=");
        serial_write_u64(parent_yields);
        serial_write_str("\r\n");

        // SAFETY: restoring interrupts so a still-running child
        // thread and the timer scheduler run while this thread waits.
        unsafe { crate::arch::x86_64::boot::enable_interrupts() };
        // Bounded wait, only for a failed parent that exited with a
        // child still running: the healthy path already waited both
        // children via the Wait syscall and the slot is empty.
        let mut waited = 0u64;
        loop {
            // Volatile: the child continuation mutates the allocator
            // from another thread; a plain read could be hoisted out
            // of the wait loop by the optimizer.
            // SAFETY: single CPU; written by spawn/child/wait paths.
            let allocator =
                unsafe { core::ptr::read_volatile(core::ptr::addr_of!(CHILD_ALLOCATOR)) };
            if !matches!(allocator.state(0), SlotState::Running { .. }) || waited >= 8000 {
                break;
            }
            preemptive::sleep_ticks(10);
            waited += 10;
        }
        // SAFETY: single CPU; see above.
        let (
            allocator,
            parent_thread,
            child_thread,
            phase_switches,
            child_total_writes,
            child_total_yields,
        ) = unsafe {
            (
                CHILD_ALLOCATOR,
                PARENT_THREAD,
                CHILD_THREAD,
                PHASE_D_SWITCHES,
                CHILD_TOTAL_WRITES,
                CHILD_TOTAL_YIELDS,
            )
        };
        let child_result = ring3_exit_result(CHILD_SLOT);
        let child_status = ring3_exit_status(CHILD_SLOT);
        let child_fault = ring3_fault(CHILD_SLOT);
        let (child_writes, _) = ring3_write_stats(CHILD_SLOT);
        let child_yields = ring3_yield_calls(CHILD_SLOT);
        let (child_reads, child_read_bytes) = ring3_read_stats(CHILD_SLOT);
        let switches = preemptive::switch_count().wrapping_sub(phase_switches);
        let parent_dispatches = if parent_thread == u64::MAX {
            0
        } else {
            preemptive::dispatch_count(parent_thread as usize).unwrap_or(0)
        };
        let child_dispatches = if child_thread == u64::MAX {
            0
        } else {
            preemptive::dispatch_count(child_thread as usize).unwrap_or(0)
        };

        let ok = parent_result == 1
            && parent_status == 0
            && parent_fault.is_none()
            && parent_writes >= 11
            && parent_yields >= 4
            && allocator.state(0) == SlotState::Empty
            && allocator.spawned() == 3
            && allocator.waited() == 3
            && child_result == 1
            && child_status == 0
            && child_fault.is_none()
            // Last incarnation is file-reader: 4 writes, no yields,
            // 5 successful reads (incl. 2 EOF) / 76 bytes.
            && child_writes >= 4
            && child_reads >= 5
            && child_read_bytes >= 76
            && child_total_writes >= 16
            && child_total_yields >= 8
            && switches > 0
            && child_dispatches > 0;
        if ok {
            print_line("AWEOS: [spawn] parent+child complete: parent writes=");
            preemptive::interrupt_free(|| {
                serial_write_u64(parent_writes);
                serial_write_str(" yields=");
                serial_write_u64(parent_yields);
                serial_write_str(" children_spawned=");
                serial_write_u64(allocator.spawned());
                serial_write_str(" children_waited=");
                serial_write_u64(allocator.waited());
                serial_write_str(" child_slot_empty=1 child_total_writes=");
                serial_write_u64(child_total_writes);
                serial_write_str(" child_total_yields=");
                serial_write_u64(child_total_yields);
                serial_write_str(" last_child writes=");
                serial_write_u64(child_writes);
                serial_write_str(" yields=");
                serial_write_u64(child_yields);
                serial_write_str(" reads=");
                serial_write_u64(child_reads);
                serial_write_str(" read_bytes=");
                serial_write_u64(child_read_bytes);
                serial_write_str(" scheduler_switches_during_spawn_phase=");
                serial_write_u64(switches);
                serial_write_str(" parent_thread_dispatches=");
                serial_write_u64(parent_dispatches);
                serial_write_str(" child_thread_dispatches=");
                serial_write_u64(child_dispatches);
                serial_write_str("\r\n");
            });
            print_line(
                "AWEOS: [ring3] back in kernel CPL0 result=PASS (1); parent+child reaped, bootstrap CR3 restored, heartbeat continues\r\n",
            );
            // The child slot is empty and boot accounting is
            // recorded: the serial shell may now `run` ramfs
            // programs into the same slot.
            // SAFETY: IF state here is enabled; single CPU, and the
            // console thread only reads this flag.
            unsafe { SHELL_RUN_ENABLED = 1 };
            print_line(
                "AWEOS: [shell] run enabled: shell may run ramfs programs (run <path> [args])\r\n",
            );
        } else {
            preemptive::interrupt_free(|| {
                serial_write_str("AWEOS: [spawn] FAIL: parent result=");
                serial_write_u64(parent_result);
                serial_write_str(" status=");
                serial_write_u64(parent_status);
                serial_write_str(" writes=");
                serial_write_u64(parent_writes);
                serial_write_str(" yields=");
                serial_write_u64(parent_yields);
                serial_write_str(" spawned=");
                serial_write_u64(allocator.spawned());
                serial_write_str(" waited=");
                serial_write_u64(allocator.waited());
                serial_write_str(" slot_empty=");
                serial_write_u64(u64::from(allocator.state(0) == SlotState::Empty));
                serial_write_str(" child result=");
                serial_write_u64(child_result);
                serial_write_str(" status=");
                serial_write_u64(child_status);
                serial_write_str(" writes=");
                serial_write_u64(child_writes);
                serial_write_str(" yields=");
                serial_write_u64(child_yields);
                serial_write_str(" switches=");
                serial_write_u64(switches);
                serial_write_str("\r\n");
            });
            fail_thread("AWEOS: [ring3] back in kernel CPL0 result=FAIL (2)\r\n");
        }
        preemptive::exit_current()
    }

    /// Page-fault reap path, called from the ISR handler (IF masked).
    /// If the fault came from CPL3 under a process CR3 (kernel page,
    /// RO segment, unmapped hole — only that process dies either
    /// way), record it against that slot and rewrite the frame to
    /// resume in that slot's exit continuation (kernel CS/SS, exit
    /// stack) instead of halting the kernel. Returns false for any
    /// other fault, leaving the generic handler in control.
    pub fn try_reap_user_fault(frame: &mut InterruptFrame) -> bool {
        let fault_address: u64;
        // SAFETY: reading CR2 in the page-fault handler.
        unsafe {
            core::arch::asm!(
                "mov {}, cr2",
                out(reg) fault_address,
                options(nomem, nostack, preserves_flags)
            );
        }
        let Some(slot) = process_slot_of_cr3(current_cr3()) else {
            return false;
        };
        if !user_fault_reapable(frame.error_code, frame.cs, fault_address) {
            return false;
        }
        let Some((exit_rsp, exit_rip)) = ring3_exit_continuation(slot) else {
            return false;
        };
        record_ring3_fault(slot, fault_address, frame.error_code);
        serial_write_str("AWEOS: [ring3] CPL3 page fault addr=");
        serial_write_u64(fault_address);
        serial_write_str(" error=");
        serial_write_u64(frame.error_code);
        serial_write_str(" slot=");
        serial_write_u64(slot as u64);
        serial_write_str("; reaping cell, kernel continues\r\n");
        frame.rip = exit_rip;
        frame.rsp = exit_rsp;
        frame.cs = KERNEL_CODE_SELECTOR as u64;
        frame.ss = KERNEL_DATA_SELECTOR as u64;
        // IF masked until the continuation re-enables interrupts.
        frame.rflags = 0x2;
        frame.vector = 0;
        frame.error_code = 0;
        true
    }

    /// Cell thread: launch incarnation 1. Never returns here — the
    /// public Exit syscall lands in the phase A continuation.
    pub extern "C" fn ring3_cell_thread() -> ! {
        // Register the Spawn/SpawnPath/Wait handlers up front; they
        // stay disabled (ERR_NOT_IMPLEMENTED) until the spawn-parent
        // phase.
        set_spawn_handler(handle_spawn);
        set_spawn_path_handler(handle_spawn_path);
        set_wait_handler(handle_wait);
        // Mount evidence: the embedded ramfs table must satisfy
        // every bound before any process opens/spawns from it. A
        // validation failure is a kernel build bug — stop the cell
        // phase fail-closed instead of serving a broken filesystem.
        if BOOT_RAMFS.validate_table().is_err() {
            fail_thread("AWEOS: [ramfs] FAIL: boot ramfs table invalid\r\n");
        }
        preemptive::interrupt_free(|| {
            serial_write_str("AWEOS: [ramfs] mounted base files=");
            serial_write_u64(BOOT_RAMFS.file_count() as u64);
            serial_write_str(" total_bytes=");
            serial_write_u64(BOOT_RAMFS.total_bytes() as u64);
            serial_write_str(" writable=/tmp max_files=");
            serial_write_u64(crate::ramfs::MAX_WRITABLE_FILES as u64);
            serial_write_str(" max_file_bytes=");
            serial_write_u64(crate::ramfs::MAX_WRITABLE_FILE_BYTES as u64);
            serial_write_str(" paths=");
            for (index, file) in BOOT_RAMFS.files().iter().enumerate() {
                if index > 0 {
                    serial_write_str(",");
                }
                serial_write_str(file.path);
            }
            serial_write_str("\r\n");
        });
        // Capability-policy integrity: verify the embedded SHA-256
        // of /etc/cap-policy before any program is launched with
        // capabilities from it. On mismatch the boot continues
        // fail-closed — granted_caps re-verifies on every grant
        // and yields EMPTY for every program — and says so here.
        preemptive::interrupt_free(|| match crate::cap_policy::boot_policy_status() {
            Ok(entries) => {
                serial_write_str("AWEOS: [cap-policy] verified /etc/cap-policy sha256=");
                for byte in crate::cap_policy::CAP_POLICY_SHA256 {
                    let hex = b"0123456789abcdef";
                    let pair = [hex[(byte >> 4) as usize], hex[(byte & 0xf) as usize]];
                    // SAFETY: pair is two ASCII hex digits.
                    serial_write_str(unsafe { core::str::from_utf8_unchecked(&pair) });
                }
                serial_write_str(" entries=");
                serial_write_u64(entries as u64);
                serial_write_str("\r\n");
            }
            Err(_) => {
                serial_write_str(
                    "AWEOS: [cap-policy] FAIL: /etc/cap-policy integrity check failed; \
                     no program will be granted capabilities\r\n",
                );
            }
        });
        // Let boot finish and the first heartbeat print before the
        // cell runs, so the serial evidence reads in causal order.
        preemptive::sleep_ticks(150);
        let error = launch_cell(
            core::ptr::addr_of!(awe_ring3_payload_start) as usize,
            core::ptr::addr_of!(awe_ring3_payload_end) as usize,
            phase_a_exit_continuation,
            "public-abi",
        );
        print_line("AWEOS: [ring3] FAIL: cell launch: ");
        print_line(error);
        fail_thread("\r\nAWEOS: [ring3] back in kernel CPL0 result=FAIL (2)\r\n")
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub use bare::{ShellRunOutcome, ring3_cell_thread, run_shell_program, try_reap_user_fault};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_must_fit_one_user_page() {
        assert!(validate_payload_len(1));
        assert!(validate_payload_len(4096));
        assert!(!validate_payload_len(0));
        assert!(!validate_payload_len(4097));
    }

    #[test]
    fn isolation_target_is_a_supervisor_kernel_page() {
        // Inside the 0..1 GiB kernel identity branch, page-aligned,
        // and outside the user window.
        assert_eq!(ISOLATION_KERNEL_PAGE_VA & 0xfff, 0);
        const {
            assert!(ISOLATION_KERNEL_PAGE_VA < 0x4000_0000);
        }
        assert_eq!(ISOLATION_FAULT_ERROR, 0x07);
    }

    #[test]
    fn argv_stack_layout_is_sysv_like() {
        // Simulate the stack page at the top of the user window.
        let top = 0x4004_0000u64;
        let mut stack = [0u8; 4096];
        let rsp = build_argv_stack(
            &mut stack,
            top,
            &[b"spawn-child", b"hello-from-parent", b"42"],
        )
        .expect("valid argv");
        assert_eq!(rsp & 0xF, 0, "entry RSP is 16-aligned");
        let base = top - 4096;
        let word = |va: u64| {
            let offset = (va - base) as usize;
            u64::from_le_bytes(stack[offset..offset + 8].try_into().unwrap())
        };
        assert_eq!(word(rsp), 3, "argc at [rsp]");
        let expected: [&[u8]; 3] = [b"spawn-child", b"hello-from-parent", b"42"];
        for (index, arg) in expected.iter().enumerate() {
            let ptr = word(rsp + (index as u64 + 1) * 8);
            assert!(
                ptr > rsp && ptr < top,
                "argv[{index}] points into the stack page"
            );
            let offset = (ptr - base) as usize;
            assert_eq!(&stack[offset..offset + arg.len()], *arg);
            assert_eq!(stack[offset + arg.len()], 0, "NUL terminated");
        }
        assert_eq!(word(rsp + 32), 0, "argv[argc] is NULL");
        // Single argument (hello-elf shape) also works.
        let mut stack = [0u8; 4096];
        let rsp = build_argv_stack(&mut stack, top, &[b"hello-elf"]).expect("argc=1");
        assert_eq!(rsp & 0xF, 0);
    }

    #[test]
    fn argv_stack_fails_closed() {
        let top = 0x4004_0000u64;
        let mut stack = [0u8; 4096];
        // No args, too many args, empty arg, over-long arg,
        // non-printable arg, misaligned stack top, tiny stack.
        assert_eq!(build_argv_stack(&mut stack, top, &[]), None);
        assert_eq!(
            build_argv_stack(&mut stack, top, &[b"a", b"b", b"c", b"d", b"e"]),
            None
        );
        assert_eq!(build_argv_stack(&mut stack, top, &[b""]), None);
        assert_eq!(build_argv_stack(&mut stack, top, &[&[b'x'; 32]]), None);
        assert_eq!(build_argv_stack(&mut stack, top, &[b"a\x01b"]), None);
        assert_eq!(build_argv_stack(&mut stack, top + 8, &[b"a"]), None);
        let mut tiny = [0u8; 32];
        assert_eq!(build_argv_stack(&mut tiny, top, &[b"spawn-child"]), None);
        // Boundary: exactly MAX_ARG_LEN printable bytes is accepted.
        assert!(build_argv_stack(&mut stack, top, &[&[b'x'; 31]]).is_some());
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn cell_window_addresses_are_valid_user_entry() {
        assert_eq!(USER_CELL_CODE_VA, 0x4000_0000);
        assert_eq!(USER_CELL_STACK_VA, USER_CELL_CODE_VA + 0x1000);
        assert_eq!(USER_CELL_STACK_TOP, USER_CELL_STACK_VA + 0x1000);
        assert!(crate::entry::validate_user_entry(USER_CELL_CODE_VA, USER_CELL_STACK_TOP).is_ok());
    }
}
