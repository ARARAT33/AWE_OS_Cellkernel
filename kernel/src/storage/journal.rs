//! Volatile transaction-state policy for a future persistent storage engine.
//!
//! This module performs no block-device I/O and stores no journal records on
//! media. A backend may call `durable_commit` only after the corresponding
//! data and commit record have been successfully flushed to its device.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JournalState {
    Empty,
    Prepared,
    Committing,
    Committed,
    Aborted,
    NeedsRecovery,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JournalError {
    InvalidTransition,
    SequenceOverflow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JournalTxn {
    pub id: u64,
    pub state: JournalState,
    pub records: u16,
}

impl JournalTxn {
    pub const MAX_RECORDS: u16 = 1024;

    pub const fn new(id: u64) -> Self {
        Self {
            id,
            state: JournalState::Empty,
            records: 0,
        }
    }

    pub fn append(&mut self) -> Result<(), JournalError> {
        if self.records == Self::MAX_RECORDS {
            return Err(JournalError::SequenceOverflow);
        }
        if !matches!(self.state, JournalState::Empty | JournalState::Prepared) {
            return Err(JournalError::InvalidTransition);
        }
        self.records += 1;
        self.state = JournalState::Prepared;
        Ok(())
    }

    pub fn begin_commit(&mut self) -> Result<(), JournalError> {
        if self.records == 0 || self.state != JournalState::Prepared {
            return Err(JournalError::InvalidTransition);
        }
        self.state = JournalState::Committing;
        Ok(())
    }

    /// Record that an external backend has completed its durable flush
    /// protocol. This state transition does not perform the flush itself.
    pub fn durable_commit(&mut self) -> Result<(), JournalError> {
        if self.state != JournalState::Committing {
            return Err(JournalError::InvalidTransition);
        }
        self.state = JournalState::Committed;
        Ok(())
    }

    pub fn abort(&mut self) -> Result<(), JournalError> {
        if matches!(self.state, JournalState::Committed | JournalState::Aborted) {
            return Err(JournalError::InvalidTransition);
        }
        self.state = JournalState::Aborted;
        Ok(())
    }

    /// Classify volatile transaction state after a simulated crash. This does
    /// not read a device journal or replay/rollback any data.
    pub const fn recover_after_crash(self) -> JournalState {
        match self.state {
            JournalState::Committing | JournalState::Prepared => JournalState::NeedsRecovery,
            state => state,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryDecision {
    pub state: JournalState,
    pub replay: bool,
}

/// Return the recovery action implied by a transaction state; no I/O occurs.
pub const fn decide_recovery(txn: JournalTxn) -> RecoveryDecision {
    match txn.recover_after_crash() {
        JournalState::NeedsRecovery => RecoveryDecision {
            state: JournalState::NeedsRecovery,
            replay: true,
        },
        state => RecoveryDecision {
            state,
            replay: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_is_not_observed_before_durable_commit() {
        let mut txn = JournalTxn::new(7);
        txn.append().unwrap();
        txn.begin_commit().unwrap();
        assert_eq!(txn.state, JournalState::Committing);
        assert!(decide_recovery(txn).replay);
        txn.durable_commit().unwrap();
        assert!(!decide_recovery(txn).replay);
    }

    #[test]
    fn record_capacity_and_illegal_transitions_fail_closed() {
        let mut txn = JournalTxn::new(1);
        assert_eq!(txn.begin_commit(), Err(JournalError::InvalidTransition));
        for _ in 0..JournalTxn::MAX_RECORDS {
            txn.append().unwrap();
        }
        assert_eq!(txn.append(), Err(JournalError::SequenceOverflow));
    }
}
