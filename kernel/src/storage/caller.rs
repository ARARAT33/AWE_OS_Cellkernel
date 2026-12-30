//! Kernel-owned storage call adapter.
//!
//! This module is the trusted boundary between a caller process and the
//! authenticated storaged dispatcher. It closes the gap left by the previous
//! run: the dispatcher still accepted `client_id` as a plain argument, so
//! nothing prevented a kernel caller from naming any identity it liked.
//!
//! The adapter inverts that trust:
//!
//! - Caller identity is derived only from kernel-owned context. The adapter
//!   asks a [`StorageAuthority`] (implemented for the kernel
//!   [`CellManager`]) which Running cell is bound to the live process.
//!   There is no constructor that turns raw, caller-supplied numbers into a
//!   storage identity.
//! - The Cell must hold [`STORAGE_CALL_CAPABILITY`] both when the session is
//!   bound and on every later call; losing the capability or the Running
//!   state makes the session unusable even though the dispatcher session
//!   itself may still exist.
//! - Sessions are per process and revocable: at most one live binding per
//!   process, rebinding revokes the previous session, and [`revoke`]
//!   closes the dispatcher session immediately.
//! - The dispatcher client identity is the kernel-allocated `CellId`, which
//!   is non-zero, unique and never derived from request payload data.
//!
//! Honest limits: the authority is still an in-kernel lookup over the
//! CellManager table, not a cross-address-space IPC hop; the storaged
//! dispatcher remains an in-process library behind this adapter. A supervised
//! userspace storaged process with kernel-delivered session keys is the next
//! gate.
//!
//! [`revoke`]: StorageGateway::revoke

use crate::cell::{CellDescriptor, CellManager, CellState};
use crate::process::{ProcessId, ProcessManager};
use crate::system_contract::KernelCapability;
use awe_storaged::{AuthError, AuthenticatedDispatcher, DispatchOutcome, SectorIo};

/// The capability a Cell must hold to bind or use a storage session.
/// A storage handle is a device grant, so the existing `DeviceGrant`
/// capability is the exact policy knob; no new capability bit is introduced.
pub const STORAGE_CALL_CAPABILITY: KernelCapability = KernelCapability::DeviceGrant;

/// Bounded number of simultaneously bound per-process storage sessions.
pub const MAX_BOUND_SESSIONS: usize = awe_storaged::MAX_SESSIONS;

/// Why the adapter refused a storage call. Every variant is fail-closed:
/// the dispatcher is never reached with an unverified caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageCallerError {
    /// No Running cell is bound to the caller process in the kernel-owned
    /// authority (or the process id is the reserved zero).
    UnknownCaller,
    /// The caller's cell does not hold [`STORAGE_CALL_CAPABILITY`].
    MissingStorageCapability,
    /// The process has no live (bound) storage session.
    NoBoundSession,
    /// The kernel-resolved cell identity differs from the one the session
    /// was bound to (the cell was rebound to another process).
    IdentityMismatch,
    /// The adapter's bounded binding table is full.
    BindingTableFull,
    /// The authenticated dispatcher refused the request; the caller was
    /// verified before this point.
    Dispatch(AuthError),
}

impl From<AuthError> for StorageCallerError {
    fn from(error: AuthError) -> Self {
        Self::Dispatch(error)
    }
}

/// Kernel-side view of the authenticated storage dispatcher. The adapter is
/// generic over this seam so gateway policy is testable without the crypto
/// stack, while production always uses [`AuthenticatedDispatcher`].
pub trait StorageDispatcher {
    fn open_session(&mut self, client_id: u64, key: &[u8; 32]) -> Result<u32, AuthError>;
    fn submit(
        &mut self,
        client_id: u64,
        request: &[u8],
        mac: &[u8; 32],
        read_out: &mut [u8],
    ) -> Result<DispatchOutcome, AuthError>;
    fn close_session(&mut self, session_id: u32) -> bool;
}

impl<S: SectorIo> StorageDispatcher for AuthenticatedDispatcher<S> {
    fn open_session(&mut self, client_id: u64, key: &[u8; 32]) -> Result<u32, AuthError> {
        AuthenticatedDispatcher::open_session(self, client_id, key)
    }

