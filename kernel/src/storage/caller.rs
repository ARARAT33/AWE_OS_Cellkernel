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
use crate::process::ProcessId;
use crate::system_contract::{CapabilitySet, KernelCapability};
use awe_storaged::{AuthError, AuthenticatedDispatcher, DispatchOutcome, SectorIo};

/// The capability a Cell must hold to bind or use a storage session.
/// A storage handle is a device grant, so the existing `DeviceGrant`
/// capability is the exact policy knob; no new capability bit is introduced.
pub const STORAGE_CALL_CAPABILITY: KernelCapability = KernelCapability::DeviceGrant;

/// Bounded number of simultaneously bound per-process storage sessions.
pub const MAX_BOUND_SESSIONS: usize = 16;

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

/// Kernel-owned source of caller identity. Implemented for the kernel
/// [`CellManager`]; production caller identity never comes from payloads.
pub trait StorageAuthority {
    /// The kernel-resolved Running cell bound to this live process, if any.
    fn running_cell(&self, process: ProcessId) -> Option<CellDescriptor>;
}

impl<const N: usize, const C: usize, const Q: usize, const S: usize> StorageAuthority
    for CellManager<N, C, Q, S>
{
    fn running_cell(&self, process: ProcessId) -> Option<CellDescriptor> {
        if process.0 == 0 {
            return None;
        }
        let mut snapshot = [const { None }; N];
        self.descriptors_snapshot(&mut snapshot);
        snapshot
            .into_iter()
            .flatten()
            .find(|cell| cell.process() == process && cell.state() == CellState::Running)
    }
}

/// One live per-process session binding. The cell identity stored here is
/// the dispatcher client id and was derived by the kernel at bind time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SessionBinding {
    cell_id: u64,
    process_id: u64,
    session_id: u32,
}

/// The kernel-owned storage call adapter. Every operation re-derives the
/// caller identity from the [`StorageAuthority`] before touching the
/// dispatcher; the caller never names an identity.
pub struct StorageGateway<D: StorageDispatcher, A: StorageAuthority> {
    dispatcher: D,
    authority: A,
    bindings: [Option<SessionBinding>; MAX_BOUND_SESSIONS],
}

impl<D: StorageDispatcher, A: StorageAuthority> StorageGateway<D, A> {
    pub fn new(dispatcher: D, authority: A) -> Self {
        Self {
            dispatcher,
            authority,
            bindings: [const { None }; MAX_BOUND_SESSIONS],
        }
    }

    fn binding_index(&self, process_id: u64) -> Option<usize> {
        self.bindings
            .iter()
            .position(|binding| matches!(binding, Some(b) if b.process_id == process_id))
    }

    /// Resolve the caller identity exactly like every other entry point.
    /// Returns `Ok(cell_id)` only for a Running cell holding the storage
    /// capability.
    fn resolve(&self, process: ProcessId) -> Result<u64, StorageCallerError> {
        let cell = self
            .authority
            .running_cell(process)
            .ok_or(StorageCallerError::UnknownCaller)?;
        if !cell.capabilities().contains(STORAGE_CALL_CAPABILITY) {
            return Err(StorageCallerError::MissingStorageCapability);
        }
        let cell_id = cell.id().0;
        if cell_id == 0 {
            // CellId zero is not allocatable by the CellManager; treat it as
            // a corrupted table rather than a valid identity.
            return Err(StorageCallerError::UnknownCaller);
        }
        Ok(cell_id)
    }

