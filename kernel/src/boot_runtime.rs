#![no_std]

//! Boot-owned authoritative process/cell runtime.
//!
//! The boot path installs one authoritative `ProcessManager`/`CellManager`
//! registry and exposes its bounded descriptors to the serial shell. The
//! supervisor process is admitted to the runnable queue and its kernel-core
//! Cell reaches Starting. Neither is reported as Running until the
//! architecture backend has actually switched to the process context and
//! acknowledged that switch through `confirm_dispatch`/`confirm_running`.
//!
//! Honest limits: the supervisor context is prepared but not dispatched;
//! kernel threads and the ring-3 smoke cell still use the separate preemptive
//! thread path; CR3 remains the bootstrap identity map (0) until per-process
//! address spaces are integrated with the process scheduler; budgets and
//! quotas remain unlimited; the process teardown hook is not installed by
//! this boot registry.

use crate::cell::{
    CellDescriptor, CellId, CellKind, CellManager, CellQuota, CellRecoveryPolicy, CellSpec,
};
use crate::process::context::{CpuContext, ProcessContext};
use crate::process::{ProcessDescriptor, ProcessId, ProcessManager, ProcessState, ResourceBudget};
use crate::system_contract::REQUIRED_RUNTIME_CAPABILITIES;
use core::sync::atomic::{AtomicBool, Ordering};

/// Supervisor and future service processes live in this bounded table.
pub const BOOT_RUNTIME_PROCESSES: usize = 8;
/// Bounded boot-time cell table.
pub const BOOT_RUNTIME_CELLS: usize = 8;
/// The kernel-owned supervisor process. Id 1 is the first allocated identity.
pub const BOOT_SUPERVISOR_PROCESS_ID: u64 = 1;
/// Upper bound for one `ps`/`cells` snapshot copy.
pub const SNAPSHOT_CAPACITY: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootRuntimeError {
    AlreadyInstalled,
    InstallAttempted,
    ProcessRegister,
    CellRegister,
    CellAdmit,
    CellStart,
}

impl BootRuntimeError {
    pub const fn name(self) -> &'static str {
        match self {
            BootRuntimeError::AlreadyInstalled => "AlreadyInstalled",
            BootRuntimeError::InstallAttempted => "InstallAttempted",
            BootRuntimeError::ProcessRegister => "ProcessRegister",
            BootRuntimeError::CellRegister => "CellRegister",
            BootRuntimeError::CellAdmit => "CellAdmit",
            BootRuntimeError::CellStart => "CellStart",
        }
    }
}

pub struct BootRuntime {
    processes: ProcessManager<BOOT_RUNTIME_PROCESSES>,
    cells: CellManager<BOOT_RUNTIME_CELLS>,
    boot_cell: CellId,
}

impl BootRuntime {
    const fn new() -> Self {
        Self {
            processes: ProcessManager::new(),
            cells: CellManager::new(),
            boot_cell: CellId(0),
        }
    }
}

static BOOT_RUNTIME_LOCK: AtomicBool = AtomicBool::new(false);
static INSTALL_ATTEMPTED: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static mut BOOT_RUNTIME: BootRuntime = BootRuntime::new();
static mut PROCESS_SNAPSHOT: [Option<ProcessDescriptor>; SNAPSHOT_CAPACITY] =
    [None; SNAPSHOT_CAPACITY];
static mut CELL_SNAPSHOT: [Option<CellDescriptor>; SNAPSHOT_CAPACITY] = [None; SNAPSHOT_CAPACITY];

struct RuntimeLockGuard;

impl Drop for RuntimeLockGuard {
    fn drop(&mut self) {
        BOOT_RUNTIME_LOCK.store(false, Ordering::Release);
    }
}

fn lock_inner<R>(f: impl FnOnce() -> R) -> R {
    while BOOT_RUNTIME_LOCK
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    let _guard = RuntimeLockGuard;
    f()
}

// On x86_64 the runtime is read by preemptible kernel threads. Mask local
// interrupts while holding the spinlock so a timer preemption cannot leave
// one thread holding it while another thread spins forever on the same CPU.
#[cfg(target_arch = "x86_64")]
fn lock<R>(f: impl FnOnce() -> R) -> R {
    crate::scheduler::preemptive::interrupt_free(|| lock_inner(f))
}

