//! The Loop runner: how a Goal advances on its own.
//!
//! Upstream's Loop keeps working within the user's brief: run the
//! next step, and on failure retry with backoff instead of either
//! spinning or giving up silently. This module is that decision
//! engine as pure logic — given the goal and the attempt history it
//! says exactly one of: run this step, wait for the human, back off
//! for N seconds, or stop (done / failed). The shell executes the
//! decision; the policy lives here where it can be reasoned about.

use crate::session::{Goal, GoalStatus};

/// Retry policy for a failing step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Attempts per step before the step is declared failed.
    pub max_attempts: u32,
    /// First backoff, seconds; doubles each attempt.
    pub base_backoff_secs: u64,
    /// Backoff never exceeds this, seconds.
    pub max_backoff_secs: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            base_backoff_secs: 5,
            max_backoff_secs: 120,
        }
    }
}

impl RetryPolicy {
    /// Backoff before attempt `attempt` (1-based: the wait after
    /// the first failure is the base, doubling after that, capped).
    pub fn backoff_secs(&self, attempt: u32) -> u64 {
        if attempt == 0 {
            return 0;
        }
        let shift = attempt.saturating_sub(1).min(20);
        let secs = self.base_backoff_secs.saturating_mul(1u64 << shift);
        secs.min(self.max_backoff_secs)
    }
}

/// What the runner should do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopAction {
    /// Run goal step `index` (attempt `attempt`, 1-based).
    RunStep { index: usize, attempt: u32 },
    /// The head step is human-only: present it and wait.
    WaitHuman { index: usize },
    /// A step failed but has attempts left: wait, then retry.
    Backoff { index: usize, wait_secs: u64 },
    /// Every step is done.
    Done,
    /// A step exhausted its attempts; the goal is failed.
    Failed { index: usize },
    /// The goal is paused/finished externally; do nothing.
    Idle,
}

/// Decide the next action from the goal's state and how many times
/// the head step has already been attempted (`attempts_on_head`).
pub fn next_action(goal: &Goal, attempts_on_head: u32, policy: &RetryPolicy) -> LoopAction {
    match goal.status {
        GoalStatus::Done => return LoopAction::Done,
        GoalStatus::Failed | GoalStatus::Paused => return LoopAction::Idle,
        _ => {}
    }
    let Some((index, step)) = goal
        .steps
        .iter()
        .enumerate()
        .find(|(_, s)| !s.done)
    else {
        return LoopAction::Done;
    };
    if step.human_only {
        return LoopAction::WaitHuman { index };
    }
    if attempts_on_head == 0 {
        return LoopAction::RunStep { index, attempt: 1 };
    }
    if attempts_on_head >= policy.max_attempts {
        return LoopAction::Failed { index };
    }
    LoopAction::Backoff {
        index,
        wait_secs: policy.backoff_secs(attempts_on_head),
    }
}

/// After a backoff, the retry itself.
pub fn retry_action(index: usize, attempts_on_head: u32) -> LoopAction {
    LoopAction::RunStep {
        index,
        attempt: attempts_on_head + 1,
    }
}
