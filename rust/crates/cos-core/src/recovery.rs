//! Recovery log and stuck-chat diagnosis.
//!
//! Upstream keeps a durable record of what each chat was doing, so
//! when a chat gets stuck one row can say why: since when, how often
//! recovery was tried, and every step it took. This module is that
//! record — an append-only JSONL event log — plus the diagnosis rules
//! that read it.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryEvent {
    pub ts_unix: u64,
    pub kind: String,
    pub detail: String,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// An append-only JSONL event log at a fixed path.
#[derive(Debug, Clone)]
pub struct RecoveryLog {
    path: PathBuf,
}

impl RecoveryLog {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn record(&self, kind: &str, detail: &str) -> std::io::Result<()> {
        let event = RecoveryEvent {
            ts_unix: now_unix(),
            kind: kind.to_string(),
            detail: detail.to_string(),
        };
        let line = serde_json::to_string(&event)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(file, "{line}")
    }

    /// All events, oldest first. Unparseable lines are skipped, so a
    /// torn final write never loses the whole history.
    pub fn events(&self) -> Vec<RecoveryEvent> {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }
}

/// One-line diagnosis of a stuck chat from its events, if it is stuck:
/// - a tool call that started but never finished,
/// - or an unfinished run whose last event is an error.
pub fn diagnose(events: &[RecoveryEvent]) -> Option<String> {
    let started = events.iter().filter(|e| e.kind == "tool_started").count();
    let finished = events.iter().filter(|e| e.kind == "tool_finished").count();
    if started > finished {
        return Some(format!(
            "{} tool call(s) started but never finished",
            started - finished
        ));
    }
    if let Some(last) = events.last() {
        if last.kind == "error" {
            return Some(format!("last step failed: {}", last.detail));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, detail: &str) -> RecoveryEvent {
        RecoveryEvent {
            ts_unix: 1,
            kind: kind.into(),
            detail: detail.into(),
        }
    }

    #[test]
    fn log_roundtrips_events() {
        let path =
            std::env::temp_dir().join(format!("cos-recovery-test-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let log = RecoveryLog::open(&path);
        log.record("chat_started", "c1").expect("record 1");
        log.record("tool_started", "fs_read").expect("record 2");
        let events = log.events();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].kind, "tool_started");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn diagnose_flags_unfinished_tool_call() {
        let events = vec![
            ev("tool_started", "a"),
            ev("tool_started", "b"),
            ev("tool_finished", "a"),
        ];
        let reason = diagnose(&events).expect("stuck");
        assert!(reason.contains("never finished"));
    }

    #[test]
    fn diagnose_flags_trailing_error_and_passes_clean_logs() {
        let bad = vec![ev("chat_started", "c1"), ev("error", "tunnel closed")];
        assert!(diagnose(&bad).unwrap().contains("tunnel closed"));
        let good = vec![
            ev("tool_started", "a"),
            ev("tool_finished", "a"),
            ev("chat_finished", "c1"),
        ];
        assert_eq!(diagnose(&good), None);
    }
}