    fn submit(
        &mut self,
        client_id: u64,
        request: &[u8],
        mac: &[u8; 32],
        read_out: &mut [u8],
    ) -> Result<DispatchOutcome, AuthError> {
        AuthenticatedDispatcher::submit(self, client_id, request, mac, read_out)
    }

    fn close_session(&mut self, session_id: u32) -> bool {
        AuthenticatedDispatcher::close_session(self, session_id)
    }
}

/// Resolve the live process from the acknowledged scheduler context and find
/// its Running Cell. No process identifier is accepted from the storage caller.
fn current_running_cell<const N: usize, const C: usize, const Q: usize, const S: usize>(
    processes: &ProcessManager<N>,
    cells: &CellManager<N, C, Q, S>,
) -> Option<(ProcessId, CellDescriptor)> {
    let process = processes.current_process_id()?;
    if process.0 == 0 {
        return None;
    }

    let mut snapshot = [const { None }; N];
    cells.descriptors_snapshot(&mut snapshot);
    let cell = snapshot
        .into_iter()
        .flatten()
        .find(|cell| cell.process() == process && cell.state() == CellState::Running)?;
    Some((process, cell))
}

/// One live per-process session binding. The cell identity stored here is
/// the dispatcher client id and was derived by the kernel at bind time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SessionBinding {
    cell_id: u64,
    process_id: u64,
    session_id: u32,
}

/// The kernel-owned storage call adapter. Every operation derives identity
/// from ProcessManager's acknowledged current process and its Running Cell.
pub struct StorageGateway<D: StorageDispatcher> {
    dispatcher: D,
    bindings: [Option<SessionBinding>; MAX_BOUND_SESSIONS],
}

impl<D: StorageDispatcher> StorageGateway<D> {
    pub fn new(dispatcher: D) -> Self {
        Self {
            dispatcher,
            bindings: [const { None }; MAX_BOUND_SESSIONS],
        }
    }

    fn binding_index(&self, process_id: u64) -> Option<usize> {
        self.bindings
            .iter()
            .position(|binding| matches!(binding, Some(b) if b.process_id == process_id))
    }

    fn resolve<const N: usize, const C: usize, const Q: usize, const S: usize>(
        &self,
        processes: &ProcessManager<N>,
        cells: &CellManager<N, C, Q, S>,
    ) -> Result<(ProcessId, u64), StorageCallerError> {
        let (process, cell) =
            current_running_cell(processes, cells).ok_or(StorageCallerError::UnknownCaller)?;
        if !cell.capabilities().contains(STORAGE_CALL_CAPABILITY) {
            return Err(StorageCallerError::MissingStorageCapability);
        }
        let cell_id = cell.id().0;
        if cell_id == 0 {
            return Err(StorageCallerError::UnknownCaller);
        }
        Ok((process, cell_id))
    }

    /// Bind a new session for the scheduler's current process. The caller
    /// supplies no PID or client identity; the CellId comes from CellManager.
    /// The key must be delivered by a trusted supervisor, never user payload.
    pub fn bind<const N: usize, const C: usize, const Q: usize, const S: usize>(
        &mut self,
        processes: &ProcessManager<N>,
        cells: &CellManager<N, C, Q, S>,
        key: &[u8; 32],
    ) -> Result<u32, StorageCallerError> {
        let (process, cell_id) = self.resolve(processes, cells)?;
        if let Some(index) = self.binding_index(process.0) {
            let Some(previous) = self.bindings[index].take() else {
                return Err(StorageCallerError::NoBoundSession);
            };
            self.dispatcher.close_session(previous.session_id);
        }
        let slot = self
            .bindings
            .iter()
            .position(Option::is_none)
            .ok_or(StorageCallerError::BindingTableFull)?;
        let session_id = self
            .dispatcher
            .open_session(cell_id, key)
            .map_err(StorageCallerError::Dispatch)?;
        self.bindings[slot] = Some(SessionBinding {
            cell_id,
            process_id: process.0,
            session_id,
        });
        Ok(session_id)
    }

