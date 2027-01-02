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
//! On x86_64 the boot path now completes that switch for real, repeatedly:
//! `dispatch_supervisor()` runs a bounded dispatch loop. Each round takes the
//! pending `next_dispatch` target, performs the architecture switch with a
//! completion callback, and only the callback running on the supervisor's own
//! stack publishes process 1 as Running and the kernel-core Cell as
//! Running/Healthy. The supervisor executes one bounded quantum, charging CPU
//! through its confirmed kernel identity, and hands control back to the boot
//! continuation. The loop then persists the backend-saved outgoing frame into
//! the authoritative `ProcessContext` (so the next round resumes the
//! process's actual execution state, not its original entry context),
//! re-enqueues it Runnable, and dispatches the next round. A backend switch
//! that never confirms on the target stack cancels the exact pending token
//! and restores the runnable queue state before the loop fails.
//!
//! Honest limits: kernel threads and the ring-3 smoke cell still use the
//! separate preemptive thread path; CR3 remains the bootstrap identity map (0)
//! until per-process address spaces are integrated with the process scheduler;
//! budgets and quotas remain unlimited; the process teardown hook is not
//! installed by this boot registry.

use crate::cell::{
    CellDescriptor, CellId, CellKind, CellManager, CellQuota, CellRecoveryPolicy, CellSpec,
};
use crate::process::context::{CpuContext, ProcessContext};
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
use crate::process::context_switch::SwitchFrame;
use crate::process::dispatch::DispatchTarget;
use crate::process::{ProcessDescriptor, ProcessId, ProcessManager, ProcessState, ResourceBudget};
use crate::system_contract::REQUIRED_RUNTIME_CAPABILITIES;
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
use core::sync::atomic::AtomicU64;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Supervisor and future service processes live in this bounded table.
pub const BOOT_RUNTIME_PROCESSES: usize = 8;
/// Bounded boot-time cell table.
pub const BOOT_RUNTIME_CELLS: usize = 8;
/// The kernel-owned supervisor process. Id 1 is the first allocated identity.
pub const BOOT_SUPERVISOR_PROCESS_ID: u64 = 1;
/// Upper bound for one `ps`/`cells` snapshot copy.
pub const SNAPSHOT_CAPACITY: usize = 16;
/// Bounded number of supervisor dispatch rounds executed by one boot-path
/// dispatch loop. The bound keeps the boot path deterministic and prevents a
/// scheduling bug from spinning the boot CPU forever.
pub const SUPERVISOR_DISPATCH_LOOP_ROUNDS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootRuntimeError {
    AlreadyInstalled,
    InstallAttempted,
    ProcessRegister,
    CellRegister,
    CellAdmit,
    CellStart,
    NotInstalled,
    DispatchPrepare,
    DispatchConfirm,
    CellConfirm,
    AlreadyDispatched,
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
            BootRuntimeError::NotInstalled => "NotInstalled",
            BootRuntimeError::DispatchPrepare => "DispatchPrepare",
            BootRuntimeError::DispatchConfirm => "DispatchConfirm",
            BootRuntimeError::CellConfirm => "CellConfirm",
            BootRuntimeError::AlreadyDispatched => "AlreadyDispatched",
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
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::process::x86_64_backend::awe_x86_64_switch;
    // One bounded quantum per dispatch: prove kernel-derived accounting
    // against the confirmed current identity, then hand control back to the
    // boot continuation instead of spinning away the CPU forever. Re-entry
    // after the switch-back resumes at the end of this loop body, so every
    // dispatched round charges exactly one CPU tick and yields again.
    loop {
        let quantum = SUPERVISOR_QUANTUM_COUNT.fetch_add(1, Ordering::AcqRel) + 1;
        let charged = matches!(
            with_runtime(|runtime| {
                runtime
                    .processes
                    .consume_cpu(ProcessId(BOOT_SUPERVISOR_PROCESS_ID), 1)
            }),
            Some(Ok(()))
        );
        if quantum == 1 {
            serial_write_str("AWEOS: supervisor process 1 executed its first quantum\r\n");
        } else {
            serial_write_str("AWEOS: supervisor process 1 executed quantum ");
            serial_write_u64(quantum);
            serial_write_str("\r\n");
        }
        serial_write_str("AWEOS: supervisor cpu accounting charged=");
        serial_write_u64(charged as u64);
        serial_write_str("\r\n");
        // SAFETY: BOOT_DISPATCH_RESUME was populated by this round's dispatch
        // switch and is validated before reuse. The outgoing supervisor
        // context is saved into SUPERVISOR_DISPATCH_FRAME by this switch; the
        // boot dispatch loop persists it into the authoritative ProcessContext
        // before the next dispatch round, so re-entry resumes the process's
        // actual execution state at the end of this loop body.
        unsafe {
            let resume = *core::ptr::addr_of!(BOOT_DISPATCH_RESUME);
            if !resume.is_well_formed() {
                crate::arch::x86_64::boot::halt()
            }
            awe_x86_64_switch(
                core::ptr::addr_of_mut!(SUPERVISOR_DISPATCH_FRAME),
                core::ptr::addr_of!(BOOT_DISPATCH_RESUME),
            );
        }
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

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut BOOT_DISPATCH_RESUME: SwitchFrame = SwitchFrame::empty();
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut SUPERVISOR_DISPATCH_FRAME: SwitchFrame = SwitchFrame::empty();
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static mut PENDING_SUPERVISOR_TARGET: Option<DispatchTarget> = None;
static DISPATCH_EXECUTED: AtomicBool = AtomicBool::new(false);
static DISPATCH_CONFIRMED: AtomicBool = AtomicBool::new(false);
static DISPATCH_CONFIRMED_ROUNDS: AtomicUsize = AtomicUsize::new(0);
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
static SUPERVISOR_QUANTUM_COUNT: AtomicU64 = AtomicU64::new(0);

fn pending_supervisor_target(
    slot: &Option<DispatchTarget>,
) -> Result<DispatchTarget, BootRuntimeError> {
    slot.as_ref()
        .copied()
        .ok_or(BootRuntimeError::DispatchConfirm)
}

/// Publish process 1 as Running and the kernel-core Cell as Running/Healthy.
/// Only the real switch-completion path (or a test reproducing it exactly)
/// may call this; the pending dispatch token must match the prepared target.
fn confirm_supervisor_running(target: DispatchTarget) -> Result<(), BootRuntimeError> {
    match with_runtime(|runtime| {
        runtime
            .processes
            .confirm_dispatch(target)
            .map_err(|_| BootRuntimeError::DispatchConfirm)?;
        runtime
            .cells
            .confirm_running(runtime.boot_cell, &runtime.processes)
            .map_err(|_| BootRuntimeError::CellConfirm)?;
        Ok(())
    }) {
        Some(result) => result,
        None => Err(BootRuntimeError::NotInstalled),
    }
}

/// Switch-completion callback: runs on the supervisor's own stack after the
/// backend loaded the target frame and before the supervisor RIP executes.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
unsafe extern "C" fn supervisor_dispatch_confirmed(context: u64, _argument: u64) {
    use crate::arch::x86_64::serial_write_str;
    // SAFETY: context is the address of PENDING_SUPERVISOR_TARGET, whose
    // actual type is Option<DispatchTarget>. The boot path initializes it
    // before switching and this callback reads it on the target stack.
    let slot = unsafe { &*(context as *const Option<DispatchTarget>) };
    let target = match pending_supervisor_target(slot) {
        Ok(target) => target,
        Err(err) => {
            serial_write_str("AWEOS: FATAL: supervisor dispatch token missing: ");
            serial_write_str(err.name());
            serial_write_str("\r\n");
            unsafe { crate::arch::x86_64::boot::halt() }
        }
    };
    match confirm_supervisor_running(target) {
        Ok(()) => {
            DISPATCH_CONFIRMED.store(true, Ordering::Release);
            DISPATCH_CONFIRMED_ROUNDS.fetch_add(1, Ordering::AcqRel);
            serial_write_str(
                "AWEOS: supervisor process 1 confirmed Running, kernel-core cell Running/Healthy\r\n",
            );
        }
        Err(err) => {
            serial_write_str("AWEOS: FATAL: supervisor dispatch confirm failed: ");
            serial_write_str(err.name());
            serial_write_str("\r\n");
            unsafe { crate::arch::x86_64::boot::halt() }
        }
    }
}

/// Dispatch the supervisor for real on x86_64, as a bounded, repeatable
/// scheduling loop: each round switches to its prepared context, confirms
/// Running from the switch-completion callback on the supervisor's own
/// stack, executes one bounded quantum, persists the backend-saved outgoing
/// frame into the authoritative ProcessContext, and returns control to this
/// loop with the supervisor re-enqueued Runnable for the next round. A
/// backend switch that never confirms on the target stack cancels the exact
/// pending token, restoring the runnable queue state, and fails the loop.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn dispatch_supervisor() -> Result<(), BootRuntimeError> {
    use crate::arch::x86_64::{serial_write_str, serial_write_u64};
    use crate::process::x86_64_backend::awe_x86_64_switch;

    if DISPATCH_EXECUTED.swap(true, Ordering::AcqRel) {
        return Err(BootRuntimeError::AlreadyDispatched);
    }
    for round in 0..SUPERVISOR_DISPATCH_LOOP_ROUNDS {
        let target = match with_runtime(|runtime| {
            runtime
                .processes
                .next_dispatch()
                .map_err(|_| BootRuntimeError::DispatchPrepare)
        }) {
            Some(Ok(target)) => target,
            Some(Err(err)) => return Err(err),
            None => return Err(BootRuntimeError::NotInstalled),
        };
        // SAFETY: the completion callback reads this slot only after this
        // round's switch installs it on the target stack and before the boot
        // continuation resumes; this loop is its only writer.
        unsafe { *core::ptr::addr_of_mut!(PENDING_SUPERVISOR_TARGET) = Some(target) };
        let prepared = unsafe {
            target.frame.with_completion(
                supervisor_dispatch_confirmed,
                core::ptr::addr_of!(PENDING_SUPERVISOR_TARGET) as usize as u64,
                0,
            )
        };
        let frame = match prepared {
            Ok(frame) => frame,
            Err(_) => {
                // The backend declined the prepared target before any switch:
                // cancel the exact pending token so the runnable process is
                // re-enqueued and queue state is preserved.
                let cancelled = with_runtime(|runtime| {
                    runtime.processes.cancel_dispatch(target).is_ok()
                });
                if cancelled != Some(true) {
                    return Err(BootRuntimeError::DispatchConfirm);
                }
                return Err(BootRuntimeError::DispatchPrepare);
            }
        };
        if round == 0 {
            serial_write_str("AWEOS: supervisor dispatch target prepared\r\n");
        } else {
            serial_write_str("AWEOS: supervisor dispatch target prepared: round ");
            serial_write_u64(round as u64 + 1);
            serial_write_str("\r\n");
        }
        let confirmed_before = DISPATCH_CONFIRMED_ROUNDS.load(Ordering::Acquire);
        // SAFETY: BOOT_DISPATCH_RESUME is a static frame the backend
        // overwrites at switch time with the live boot continuation. The
        // target frame was validated by with_completion. On return, the
        // supervisor has switched back for this round (or never left).
        unsafe {
            awe_x86_64_switch(
                core::ptr::addr_of_mut!(BOOT_DISPATCH_RESUME),
                &frame as *const SwitchFrame,
            )
        };
        if DISPATCH_CONFIRMED_ROUNDS.load(Ordering::Acquire) == confirmed_before {
            // The backend switch failed before the target stack could
            // confirm it: cancel the exact pending token. The process is
            // still Runnable (confirm never committed), so cancel_dispatch
            // re-enqueues it and preserves queue state.
            let cancelled = with_runtime(|runtime| {
                runtime.processes.cancel_dispatch(target).is_ok()
            });
            if cancelled != Some(true) {
                return Err(BootRuntimeError::DispatchConfirm);
            }
            serial_write_str(
                "AWEOS: WARN: supervisor switch unconfirmed: pending token cancelled\r\n",
            );
            return Err(BootRuntimeError::DispatchConfirm);
        }
        // Persist the outgoing supervisor frame the backend saved into the
        // authoritative ProcessContext, so the next dispatch round resumes
        // the process's actual execution state instead of its original
        // entry context.
        let persisted = with_runtime(|runtime| {
            runtime
                .processes
                .persist_outgoing_frame(
                    ProcessId(BOOT_SUPERVISOR_PROCESS_ID),
                    &*core::ptr::addr_of!(SUPERVISOR_DISPATCH_FRAME),
                )
                .map_err(|_| BootRuntimeError::DispatchPrepare)
        });
        match persisted {
            Some(Ok(())) => {}
            Some(Err(err)) => return Err(err),
            None => return Err(BootRuntimeError::NotInstalled),
        }
        // Re-enqueue the supervisor for the next round. Its confirmed current
        // identity is retired by this Running -> Runnable transition.
        let yielded = with_runtime(|runtime| {
            runtime
                .processes
                .yield_process(ProcessId(BOOT_SUPERVISOR_PROCESS_ID))
                .map_err(|_| BootRuntimeError::DispatchPrepare)
        });
        match yielded {
            Some(Ok(())) => {}
            Some(Err(err)) => return Err(err),
            None => return Err(BootRuntimeError::NotInstalled),
        }
        serial_write_str("AWEOS: supervisor yielded: state Runnable, boot continuation resumed\r\n");
    }
    Ok(())
}

/// Supervisor dispatch rounds confirmed by the architecture completion path
/// during the boot dispatch loop. Zero means the loop never confirmed a
/// switch; a value below `SUPERVISOR_DISPATCH_LOOP_ROUNDS` means the loop
/// failed partway.
pub fn supervisor_dispatch_confirmed_rounds() -> usize {
    DISPATCH_CONFIRMED_ROUNDS.load(Ordering::Acquire)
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
        // reader can observe reset manager state or snapshot buffers.
        unsafe {
            core::ptr::write(core::ptr::addr_of_mut!(BOOT_RUNTIME), BootRuntime::new());
        }
        INSTALL_ATTEMPTED.store(false, Ordering::Release);
        DISPATCH_EXECUTED.store(false, Ordering::Release);
        DISPATCH_CONFIRMED.store(false, Ordering::Release);
        DISPATCH_CONFIRMED_ROUNDS.store(0, Ordering::Release);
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
    fn pending_supervisor_target_reads_the_option_slot_and_rejects_empty() {
        let empty: Option<DispatchTarget> = None;
        assert_eq!(
            pending_supervisor_target(&empty),
            Err(BootRuntimeError::DispatchConfirm)
        );

        let context = supervisor_context();
        let target = DispatchTarget {
            process: ProcessId(BOOT_SUPERVISOR_PROCESS_ID),
            frame: crate::process::context_switch::SwitchFrame::from_context(&context),
        };
        let slot = Some(target);
        let slot_ptr = core::ptr::addr_of!(slot);
        let loaded = unsafe { &*slot_ptr };
        assert_eq!(pending_supervisor_target(loaded), Ok(target));
    }

    #[test]
    fn dispatch_confirm_publishes_running_identity_and_cell_health() {
        let _guard = fresh_runtime();
        assert_eq!(install_boot_runtime(), Ok(()));
        let target = with_runtime(|runtime| {
            runtime
                .processes
                .next_dispatch()
                .map_err(|_| BootRuntimeError::DispatchPrepare)
        })
        .expect("installed")
        .expect("pending target");
        assert_eq!(confirm_supervisor_running(target), Ok(()));
        assert_eq!(
            boot_current_process_id(),
            Some(ProcessId(BOOT_SUPERVISOR_PROCESS_ID))
        );
        let cell = boot_cell_descriptor().expect("kernel-core cell");
        assert_eq!(cell.state(), CellState::Running);
        assert_eq!(cell.health(), CellHealth::Healthy);
        // CPU accounting now accepts the confirmed supervisor identity.
        let charged = with_runtime(|runtime| {
            runtime
                .processes
                .consume_cpu(ProcessId(BOOT_SUPERVISOR_PROCESS_ID), 1)
        })
        .expect("installed");
        assert!(charged.is_ok());
        assert_eq!(
            boot_current_process_id(),
            Some(ProcessId(BOOT_SUPERVISOR_PROCESS_ID))
        );
    }

    #[test]
    fn dispatch_confirm_rejects_missing_mismatched_and_stale_targets() {
        let _guard = fresh_runtime();
        assert_eq!(install_boot_runtime(), Ok(()));
        let frame_from = crate::process::context::CpuContext::kernel_entry(0x3000, 0x4000, 0);
        let bogus = DispatchTarget {
            process: ProcessId(BOOT_SUPERVISOR_PROCESS_ID),
            frame: crate::process::context_switch::SwitchFrame::from_context(&frame_from),
        };
        // No pending dispatch yet.
        assert_eq!(
            confirm_supervisor_running(bogus),
            Err(BootRuntimeError::DispatchConfirm)
        );
        let target = with_runtime(|runtime| {
            runtime
                .processes
                .next_dispatch()
                .map_err(|_| BootRuntimeError::DispatchPrepare)
        })
        .expect("installed")
        .expect("pending target");
        let mut stale = target;
        stale.frame.rip = 0x2000;
        assert_eq!(
            confirm_supervisor_running(stale),
            Err(BootRuntimeError::DispatchConfirm)
        );
        assert_eq!(confirm_supervisor_running(target), Ok(()));
        // The token is one-shot: a second confirm has nothing pending.
        assert_eq!(
            confirm_supervisor_running(target),
            Err(BootRuntimeError::DispatchConfirm)
        );
    }

    #[test]
    fn capability_constants_cover_the_supervisor_contract() {
        assert!(REQUIRED_RUNTIME_CAPABILITIES.contains(KernelCapability::Processes));
        assert!(REQUIRED_RUNTIME_CAPABILITIES.contains(KernelCapability::Ipc));
        assert!(!CapabilitySet::EMPTY.contains(KernelCapability::Processes));
    }

    #[test]
    fn persisted_outgoing_frame_feeds_the_next_dispatch_round() {
        let _guard = fresh_runtime();
        assert_eq!(install_boot_runtime(), Ok(()));
        let target = with_runtime(|runtime| {
            runtime
                .processes
                .next_dispatch()
                .map_err(|_| BootRuntimeError::DispatchPrepare)
        })
        .expect("installed")
        .expect("pending target");
        assert_eq!(confirm_supervisor_running(target), Ok(()));
        // The backend saved this outgoing frame on the switch back; the boot
        // dispatch loop must persist it before re-enqueuing the process.
        let entry_context = supervisor_context();
        let mut outgoing =
            crate::process::context_switch::SwitchFrame::from_context(&entry_context);
        outgoing.rip = 0xffff_8000_0000_2000;
        outgoing.rsp = 0xffff_8000_0000_a000;
        with_runtime(|runtime| {
            runtime
                .processes
                .persist_outgoing_frame(ProcessId(BOOT_SUPERVISOR_PROCESS_ID), &outgoing)
                .expect("persist outgoing frame");
            runtime
                .processes
                .yield_process(ProcessId(BOOT_SUPERVISOR_PROCESS_ID))
                .expect("yield");
        })
        .expect("installed");
        // The next dispatch round must use the persisted execution state,
        // not the original entry context.
        let next = with_runtime(|runtime| runtime.processes.next_dispatch())
            .expect("installed")
            .expect("next target");
        assert_eq!(next.process, ProcessId(BOOT_SUPERVISOR_PROCESS_ID));
        assert_eq!(next.frame.rip, 0xffff_8000_0000_2000);
        assert_eq!(next.frame.rsp, 0xffff_8000_0000_a000);
        assert_eq!(supervisor_dispatch_confirmed_rounds(), 0);
    }
}