    /// Bind a new storage session for the process. Identity and capability
    /// come from the kernel authority; `key` is delivered by the trusted
    /// supervisor path, never read from user payload. Any previous session
    /// of the same process is revoked first: sessions are per process and
    /// revocable.
    pub fn bind(
        &mut self,
        process: ProcessId,
        key: &[u8; 32],
    ) -> Result<u32, StorageCallerError> {
        let cell_id = self.resolve(process)?;
        if let Some(index) = self.binding_index(process.0) {
            // Rebinding replaces the previous session fail-closed.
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

    /// Submit one authenticated request on behalf of the process. The caller
    /// identity is re-derived from kernel context and re-checked against the
    /// binding and the storage capability before the dispatcher is reached.
    /// The client id handed to the dispatcher is the kernel-derived cell id,
    /// never a value from `request`.
    pub fn submit(
        &mut self,
        process: ProcessId,
        request: &[u8],
        mac: &[u8; 32],
        read_out: &mut [u8],
    ) -> Result<DispatchOutcome, StorageCallerError> {
        let index = self
            .binding_index(process.0)
            .ok_or(StorageCallerError::NoBoundSession)?;
        let Some(binding) = self.bindings[index] else {
            return Err(StorageCallerError::NoBoundSession);
        };
        let cell_id = self.resolve(process)?;
        if cell_id != binding.cell_id {
            // The cell was rebound to another process; this session must not
            // survive the identity change.
            return Err(StorageCallerError::IdentityMismatch);
        }
        self.dispatcher
            .submit(cell_id, request, mac, read_out)
            .map_err(StorageCallerError::Dispatch)
    }

    /// Revoke the process session: the dispatcher session is closed and the
    /// binding slot released. Returns `true` when a live session existed.
    pub fn revoke(&mut self, process: ProcessId) -> bool {
        let Some(index) = self.binding_index(process.0) else {
            return false;
        };
        let Some(binding) = self.bindings[index].take() else {
            return false;
        };
        self.dispatcher.close_session(binding.session_id)
    }

    /// Number of live per-process bindings.
    pub fn live_bindings(&self) -> usize {
        self.bindings.iter().flatten().count()
    }

    /// Hand the dispatcher back for supervised teardown paths.
    pub fn into_dispatcher(self) -> D {
        self.dispatcher
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    use crate::cell::{CellKind, CellRecoveryPolicy, CellSpec, CellQuota};
    use crate::process::context::{CpuContext, ProcessContext};
    use crate::process::{
        ProcessDescriptor, ProcessManager, ProcessState, ResourceBudget,
    };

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

    /// Minimal recording dispatcher: verifies the client id the adapter
    /// presents, without touching the crypto stack.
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

    /// Register a cell over the process and drive the real lifecycle all the
    /// way to Running, exactly as the kernel does at boot.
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
        let mut dispatched = false;
        for _ in 0..=N {
            let Some(target) = processes.next_dispatch() else {
                break;
            };
            let selected = target.process;
            processes.confirm_dispatch(target).unwrap();
            if selected == bound {
                dispatched = true;
                break;
            }
        }
        assert!(dispatched, "process {bound:?} was never dispatched");
        cells.confirm_running(id, processes).unwrap();
        id
    }

    fn gateway(
        cells: CellManager<8>,
        expected_client: u64,
    ) -> StorageGateway<FakeDispatcher, CellManager<8>> {
        StorageGateway::new(FakeDispatcher::new(expected_client), cells)
    }

    #[test]
    fn bind_and_submit_use_kernel_derived_identity_only() {
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 7);
        let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
        let mut gateway = gateway(cells, cell.0);

        let session = gateway.bind(process, &storage_key()).unwrap();
        assert_eq!(session, 41);
        assert_eq!(gateway.live_bindings(), 1);
        // The dispatcher saw exactly the kernel cell id, not a payload value.
        assert_eq!(gateway.into_dispatcher().opened, vec![(cell.0, 41)]);
    }

    #[test]
    fn submit_requires_a_bound_session_and_uses_the_derived_client_id() {
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 3);
        let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
        let mut gateway = gateway(cells, cell.0);

        let outcome = gateway.submit(process, &[0u8; 32], &[1u8; 32], &mut []);
        assert_eq!(outcome, Err(StorageCallerError::NoBoundSession));

        gateway.bind(process, &storage_key()).unwrap();
        let outcome = gateway.submit(process, &[0u8; 32], &[1u8; 32], &mut []).unwrap();
        assert_eq!(outcome.opcode, 3);
        assert_eq!(outcome.sequence, 1);
        let dispatcher = gateway.into_dispatcher();
        assert_eq!(dispatcher.submits, vec![cell.0]);
    }

    #[test]
    fn zero_process_identity_is_never_resolvable() {
        let mut processes = ProcessManager::<8>>new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 1);
        running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
        let mut gateway = gateway(cells, 1);

