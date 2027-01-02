#![no_std]

use awe_boot_protocol::{BootInfo, validate};

use crate::boot_phase::{BootPhase, BootProgress};
use crate::memory::{DirectMapGateError, PhysicalFrameAllocator, reserve_boot_owned_ranges};

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KernelBootStatus {
    Ready = 0,
    InvalidBootInfo = 1,
    UnsupportedArchitecture = 2,
    NoCpu = 3,
    NoUsableMemory = 4,
    InvalidMemoryMap = 5,
    BootReservationFailed = 6,
    /// A usable RAM range of the boot memory map does not fit inside the
    /// bounded direct-map window. Boot fails closed before any allocator or
    /// page-table state is created; see `memory::boot_direct_map`.
    DirectMapWindowExceeded = 7,
}

pub struct KernelContext {
    progress: BootProgress,
}

impl Default for KernelContext {
    fn default() -> Self {
        Self::new()
    }
}

impl KernelContext {
    pub const fn new() -> Self {
        Self {
            progress: BootProgress::new(),
        }
    }
    pub const fn phase(&self) -> BootPhase {
        self.progress.phase()
    }
    pub fn advance(&mut self) -> bool {
        self.progress.advance()
    }
}

/// Stable entry contract between AWE Loader and CellKernel.
pub fn kernel_entry(info: &BootInfo) -> KernelBootStatus {
    if !validate(info) {
        return KernelBootStatus::InvalidBootInfo;
    }
    if !info.architecture.is_supported() {
        return KernelBootStatus::UnsupportedArchitecture;
    }
    if info.cpu_count == 0 {
        return KernelBootStatus::NoCpu;
    }
    if info.memory_region_count == 0 || info.memory_regions.is_null() {
        return KernelBootStatus::NoUsableMemory;
    }

    // No-allocation direct-map gate: every usable RAM range must fit the
    // 64 TiB bounded direct-map window before any allocator or page-table
    // state exists. A memory map beyond the window fails closed.
    match crate::memory::validate_boot_direct_map(info) {
        Ok(_) => {}
        Err((_, DirectMapGateError::BeyondDirectMapWindow { .. })) => {
            return KernelBootStatus::DirectMapWindowExceeded;
        }
        Err(_) => return KernelBootStatus::InvalidMemoryMap,
    }

    let mut frames = match unsafe { PhysicalFrameAllocator::try_from_boot_info(info) } {
        Ok(allocator) => allocator,
        Err(_) => return KernelBootStatus::InvalidMemoryMap,
    };
    let _reserved_range_count = match reserve_boot_owned_ranges(&mut frames, info) {
        Ok(count) => count,
        Err(_) => return KernelBootStatus::BootReservationFailed,
    };

    // QEMU evidence probe (kernel-selftest builds only): reserve a small
    // table-frame arena through the boot reservation ledger and prove that
    // a real PhysicalTablePool allocates, zeroes, maps, releases and
    // reclaims page-table frames over it. Production builds do not run it.
    #[cfg(all(
        feature = "kernel-selftest",
        target_arch = "x86_64",
        target_os = "none"
    ))]
    crate::memory::table_arena::boot_table_pool_probe(&mut frames);

    // QEMU evidence probe (kernel-selftest builds only): through the same
    // proven arena path, build a real supervisor-only kernel-half root via
    // the merged KernelPageTableBuilder and validate it by readback. The
    // root is never published and never written to CR3.
    #[cfg(all(
        feature = "kernel-selftest",
        target_arch = "x86_64",
        target_os = "none"
    ))]
    crate::memory::table_arena::boot_kernel_root_probe(&mut frames);

    // QEMU evidence probe (kernel-selftest builds only): discover the CPU's
    // real address widths through the live CPUID instruction and prove the
    // discovered MAXPHYADDR is accepted by the CR3 contract's width range.
    // Read-only probe: no CR3 write, no CR4 mutation, no TLB invalidation.
    #[cfg(all(
        feature = "kernel-selftest",
        target_arch = "x86_64",
        target_os = "none"
    ))]
    crate::arch::x86_64::cpuid_discovery::boot_cpuid_probe();

    if frames.allocate().is_none() {
        return KernelBootStatus::NoUsableMemory;
    }

    #[cfg(all(target_arch = "x86_64", target_os = "none"))]
    {
        use crate::arch::x86_64::gdt::init_gdt;
        use crate::arch::x86_64::interrupts::init_pic;
        use crate::arch::x86_64::{serial_write_str, serial_write_u64};
        use crate::memory::allocator::init_kernel_heap;
        use crate::platform::pit::Pit;

        serial_write_str("AWEOS: boot-owned physical ranges reserved = ");
        serial_write_u64(_reserved_range_count as u64);
        serial_write_str("\r\n");

        #[repr(align(16))]
        struct KernelStack([u8; 65536]);
        static mut KERNEL_STACK: KernelStack = KernelStack([0; 65536]);

        // 16-byte aligned top: TSS rsp0 and the syscall entry stub both
        // load this value straight into RSP and validate alignment.
        let stack_top = (core::ptr::addr_of_mut!(KERNEL_STACK) as u64 + 65536) & !0xF;

        use crate::arch::x86_64::gdt::{
            KERNEL_CODE_SELECTOR, USER_CODE_SELECTOR, USER_DATA_SELECTOR,
        };
        use crate::arch::x86_64::idt::IDT;
        use crate::arch::x86_64::isr_stubs::init_idt_stubs;
        use crate::syscall::{entry_address, init_msr_syscall, install_syscall_stacks};

        // Fail closed like the IDT/IST setup below: booting with an
        // unloaded GDT/TSS or unprogrammed syscall MSRs would fault or
        // jump to LSTAR=0 on the first Ring 3 transition.
        if !init_gdt(stack_top) {
            serial_write_str("AWEOS: FATAL: GDT/TSS setup failed\r\n");
            unsafe { crate::arch::x86_64::boot::halt() }
        }
        serial_write_str("AWEOS: GDT & TSS initialized\r\n");

        // Per-slot syscall stacks, deliberately distinct from the
        // boot/TSS-rsp0 stack above: Yield parks a process inside its
        // syscall handler, and a CPL3 timer IRQ frame at rsp0 must
        // not overwrite that parked frame.
        if install_syscall_stacks().is_err() {
            serial_write_str("AWEOS: FATAL: syscall kernel stack invalid\r\n");
            unsafe { crate::arch::x86_64::boot::halt() }
        }
        let msr_config = unsafe {
            init_msr_syscall(
                entry_address(),
                KERNEL_CODE_SELECTOR,
                USER_CODE_SELECTOR,
                USER_DATA_SELECTOR,
            )
        };
        if msr_config.is_err() {
            serial_write_str("AWEOS: FATAL: SYSCALL/SYSRET MSR setup failed\r\n");
            unsafe { crate::arch::x86_64::boot::halt() }
        }
        serial_write_str("AWEOS: SYSCALL/SYSRET MSRs initialized\r\n");

        let idt_ptr = core::ptr::addr_of_mut!(IDT);
        let tss_ptr = core::ptr::addr_of_mut!(crate::arch::x86_64::gdt::TSS);
        unsafe {
            if !init_idt_stubs(&mut *idt_ptr, KERNEL_CODE_SELECTOR) {
                serial_write_str("AWEOS: FATAL: invalid IDT handler address\r\n");
                crate::arch::x86_64::boot::halt();
            }
            // Boot-order contract: the critical #NMI/#DF/#MC vectors get
            // their dedicated IST stacks after the handlers are installed
            // and before the IDT is loaded. Failing closed is the only
            // safe option: continuing without IST would let a fault on a
            // broken kernel stack escalate to a triple fault.
            if crate::arch::x86_64::ist::configure_ist_stacks(&mut *tss_ptr, &mut *idt_ptr).is_err()
            {
                serial_write_str("AWEOS: FATAL: critical IST stack setup failed\r\n");
                crate::arch::x86_64::boot::halt();
            }
            (*idt_ptr).load();
        }
        serial_write_str("AWEOS: IDT & critical IST stacks initialized\r\n");

        init_kernel_heap();
        serial_write_str("AWEOS: Kernel Heap initialized\r\n");

        use crate::drivers::pci;
        let mut pci_out = [None; 16];
        let mut enumerator = pci::Enumerator::new(pci::PortConfigSpace);
        if let Ok(_count) = enumerator.scan_bus(0, &mut pci_out) {
            serial_write_str("AWEOS: PCI Bus 0 enumerated\r\n");
        }

        unsafe {
            init_pic();
        }
        if let Some(pit) = Pit::new(1000) {
            unsafe {
                pit.program();
            }
        }
        serial_write_str("AWEOS: Interrupts & PIC/PIT initialized\r\n");

        // Bring up the preemptive kernel-thread scheduler. These are ring-0
        // threads sharing the kernel address space; per-process address
        // spaces and ring-3 execution remain separate readiness gates.
        use crate::scheduler::preemptive;
        preemptive::register_boot_context();
        let heartbeat = preemptive::spawn(heartbeat_service_thread);
        let diagnostics = preemptive::spawn(diagnostics_service_thread);
        let console = preemptive::spawn(serial_console_thread);
        let ring3_cell = preemptive::spawn(crate::ring3_cell::ring3_cell_thread);
        // Install the boot-owned process/cell registry before arming the
        // preemptive scheduler. No service thread can observe partial state,
        // and the bounded managers are initialized in static storage.
        match crate::boot_runtime::install_boot_runtime() {
            Ok(()) => {
                serial_write_str(
                    "AWEOS: boot runtime installed: supervisor process 1 Runnable, kernel-core cell Starting\r\n",
                );
                match crate::boot_runtime::dispatch_supervisor() {
                    Ok(()) => {
                        serial_write_str("AWEOS: supervisor dispatch loop completed ");
                        serial_write_u64(
                            crate::boot_runtime::supervisor_dispatch_confirmed_rounds() as u64,
                        );
                        serial_write_str(
                            " rounds: process 1 Running, kernel-core cell Running/Healthy, yielded back Runnable\r\n",
                        );
                    }
                    Err(err) => {
                        serial_write_str("AWEOS: WARN: supervisor dispatch refused: ");
                        serial_write_str(err.name());
                        serial_write_str("\r\n");
                    }
                }
            }
            Err(err) => {
                serial_write_str("AWEOS: WARN: boot runtime install refused: ");
                serial_write_str(err.name());
                serial_write_str("\r\n");
            }
        }

        if heartbeat.is_some() && diagnostics.is_some() {
            preemptive::start(preemptive::DEFAULT_QUANTUM_TICKS);
            serial_write_str("AWEOS: preemptive scheduler armed: ");
            serial_write_u64(preemptive::thread_count() as u64);
            serial_write_str(" kernel threads, quantum 50ms\r\n");
            if console.is_some() {
                serial_write_str(
                    "AWEOS: serial console thread spawned (COM1 poll, shell with run)\r\n",
                );
            } else {
                serial_write_str("AWEOS: WARN: serial console not spawned: thread table full\r\n");
            }
        } else {
            serial_write_str("AWEOS: WARN: scheduler not armed: thread table full\r\n");
        }
        serial_write_str("AWEOS: boot protocol validated\r\n");
        serial_write_str("AWEOS: kernel state = RUNNING\r\n");
        serial_write_str("AWEOS: kernel is alive\r\n");
        // Ring 3 user cell: its thread builds per-process address
        // spaces (own page tables; kernel branch supervisor-only,
        // user window W^X), loads the CR3, and iretqs to CPL3 for
        // the public-ABI, isolation-probe, ELF64, and spawn-parent
        // incarnations; the last spawns a second process in slot 1
        // under its own CR3/thread. Two process slots, not general
        // multi-process scheduling.
        if ring3_cell.is_some() {
            serial_write_str(
                "AWEOS: [ring3] user cell thread spawned (per-process CR3, public yield/exit/spawn/write)\r\n",
            );
        } else {
            serial_write_str(
                "AWEOS: Ring 3 deferred: cell thread not spawned (thread table full)\r\n",
            );
        }

        // QEMU exception-injection validation (cargo feature
        // "kernel-selftest"): deliberately inject #DE/#UD/#PF/#DF and wait
        // for an externally injected NMI to prove the real IDT handlers,
        // the long-mode frame model and the dedicated IST stacks recover
        // execution. Runs only in validation builds; production images
        // contain no self-test code path.
        #[cfg(feature = "kernel-selftest")]
        {
            crate::arch::x86_64::selftest::run();
        }
    }

    KernelBootStatus::Ready
}

