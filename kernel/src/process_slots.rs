#![no_std]

//! Process-slot allocator with zombie/`Wait` reuse semantics.
//!
//! Pure decision logic (host-tested) behind the `Spawn`/`Wait`
//! syscalls: the bare-metal cell launcher (`crate::ring3_cell`) owns
//! one allocator over the spawnable process slots and drives it from
//! the spawn handler, the child exit continuation, and the wait
//! handler. Lifecycle per slot:
//!
//! ```text
//! Empty --allocate(parent)--> Running --mark_zombie(status)--> Zombie
//!   ^                                                            |
//!   +----------------- consume_zombie(pid, parent) --------------+
//! ```
//!
//! A slot is reusable only after the parent has consumed the zombie
//! through `Wait`: spawning while a child is running *or* exited but
//! not yet waited on fails (the caller maps that to `ERR_BUSY`), so
//! an exit status can never be silently overwritten by the next
//! incarnation. PIDs are monotonic and never reused, even though the
//! slot is: the first child gets `first_pid`, the next incarnation
//! in the same slot gets `first_pid + 1`, and so on, so a stale pid
//! held by the parent can never alias a later child. A failed spawn
//! build rolls back with [`ProcessSlotAllocator::release_running`];
//! the pid it burned is still never reused.

/// State of one spawnable process slot.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlotState {
    /// No process; the slot can be allocated by `Spawn`.
    Empty,
    /// A child process is alive in this slot.
    Running {
        /// PID assigned at allocation; never reused.
        pid: u64,
        /// Slot of the spawning parent; only it may `Wait` the child.
        parent_slot: usize,
    },
    /// The child exited (or was fault-reaped) and its exit status is
    /// held for the parent's `Wait`. The slot is not yet reusable.
    Zombie {
        /// PID of the exited child.
        pid: u64,
        /// Slot of the spawning parent; only it may consume it.
        parent_slot: usize,
        /// Exit status reported to the parent (see
        /// [`wait_status_for_exit`]).
        status: u64,
    },
}

/// What a `Wait(pid)` lookup found for the calling parent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WaitLookup {
    /// No running or zombie child with that pid belongs to the
    /// caller (never spawned, already waited on, or another
    /// parent's child): `Wait` fails closed with `ERR_NOT_FOUND`.
    NotFound,
    /// The child is still running; `Wait` blocks until it exits.
    Running,
    /// The child exited; carries the status `Wait` must deliver.
    /// The slot is freed only by
    /// [`ProcessSlotAllocator::consume_zombie`], after the caller
    /// has validated where the status will be written.
    Zombie(u64),
}

/// Exit status a `Wait` reports for a reaped child: the recorded
/// `Exit(status)`, except that a fault-reaped child that never
/// called `Exit` (recorded status still 0) reports 1, so a crashed
/// child can never look like a clean exit to its parent.
pub const fn wait_status_for_exit(recorded_status: u64, faulted: bool) -> u64 {
    if faulted && recorded_status == 0 {
        1
    } else {
        recorded_status
    }
}

/// Fixed-capacity allocator over `N` spawnable process slots.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ProcessSlotAllocator<const N: usize> {
    slots: [SlotState; N],
    next_pid: u64,
    spawned: u64,
    waited: u64,
}

impl<const N: usize> ProcessSlotAllocator<N> {
    /// A fresh allocator whose first child gets `first_pid`.
    pub const fn new(first_pid: u64) -> Self {
        Self {
            slots: [SlotState::Empty; N],
            next_pid: first_pid,
            spawned: 0,
            waited: 0,
        }
    }

    /// Allocate the first empty slot for a child of `parent_slot`,
    /// returning `(slot_index, pid)`. `None` when every slot is
    /// running or an unwaited zombie (the caller returns
    /// `ERR_BUSY`); nothing is allocated in that case.
    pub fn allocate(&mut self, parent_slot: usize) -> Option<(usize, u64)> {
        let index = self
            .slots
            .iter()
            .position(|slot| *slot == SlotState::Empty)?;
        let pid = self.next_pid;
        self.next_pid = self.next_pid.wrapping_add(1);
        self.spawned = self.spawned.wrapping_add(1);
        self.slots[index] = SlotState::Running { pid, parent_slot };
        Some((index, pid))
    }