#[cfg(not(target_arch = "x86_64"))]
fn lock<R>(f: impl FnOnce() -> R) -> R {
    lock_inner(f)
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut SUPERVISOR_STACK: [u8; 4096] = [0; 4096];

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
extern "C" fn supervisor_entry() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

/// The supervisor context points at real kernel code (the supervisor idle
/// entry) and a dedicated stack on the target; host tests use an equivalent
/// canonical kernel-half context. CR3 stays 0 until per-process address
/// spaces are wired (see module limits).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
fn supervisor_context() -> CpuContext {
    let stack_top = (core::ptr::addr_of!(SUPERVISOR_STACK) as u64 + 4096) & !0xF;
    CpuContext::kernel_entry(supervisor_entry as *const () as u64, stack_top, 0)
}

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
fn supervisor_context() -> CpuContext {
    CpuContext::kernel_entry(0xffff_8000_0000_1000, 0xffff_8000_0000_9000, 0)
}

/// Initialize the statically allocated boot registry in place. The bounded
/// managers are never materialized as a large temporary on the boot stack.
/// The install attempt is single-shot: on any partial failure the runtime
/// remains unpublished and cannot be retried against partially initialized
/// state.
pub fn install_boot_runtime() -> Result<(), BootRuntimeError> {
    lock(|| {
        if INSTALLED.load(Ordering::Acquire) {
            return Err(BootRuntimeError::AlreadyInstalled);
        }
        if INSTALL_ATTEMPTED.swap(true, Ordering::AcqRel) {
            return Err(BootRuntimeError::InstallAttempted);
        }

        // SAFETY: the static slot is initialized at compile time and this
        // function is the only writer. It remains unpublished until every
        // process and cell lifecycle step succeeds.
        let runtime = unsafe { &mut *core::ptr::addr_of_mut!(BOOT_RUNTIME) };
        let pid = ProcessId(BOOT_SUPERVISOR_PROCESS_ID);
        let context = ProcessContext::new(pid, supervisor_context());
        runtime
            .processes
            .register(
                ProcessDescriptor {
                    id: pid,
                    state: ProcessState::Created,
                    budget: ResourceBudget::unlimited(),
                },
                context,
            )
            .map_err(|_| BootRuntimeError::ProcessRegister)?;

        let spec = CellSpec::new(
            CellKind::KernelCore,
            pid,
            REQUIRED_RUNTIME_CAPABILITIES,
            REQUIRED_RUNTIME_CAPABILITIES,
            CellQuota::unlimited(),
            CellRecoveryPolicy::new(0),
        );
        let cell_id = runtime
            .cells
            .register(spec, &runtime.processes)
            .map_err(|_| BootRuntimeError::CellRegister)?;
        runtime
            .cells
            .admit(cell_id)
            .map_err(|_| BootRuntimeError::CellAdmit)?;
        runtime
            .cells
            .begin_start(cell_id, &mut runtime.processes)
            .map_err(|_| BootRuntimeError::CellStart)?;
        runtime.boot_cell = cell_id;
        INSTALLED.store(true, Ordering::Release);
        Ok(())
    })
}

pub fn boot_runtime_installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

fn with_runtime<R>(f: impl FnOnce(&mut BootRuntime) -> R) -> Option<R> {
    if !INSTALLED.load(Ordering::Acquire) {
        return None;
    }
    lock(|| {
        if !INSTALLED.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: initialized once under this lock by
        // `install_boot_runtime` and never reassigned afterwards.
        let runtime = unsafe { &mut *core::ptr::addr_of_mut!(BOOT_RUNTIME) };
        Some(f(runtime))
    })
}

/// The kernel-tracked current process identity of the boot runtime. The
/// identity comes from the confirmed dispatch path, never from caller input.
pub fn boot_current_process_id() -> Option<ProcessId> {
    with_runtime(|runtime| runtime.processes.current_process_id()).flatten()
}

/// Scheduler ticks accumulated inside the boot runtime's own scheduler.
pub fn boot_scheduler_ticks() -> u64 {
    with_runtime(|runtime| runtime.processes.scheduler_ticks()).unwrap_or(0)
}

/// The boot supervisor cell descriptor, when the runtime is installed.
pub fn boot_cell_descriptor() -> Option<CellDescriptor> {
    with_runtime(|runtime| runtime.cells.cell(runtime.boot_cell)).flatten()
}

/// Snapshot the boot runtime for read-only consumers such as the shell
/// `ps`/`cells` commands. The callback runs while the runtime lock is held;
/// descriptor slices must not be retained after it returns.
pub fn with_runtime_snapshot<R>(
    f: impl FnOnce(&[Option<ProcessDescriptor>], usize, &[Option<CellDescriptor>], usize, u64) -> R,
) -> Option<R> {
    with_runtime(|runtime| {
        // SAFETY: fixed static snapshot buffers, accessed only under the
        // runtime lock.
        let processes = unsafe { &mut *core::ptr::addr_of_mut!(PROCESS_SNAPSHOT) };
        let cells = unsafe { &mut *core::ptr::addr_of_mut!(CELL_SNAPSHOT) };
        let process_total = runtime.processes.descriptors_snapshot(processes);
        let cell_total = runtime.cells.descriptors_snapshot(cells);
        f(
            processes,
            process_total,
            cells,
            cell_total,
            runtime.processes.scheduler_ticks(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::{CellError, CellHealth, CellState};
    use crate::system_contract::{CapabilitySet, KernelCapability};

    static TEST_LOCK: AtomicBool = AtomicBool::new(false);

    struct TestGuard;

    impl Drop for TestGuard {
        fn drop(&mut self) {
            TEST_LOCK.store(false, Ordering::Release);
        }
    }

    fn fresh_runtime() -> TestGuard {
        while TEST_LOCK
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        lock(reset_for_tests);
        TestGuard
    }

    fn reset_for_tests() {
        INSTALLED.store(false, Ordering::Release);
        // SAFETY: test-only reset, called under the runtime lock, so no
        // reader can observe the cleared slot or snapshot buffers.
        unsafe {
            core::ptr::write(
                core::ptr::addr_of_mut!(BOOT_RUNTIME),
                BootRuntime::new(),
            );
        }
        INSTALL_ATTEMPTED.store(false, Ordering::Release);
        unsafe { *core::ptr::addr_of_mut!(PROCESS_SNAPSHOT) = [None; SNAPSHOT_CAPACITY] };
        unsafe { *core::ptr::addr_of_mut!(CELL_SNAPSHOT) = [None; SNAPSHOT_CAPACITY] };
    }

    #[test]
    fn before_install_everything_reports_absent() {
        let _guard = fresh_runtime();
        assert!(!boot_runtime_installed());
        assert!(boot_current_process_id().is_none());
        assert_eq!(boot_scheduler_ticks(), 0);
        assert!(boot_cell_descriptor().is_none());
        assert!(with_runtime_snapshot(|_, _, _, _, _| ()).is_none());
    }

    #[test]
    fn install_is_single_shot() {
        let _guard = fresh_runtime();
        assert_eq!(install_boot_runtime(), Ok(()));
        assert_eq!(
            install_boot_runtime(),
            Err(BootRuntimeError::AlreadyInstalled)
        );
        assert!(boot_runtime_installed());
    }

    #[test]
    fn supervisor_is_runnable_but_not_current_before_a_real_switch() {
        let _guard = fresh_runtime();
        assert_eq!(install_boot_runtime(), Ok(()));
        let (total, state, id) = with_runtime_snapshot(|processes, process_total, _, _, _| {
            let only = processes.iter().flatten().next().expect("supervisor");
            (process_total, only.state, only.id)
        })
        .expect("installed");
        assert_eq!(total, 1);
        assert_eq!(state, ProcessState::Runnable);
        assert_eq!(id, ProcessId(BOOT_SUPERVISOR_PROCESS_ID));
        assert_eq!(boot_current_process_id(), None);
    }

    #[test]
    fn kernel_core_cell_waits_for_real_dispatch_confirmation() {
        let _guard = fresh_runtime();
        assert_eq!(install_boot_runtime(), Ok(()));
        let cell = boot_cell_descriptor().expect("kernel-core cell");
        assert_eq!(cell.kind(), CellKind::KernelCore);
        assert_eq!(cell.state(), CellState::Starting);
        assert_eq!(cell.health(), CellHealth::Unknown);
        assert_eq!(cell.process(), ProcessId(BOOT_SUPERVISOR_PROCESS_ID));
    }

    #[test]
    fn cpu_accounting_refuses_unconfirmed_process_identity() {
        let _guard = fresh_runtime();
        assert_eq!(install_boot_runtime(), Ok(()));
        let (own, foreign) = with_runtime(|runtime| {
            (
                runtime
                    .processes
                    .consume_cpu(ProcessId(BOOT_SUPERVISOR_PROCESS_ID), 1),
                runtime.processes.consume_cpu(ProcessId(2), 1),
            )
        })
        .expect("installed");
        assert!(own.is_err());
        assert!(foreign.is_err());
    }

    #[test]
    fn a_second_cell_for_the_supervisor_process_is_refused() {
        let _guard = fresh_runtime();
        assert_eq!(install_boot_runtime(), Ok(()));
        let refused = with_runtime(|runtime| {
            let spec = CellSpec::new(
                CellKind::Service,
                ProcessId(BOOT_SUPERVISOR_PROCESS_ID),
                REQUIRED_RUNTIME_CAPABILITIES,
                REQUIRED_RUNTIME_CAPABILITIES,
                CellQuota::unlimited(),
                CellRecoveryPolicy::new(0),
            );
            runtime.cells.register(spec, &runtime.processes)
        })
        .expect("installed");
        assert_eq!(refused, Err(CellError::DuplicateProcess));
    }

    #[test]
    fn snapshot_totals_are_complete_within_capacity() {
        let _guard = fresh_runtime();
        assert_eq!(install_boot_runtime(), Ok(()));
        let (process_total, cell_total) =
            with_runtime_snapshot(|_, process_total, _, cell_total, _| (process_total, cell_total))
                .expect("installed");
        assert_eq!(process_total, 1);
        assert_eq!(cell_total, 1);
        assert!(process_total <= SNAPSHOT_CAPACITY);
        assert!(cell_total <= SNAPSHOT_CAPACITY);
    }

    #[test]
    fn capability_constants_cover_the_supervisor_contract() {
        assert!(REQUIRED_RUNTIME_CAPABILITIES.contains(KernelCapability::Processes));
        assert!(REQUIRED_RUNTIME_CAPABILITIES.contains(KernelCapability::Ipc));
        assert!(!CapabilitySet::EMPTY.contains(KernelCapability::Processes));
    }
}
