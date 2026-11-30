//! Notification policy: which session events deserve a phone buzz.
//!
//! Upstream notifies on finish / needs-human / failure and stays
//! quiet otherwise (plus its stuck-chat notices). This module is
//! that decision as a pure function: event + policy -> notify or
//! not, with the exact title/body the notifier will send. Keeping
//! the decision pure means the rules are unit-tested, and the shell
//! only executes them.

use serde::{Deserialize, Serialize};

/// Something that happened in a chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionEvent {
    ChatFinished {
        chat: String,
    },
    NeedsHuman {
        chat: String,
        reason: String,
    },
    ChatFailed {
        chat: String,
        error: String,
    },
    /// A turn has been active longer than the stuck threshold.
    ChatStuck {
        chat: String,
        active_secs: u64,
    },
    /// A worker batch completed.
    WorkersDone {
        count: usize,
    },
    /// Progress chatter — never notifies by itself.
    Progress {
        chat: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotifyPolicy {
    /// Master switch.
    pub enabled: bool,
    pub on_finish: bool,
    pub on_needs_human: bool,
    pub on_failure: bool,
    pub on_stuck: bool,
    pub on_workers_done: bool,
    /// A turn active longer than this (seconds) counts as stuck.
    pub stuck_after_secs: u64,
}

impl Default for NotifyPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            on_finish: true,
            on_needs_human: true,
            on_failure: true,
            on_stuck: true,
            on_workers_done: false,
            stuck_after_secs: 600,
        }
    }
}

/// A notification ready to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingNotification {
    pub title: String,
    pub body: String,
}

/// Decide: does this event notify, and with what text?
pub fn decide(policy: &NotifyPolicy, event: &SessionEvent) -> Option<OutgoingNotification> {
    if !policy.enabled {
        return None;
    }
    match event {
        SessionEvent::ChatFinished { chat } if policy.on_finish => Some(OutgoingNotification {
            title: format!("{chat} finished"),
            body: String::new(),
        }),
        SessionEvent::NeedsHuman { chat, reason } if policy.on_needs_human => {
            Some(OutgoingNotification {
                title: format!("{chat} needs you"),
                body: reason.clone(),
            })
        }
        SessionEvent::ChatFailed { chat, error } if policy.on_failure => {
            Some(OutgoingNotification {
                title: format!("{chat} failed"),
                body: error.clone(),
            })
        }
        SessionEvent::ChatStuck { chat, active_secs } if policy.on_stuck => {
            Some(OutgoingNotification {
                title: format!("{chat} looks stuck"),
                body: format!("active for {active_secs}s without finishing"),
            })
        }
        SessionEvent::WorkersDone { count } if policy.on_workers_done => {
            Some(OutgoingNotification {
                title: format!("{count} worker(s) done"),
                body: String::new(),
            })
        }
        _ => None,
    }
}

/// Is a turn that has been active for `active_secs` stuck under
/// this policy?
pub fn is_stuck(policy: &NotifyPolicy, active_secs: u64) -> bool {
    active_secs >= policy.stuck_after_secs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_notify_on_the_big_three() {
        let policy = NotifyPolicy::default();
        assert!(decide(&policy, &SessionEvent::ChatFinished { chat: "A".into() }).is_some());
        assert!(decide(
            &policy,
            &SessionEvent::NeedsHuman {
                chat: "A".into(),
                reason: "approval".into()
            }
        )
        .is_some());
        assert!(decide(
            &policy,
            &SessionEvent::ChatFailed {
                chat: "A".into(),
                error: "boom".into()
            }
        )
        .is_some());
        // Workers-done and progress stay quiet by default.
        assert!(decide(&policy, &SessionEvent::WorkersDone { count: 3 }).is_none());
        assert!(decide(&policy, &SessionEvent::Progress { chat: "A".into() }).is_none());
    }

    #[test]
    fn master_switch_and_toggles_gate() {
        let policy = NotifyPolicy {
            enabled: false,
            ..NotifyPolicy::default()
        };
        assert!(decide(&policy, &SessionEvent::ChatFinished { chat: "A".into() }).is_none());
        let policy = NotifyPolicy {
            on_finish: false,
            ..NotifyPolicy::default()
        };
        assert!(decide(&policy, &SessionEvent::ChatFinished { chat: "A".into() }).is_none());
    }

    #[test]
    fn stuck_threshold_is_policy_driven() {
        let policy = NotifyPolicy::default();
        assert!(!is_stuck(&policy, 599));
        assert!(is_stuck(&policy, 600));
        let note = decide(
            &policy,
            &SessionEvent::ChatStuck {
                chat: "A".into(),
                active_secs: 900,
            },
        )
        .expect("stuck notifies");
        assert!(note.title.contains("stuck"));
    }
}
