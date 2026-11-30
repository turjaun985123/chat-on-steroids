//! Summarisation and handoff: how a long chat becomes a fresh one.
//!
//! Upstream's Compact flow summarises the session, then hands the
//! summary to a new chat as a structured prompt (`session/summarize`,
//! `session/handoff-prompt`, `session/resume-gate`). The summariser
//! here is deterministic and extractive — it scores the chat's own
//! sentences by term frequency and keeps the strongest, in order —
//! so it works offline and its output is reproducible in tests.
//! A provider-written summary can replace it behind the same shape.

use crate::session::{CompactSnapshot, GoalStatus};
use crate::turns::{Role, Turn};
use std::collections::HashMap;

const STOPWORDS: [&str; 20] = [
    "the", "a", "an", "and", "or", "of", "to", "in", "is", "it", "for", "on", "with", "as", "at",
    "by", "this", "that", "be", "are",
];

fn sentences_of(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        current.push(ch);
        if matches!(ch, '.' | '!' | '?' | '\n') {
            let s = current.trim().to_string();
            if s.len() > 12 {
                out.push(s);
            }
            current = String::new();
        }
    }
    let tail = current.trim().to_string();
    if tail.len() > 12 {
        out.push(tail);
    }
    out
}

fn word_freq(sentences: &[String]) -> HashMap<String, usize> {
    let mut freq = HashMap::new();
    for s in sentences {
        for word in s.split(|c: char| !c.is_alphanumeric()) {
            let w = word.to_lowercase();
            if w.len() > 2 && !STOPWORDS.contains(&w.as_str()) {
                *freq.entry(w).or_insert(0) += 1;
            }
        }
    }
    freq
}

/// Extractive summary of a turn list: the `max_sentences`
/// highest-scoring sentences, restored to conversation order.
/// The user's first message is always kept — it states the task.
pub fn summarize_turns(turns: &[Turn], max_sentences: usize) -> String {
    if turns.is_empty() || max_sentences == 0 {
        return String::new();
    }
    let mut sentences: Vec<(usize, String)> = Vec::new();
    for turn in turns {
        for s in sentences_of(&turn.text) {
            sentences.push((turn.index, s));
        }
    }
    if sentences.is_empty() {
        return String::new();
    }
    let freq = word_freq(&sentences.iter().map(|(_, s)| s.clone()).collect::<Vec<_>>());
    let mut scored: Vec<(usize, usize, &String)> = sentences
        .iter()
        .enumerate()
        .map(|(pos, (_, s))| {
            let score: usize = s
                .split(|c: char| !c.is_alphanumeric())
                .map(|w| freq.get(&w.to_lowercase()).copied().unwrap_or(0))
                .sum();
            (score, pos, s)
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut chosen: Vec<(usize, &String)> = scored
        .iter()
        .take(max_sentences)
        .map(|(_, pos, s)| (*pos, *s))
        .collect();

    // Always keep the opening user sentence (the task statement).
    if let Some(first_user) = turns.iter().find(|t| t.role == Role::User) {
        if let Some(first_sentence) = sentences_of(&first_user.text).first().cloned() {
            if let Some((pos, _)) = sentences
                .iter()
                .enumerate()
                .find(|(_, (_, sent))| sent == &first_sentence)
            {
                if !chosen.iter().any(|(p, _)| *p == pos) {
                    chosen.push((pos, &sentences[pos].1));
                }
            }
        }
    }
    chosen.sort_by_key(|(pos, _)| *pos);
    chosen
        .iter()
        .map(|(_, s)| s.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The structured prompt a fresh chat starts from after Compact:
/// task, summary, worker results, goal state, next step.
pub fn handoff_prompt(snapshot: &CompactSnapshot) -> String {
    let mut out = String::from("Continue this work in a fresh chat.\n");
    out.push_str(&format!("\n## Summary so far\n{}\n", snapshot.summary));
    if !snapshot.worker_summaries.is_empty() {
        out.push_str("\n## Worker results\n");
        for (name, summary) in &snapshot.worker_summaries {
            out.push_str(&format!("- **{name}**: {summary}\n"));
        }
    }
    if let Some(goal) = &snapshot.goal {
        out.push_str(&format!(
            "\n## Goal\n{} (status: {:?})\n",
            goal.brief, goal.status
        ));
        for (i, step) in goal.steps.iter().enumerate() {
            let mark = if step.done { "x" } else { " " };
            out.push_str(&format!("- [{mark}] {}. {}\n", i + 1, step.title));
        }
        if let Some(next) = goal.next_step() {
            out.push_str(&format!("\nNext step: {}\n", next.title));
        }
    }
    out
}

/// Resume gate: may this snapshot seed a new chat? A finished goal
/// or an empty summary blocks the resume, with the reason — upstream
/// gates resume instead of silently starting from nothing.
pub fn resume_allowed(snapshot: &CompactSnapshot) -> Result<(), String> {
    if snapshot.summary.trim().is_empty() {
        return Err("nothing to resume: the snapshot has no summary".to_string());
    }
    if let Some(goal) = &snapshot.goal {
        if goal.status == GoalStatus::Done {
            return Err("goal already done: nothing left to resume".to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Goal;
    use crate::turns::TurnLog;

    fn sample_turns() -> Vec<Turn> {
        let mut log = TurnLog::new("c1");
        log.record(Role::User, "Fix the login bug in the auth module please.");
        log.record(
            Role::Assistant,
            "The login bug is in the session token check. The token check \
             compares expiry wrongly. Weather is nice today. I will fix \
             the token expiry comparison in the auth module.",
        );
        log.turns.clone()
    }

    #[test]
    fn summary_keeps_task_and_key_sentence() {
        let summary = summarize_turns(&sample_turns(), 2);
        assert!(summary.contains("Fix the login bug"));
        assert!(summary.contains("token"));
        assert!(!summary.contains("Weather"));
    }

    #[test]
    fn empty_inputs_summarize_to_empty() {
        assert_eq!(summarize_turns(&[], 3), "");
        assert_eq!(summarize_turns(&sample_turns(), 0), "");
    }

    #[test]
    fn handoff_prompt_has_sections_and_next_step() {
        let mut goal = Goal::new("g1", "c1", "ship the fix");
        goal.steps = vec![
            crate::session::Step {
                title: "write patch".into(),
                done: true,
                human_only: false,
            },
            crate::session::Step {
                title: "run tests".into(),
                done: false,
                human_only: false,
            },
        ];
        let snap = crate::session::compact_snapshot(
            "c1",
            "half done",
            vec![("alpha".into(), "patched auth".into())],
            Some(goal),
        );
        let prompt = handoff_prompt(&snap);
        assert!(prompt.contains("## Summary so far"));
        assert!(prompt.contains("**alpha**"));
        assert!(prompt.contains("Next step: run tests"));
    }

    #[test]
    fn resume_gate_blocks_empty_and_done() {
        let empty = crate::session::compact_snapshot("c1", "  ", vec![], None);
        assert!(resume_allowed(&empty).is_err());
        let mut goal = Goal::new("g", "c1", "b");
        goal.status = GoalStatus::Done;
        let done = crate::session::compact_snapshot("c1", "summary", vec![], Some(goal));
        assert!(resume_allowed(&done).is_err());
        let ok = crate::session::compact_snapshot("c1", "summary", vec![], None);
        assert!(resume_allowed(&ok).is_ok());
    }
}