/// Heartbeat kernel service thread: proves that a ring-0 thread other than
/// the boot context runs, survives preemption and observes scheduler time.
/// Prints once per second (1000 PIT ticks).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
extern "C" fn heartbeat_service_thread() -> ! {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::scheduler::preemptive;
    let mut beat = 0u64;
    loop {
        beat += 1;
        // Mask interrupts while printing so concurrent thread output cannot
        // interleave inside a single line.
        preemptive::interrupt_free(|| {
            serial_write_str("AWEOS: [cell:heartbeat] beat ");
            serial_write_u64(beat);
            serial_write_str(" @ tick ");
            serial_write_u64(preemptive::ticks());
            serial_write_str("\r\n");
        });
        preemptive::sleep_ticks(1000);
    }
}

/// Diagnostics kernel service thread: reports preemption counters every two
/// seconds so QEMU smoke runs can verify real context switches.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
extern "C" fn diagnostics_service_thread() -> ! {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::scheduler::preemptive;
    loop {
        preemptive::sleep_ticks(2000);
        preemptive::interrupt_free(|| {
            serial_write_str("AWEOS: [cell:diagnostics] switches=");
            serial_write_u64(preemptive::switch_count());
            serial_write_str(" dispatches(boot/heartbeat/diagnostics/console/cell/child)=");
            for index in 0..6 {
                if index > 0 {
                    serial_write_str("/");
                }
                serial_write_u64(preemptive::dispatch_count(index).unwrap_or(0));
            }
            serial_write_str("\r\n");
        });
    }
}

