#![no_std]

//! Boot-owned authoritative process/cell runtime.
//!
//! The authoritative `ProcessManager` and `CellManager` are no longer
//! exercised only by harnesses and selftests: at boot the kernel installs one
//! runtime instance that registers the supervisor process (id 1), binds a real
//! kernel-core Cell to it and drives the genuine dispatch chain
//! Created -> register/admit/begin_start -> Runnable queued ->
//! `next_dispatch` -> `confirm_dispatch` -> Running, so the manager's
//! current-process identity is established by the trusted scheduler path, not
//! by intent. The shell `ps`/`cells` snapshots read this runtime instead of
//! reporting an empty registry.
//!
//! Honest limits: the supervisor context carries a real kernel entry address
//! and a dedicated stack, but nothing context-switches into it yet (kernel
//! threads and the ring-3 cell still run on the preemptive scheduler); CR3 is
//! the bootstrap identity map (0) until per-process address spaces are wired;
//! the supervisor budget and cell quota are unlimited until a resource policy
//! exists; the teardown hook is not yet installed by this module.

use crate::cell::{
    CellDescriptor, CellId, CellKind, CellManager, CellQuota, CellRecoveryPolicy, CellSpec,
};
use crate::process::context::{CpuContext, ProcessContext};
use crate::process::{ProcessDescriptor, ProcessId, ProcessManager, ProcessState, ResourceBudget};
use crate::system_contract::{CapabilitySet, KernelCapability, REQUIRED_RUNTIME_CAPABILITIES};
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
    ProcessRegister,
    CellRegister,
    CellAdmit,
    CellStart,
    ProcessDispatch,
    CellConfirm,
}

impl BootRuntimeError {
    pub const fn name(self) -> &'static str {
        match self {
            BootRuntimeError::AlreadyInstalled => "AlreadyInstalled",
            BootRuntimeError::ProcessRegister => "ProcessRegister",
            BootRuntimeError::CellRegister => "CellRegister",
            BootRuntimeError::CellAdmit => "CellAdmit",
            BootRuntimeError::CellStart => "CellStart",
            BootRuntimeError::ProcessDispatch => "ProcessDispatch",
            BootRuntimeError::CellConfirm => "CellConfirm",
        }
    }
}

pub struct BootRuntime {
    processes: ProcessManager<BOOT_RUNTIME_PROCESSES>,
    cells: CellManager<BOOT_RUNTIME_CELLS>,
    boot_process: ProcessId,
    boot_cell: CellId,
}

static BOOT_RUNTIME_LOCK: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static mut BOOT_RUNTIME: Option<BootRuntime> = None;
static mut PROCESS_SNAPSHOT: [Option<ProcessDescriptor>; SNAPSHOT_CAPACITY] =
    [None; SNAPSHOT_CAPACITY];
static mut CELL_SNAPSHOT: [Option<CellDescriptor>; SNAPSHOT_CAPACITY] = [None; SNAPSHOT_CAPACITY];

fn lock<R>(f: impl FnOnce() -> R) -> R {
    while BOOT_RUNTIME_LOCK
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    let result = f();
    BOOT_RUNTIME_LOCK.store(false, Ordering::Release);
    result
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

fn build_boot_runtime() -> Result<BootRuntime, BootRuntimeError> {
    let mut processes = ProcessManager::new();
    let mut cells = CellManager::new();
    let pid = ProcessId(BOOT_SUPERVISOR_PROCESS_ID);
    let context = ProcessContext::new(pid, supervisor_context());
    processes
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
    let cell_id = cells
        .register(spec, &processes)
        .map_err(|_| BootRuntimeError::CellRegister)?;
    cells.admit(cell_id).map_err(|_| BootRuntimeError::CellAdmit)?;
    cells
        .begin_start(cell_id, &mut processes)
        .map_err(|_| BootRuntimeError::CellStart)?;
    let target = processes
        .next_dispatch()
        .map_err(|_| BootRuntimeError::ProcessDispatch)?;
    processes
        .confirm_dispatch(target)
        .map_err(|_| BootRuntimeError::ProcessDispatch)?;
    cells
        .confirm_running(cell_id, &processes)
        .map_err(|_| BootRuntimeError::CellConfirm)?;
    Ok(BootRuntime {
        processes,
        cells,
        boot_process: pid,
        boot_cell: cell_id,
    })
}

/// Build and install the boot runtime. Single-shot: the first successful
/// install wins and a later call fails with
/// `BootRuntimeError::AlreadyInstalled` without touching the installed
/// runtime. Callers that can run concurrently with this install (scheduler
/// threads) must hold the kernel's interrupt-free guard around the call.
pub fn install_boot_runtime() -> Result<(), BootRuntimeError> {
    let runtime = build_boot_runtime()?;
    lock(|| {
        if INSTALLED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(BootRuntimeError::AlreadyInstalled);
        }
        // SAFETY: the slot is written exactly once, under the runtime lock,
        // and every reader path observes `INSTALLED` and then takes the same
        // lock before touching the slot.
        unsafe { *core::ptr::addr_of_mut!(BOOT_RUNTIME) = Some(runtime) };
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
        let runtime = unsafe { &mut *core::ptr::addr_of_mut!(BOOT_RUNTIME) }.as_mut()?;
        Some(f(runtime))
    })
}

