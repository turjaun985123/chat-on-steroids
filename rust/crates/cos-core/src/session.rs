//! Goal, Loop and Compact & Resume: the durable-work model.
//!
//! Upstream semantics, kept faithfully:
//! - **Goal** follows unfinished work across chats until it is done.
//! - **Loop** keeps working within the user's brief (modelled here as a
//!   goal whose steps can repeat; the runner lands in a later wave).
//! - **Compact & Resume** carries the session and worker history into a
//!   fresh chat as a [`CompactSnapshot`].
//!
//! None of these grant extra quota or model access; they only organise
//! work the user already asked for.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoalStatus {
    Idle,
    Running,
    Paused,
    /// Waiting on the human (a "step for you" upstream).
    Blocked,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub title: String,
    pub done: bool,
    /// True when only the human can do this step; the app must never
    /// run it, only present it and wait for "done".
    #[serde(default)]
    pub human_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    pub id: String,
    pub chat_id: String,
    pub brief: String,
    pub status: GoalStatus,
    #[serde(default)]
    pub steps: Vec<Step>,
}

impl Goal {
    pub fn new(
        id: impl Into<String>,
        chat_id: impl Into<String>,
        brief: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            chat_id: chat_id.into(),
            brief: brief.into(),
            status: GoalStatus::Idle,
            steps: Vec::new(),
        }
    }

    /// (done, total) step counts for progress display.
    pub fn progress(&self) -> (usize, usize) {
        (
            self.steps.iter().filter(|s| s.done).count(),
            self.steps.len(),
        )
    }

    pub fn is_finished(&self) -> bool {
        matches!(self.status, GoalStatus::Done | GoalStatus::Failed)
    }

    /// A goal with every step done is Done; a goal with an unfinished
    /// human-only step at the head of the queue is Blocked on the human.
    pub fn refresh_status(&mut self) {
        if self.is_finished() {
            return;
        }
        let (done, total) = self.progress();
        if total > 0 && done == total {
            self.status = GoalStatus::Done;
        } else if self
            .steps
            .iter()
            .find(|s| !s.done)
            .is_some_and(|s| s.human_only)
        {
            self.status = GoalStatus::Blocked;
        }
    }
}

impl Goal {
    /// The next unfinished step, if any — what a Goal runner (or the
    /// human, for a human-only step) should do next.
    pub fn next_step(&self) -> Option<&Step> {
        self.steps.iter().find(|s| !s.done)
    }

    /// Mark step `index` done and refresh the goal's status.
    /// Returns false when the index is out of range.
    pub fn mark_step_done(&mut self, index: usize) -> bool {
        match self.steps.get_mut(index) {
            Some(step) => {
                step.done = true;
                self.refresh_status();
                true
            }
            None => false,
        }
    }
}

/// Build a Compact & Resume snapshot from the live pieces: the chat's
/// summary, every worker's (name, summary) and the active goal.
pub fn compact_snapshot(
    chat_id: impl Into<String>,
    summary: impl Into<String>,
    worker_summaries: Vec<(String, String)>,
    goal: Option<Goal>,
) -> CompactSnapshot {
    CompactSnapshot {
        chat_id: chat_id.into(),
        summary: summary.into(),
        worker_summaries,
        goal,
    }
}

/// What Compact & Resume carries into a fresh chat: the session summary
/// plus each worker's summary, so work picks up where it left off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactSnapshot {
    pub chat_id: String,
    pub summary: String,
    #[serde(default)]
    pub worker_summaries: Vec<(String, String)>,
    #[serde(default)]
    pub goal: Option<Goal>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goal_with_steps() -> Goal {
        let mut goal = Goal::new("g1", "c1", "ship it");
        goal.steps = vec![
            Step {
                title: "code".into(),
                done: true,
                human_only: false,
            },
            Step {
                title: "sign the build".into(),
                done: false,
                human_only: true,
            },
        ];
        goal
    }

    #[test]
    fn progress_counts_done_steps() {
        assert_eq!(goal_with_steps().progress(), (1, 2));
    }

    #[test]
    fn human_step_blocks_goal() {
        let mut goal = goal_with_steps();
        goal.refresh_status();
        assert_eq!(goal.status, GoalStatus::Blocked);
    }

    #[test]
    fn all_done_completes_goal() {
        let mut goal = goal_with_steps();
        goal.steps[1].done = true;
        goal.refresh_status();
        assert_eq!(goal.status, GoalStatus::Done);
        assert!(goal.is_finished());
    }

    #[test]
    fn mark_step_done_advances_goal() {
        let mut goal = goal_with_steps();
        assert_eq!(
            goal.next_step().map(|s| s.title.as_str()),
            Some("sign the build")
        );
        assert!(goal.mark_step_done(1));
        assert_eq!(goal.status, GoalStatus::Done);
        assert!(!goal.mark_step_done(99));
    }

    #[test]
    fn compact_snapshot_collects_workers() {
        let snap = compact_snapshot(
            "c9",
            "session summary",
            vec![("alpha".into(), "did x".into())],
            None,
        );
        assert_eq!(snap.chat_id, "c9");
        assert_eq!(snap.worker_summaries.len(), 1);
    }

    #[test]
    fn snapshot_roundtrips_through_json() {
        let snap = CompactSnapshot {
            chat_id: "c1".into(),
            summary: "half-way".into(),
            worker_summaries: vec![("w1".into(), "did x".into())],
            goal: Some(goal_with_steps()),
        };
        let json = serde_json::to_string(&snap).expect("serialise");
        let back: CompactSnapshot = serde_json::from_str(&json).expect("deserialise");
        assert_eq!(snap, back);
    }
}