/// Serial console kernel service thread: the user-facing shell surface.
///
/// Polls COM1 RX (no IRQ path yet) and feeds bytes to the line-editing
/// console over the shell dispatcher. Each submitted command runs
/// against a fresh snapshot of real scheduler state (PIT ticks and
/// registered kernel-thread count), the boot-owned process/cell registry
/// (the supervisor has completed one confirmed x86_64 switch and one CPU
/// quantum, then yielded back Runnable; its kernel-core Cell remains
/// Running/Healthy), and the live ramfs view (embedded base + writable
/// `/tmp` overlay) for `ls`/`cat`/`stat`/`run`.
/// `touch <path>` creates an empty file in the live overlay here
/// (never truncating an existing one), `rm <path>` removes a file
/// from it, `mkdir <path>` creates a directory in it,
/// `rmdir <path>` removes an empty `Mkdir` directory from it,
/// `mv <src> <dst>` renames a file/directory within it, and
/// `cp <src> <dst>` copies a base/overlay file into it without
/// ever overwriting (the
/// shell/console only request them; the shell holds the
/// filesystem-write capability, checked before acting) and reports
/// the real outcome or refusal before the next prompt.
/// `exit`/Ctrl-D only requests leaving; there is no process to exit
/// to, so the console reopens and says so. `run <path> [args]` spawns
/// the ramfs ELF program via `ring3_cell::run_shell_program` (enabled
/// only after the boot cell sequence), waits for it with interrupts
/// enabled, and reports its real exit status before the next prompt.
/// Command output is written with interrupts masked so it cannot
/// interleave inside heartbeat/diagnostics lines.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
extern "C" fn serial_console_thread() -> ! {
    use crate::arch::x86_64::{serial_try_read_byte, serial_write_str, serial_write_u64};
    use crate::console::{ConsoleEvent, SerialSink, ShellConsole};
    use crate::scheduler::preemptive;
    use crate::shell::ShellSnapshot;

    let mut console = ShellConsole::new(SerialSink);
    preemptive::interrupt_free(|| {
        let _ = console.start();
    });
    loop {
        match serial_try_read_byte() {
            Some(byte) => {
                let base = ShellSnapshot {
                    scheduler_ticks: preemptive::ticks(),
                    kernel_threads: preemptive::thread_count(),
                    // Live ramfs (base + writable /tmp overlay);
                    // only read inside the interrupt-masked feed
                    // below, per the global overlay contract.
                    ramfs: crate::ramfs::global_view(),
                    ..ShellSnapshot::empty()
                };
                // When installed, the boot runtime supplies process/cell
                // descriptors; otherwise the shell uses the honest empty
                // snapshot. Consume borrowed slices inside the callback
                // while the runtime lock is held.
                let event = crate::boot_runtime::with_runtime_snapshot(
                    |processes, process_total, cells, cell_total, ticks| {
                        let snapshot = ShellSnapshot {
                            scheduler_ticks: ticks,
                            kernel_threads: preemptive::thread_count(),
                            ramfs: crate::ramfs::global_view(),
                            processes,
                            process_total,
                            cells,
                            cell_total,
                        };
                        console.feed_byte(byte, &snapshot)
                    },
                )
                .unwrap_or_else(|| preemptive::interrupt_free(|| console.feed_byte(byte, &base)));
                match event {
                    Ok(ConsoleEvent::RunRequested(request)) => {
                        // Spawn + wait with interrupts enabled (the
                        // feed above already restored them); the
                        // program's own console writes interleave
                        // with heartbeat lines like any process.
                        match crate::ring3_cell::run_shell_program(&request) {
                            crate::ring3_cell::ShellRunOutcome::Exited { pid, status } => {
                                preemptive::interrupt_free(|| {
                                    serial_write_str("run: ");
                                    // SAFETY: shell-validated ASCII path.
                                    serial_write_str(unsafe {
                                        core::str::from_utf8_unchecked(request.path())
                                    });
                                    serial_write_str(" pid=");
                                    serial_write_u64(pid);
                                    serial_write_str(" exited status=");
                                    serial_write_u64(status);
                                    serial_write_str("\r\n");
                                });
                            }
                            crate::ring3_cell::ShellRunOutcome::Refused(reason) => {
                                preemptive::interrupt_free(|| {
                                    serial_write_str("run: refused: ");
                                    serial_write_str(reason);
                                    serial_write_str("\r\n");
                                });
                            }
                        }
                        preemptive::interrupt_free(|| {
                            let _ = console.prompt();
                        });
                    }
                    Ok(ConsoleEvent::TouchRequested(request)) => {
                        // Perform + report with interrupts masked,
                        // per the global overlay contract. Same
                        // refusals as the Create syscall, except an
                        // existing file is refused, never truncated
                        // (overlay create_new); the shell's FS_WRITE
                        // capability is checked first, fail-closed.
                        preemptive::interrupt_free(|| {
                            use crate::ramfs::{RamFsError, with_global_writable};
                            use crate::syscall::ProcessCaps;
                            // SAFETY: shell-validated ASCII path.
                            let path = unsafe { core::str::from_utf8_unchecked(request.path()) };
                            if !crate::cap_policy::granted_caps(b"shell", ProcessCaps::SHELL)
                                .contains(ProcessCaps::FS_WRITE)
                            {
                                serial_write_str(
                                    "touch: refused: shell lacks filesystem-write capability path=",
                                );
                                serial_write_str(path);
                                serial_write_str("\r\n");
                            } else {
                                match with_global_writable(|overlay| {
                                    overlay.create_new(request.path())
                                }) {
                                    Ok(()) => {
                                        serial_write_str("touch: created ");
                                        serial_write_str(path);
                                        serial_write_str("\r\n");
                                    }
                                    Err(error) => {
                                        serial_write_str("touch: refused: ");
                                        serial_write_str(match error {
                                            RamFsError::AlreadyExists => {
                                                "already exists (left unchanged)"
                                            }
                                            RamFsError::ReadOnly => "protected (only under /tmp)",
                                            RamFsError::Full => "file table full",
                                            _ => "invalid path",
                                        });
                                        serial_write_str(" path=");
                                        serial_write_str(path);
                                        serial_write_str("\r\n");
                                    }
                                }
                            }
                            let _ = console.prompt();
                        });
                    }
                    Ok(ConsoleEvent::RmRequested(request)) => {
                        // Perform + report with interrupts masked,
                        // per the global overlay contract. Same
                        // operation (and refusals) as the Unlink
                        // syscall; the shell's FS_WRITE capability
                        // is checked first, fail-closed.
                        preemptive::interrupt_free(|| {
                            use crate::ramfs::{RamFsError, with_global_writable};
                            use crate::syscall::ProcessCaps;
                            // SAFETY: shell-validated ASCII path.
                            let path = unsafe { core::str::from_utf8_unchecked(request.path()) };
                            if !crate::cap_policy::granted_caps(b"shell", ProcessCaps::SHELL)
                                .contains(ProcessCaps::FS_WRITE)
                            {
                                serial_write_str(
                                    "rm: refused: shell lacks filesystem-write capability path=",
                                );
                                serial_write_str(path);
                                serial_write_str("\r\n");
                            } else {
                                // A Mkdir directory is not a file:
                                // say so instead of a bare not-found.
                                let outcome = with_global_writable(|overlay| {
                                    if overlay.is_dir(request.path()) {
                                        Err("is a directory (use rmdir)")
                                    } else {
                                        overlay.unlink(request.path()).map_err(
                                            |error| match error {
                                                RamFsError::NotFound => "no such file",
                                                RamFsError::ReadOnly => {
                                                    "protected (only under /tmp)"
                                                }
                                                _ => "invalid path",
                                            },
                                        )
                                    }
                                });
                                match outcome {
                                    Ok(()) => {
                                        serial_write_str("rm: removed ");
                                        serial_write_str(path);
                                        serial_write_str("\r\n");
                                    }
                                    Err(reason) => {
                                        serial_write_str("rm: refused: ");
                                        serial_write_str(reason);
                                        serial_write_str(" path=");
                                        serial_write_str(path);
                                        serial_write_str("\r\n");
                                    }
                                }
                            }
                            let _ = console.prompt();
                        });
                    }
                    Ok(ConsoleEvent::MkdirRequested(request)) => {
                        // Perform + report with interrupts masked,
                        // per the global overlay contract. Same
                        // operation (and refusals) as the Mkdir
                        // syscall; the shell's FS_WRITE capability
                        // is checked first, fail-closed.
                        preemptive::interrupt_free(|| {
                            use crate::ramfs::{RamFsError, with_global_writable};
                            use crate::syscall::ProcessCaps;
                            // SAFETY: shell-validated ASCII path.
                            let path = unsafe { core::str::from_utf8_unchecked(request.path()) };
                            if !crate::cap_policy::granted_caps(b"shell", ProcessCaps::SHELL)
                                .contains(ProcessCaps::FS_WRITE)
                            {
                                serial_write_str(
                                    "mkdir: refused: shell lacks filesystem-write capability path=",
                                );
                                serial_write_str(path);
                                serial_write_str("\r\n");
                            } else {
                                match with_global_writable(|overlay| overlay.mkdir(request.path()))
                                {
                                    Ok(()) => {
                                        serial_write_str("mkdir: created ");
                                        serial_write_str(path);
                                        serial_write_str("\r\n");
                                    }
                                    Err(error) => {
                                        serial_write_str("mkdir: refused: ");
                                        serial_write_str(match error {
                                            RamFsError::AlreadyExists => "already exists",
                                            RamFsError::NotFound => "parent directory not found",
                                            RamFsError::NotDirectory => "parent is not a directory",
                                            RamFsError::ReadOnly => "protected (only under /tmp)",
                                            RamFsError::Full => "directory table full",
                                            _ => "invalid path",
                                        });
                                        serial_write_str(" path=");
                                        serial_write_str(path);
                                        serial_write_str("\r\n");
                                    }
                                }
                            }
                            let _ = console.prompt();
                        });
                    }
                    Ok(ConsoleEvent::RmdirRequested(request)) => {
                        // Perform + report with interrupts masked,
                        // per the global overlay contract. Same
                        // operation (and refusals) as the Rmdir
                        // syscall; the shell's FS_WRITE capability
                        // is checked first, fail-closed (this arm
                        // previously skipped the check its sibling
                        // mkdir/mv arms perform).
                        preemptive::interrupt_free(|| {
                            use crate::ramfs::{RamFsError, with_global_writable};
                            use crate::syscall::ProcessCaps;
                            // SAFETY: shell-validated ASCII path.
                            let path = unsafe { core::str::from_utf8_unchecked(request.path()) };
                            if !crate::cap_policy::granted_caps(b"shell", ProcessCaps::SHELL)
                                .contains(ProcessCaps::FS_WRITE)
                            {
                                serial_write_str(
                                    "rmdir: refused: shell lacks filesystem-write capability path=",
                                );
                                serial_write_str(path);
                                serial_write_str("\r\n");
                            } else {
                                match with_global_writable(|overlay| overlay.rmdir(request.path()))
                                {
                                    Ok(()) => {
                                        serial_write_str("rmdir: removed ");
                                        serial_write_str(path);
                                        serial_write_str("\r\n");
                                    }
                                    Err(error) => {
                                        serial_write_str("rmdir: refused: ");
                                        serial_write_str(match error {
                                            RamFsError::NotEmpty => "directory not empty",
                                            RamFsError::NotDirectory => "not a directory",
                                            RamFsError::NotFound => "no such directory",
                                            RamFsError::ReadOnly => {
                                                "protected (only empty /tmp Mkdir directories)"
                                            }
                                            _ => "invalid path",
                                        });
                                        serial_write_str(" path=");
                                        serial_write_str(path);
                                        serial_write_str("\r\n");
                                    }
                                }
                            }
                            let _ = console.prompt();
                        });
                    }
                    Ok(ConsoleEvent::RenameRequested(request)) => {
                        // Perform + report with interrupts masked,
                        // per the global overlay contract. Same
                        // operation (and refusals) as the Rename
                        // syscall; the shell's FS_WRITE capability
                        // is checked first, fail-closed.
                        preemptive::interrupt_free(|| {
                            use crate::ramfs::{RamFsError, with_global_writable};
                            use crate::syscall::ProcessCaps;
                            // SAFETY: shell-validated ASCII paths.
                            let src = unsafe { core::str::from_utf8_unchecked(request.src()) };
                            let dst = unsafe { core::str::from_utf8_unchecked(request.dst()) };
                            if !crate::cap_policy::granted_caps(b"shell", ProcessCaps::SHELL)
                                .contains(ProcessCaps::FS_WRITE)
                            {
                                serial_write_str(
                                    "mv: refused: shell lacks filesystem-write capability src=",
                                );
                                serial_write_str(src);
                                serial_write_str(" dst=");
                                serial_write_str(dst);
                                serial_write_str("\r\n");
                            } else {
                                match with_global_writable(|overlay| {
                                    overlay.rename(request.src(), request.dst())
                                }) {
                                    Ok(()) => {
                                        serial_write_str("mv: moved ");
                                        serial_write_str(src);
                                        serial_write_str(" -> ");
                                        serial_write_str(dst);
                                        serial_write_str("\r\n");
                                    }
                                    Err(error) => {
                                        serial_write_str("mv: refused: ");
                                        serial_write_str(match error {
                                            RamFsError::AlreadyExists => "destination exists",
                                            RamFsError::NotFound => {
                                                "no such source or destination parent"
                                            }
                                            RamFsError::NotDirectory => {
                                                "destination parent is not a directory"
                                            }
                                            RamFsError::ReadOnly => "protected (only within /tmp)",
                                            _ => "invalid path",
                                        });
                                        serial_write_str(" src=");
                                        serial_write_str(src);
                                        serial_write_str(" dst=");
                                        serial_write_str(dst);
                                        serial_write_str("\r\n");
                                    }
                                }
                            }
                            let _ = console.prompt();
                        });
                    }
                    Ok(ConsoleEvent::CopyRequested(request)) => {
                        // Perform + report with interrupts masked,
                        // per the global overlay contract. The
                        // overlay copy operation refuses whole
                        // (missing/directory source, existing or
                        // protected destination, oversized source);
                        // the shell's FS_WRITE capability is
                        // checked first, fail-closed, like the
                        // sibling touch/rm/mkdir/rmdir/mv arms.
                        preemptive::interrupt_free(|| {
                            use crate::ramfs::{
                                BOOT_RAMFS, MAX_WRITABLE_FILE_BYTES, RamFsError,
                                with_global_writable,
                            };
                            use crate::syscall::ProcessCaps;
                            // SAFETY: shell-validated ASCII paths.
                            let src = unsafe { core::str::from_utf8_unchecked(request.src()) };
                            let dst = unsafe { core::str::from_utf8_unchecked(request.dst()) };
                            if !crate::cap_policy::granted_caps(b"shell", ProcessCaps::SHELL)
                                .contains(ProcessCaps::FS_WRITE)
                            {
                                serial_write_str(
                                    "cp: refused: shell lacks filesystem-write capability src=",
                                );
                                serial_write_str(src);
                                serial_write_str(" dst=");
                                serial_write_str(dst);
                                serial_write_str("\r\n");
                            } else {
                                match with_global_writable(|overlay| {
                                    overlay.copy(BOOT_RAMFS, request.src(), request.dst())
                                }) {
                                    Ok(bytes) => {
                                        serial_write_str("cp: copied ");
                                        serial_write_str(src);
                                        serial_write_str(" -> ");
                                        serial_write_str(dst);
                                        serial_write_str(" bytes=");
                                        serial_write_u64(bytes as u64);
                                        serial_write_str("\r\n");
                                    }
                                    Err(error) => {
                                        serial_write_str("cp: refused: ");
                                        match error {
                                            RamFsError::TooLarge => {
                                                serial_write_str("source too large for /tmp (max ");
                                                serial_write_u64(MAX_WRITABLE_FILE_BYTES as u64);
                                                serial_write_str(" bytes)");
                                            }
                                            RamFsError::AlreadyExists => serial_write_str(
                                                "destination exists (left unchanged)",
                                            ),
                                            RamFsError::NotFound => serial_write_str(
                                                "no such source or destination parent",
                                            ),
                                            RamFsError::NotDirectory => serial_write_str(
                                                "source is a directory, or destination parent is not a directory",
                                            ),
                                            RamFsError::ReadOnly => serial_write_str(
                                                "protected (destination only under /tmp)",
                                            ),
                                            RamFsError::Full => serial_write_str("file table full"),
                                            _ => serial_write_str("invalid path"),
                                        }
                                        serial_write_str(" src=");
                                        serial_write_str(src);
                                        serial_write_str(" dst=");
                                        serial_write_str(dst);
                                        serial_write_str("\r\n");
                                    }
                                }
                            }
                            let _ = console.prompt();
                        });
                    }
                    Ok(ConsoleEvent::WriteRequested(request)) => {
                        // Perform + report with interrupts masked,
                        // per the global overlay contract. The
                        // overlay write-file (`>`) / append-file
                        // (`>>`) operations refuse whole
                        // (protected path, directory, missing
                        // parent, oversized, full) and never
                        // truncate or partially append on a
                        // refusal; the shell's FS_WRITE
                        // capability is checked first,
                        // fail-closed, like the sibling
                        // touch/rm/mkdir/rmdir/mv/cp arms.
                        preemptive::interrupt_free(|| {
                            use crate::ramfs::{RamFsError, with_global_writable};
                            use crate::syscall::ProcessCaps;
                            // SAFETY: shell-validated ASCII path.
                            let path = unsafe { core::str::from_utf8_unchecked(request.path()) };
                            if !crate::cap_policy::granted_caps(b"shell", ProcessCaps::SHELL)
                                .contains(ProcessCaps::FS_WRITE)
                            {
                                serial_write_str(
                                    "echo: refused: shell lacks filesystem-write capability path=",
                                );
                                serial_write_str(path);
                                serial_write_str("\r\n");
                            } else {
                                // `>>` also reports the resulting
                                // total size, so an append (vs a
                                // truncating write) is provable
                                // from the report alone.
                                let outcome = with_global_writable(|overlay| {
                                    if request.append() {
                                        overlay
                                            .append_file(request.path(), request.content())
                                            .map(|(bytes, size)| (bytes, Some(size)))
                                    } else {
                                        overlay
                                            .write_file(request.path(), request.content())
                                            .map(|bytes| (bytes, None))
                                    }
                                });
                                match outcome {
                                    Ok((bytes, size)) => {
                                        serial_write_str(if request.append() {
                                            "echo: appended "
                                        } else {
                                            "echo: wrote "
                                        });
                                        serial_write_str(path);
                                        serial_write_str(" bytes=");
                                        serial_write_u64(bytes as u64);
                                        if let Some(size) = size {
                                            serial_write_str(" size=");
                                            serial_write_u64(size as u64);
                                        }
                                        serial_write_str("\r\n");
                                    }
                                    Err(error) => {
                                        serial_write_str("echo: refused: ");
                                        serial_write_str(match error {
                                            RamFsError::AlreadyExists => "is a directory",
                                            RamFsError::NotFound => "parent directory not found",
                                            RamFsError::NotDirectory => "parent is not a directory",
                                            RamFsError::ReadOnly => "protected (only under /tmp)",
                                            RamFsError::TooLarge if request.append() => {
                                                "append would exceed /tmp file size cap"
                                            }
                                            RamFsError::TooLarge => "content too large for /tmp",
                                            RamFsError::Full => "file table full",
                                            _ => "invalid path",
                                        });
                                        serial_write_str(" path=");
                                        serial_write_str(path);
                                        serial_write_str("\r\n");
                                    }
                                }
                            }
                            let _ = console.prompt();
                        });
                    }
                    Ok(ConsoleEvent::ExitRequested) => {
                        preemptive::interrupt_free(|| {
                            serial_write_str(
                                "AWEOS: console exit requested; no process to exit to, reopening\r\n",
                            );
                            let _ = console.reset();
                        });
                    }
                    Err(_) => {
                        // Sink failure faulted the console; reset is the
                        // only way back. SerialSink writes cannot fail
                        // today, so this is a fail-closed guard, and the
                        // pause keeps a persistent fault from spinning.
                        preemptive::interrupt_free(|| {
                            let _ = console.reset();
                        });
                        preemptive::sleep_ticks(100);
                    }
                    Ok(_) => {}
                }
            }
            None => preemptive::sleep_ticks(5),
        }
    }
}

