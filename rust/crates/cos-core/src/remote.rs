//! Remote control: steering the desktop app from a phone.
//!
//! Upstream's remote feature (src/main/remote) pairs a phone with a
//! short-lived code and then accepts a small, fixed command
//! vocabulary — never free-form shell. This module is that model:
//! the pairing session lifecycle and the command allowlist parser.
//! Crucially, approval-shaped commands are *requests* the desktop
//! confirms; the parser only classifies them.

use serde::{Deserialize, Serialize};

/// A command a paired phone may send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteCommand {
    /// "Where is everything?" — the app answers with a digest.
    Status,
    /// Pause the active goal/loop.
    Pause,
    /// Resume it.
    Resume,
    /// Approve the pending action with this id (desktop confirms).
    Approve { id: String },
    /// Deny the pending action with this id.
    Deny { id: String },
    /// Mark a human-only step done.
    StepDone { index: usize },
    /// Anything else — rejected by design.
    Unknown { text: String },
}

/// Parse one line of phone input into the allowlist.
/// Accepts "/status", "status", "approve abc123", "done 2", ...
pub fn parse_remote_command(input: &str) -> RemoteCommand {
    let text = input.trim().trim_start_matches('/').trim();
    let mut parts = text.splitn(2, char::is_whitespace);
    let verb = parts.next().unwrap_or("").to_lowercase();
    let rest = parts.next().unwrap_or("").trim().to_string();
    match verb.as_str() {
        "status" => RemoteCommand::Status,
        "pause" => RemoteCommand::Pause,
        "resume" => RemoteCommand::Resume,
        "approve" if !rest.is_empty() => RemoteCommand::Approve { id: rest },
        "deny" if !rest.is_empty() => RemoteCommand::Deny { id: rest },
        "done" => match rest.parse::<usize>() {
            Ok(index) => RemoteCommand::StepDone { index },
            Err(_) => RemoteCommand::Unknown { text: text.to_string() },
        },
        _ => RemoteCommand::Unknown { text: text.to_string() },
    }
}

/// Lifecycle of a phone pairing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PairingState {
    /// Code issued, phone not yet connected.
    Waiting,
    /// Phone connected and verified.
    Paired,
    /// Code expired unused.
    Expired,
    /// Pairing revoked from the desktop.
    Revoked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteSession {
    pub code: String,
    pub state: PairingState,
    /// Unix seconds when the code stops working.
    pub expires_at: u64,
}

impl RemoteSession {
    pub fn new(code: impl Into<String>, now: u64, ttl_secs: u64) -> Self {
        Self {
            code: code.into(),
            state: PairingState::Waiting,
            expires_at: now + ttl_secs,
        }
    }

    /// Try to pair with `code` at time `now`.
    pub fn try_pair(&mut self, code: &str, now: u64) -> bool {
        if self.state != PairingState::Waiting {
            return false;
        }
        if now > self.expires_at {
            self.state = PairingState::Expired;
            return false;
        }
        if code == self.code {
            self.state = PairingState::Paired;
            true
        } else {
            false
        }
    }

    pub fn revoke(&mut self) {
        self.state = PairingState::Revoked;
    }

    /// May this session accept commands at `now`?
    pub fn accepts_commands(&self, now: u64) -> bool {
        self.state == PairingState::Paired && now <= self.expires_at + 86_400
    }
}
