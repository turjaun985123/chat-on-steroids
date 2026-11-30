//! Session operations on the turn record: search, edit-fork,
//! auto-titles, and the continuation decision.
//!
//! These mirror upstream's `session/search`, `session/chat-edits`,
//! `session/title` and `session/continuation` behaviours at the
//! data layer — pure functions over the turn log, so every rule is
//! unit-testable without a browser.

use crate::session::{Goal, GoalStatus};
use crate::turns::{Role, TurnLog};

/// Indices of turns whose text contains `query` (case-insensitive).
pub fn search_turns(log: &TurnLog, query: &str) -> Vec<usize> {
    let needle = query.to_lowercase();
    if needle.trim().is_empty() {
        return Vec::new();
    }
    log.turns
        .iter()
        .filter(|t| t.text.to_lowercase().contains(&needle))
        .map(|t| t.index)
        .collect()
}

/// Edit a turn and fork the conversation there: everything after
/// the edited turn is dropped (upstream chat-edits semantics — the
/// old continuation belongs to the old text). Returns how many
/// turns were removed, or None when the index does not exist.
pub fn edit_turn_fork(
    log: &mut TurnLog,
    index: usize,
    new_text: impl Into<String>,
) -> Option<usize> {
    let turn = log.turns.get_mut(index)?;
    turn.text = new_text.into();
    let removed = log.turns.len() - (index + 1);
    log.turns.truncate(index + 1);
    log.branches.retain(|b| b.turn_index <= index);
    log.bookmarks.retain(|&b| b <= index);
    Some(removed)
}

/// Auto-title from the first user turn: the first six words,
/// hard-capped at 48 characters, ellipsis when cut.
pub fn generate_title(log: &TurnLog) -> String {
    let Some(first) = log.turns.iter().find(|t| t.role == Role::User) else {
        return "Untitled chat".to_string();
    };
    let words: Vec<&str> = first.text.split_whitespace().take(6).collect();
    let mut title = words.join(" ");
    if title.chars().count() > 48 {
        title = title.chars().take(45).collect::<String>() + "…";
    } else if first.text.split_whitespace().count() > 6 {
        title.push('…');
    }
    if title.is_empty() {
        "Untitled chat".to_string()
    } else {
        title
    }
}

/// What should happen next in a goal-driven chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextAction {
    /// Run this goal step (its index in the goal).
    Continue { step: usize },
    /// A human-only step is next; the agent must wait.
    BlockedHuman { step: usize },
    /// The last turn is a tool result the assistant has not answered.
    AnswerToolResult,
    /// Nothing to do: goal finished or no goal and conversation idle.
    Idle,
}

/// The continuation decision (upstream `session/continuation`):
/// tool results are answered first, then the goal's next open step
/// drives — unless it is human-only, which blocks by design.
pub fn next_action(goal: Option<&Goal>, log: &TurnLog) -> NextAction {
    if let Some(last) = log.turns.last() {
        if last.role == Role::Tool {
            return NextAction::AnswerToolResult;
        }
    }
    if let Some(goal) = goal {
        if goal.status != GoalStatus::Done {
            if let Some(step) = goal.next_step() {
                let index = goal.steps.iter().position(|s| !s.done).unwrap_or(0);
                if step.human_only {
                    return NextAction::BlockedHuman { step: index };
                }
                return NextAction::Continue { step: index };
            }
        }
    }
    NextAction::Idle
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Step;
    use crate::turns::Role;

    fn sample() -> TurnLog {
        let mut log = TurnLog::new("c1");
        log.record(Role::User, "Fix the Login Bug in the auth module");
        log.record(Role::Assistant, "Looking at the login code now");
        log.record_tool(
            Role::Tool,
            "test output: login fails",
            Some("shell_run".into()),
        );
        log
    }

    #[test]
    fn search_is_case_insensitive() {
        let log = sample();
        assert_eq!(search_turns(&log, "login"), vec![0, 1, 2]);
        assert_eq!(search_turns(&log, "LOGIN"), vec![0, 1, 2]);
        assert!(search_turns(&log, "missing").is_empty());
        assert!(search_turns(&log, "  ").is_empty());
    }

    #[test]
    fn edit_forks_and_drops_tail() {
        let mut log = sample();
        log.toggle_bookmark(2);
        let removed = edit_turn_fork(&mut log, 0, "Different task entirely");
        assert_eq!(removed, Some(2));
        assert_eq!(log.turns.len(), 1);
        assert_eq!(log.turns[0].text, "Different task entirely");
        assert!(log.bookmarks.is_empty());
        assert_eq!(edit_turn_fork(&mut log, 9, "x"), None);
    }

    #[test]
    fn title_uses_first_user_words() {
        assert_eq!(generate_title(&sample()), "Fix the Login Bug in the…");
        assert_eq!(generate_title(&TurnLog::new("x")), "Untitled chat");
    }

    #[test]
    fn continuation_prioritizes_tool_results_then_goal() {
        let mut goal = Goal::new("g", "c1", "brief");
        goal.steps = vec![
            Step {
                title: "auto".into(),
                done: false,
                human_only: false,
            },
            Step {
                title: "human".into(),
                done: false,
                human_only: true,
            },
        ];
        // Last turn is a tool result -> answer it first.
        assert_eq!(
            next_action(Some(&goal), &sample()),
            NextAction::AnswerToolResult
        );
        let mut log = sample();
        log.record(Role::Assistant, "answered");
        assert_eq!(
            next_action(Some(&goal), &log),
            NextAction::Continue { step: 0 }
        );
        goal.steps[0].done = true;
        assert_eq!(
            next_action(Some(&goal), &log),
            NextAction::BlockedHuman { step: 1 }
        );
        goal.status = GoalStatus::Done;
        assert_eq!(next_action(Some(&goal), &log), NextAction::Idle);
    }
}