    /// Roll back an allocation whose child could not be built or
    /// started: the slot returns to `Empty` so a later spawn can
    /// reuse it. The pid is not recycled. Returns `false` (and
    /// changes nothing) unless the slot is running exactly `pid`.
    pub fn release_running(&mut self, slot: usize, pid: u64) -> bool {
        match self.slots.get(slot) {
            Some(SlotState::Running {
                pid: running_pid, ..
            }) if *running_pid == pid => {
                self.slots[slot] = SlotState::Empty;
                true
            }
            _ => false,
        }
    }

    /// Record that the child in `slot` exited with `status`: the
    /// slot becomes a zombie holding the status for `Wait`.
    /// Returns `false` (and changes nothing) unless the slot is
    /// running exactly `pid`, so a stale continuation cannot
    /// zombify a later incarnation.
    pub fn mark_zombie(&mut self, slot: usize, pid: u64, status: u64) -> bool {
        match self.slots.get(slot) {
            Some(SlotState::Running {
                pid: running_pid,
                parent_slot,
            }) if *running_pid == pid => {
                let parent_slot = *parent_slot;
                self.slots[slot] = SlotState::Zombie {
                    pid,
                    parent_slot,
                    status,
                };
                true
            }
            _ => false,
        }
    }

    /// Look up `pid` for a `Wait` by `parent_slot` without changing
    /// anything. A pid belonging to a different parent is
    /// indistinguishable from an unknown pid.
    pub fn lookup(&self, pid: u64, parent_slot: usize) -> WaitLookup {
        for slot in &self.slots {
            match *slot {
                SlotState::Running {
                    pid: running_pid,
                    parent_slot: owner,
                } if running_pid == pid && owner == parent_slot => {
                    return WaitLookup::Running;
                }
                SlotState::Zombie {
                    pid: zombie_pid,
                    parent_slot: owner,
                    status,
                } if zombie_pid == pid && owner == parent_slot => {
                    return WaitLookup::Zombie(status);
                }
                _ => {}
            }
        }
        WaitLookup::NotFound
    }

    /// Consume the zombie `pid` for its parent: frees the slot for
    /// reuse and returns the exit status. `None` (nothing freed)
    /// when the pid is unknown, still running, already consumed, or
    /// belongs to another parent — a double `Wait` fails closed.
    pub fn consume_zombie(&mut self, pid: u64, parent_slot: usize) -> Option<u64> {
        let index = self.slots.iter().position(|slot| {
            matches!(
                slot,
                SlotState::Zombie {
                    pid: zombie_pid,
                    parent_slot: owner,
                    ..
                } if *zombie_pid == pid && *owner == parent_slot
            )
        })?;
        let SlotState::Zombie { status, .. } = self.slots[index] else {
            return None;
        };
        self.slots[index] = SlotState::Empty;
        self.waited = self.waited.wrapping_add(1);
        Some(status)
    }

    /// Current state of `slot` (`Empty` for an out-of-range index).
    pub fn state(&self, slot: usize) -> SlotState {
        self.slots.get(slot).copied().unwrap_or(SlotState::Empty)
    }

    /// PID currently running or zombied in `slot`, if any.
    pub fn pid_in_slot(&self, slot: usize) -> Option<u64> {
        match self.state(slot) {
            SlotState::Empty => None,
            SlotState::Running { pid, .. } | SlotState::Zombie { pid, .. } => Some(pid),
        }
    }

    /// Total successful allocations this boot (evidence counter).
    pub fn spawned(&self) -> u64 {
        self.spawned
    }

