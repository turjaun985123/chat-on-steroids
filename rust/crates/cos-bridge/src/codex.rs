//! Codex-side session machinery: how prompts get to ChatGPT and how
//! a turn's life is tracked.
//!
//! Upstream's `codex` + `cos-browser` areas (8,086 lines) drive the
//! ChatGPT web app through the extension: prompts are queued, sent,
//! streamed, and either finish, block on the human, or fail — and
//! the app must never lose track of which. This module is that
//! state machinery as pure, testable logic:
//!
//! - [`TurnTracker`]: the turn state machine with validated
//!   transitions (an illegal jump is an error, never a silent state).
//! - [`OutboundQueue`]: prompts waiting to be sent, FIFO, deduped.
//! - [`route_message`]: extension messages → typed routes, extending
//!   the native-messaging kinds with chat-state reports and send
//!   requests from the page.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;

/// Life of one assistant turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TurnState {
    Idle,
    Composing,
    Streaming,
    AwaitingApproval,
    Done,
    Blocked,
    Failed,
}

/// Tracks one chat's current turn. Transitions are validated:
/// e.g. a turn cannot finish before it streams, and a finished
/// turn can only be left by beginning a new one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnTracker {
    pub chat_id: String,
    pub state: TurnState,
    pub turns_completed: u64,
    #[serde(default)]
    pub block_reason: Option<String>,
}

impl TurnTracker {
    pub fn new(chat_id: impl Into<String>) -> Self {
        Self {
            chat_id: chat_id.into(),
            state: TurnState::Idle,
            turns_completed: 0,
            block_reason: None,
        }
    }

    fn go(&mut self, from: &[TurnState], to: TurnState) -> Result<(), String> {
        if from.contains(&self.state) {
            self.state = to;
            Ok(())
        } else {
            Err(format!(
                "illegal turn transition: {:?} -> {:?}",
                self.state, to
            ))
        }
    }

    pub fn begin(&mut self) -> Result<(), String> {
        self.go(
            &[
                TurnState::Idle,
                TurnState::Done,
                TurnState::Blocked,
                TurnState::Failed,
            ],
            TurnState::Composing,
        )?;
        self.block_reason = None;
        Ok(())
    }

    pub fn mark_streaming(&mut self) -> Result<(), String> {
        self.go(&[TurnState::Composing], TurnState::Streaming)
    }

    pub fn mark_awaiting_approval(&mut self) -> Result<(), String> {
        self.go(
            &[TurnState::Streaming, TurnState::Composing],
            TurnState::AwaitingApproval,
        )
    }

    pub fn resume_streaming(&mut self) -> Result<(), String> {
        self.go(&[TurnState::AwaitingApproval], TurnState::Streaming)
    }

    pub fn finish(&mut self) -> Result<(), String> {
        self.go(
            &[TurnState::Streaming, TurnState::AwaitingApproval],
            TurnState::Done,
        )?;
        self.turns_completed += 1;
        Ok(())
    }

    pub fn block(&mut self, reason: impl Into<String>) -> Result<(), String> {
        self.go(
            &[
                TurnState::Composing,
                TurnState::Streaming,
                TurnState::AwaitingApproval,
            ],
            TurnState::Blocked,
        )?;
        self.block_reason = Some(reason.into());
        Ok(())
    }

    pub fn fail(&mut self, reason: impl Into<String>) -> Result<(), String> {
        self.go(
            &[
                TurnState::Composing,
                TurnState::Streaming,
                TurnState::AwaitingApproval,
            ],
            TurnState::Failed,
        )?;
        self.block_reason = Some(reason.into());
        Ok(())
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.state,
            TurnState::Composing | TurnState::Streaming | TurnState::AwaitingApproval
        )
    }
}

/// A prompt waiting to be sent to a chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboundPrompt {
    pub id: String,
    pub chat_id: String,
    pub text: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

/// FIFO queue of outbound prompts. Ids are unique: re-enqueueing an
/// existing id is refused so a retry can never double-send.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutboundQueue {
    #[serde(default)]
    queue: VecDeque<OutboundPrompt>,
}