    /// Submit for the scheduler's current process. Identity and capability are
    /// re-checked on every request before the authenticated dispatcher is called.
    pub fn submit<const N: usize, const C: usize, const Q: usize, const S: usize>(
        &mut self,
        processes: &ProcessManager<N>,
        cells: &CellManager<N, C, Q, S>,
        request: &[u8],
        mac: &[u8; 32],
        read_out: &mut [u8],
    ) -> Result<DispatchOutcome, StorageCallerError> {
        let (process, cell_id) = match self.resolve(processes, cells) {
            Ok(identity) => identity,
            Err(error @ StorageCallerError::MissingStorageCapability) => {
                if let Some((process, _)) = current_running_cell(processes, cells) {
                    self.revoke_process(process);
                }
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        let index = self
            .binding_index(process.0)
            .ok_or(StorageCallerError::NoBoundSession)?;
        let Some(binding) = self.bindings[index] else {
            return Err(StorageCallerError::NoBoundSession);
        };
        if cell_id != binding.cell_id {
            self.bindings[index] = None;
            self.dispatcher.close_session(binding.session_id);
            return Err(StorageCallerError::IdentityMismatch);
        }
        self.dispatcher
            .submit(cell_id, request, mac, read_out)
            .map_err(StorageCallerError::Dispatch)
    }

    /// Revoke the current process session without accepting a caller-supplied PID.
    pub fn revoke_current<const N: usize, const C: usize, const Q: usize, const S: usize>(
        &mut self,
        processes: &ProcessManager<N>,
        cells: &CellManager<N, C, Q, S>,
    ) -> bool {
        let Some((process, _)) = current_running_cell(processes, cells) else {
            return false;
        };
        self.revoke_process(process)
    }

    /// Supervisor-only teardown hook for process exit/restart paths.
    pub(crate) fn revoke_process(&mut self, process: ProcessId) -> bool {
        let Some(index) = self.binding_index(process.0) else {
            return false;
        };
        let Some(binding) = self.bindings[index].take() else {
            return false;
        };
        self.dispatcher.close_session(binding.session_id)
    }

    pub fn live_bindings(&self) -> usize {
        self.bindings.iter().flatten().count()
    }

    pub fn into_dispatcher(self) -> D {
        self.dispatcher
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    use crate::cell::{CellId, CellKind, CellQuota, CellRecoveryPolicy, CellSpec};
    use crate::process::context::{CpuContext, ProcessContext};
    use crate::process::{ProcessDescriptor, ProcessManager, ProcessState, ResourceBudget};
    use crate::system_contract::CapabilitySet;

    const STORAGE_CAPS: CapabilitySet =
        CapabilitySet::EMPTY.with(KernelCapability::DeviceGrant);
    const PLAIN_CAPS: CapabilitySet = CapabilitySet::EMPTY.with(KernelCapability::Ipc);

    fn budget() -> ResourceBudget {
        ResourceBudget {
            cpu_ticks: 100,
            memory_bytes: 16 * 1024,
            ipc_messages: 16,
        }
    }

    fn quota() -> CellQuota {
        CellQuota::new(20, 4096, 4)
    }

    fn storage_key() -> [u8; 32] {
        let mut key = [0u8; 32];
        key[0] = 0xA5;
        key
    }

    struct FakeDispatcher {
        expected_client: u64,
        next_session: u32,
        opened: Vec<(u64, u32)>,
        closed: Vec<u32>,
        submits: Vec<u64>,
    }

    impl FakeDispatcher {
        fn new(expected_client: u64) -> Self {
            Self {
                expected_client,
                next_session: 41,
                opened: Vec::new(),
                closed: Vec::new(),
                submits: Vec::new(),
            }
        }
    }

    impl StorageDispatcher for FakeDispatcher {
        fn open_session(&mut self, client_id: u64, _key: &[u8; 32]) -> Result<u32, AuthError> {
            let session = self.next_session;
            self.next_session += 1;
            self.opened.push((client_id, session));
            Ok(session)
        }

        fn submit(
            &mut self,
            client_id: u64,
            _request: &[u8],
            _mac: &[u8; 32],
            _read_out: &mut [u8],
        ) -> Result<DispatchOutcome, AuthError> {
            assert_eq!(client_id, self.expected_client);
            self.submits.push(client_id);
            Ok(DispatchOutcome {
                opcode: 3,
                sequence: 1,
                sector: 0,
                payload_len: 0,
            })
        }

        fn close_session(&mut self, session_id: u32) -> bool {
            self.closed.push(session_id);
            true
        }
    }

    fn register_process<const N: usize>(
        processes: &mut ProcessManager<N>,
        id: u64,
    ) -> ProcessId {
        let process_id = ProcessId(id);
        let descriptor = ProcessDescriptor {
            id: process_id,
            state: ProcessState::Created,
            budget: budget(),
        };
        let context = ProcessContext::new(
            process_id,
            CpuContext::kernel_entry(0x1000 + id * 0x10, 0x8000 + id * 0x100, 0),
        );
        processes.register(descriptor, context).unwrap();
        process_id
    }

    fn switch_to_process<const N: usize>(
        processes: &mut ProcessManager<N>,
        expected: ProcessId,
    ) {
        let mut dispatched = false;
        for _ in 0..=N {
            let Ok(target) = processes.next_dispatch() else {
                break;
            };
            let selected = target.process;
            processes.confirm_dispatch(target).unwrap();
            if selected == expected {
                dispatched = true;
                break;
            }
        }
        assert!(dispatched, "process {expected:?} was never dispatched");
    }

    fn running_cell<const N: usize>(
        cells: &mut CellManager<N>,
        processes: &mut ProcessManager<N>,
        process: ProcessId,
        capabilities: CapabilitySet,
    ) -> CellId {
        let spec = CellSpec::new(
            CellKind::Storage,
            process,
            capabilities,
            capabilities,
            quota(),
            CellRecoveryPolicy::new(1),
        );
        let id = cells.register(spec, processes).unwrap();
        cells.admit(id).unwrap();
        cells.begin_start(id, processes).unwrap();
        let bound = cells.cell(id).unwrap().process();
        switch_to_process(processes, bound);
        cells.confirm_running(id, processes).unwrap();
        id
    }

    fn gateway(expected_client: u64) -> StorageGateway<FakeDispatcher> {
        StorageGateway::new(FakeDispatcher::new(expected_client))
    }

    #[test]
    fn bind_and_submit_use_scheduler_derived_identity() {
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 7);
        let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
        let mut gateway = gateway(cell.0);

        let session = gateway
            .bind(&processes, &cells, &storage_key())
            .unwrap();
        assert_eq!(session, 41);
        assert_eq!(gateway.live_bindings(), 1);
        let outcome = gateway
            .submit(&processes, &cells, &[0u8; 32], &[1u8; 32], &mut [])
            .unwrap();
        assert_eq!(outcome.opcode, 3);
        assert_eq!(outcome.sequence, 1);
        let dispatcher = gateway.into_dispatcher();
        assert_eq!(dispatcher.opened, vec![(cell.0, 41)]);
        assert_eq!(dispatcher.submits, vec![cell.0]);
    }

    #[test]
    fn submit_requires_a_bound_session() {
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 3);
        let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
        let mut gateway = gateway(cell.0);

        assert_eq!(
            gateway.submit(&processes, &cells, &[0u8; 32], &[1u8; 32], &mut []),
            Err(StorageCallerError::NoBoundSession)
        );
        gateway.bind(&processes, &cells, &storage_key()).unwrap();
        let outcome = gateway
            .submit(&processes, &cells, &[0u8; 32], &[1u8; 32], &mut [])
            .unwrap();
        assert_eq!(outcome.opcode, 3);
        assert_eq!(outcome.sequence, 1);
    }

    #[test]
    fn no_current_process_identity_is_never_resolvable() {
        let processes = ProcessManager::<8>::new();
        let cells = CellManager::<8>::new();
        let mut gateway = gateway(1);

        assert_eq!(
            gateway.bind(&processes, &cells, &storage_key()),
            Err(StorageCallerError::UnknownCaller)
        );
        assert_eq!(gateway.live_bindings(), 0);
    }

    #[test]
    fn a_cell_without_the_storage_capability_is_refused() {
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 2);
        running_cell(&mut cells, &mut processes, process, PLAIN_CAPS);
        let mut gateway = gateway(1);

        assert_eq!(
            gateway.bind(&processes, &cells, &storage_key()),
            Err(StorageCallerError::MissingStorageCapability)
        );
        assert_eq!(gateway.live_bindings(), 0);
    }