/// The kernel-tracked current process identity of the boot runtime. The
/// identity comes from the confirmed dispatch path, never from caller input.
pub fn boot_current_process_id() -> Option<ProcessId> {
    with_runtime(|runtime| runtime.processes.current_process_id())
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
/// `ps`/`cells` commands. The returned slices borrow fixed static buffers
/// that are only written under the runtime lock; the runtime is only mutated
/// at boot, before consumer threads start.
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

    #[cfg(test)]
    fn reset_for_tests() {
        INSTALLED.store(false, Ordering::Release);
        // SAFETY: test-only reset, always called while holding the runtime
        // lock, so no reader can observe the cleared slot.
        unsafe { *core::ptr::addr_of_mut!(BOOT_RUNTIME) = None };
        unsafe { *core::ptr::addr_of_mut!(PROCESS_SNAPSHOT) = [None; SNAPSHOT_CAPACITY] };
        unsafe { *core::ptr::addr_of_mut!(CELL_SNAPSHOT) = [None; SNAPSHOT_CAPACITY] };
    }

    #[test]
    fn before_install_everything_reports_absent() {
        lock(|| {
            reset_for_tests();
            assert!(!boot_runtime_installed());
            assert!(boot_current_process_id().is_none());
            assert_eq!(boot_scheduler_ticks(), 0);
            assert!(boot_cell_descriptor().is_none());
            assert!(with_runtime_snapshot(|_, _, _, _, _| ()).is_none());
        });
    }

    #[test]
    fn install_is_single_shot() {
        lock(|| {
            reset_for_tests();
            assert_eq!(install_boot_runtime(), Ok(()));
            assert_eq!(
                install_boot_runtime(),
                Err(BootRuntimeError::AlreadyInstalled)
            );
            assert!(boot_runtime_installed());
        });
    }

    #[test]
    fn supervisor_process_is_running_and_current() {
        lock(|| {
            reset_for_tests();
            assert_eq!(install_boot_runtime(), Ok(()));
            let (total, state, id) =
                with_runtime_snapshot(|processes, process_total, _, _, _| {
                    let only = processes.iter().flatten().next().expect("supervisor");
                    (process_total, only.state, only.id)
                })
                .expect("installed");
            assert_eq!(total, 1);
            assert_eq!(state, ProcessState::Running);
            assert_eq!(id, ProcessId(BOOT_SUPERVISOR_PROCESS_ID));
            assert_eq!(
                boot_current_process_id(),
                Some(ProcessId(BOOT_SUPERVISOR_PROCESS_ID))
            );
        });
    }

    #[test]
    fn kernel_core_cell_is_running_and_healthy() {
        lock(|| {
            reset_for_tests();
            assert_eq!(install_boot_runtime(), Ok(()));
            let cell = boot_cell_descriptor().expect("kernel-core cell");
            assert_eq!(cell.kind, CellKind::KernelCore);
            assert_eq!(cell.state, CellState::Running);
            assert_eq!(cell.health, CellHealth::Healthy);
            assert_eq!(cell.process, ProcessId(BOOT_SUPERVISOR_PROCESS_ID));
        });
    }

    #[test]
    fn cpu_accounting_requires_the_confirmed_current_identity() {
        lock(|| {
            reset_for_tests();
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
            assert!(own.is_ok());
            assert!(foreign.is_err());
        });
    }

    #[test]
    fn a_second_cell_for_the_supervisor_process_is_refused() {
        lock(|| {
            reset_for_tests();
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
        });
    }

    #[test]
    fn snapshot_totals_are_complete_within_capacity() {
        lock(|| {
            reset_for_tests();
            assert_eq!(install_boot_runtime(), Ok(()));
            let (process_total, cell_total) =
                with_runtime_snapshot(|_, process_total, _, cell_total, _| (process_total, cell_total))
                    .expect("installed");
            assert_eq!(process_total, 1);
            assert_eq!(cell_total, 1);
            assert!(process_total <= SNAPSHOT_CAPACITY);
            assert!(cell_total <= SNAPSHOT_CAPACITY);
        });
    }

    #[test]
    fn capability_constants_cover_the_supervisor_contract() {
        assert!(REQUIRED_RUNTIME_CAPABILITIES.contains(KernelCapability::Processes));
        assert!(REQUIRED_RUNTIME_CAPABILITIES.contains(KernelCapability::Ipc));
        assert_eq!(CapabilitySet::EMPTY.contains(KernelCapability::Processes), false);
    }
}