    /// Total zombies consumed by `Wait` this boot (evidence counter).
    pub fn waited(&self) -> u64 {
        self.waited
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_zombie_wait_then_slot_is_reused_with_fresh_pid() {
        let mut alloc = ProcessSlotAllocator::<1>::new(257);
        assert_eq!(alloc.allocate(0), Some((0, 257)));
        // Running: no second allocation, wait sees it running.
        assert_eq!(alloc.allocate(0), None);
        assert_eq!(alloc.lookup(257, 0), WaitLookup::Running);
        assert_eq!(alloc.consume_zombie(257, 0), None);

        assert!(alloc.mark_zombie(0, 257, 0));
        // Zombie: still not reusable until the parent waits.
        assert_eq!(alloc.allocate(0), None);
        assert_eq!(alloc.lookup(257, 0), WaitLookup::Zombie(0));

        assert_eq!(alloc.consume_zombie(257, 0), Some(0));
        // Double wait fails closed; the stale pid is gone.
        assert_eq!(alloc.consume_zombie(257, 0), None);
        assert_eq!(alloc.lookup(257, 0), WaitLookup::NotFound);

        // The slot is reused, but the pid is not.
        assert_eq!(alloc.allocate(0), Some((0, 258)));
        assert_eq!(alloc.lookup(257, 0), WaitLookup::NotFound);
        assert_eq!(alloc.lookup(258, 0), WaitLookup::Running);
        assert_eq!(alloc.spawned(), 2);
        assert_eq!(alloc.waited(), 1);
    }

    #[test]
    fn wait_is_scoped_to_the_spawning_parent() {
        let mut alloc = ProcessSlotAllocator::<2>::new(257);
        let (slot, pid) = alloc.allocate(0).expect("first child");
        assert_eq!(alloc.lookup(pid, 1), WaitLookup::NotFound);
        assert!(alloc.mark_zombie(slot, pid, 42));
        // Another parent can neither see nor consume the zombie, and
        // the failed attempts do not free the slot.
        assert_eq!(alloc.lookup(pid, 1), WaitLookup::NotFound);
        assert_eq!(alloc.consume_zombie(pid, 1), None);
        assert_eq!(alloc.consume_zombie(pid, 0), Some(42));
    }

    #[test]
    fn unknown_and_stale_pids_fail_closed() {
        let mut alloc = ProcessSlotAllocator::<1>::new(257);
        assert_eq!(alloc.lookup(257, 0), WaitLookup::NotFound);
        assert_eq!(alloc.lookup(999, 0), WaitLookup::NotFound);
        assert_eq!(alloc.consume_zombie(999, 0), None);
        assert!(!alloc.mark_zombie(0, 257, 0));
        assert!(!alloc.release_running(0, 257));

        let (slot, pid) = alloc.allocate(0).expect("child");
        // A stale pid cannot zombify or release the live incarnation.
        assert!(!alloc.mark_zombie(slot, pid + 1, 0));
        assert!(!alloc.release_running(slot, pid + 1));
        assert_eq!(alloc.lookup(pid, 0), WaitLookup::Running);
    }

    #[test]
    fn failed_spawn_rollback_frees_slot_but_not_pid() {
        let mut alloc = ProcessSlotAllocator::<1>::new(257);
        let (slot, pid) = alloc.allocate(0).expect("child");
        assert!(alloc.release_running(slot, pid));
        assert_eq!(alloc.state(slot), SlotState::Empty);
        assert_eq!(alloc.lookup(pid, 0), WaitLookup::NotFound);
        // Slot reusable immediately; pid still monotonic.
        assert_eq!(alloc.allocate(0), Some((slot, 258)));
    }

    #[test]
    fn multiple_slots_allocate_independently() {
        let mut alloc = ProcessSlotAllocator::<2>::new(257);
        assert_eq!(alloc.allocate(0), Some((0, 257)));
        assert_eq!(alloc.allocate(0), Some((1, 258)));
        assert_eq!(alloc.allocate(0), None);
        assert!(alloc.mark_zombie(0, 257, 7));
        assert_eq!(alloc.consume_zombie(257, 0), Some(7));
        // Only the freed slot is reused; the running sibling is kept.
        assert_eq!(alloc.allocate(0), Some((0, 259)));
        assert_eq!(alloc.pid_in_slot(1), Some(258));
        assert_eq!(alloc.pid_in_slot(9), None);
    }

    #[test]
    fn fault_reaped_child_never_reports_clean_status() {
        assert_eq!(wait_status_for_exit(0, false), 0);
        assert_eq!(wait_status_for_exit(0, true), 1);
        assert_eq!(wait_status_for_exit(5, true), 5);
        assert_eq!(wait_status_for_exit(5, false), 5);
    }
}