        assert_eq!(
            gateway.bind(ProcessId(0), &storage_key()),
            Err(StorageCallerError::UnknownCaller)
        );
        assert_eq!(gateway.live_bindings(), 0);
    }

    #[test]
    fn a_cell_without_the_storage_capability_is_refused() {
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 2);
        running_cell(&mut cells, &mut processes, process, PLIAN_CAPS);
        let mut gateway = gateway(cells, 1);

        assert_eq!(
            gateway.bind(process, &storage_key()),
            Err(StorageCallerError::MissingStorageCapability)
        );
        assert_eq!(gateway.live_bindings(), 0);
    }

    #[test]
    fn an_unbound_process_has_no_running_cell() {
        let mut processes = ProcessManager::<8>>new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 4);
        // The process exists but no cell was ever registered for it.
        let mut gateway = gateway(cells, 1);
        assert_eq!(
            gateway.bind(process, &storage_key()),
            Err(StorageCallerError::UnknownCaller)
        );
    }

    #[test]
    fn rebinding_revokes_the_previous_session() {
        let mut processes = ProcessManager::<8>>new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 5);
        let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
        let mut gateway = gateway(cells, cell.0);

        let first = gateway.bind(process, &storage_key()).unwrap();
        let second = gateway.bind(process, &storage_key()).unwrap();
        assert_ne!(first, second);
        assert_eq!(gateway.live_bindings(), 1);
        let dispatcher = gateway.into_dispatcher();
        assert_eq!(dispatcher.closed, vec![first]);
    }

    #[test]
    fn revoked_sessions_fail_closed_even_while_the_cell_stays_running() {
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 6);
        let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
        let mut gateway = gateway(cells, cell.0);

        gateway.bind(process, &storage_key()).unwrap();
        assert!(gateway.revoke(process));
        assert!(!gateway.revoke(process));
        assert_eq!(gateway.live_bindings(), 0);
        assert_eq!(
            gateway.submit(process, &[0u8; 32], &[1u8; 32], &mut []),
            Err(StorageCallerError::NoBoundSession)
        );
    }

    #[test]
    fn the_binding_table_is_bounded_and_freed_by_revocation() {
        const PROCESSES: usize = 20;
        let mut processes = ProcessManager::<PROCESSES>::new();
        let mut cells = CellManager::<PROCESSES>::new();
        let mut ids = Vec::new();
        for index in 1..=MAX_BOUND_SESSIONS as u64 {
            let process = register_process(&mut processes, index);
            let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
            ids.push((process, cell));
        }
        // One more admitted cell before the gateway owns the table: it still
        // cannot exceed the bound table once the first MAX sessions are held.
        let extra = register_process(&mut processes, 99);
        let _extra_cell = running_cell(&mut cells, &mut processes, extra, STORAGE_CAPS);
        let mut gateway = StorageGateway::new(FakeDispatcher::new(1), cells);
        for (process, _cell) in &ids {
            gateway.bind(*process, &storage_key()).unwrap();
        }
        assert_eq!(gateway.live_bindings(), MAX_BOUND_SESSIONS);
        assert_eq!(
            gateway.bind(extra, &storage_key()),
            Err(StorageCallerError::BindingTableFull)
        );

        let freed = ids[0].0;
        assert!(gateway.revoke(freed));
        gateway.bind(extra, &storage_key()).unwrap();
        assert_eq!(gateway.live_bindings(), MAX_BOUND_SESSIONS);
    }

    #[test]
    fn identity_mismatch_blocks_a_tampered_binding_before_the_dispatcher() {
        // If the stored binding's cell id no longer matches the kernel-resolved
        // identity (kernel-table corruption or a cell rebind), the call is
        // refused before the dispatcher is reached. The recording dispatcher
        // panics if any submit with a foreign client id leaks through.
        let mut processes = ProcessManager::<8>::new();
        let mut cells = CellManager::<8>::new();
        let process = register_process(&mut processes, 1);
        let cell = running_cell(&mut cells, &mut processes, process, STORAGE_CAPS);
        let mut gateway = gateway(cells, cell.0);
        gateway.bind(process, &storage_key()).unwrap();

        gateway.bindings[0].as_mut().unwrap().cell_id = 0xDEAD;
        assert_eq!(
            gateway.submit(process, &[0u8; 32], &[1u8; 32], &mut []),
            Err(StorageCallerError::IdentityMismatch)
        );
    }
}
