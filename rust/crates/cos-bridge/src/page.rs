//! ChatGPT page automation: the plan the extension executes.
//!
//! Upstream's codex machinery drives the ChatGPT web page: find
//! the composer, set the prompt text, click send, watch the
//! response stream, extract the finished answer. The desktop side
//! never touches the DOM itself — it produces a *plan* (ordered
//! steps with selectors and waits) that the extension runs, and it
//! parses the results the extension reports back. Both halves are
//! modelled here as data + pure functions.

use serde::{Deserialize, Serialize};

/// One step of a page-automation plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageStep {
    /// Wait until a selector exists (timeout in ms).
    WaitFor { selector: String, timeout_ms: u64 },
    /// Set a contenteditable/textarea's text and fire input events.
    SetText { selector: String, text: String },
    /// Click an element.
    Click { selector: String },
    /// Wait until the response stops changing for `stable_ms`.
    WaitStable { stable_ms: u64, timeout_ms: u64 },
    /// Read the text of the last matching element.
    ExtractLast { selector: String },
}

/// Selectors for the ChatGPT page, in one place — when the page
/// changes, this table is the single thing to update.
pub mod selectors {
    pub const COMPOSER: &str = "#prompt-textarea";
    pub const SEND_BUTTON: &str = "button[data-testid='send-button']";
    pub const STOP_BUTTON: &str = "button[data-testid='stop-button']";
    pub const ASSISTANT_TURN: &str = "[data-message-author-role='assistant']";
    pub const LOGIN_WALL: &str = "a[href^='/auth/login']";
}

/// Build the standard "send a prompt and read the answer" plan.
pub fn send_and_read_plan(prompt: &str) -> Vec<PageStep> {
    vec![
        PageStep::WaitFor {
            selector: selectors::COMPOSER.to_string(),
            timeout_ms: 15_000,
        },
        PageStep::SetText {
            selector: selectors::COMPOSER.to_string(),
            text: prompt.to_string(),
        },
        PageStep::Click {
            selector: selectors::SEND_BUTTON.to_string(),
        },
        PageStep::WaitStable {
            stable_ms: 1_500,
            timeout_ms: 600_000,
        },
        PageStep::ExtractLast {
            selector: selectors::ASSISTANT_TURN.to_string(),
        },
    ]
}

/// What the extension reports back after running a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageOutcome {
    /// The extracted assistant text.
    Answered { text: String },
    /// A login wall was detected — a human must sign in.
    NeedsLogin,
    /// The page asked for approval/confirmation mid-turn.
    NeedsApproval { prompt: String },
    /// The plan failed at a step, with the reason.
    Failed { step: usize, reason: String },
}

/// Clean extracted page text: collapse 3+ newlines, trim, and drop
/// the known UI chrome lines the page wraps around answers.
pub fn clean_extracted_text(raw: &str) -> String {
    let chrome = ["ChatGPT can make mistakes", "ChatGPT:"];
    let mut out: Vec<&str> = raw
        .lines()
        .map(str::trim_end)
        .filter(|line| !chrome.iter().any(|c| line.contains(c)))
        .collect();
    while out.first().is_some_and(|l| l.trim().is_empty()) {
        out.remove(0);
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    let mut text = out.join("\n");
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }
    text.trim().to_string()
}