impl OutboundQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue(&mut self, prompt: OutboundPrompt) -> bool {
        if self.queue.iter().any(|p| p.id == prompt.id) {
            return false;
        }
        self.queue.push_back(prompt);
        true
    }

    pub fn peek(&self) -> Option<&OutboundPrompt> {
        self.queue.front()
    }

    pub fn dequeue(&mut self) -> Option<OutboundPrompt> {
        self.queue.pop_front()
    }

    /// Remove a queued prompt (user cancelled before send).
    pub fn cancel(&mut self, id: &str) -> bool {
        if let Some(pos) = self.queue.iter().position(|p| p.id == id) {
            self.queue.remove(pos);
            return true;
        }
        false
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// A typed extension message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Ping,
    Pair { code: String },
    Event { name: String },
    ChatState { chat_id: String, state: String },
    SendRequest { prompt: OutboundPrompt },
    Unknown { kind: String },
}

/// Route one extension message. Extends the native-messaging kinds:
/// `chat_state` reports what the page observes; `send_request`
/// carries a full outbound prompt.
pub fn route_message(message: &Value) -> Route {
    let kind = message.get("kind").and_then(Value::as_str).unwrap_or("");
    match kind {
        "ping" => Route::Ping,
        "pair" => Route::Pair {
            code: message
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        },
        "event" => Route::Event {
            name: message
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        },
        "chat_state" => Route::ChatState {
            chat_id: message
                .get("chatId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            state: message
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        },
        "send_request" => Route::SendRequest {
            prompt: OutboundPrompt {
                id: message
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                chat_id: message
                    .get("chatId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                text: message
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                model: message
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                effort: message
                    .get("effort")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            },
        },
        other => Route::Unknown {
            kind: other.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn turn_lifecycle_is_validated() {
        let mut t = TurnTracker::new("c1");
        assert!(t.finish().is_err()); // cannot finish from Idle
        t.begin().expect("begin");
        assert!(t.finish().is_err()); // cannot finish before streaming
        t.mark_streaming().expect("stream");
        t.mark_awaiting_approval().expect("approval");
        assert!(t.is_active());
        t.resume_streaming().expect("resume");
        t.finish().expect("finish");
        assert_eq!(t.turns_completed, 1);
        t.begin().expect("next turn");
        t.block("needs login").expect("block");
        assert_eq!(t.block_reason.as_deref(), Some("needs login"));
        assert!(!t.is_active());
    }

    #[test]
    fn queue_is_fifo_and_deduped() {
        let mut q = OutboundQueue::new();
        let p1 = OutboundPrompt {
            id: "1".into(),
            chat_id: "c".into(),
            text: "a".into(),
            model: None,
            effort: None,
        };
        let p2 = OutboundPrompt {
            id: "2".into(),
            chat_id: "c".into(),
            text: "b".into(),
            model: None,
            effort: None,
        };
        assert!(q.enqueue(p1.clone()));
        assert!(!q.enqueue(p1)); // duplicate id refused
        assert!(q.enqueue(p2));
        assert_eq!(q.dequeue().map(|p| p.id), Some("1".into()));
        assert!(q.cancel("2"));
        assert!(q.is_empty());
    }

    #[test]
    fn routes_extension_messages() {
        assert_eq!(route_message(&json!({ "kind": "ping" })), Route::Ping);
        assert_eq!(
            route_message(&json!({ "kind": "chat_state", "chatId": "c9", "state": "streaming" })),
            Route::ChatState {
                chat_id: "c9".into(),
                state: "streaming".into()
            }
        );
        match route_message(
            &json!({ "kind": "send_request", "id": "x", "chatId": "c9", "text": "hi", "model": "gpt" }),
        ) {
            Route::SendRequest { prompt } => {
                assert_eq!(prompt.text, "hi");
                assert_eq!(prompt.model.as_deref(), Some("gpt"));
            }
            other => panic!("unexpected route: {other:?}"),
        }
        assert_eq!(
            route_message(&json!({ "kind": "nope" })),
            Route::Unknown {
                kind: "nope".into()
            }
        );
    }
}