/// Validate a Ring 3 entry point/stack pair before `iretq`.
///
/// Both addresses must be canonical lower-half (user) addresses: entering
/// Ring 3 at a kernel-half RIP/RSP would fault immediately or, worse,
/// run user code against supervisor mappings if page tables were wrong.
/// RSP must be non-zero and 16-byte aligned (SysV entry convention).
/// This checks address shape only; the caller still owns the page-table
/// contract in [`enter_userspace`].
pub fn validate_user_entry(user_rip: u64, user_rsp: u64) -> Result<(), &'static str> {
    use crate::memory::address::is_canonical_x86_64_48;
    // Lower canonical half: bit 47 clear (and canonical per the helper).
    let is_user_address =
        |addr: u64| addr != 0 && addr & (1u64 << 47) == 0 && is_canonical_x86_64_48(addr);
    if !is_user_address(user_rip) {
        return Err("user RIP must be a non-zero canonical user address");
    }
    if !is_user_address(user_rsp) {
        return Err("user RSP must be a non-zero canonical user address");
    }
    if user_rsp & 0xF != 0 {
        return Err("user RSP must be 16-byte aligned");
    }
    Ok(())
}

/// Enter a user-mode bootstrap context via `iretq` to Ring 3.
///
/// Returns the validation error without changing privilege when
/// [`validate_user_entry`] refuses the pair; on success it never returns.
///
/// # Safety
/// The active page tables must map user_rip and the stack containing
/// user_rsp as user-accessible, while every kernel mapping remains
/// supervisor-only. The caller must also have installed a valid syscall
/// entry and kernel stack. The current boot path deliberately does not call
/// this helper until a per-process address-space builder exists.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn enter_userspace(user_rip: u64, user_rsp: u64) -> &'static str {
    use crate::arch::x86_64::gdt::{USER_CODE_SELECTOR, USER_DATA_SELECTOR};

    if let Err(error) = validate_user_entry(user_rip, user_rsp) {
        return error;
    }
    let user_cs = USER_CODE_SELECTOR as u64;
    let user_ss = USER_DATA_SELECTOR as u64;
    // IF=1, IOPL=0. Ring 3 must use syscalls/IPC for privileged operations.
    let rflags = 0x0202u64;

    unsafe {
        core::arch::asm!(
            "push {0}",
            "push {1}",
            "push {2}",
            "push {3}",
            "push {4}",
            "iretq",
            in(reg) user_ss,
            in(reg) user_rsp,
            in(reg) rflags,
            in(reg) user_cs,
            in(reg) user_rip,
            options(noreturn)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awe_boot_protocol::{Architecture, BootInfo, MemoryRegion};

    #[test]
    fn accepts_valid_x86_64_handoff_with_memory() {
        let regions = [MemoryRegion {
            base: 0x1000,
            length: 0x10000,
            kind: 1,
            reserved: 0,
        }];
        let info = BootInfo {
            magic: awe_boot_protocol::AWE_BOOT_MAGIC,
            version: awe_boot_protocol::AWE_BOOT_VERSION,
            size: core::mem::size_of::<BootInfo>() as u32,
            architecture: Architecture::X86_64,
            cpu_count: 1,
            memory_regions: regions.as_ptr(),
            memory_region_count: 1,
            framebuffer_address: 0,
            framebuffer_size: 0,
            framebuffer_width: 0,
            framebuffer_height: 0,
            framebuffer_pitch: 0,
            acpi_rsdp: 0,
            device_tree: 0,
            kernel_base: 0,
            kernel_size: 0,
        };
        assert_eq!(kernel_entry(&info), KernelBootStatus::Ready);
    }

    #[test]
    fn user_entry_validation_fails_closed() {
        assert!(validate_user_entry(0x0000_0000_0040_0000, 0x0000_7fff_ffff_f000).is_ok());
        // Null, kernel-half, and non-canonical RIP/RSP are refused.
        assert!(validate_user_entry(0, 0x0000_7fff_ffff_f000).is_err());
        assert!(validate_user_entry(0xffff_8000_0010_0000, 0x0000_7fff_ffff_f000).is_err());
        assert!(validate_user_entry(0x0000_8000_0000_0000, 0x0000_7fff_ffff_f000).is_err());
        assert!(validate_user_entry(0x40_0000, 0).is_err());
        assert!(validate_user_entry(0x40_0000, 0xffff_8000_0010_0000).is_err());
        // Misaligned user stack is refused.
        assert!(validate_user_entry(0x40_0000, 0x0000_7fff_ffff_f001).is_err());
    }

    #[test]
    fn rejects_invalid_handoff() {
        let mut info = BootInfo::empty(Architecture::X86_64);
        info.magic = 0;
        assert_eq!(kernel_entry(&info), KernelBootStatus::InvalidBootInfo);
    }

    #[test]
    fn rejects_missing_memory_map() {
        let info = BootInfo::empty(Architecture::X86_64);
        assert_eq!(kernel_entry(&info), KernelBootStatus::NoUsableMemory);
    }

    #[test]
    fn rejects_memory_map_beyond_the_direct_map_window() {
        let regions = [MemoryRegion {
            base: super::super::memory::GATE_DIRECT_MAP_LIMIT,
            length: 0x10000,
            kind: 1,
            reserved: 0,
        }];
        let info = BootInfo {
            magic: awe_boot_protocol::AWE_BOOT_MAGIC,
            version: awe_boot_protocol::AWE_BOOT_VERSION,
            size: core::mem::size_of::<BootInfo>() as u32,
            architecture: Architecture::X86_64,
            cpu_count: 1,
            memory_regions: regions.as_ptr(),
            memory_region_count: 1,
            framebuffer_address: 0,
            framebuffer_size: 0,
            framebuffer_width: 0,
            framebuffer_height: 0,
            framebuffer_pitch: 0,
            acpi_rsdp: 0,
            device_tree: 0,
            kernel_base: 0,
            kernel_size: 0,
        };
        assert_eq!(
            kernel_entry(&info),
            KernelBootStatus::DirectMapWindowExceeded
        );
    }

    #[test]
    fn rejects_overlapping_memory_map() {
        let regions = [
            MemoryRegion {
                base: 0x1000,
                length: 0x3000,
                kind: 1,
                reserved: 0,
            },
            MemoryRegion {
                base: 0x3000,
                length: 0x1000,
                kind: 2,
                reserved: 0,
            },
        ];
        let info = BootInfo {
            magic: awe_boot_protocol::AWE_BOOT_MAGIC,
            version: awe_boot_protocol::AWE_BOOT_VERSION,
            size: core::mem::size_of::<BootInfo>() as u32,
            architecture: Architecture::X86_64,
            cpu_count: 1,
            memory_regions: regions.as_ptr(),
            memory_region_count: 2,
            framebuffer_address: 0,
            framebuffer_size: 0,
            framebuffer_width: 0,
            framebuffer_height: 0,
            framebuffer_pitch: 0,
            acpi_rsdp: 0,
            device_tree: 0,
            kernel_base: 0,
            kernel_size: 0,
        };
        assert_eq!(kernel_entry(&info), KernelBootStatus::InvalidMemoryMap);
    }

    #[test]
    fn rejects_overflowing_memory_map_region() {
        let regions = [MemoryRegion {
            base: u64::MAX - 0xfff,
            length: 0x2000,
            kind: 1,
            reserved: 0,
        }];
        let info = BootInfo {
            magic: awe_boot_protocol::AWE_BOOT_MAGIC,
            version: awe_boot_protocol::AWE_BOOT_VERSION,
            size: core::mem::size_of::<BootInfo>() as u32,
            architecture: Architecture::X86_64,
            cpu_count: 1,
            memory_regions: regions.as_ptr(),
            memory_region_count: 1,
            framebuffer_address: 0,
            framebuffer_size: 0,
            framebuffer_width: 0,
            framebuffer_height: 0,
            framebuffer_pitch: 0,
            acpi_rsdp: 0,
            device_tree: 0,
            kernel_base: 0,
            kernel_size: 0,
        };
        assert_eq!(kernel_entry(&info), KernelBootStatus::InvalidMemoryMap);
    }

    #[test]
    fn rejects_misaligned_memory_map_pointer_before_reading_it() {
        let storage = [0u64; 4];
        let misaligned = unsafe { storage.as_ptr().cast::<u8>().add(1).cast::<MemoryRegion>() };
        let info = BootInfo {
            magic: awe_boot_protocol::AWE_BOOT_MAGIC,
            version: awe_boot_protocol::AWE_BOOT_VERSION,
            size: core::mem::size_of::<BootInfo>() as u32,
            architecture: Architecture::X86_64,
            cpu_count: 1,
            memory_regions: misaligned,
            memory_region_count: 1,
            framebuffer_address: 0,
            framebuffer_size: 0,
            framebuffer_width: 0,
            framebuffer_height: 0,
            framebuffer_pitch: 0,
            acpi_rsdp: 0,
            device_tree: 0,
            kernel_base: 0,
            kernel_size: 0,
        };
        assert_eq!(kernel_entry(&info), KernelBootStatus::InvalidMemoryMap);
    }
}
