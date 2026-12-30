#![no_std]

//! Process teardown hook registry.
//!
//! The storage caller boundary (\`storage::caller\`) keeps one bound storage
//! session per process and exposes a supervisor revocation hook. This module
//! is the process-lifecycle side of that contract: one kernel-owned hook that
//! the owner of the storage gateway installs at boot, fired by
//! \`ProcessManager::exit\` exactly when a process first transitions to
//! \`Exited\` (graceful cell stops and fault reaps both go through that
//! transition), so no dead process can keep a live storage session.
//!
//! Design rules:
//! - The hook slot is a single atomic word. A second install while one hook
//!   is held fails and the first hook stays authoritative.
//! - With no hook installed, \`notify_process_teardown\` is a cheap no-op
//!   returning \`false\`; lifecycle paths never block on teardown.
//! - The hook receives the kernel-allocated \`ProcessId\`; it never receives
//!   identity decoded from user payload data.
//!
//! Honest limits: the hook is a synchronous in-kernel call. The storage
//! gateway that consumes it is not yet owned by a separately scheduled
//! storaged userspace process, session keys are not yet provisioned by a
//! security service, and authenticated cross-address-space IPC is a later
//! acceptance gate.

use crate::process::ProcessId;
use core::sync::atomic::{AtomicUsize, Ordering};

/// A supervisor teardown callback: returns \`true\` when it revoked something.
pub type ProcessTeardownHook = fn(ProcessId) -> bool;

static TEARDOWN_HOOK: AtomicUsize = AtomicUsize::new(0);

/// Install the single process-teardown hook. Returns \`false\` (changing
/// nothing) when a hook is already installed: the first installer wins.
/// After \`take_process_teardown_hook\` clears the slot, a new hook installs.
pub fn install_process_teardown_hook(hook: ProcessTeardownHook) -> bool {
    let addr = (hook as ProcessTeardownHook) as usize;
    TEARDOWN_HOOK
        .compare_exchange(0, addr, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

/// Remove and return the installed hook, if any.
pub fn take_process_teardown_hook() -> Option<ProcessTeardownHook> {
    let addr = TEARDOWN_HOOK.swap(0, Ordering::AcqRel);
    if addr == 0 {
        None
    } else {
        // SAFETY: the address was produced by casting a valid
        // \`ProcessTeardownHook\` in \`install_process_teardown_hook\` and is
        // cleared on take, so a non-zero address is always one such fn pointer.
        Some(unsafe { core::mem::transmute::<usize, ProcessTeardownHook>(addr) })
    }
}

/// Fire the teardown hook for \`id\`. Returns \`false\` when no hook is
/// installed or the hook reports it revoked nothing. Never panics.
pub fn notify_process_teardown(id: ProcessId) -> bool {
    let addr = TEARDOWN_HOOK.load(Ordering::Acquire);
    if addr == 0 {
        return false;
    }
    // SAFETY: same invariant as \`take_process_teardown_hook\`.
    let hook = unsafe { core::mem::transmute::<usize, ProcessTeardownHook>(addr) };
    hook(id)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::process::context::{CpuContext, ProcessContext};
    use crate::process::{ProcessDescriptor, ProcessManager, ProcessState, ResourceBudget};
    use core::sync::atomic::{AtomicBool, AtomicU64};

    // The hook slot is process-global, so tests that install a hook hold a
    // spinlock for the install/notify/take window; parallel test threads
    // serialize there instead of racing on the slot.
    static LOCK: AtomicBool = AtomicBool::new(false);
    static SEEN_LEN: AtomicUsize = AtomicUsize::new(0);
    static SEEN: [AtomicU64; 8] = [
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
    ];

    fn lock<R>(f: impl FnOnce() -> R) -> R {
        while LOCK
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        let r = f();
        LOCK.store(false, Ordering::Release);
        r
    }

    fn recorder(id: ProcessId) -> bool {
        let index = SEEN_LEN.load(Ordering::Acquire);
        if index < SEEN.len() {
            SEEN[index].store(id.0, Ordering::Release);
            SEEN_LEN.store(index + 1, Ordering::Release);
        }
        true
    }

    fn refuse_all(_id: ProcessId) -> bool {
        false
    }

    fn saw(pid: u64) -> bool {
        (0..SEEN_LEN.load(Ordering::Acquire)).any(|i| SEEN[i].load(Ordering::Acquire) == pid)
    }

    fn reset_seen() {
        SEEN_LEN.store(0, Ordering::Release);
        SEEN.iter().for_each(|slot| slot.store(0, Ordering::Release));
    }

    #[test]
    fn notify_without_a_hook_is_a_no_op() {
        lock(|| {
            assert!(take_process_teardown_hook().is_none());
            assert!(!notify_process_teardown(ProcessId(7)));
            assert!(!saw(7));
        });
    }

    #[test]
    fn install_is_single_shot_until_taken() {
        lock(|| {
            assert!(take_process_teardown_hook().is_none());
            assert!(install_process_teardown_hook(recorder));
            assert!(!install_process_teardown_hook(refuse_all));
            assert!(take_process_teardown_hook().is_some());
            assert!(take_process_teardown_hook().is_none());
            assert!(install_process_teardown_hook(refuse_all));
            assert!(take_process_teardown_hook().is_some());
        });
    }

    #[test]
    fn notify_delivers_the_kernel_process_id() {
        lock(|| {
            reset_seen();
            assert!(install_process_teardown_hook(recorder));
            assert!(notify_process_teardown(ProcessId(42)));
            assert!(saw(42));
            assert!(take_process_teardown_hook().is_some());
        });
    }

    #[test]
    fn the_hook_result_is_propagated_verbatim() {
        lock(|| {
            assert!(install_process_teardown_hook(refuse_all));
            assert!(!notify_process_teardown(ProcessId(9)));
            assert!(take_process_teardown_hook().is_some());
        });
    }

    fn register_process<const N: usize>(
        processes: &mut ProcessManager<N>,
        id: u64,
    ) -> ProcessId {
        let process_id = ProcessId(id);
        let descriptor = ProcessDescriptor {
            id: process_id,
            state: ProcessState::Created,
            budget: ResourceBudget {
                cpu_ticks: 100,
                memory_bytes: 16 * 1024,
                ipc_messages: 16,
            },
        };
        let context = ProcessContext::new(
            process_id,
            CpuContext::kernel_entry(0x1000 + id * 0x10, 0x8000 + id * 0x100, 0),
        );
        processes.register(descriptor, context).unwrap();
        process_id
    }

    #[test]
    fn process_exit_fires_the_teardown_hook_once() {
        lock(|| {
            reset_seen();
            assert!(install_process_teardown_hook(recorder));
            let mut processes = ProcessManager::<8>::new();
            let process = register_process(&mut processes, 5);
            assert!(processes.exit(process).is_ok());
            // A repeated exit cannot re-transition, so the hook stays silent.
            assert!(processes.exit(process).is_err());
            assert!(saw(5));
            assert!(take_process_teardown_hook().is_some());
        });
    }
}