    #[test]
    fn a_running_process_without_a_cell_is_refused() {
        let mut processes = ProcessManager::<8>::new();
        let cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 4);
        processes.make_runnable(process).unwrap();
        switch_to_process(&mut processes, process);
        let mut gateway = gateway(1);

        assert_eq!(
            gateway.bind(&processes, &cells, &storage_key()),
            Err(StorageCallerError::UnknownCaller)
        );
    }

    #[test]
    fn rebinding_revokes_the_previous_session() {
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 5);
        let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
        let mut gateway = gateway(cell.0);

        let first = gateway.bind(&processes, &cells, &storage_key()).unwrap();
        let second = gateway.bind(&processes, &cells, &storage_key()).unwrap();
        assert_ne!(first, second);
        assert_eq!(gateway.live_bindings(), 1);
        let dispatcher = gateway.into_dispatcher();
        assert_eq!(dispatcher.closed, vec![first]);
    }

    #[test]
    fn revoked_sessions_fail_closed_while_the_cell_stays_running() {
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 6);
        let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
        let mut gateway = gateway(cell.0);

        gateway.bind(&processes, &cells, &storage_key()).unwrap();
        assert!(gateway.revoke_current(&processes, &cells));
        assert!(!gateway.revoke_current(&processes, &cells));
        assert_eq!(gateway.live_bindings(), 0);
        assert_eq!(
            gateway.submit(&processes, &cells, &[0u8; 32], &[1u8; 32], &mut []),
            Err(StorageCallerError::NoBoundSession)
        );
    }

    #[test]
    fn the_binding_table_is_bounded_and_freed_by_supervisor_revocation() {
        const PROCESSES: usize = 20;
        let mut processes = ProcessManager::<PROCESSES>::new();
        let mut cells = CellManager::<PROCESSES>::new();
        let mut gateway = StorageGateway::new(FakeDispatcher::new(1));
        let mut ids = Vec::new();

        for index in 1..=MAX_BOUND_SESSIONS as u64 {
            let process = register_process(&mut processes, index);
            let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
            ids.push((process, cell));
            gateway
                .bind(&processes, &cells, &storage_key())
                .unwrap();
        }
        assert_eq!(gateway.live_bindings(), MAX_BOUND_SESSIONS);

        let extra = register_process(&mut processes, 99);
        running_cell(&mut cells, &mut processes, extra, STORAGE_CAPS);
        assert_eq!(
            gateway.bind(&processes, &cells, &storage_key()),
            Err(StorageCallerError::BindingTableFull)
        );

        let freed = ids[0].0;
        assert!(gateway.revoke_process(freed));
        gateway.bind(&processes, &cells, &storage_key()).unwrap();
        assert_eq!(gateway.live_bindings(), MAX_BOUND_SESSIONS);
    }

    #[test]
    fn identity_mismatch_closes_the_session_before_dispatch() {
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 1);
        let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
        let mut gateway = gateway(cell.0);
        let session = gateway.bind(&processes, &cells, &storage_key()).unwrap();

        gateway.bindings[0].as_mut().unwrap().cell_id = 0xDEAD;
        assert_eq!(
            gateway.submit(&processes, &cells, &[0u8; 32], &[1u8; 32], &mut []),
            Err(StorageCallerError::IdentityMismatch)
        );
        assert_eq!(gateway.live_bindings(), 0);
        let dispatcher = gateway.into_dispatcher();
        assert_eq!(dispatcher.closed, vec![session]);
        assert!(dispatcher.submits.is_empty());
    }

    #[test]
    fn scheduler_switch_cannot_select_another_process_session() {
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let first = register_process(&mut processes, 1);
        let first_cell = running_cell(&mut cells, &mut processes, first, STORAGE_CAPS);
        let mut gateway = gateway(first_cell.0);
        gateway.bind(&processes, &cells, &storage_key()).unwrap();

        let second = register_process(&mut processes, 2);
        running_cell(&mut cells, &mut processes, second, STORAGE_CAPS);
        assert_eq!(
            gateway.submit(&processes, &cells, &[0u8; 32], &[1u8; 32], &mut []),
            Err(StorageCallerError::NoBoundSession)
        );
        assert_eq!(gateway.live_bindings(), 1);
    }
}

