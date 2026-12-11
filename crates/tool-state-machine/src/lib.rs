//! Database-agnostic tool execution lifecycle state machine.
//!
//! This package defines the lifecycle vocabulary and legal transitions only.
//! Persistence, scheduling, runtime execution, and result envelopes belong to
//! adapters and application orchestration layers.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Tool execution lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunState {
    /// Accepted and waiting for scheduling.
    Queued,
    /// No eligible runner is currently available.
    WaitingForRunner,
    /// Runner is available and runtime preparation is in progress.
    Preparing,
    /// The tool execution is active.
    Running,
    /// Execution completed successfully.
    Succeeded,
    /// Execution failed.
    Failed,
    /// Execution exceeded its time budget.
    TimedOut,
    /// Execution was cancelled.
    Cancelled,
}

impl RunState {
    /// Whether the state is terminal.
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Failed | Self::TimedOut | Self::Cancelled
        )
    }
}

/// All legal lifecycle transitions (initial creation is not a transition).
pub const LEGAL_TRANSITIONS: [(RunState, RunState); 11] = [
    (RunState::Queued, RunState::Preparing),
    (RunState::Queued, RunState::WaitingForRunner),
    (RunState::WaitingForRunner, RunState::Preparing),
    (RunState::WaitingForRunner, RunState::Cancelled),
    (RunState::Preparing, RunState::Running),
    (RunState::Preparing, RunState::Failed),
    (RunState::Preparing, RunState::WaitingForRunner),
    (RunState::Running, RunState::Succeeded),
    (RunState::Running, RunState::Failed),
    (RunState::Running, RunState::TimedOut),
    (RunState::Running, RunState::Cancelled),
];

/// Check whether a transition is permitted. Terminal states cannot transition.
pub fn is_legal(from: RunState, to: RunState) -> bool {
    !from.is_terminal()
        && from != to
        && LEGAL_TRANSITIONS
            .iter()
            .any(|&(source, target)| source == from && target == to)
}

/// Whether cooperative cancellation may be requested in the given state.
pub const fn cancel_requestable(state: RunState) -> bool {
    matches!(state, RunState::Running | RunState::WaitingForRunner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_declared_transitions_are_legal() {
        assert_eq!(LEGAL_TRANSITIONS.len(), 11);
        for (from, to) in LEGAL_TRANSITIONS {
            assert!(is_legal(from, to));
        }
    }

    #[test]
    fn terminal_states_are_absorbing() {
        for terminal in [
            RunState::Succeeded,
            RunState::Failed,
            RunState::TimedOut,
            RunState::Cancelled,
        ] {
            for target in [
                RunState::Queued,
                RunState::WaitingForRunner,
                RunState::Preparing,
                RunState::Running,
                RunState::Succeeded,
                RunState::Failed,
                RunState::TimedOut,
                RunState::Cancelled,
            ] {
                assert!(!is_legal(terminal, target));
            }
        }
    }

    #[test]
    fn cancellation_is_only_requestable_while_running_or_waiting() {
        assert!(cancel_requestable(RunState::Running));
        assert!(cancel_requestable(RunState::WaitingForRunner));
        assert!(!cancel_requestable(RunState::Queued));
        assert!(!cancel_requestable(RunState::Preparing));
        assert!(!cancel_requestable(RunState::Succeeded));
    }
}
