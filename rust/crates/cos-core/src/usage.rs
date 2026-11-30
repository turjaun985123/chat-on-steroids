//! Usage accounting.
//!
//! Upstream tracks per-chat usage (`session/usage`, `usage-export`)
//! because ChatGPT Work and Codex share the user's plan limits: the
//! user needs to see what each chat and model consumed. Counts here
//! are recorded from real turn traffic; token figures are ESTIMATES
//! (a labelled chars/4 heuristic) unless a provider reports exact
//! numbers, in which case those are recorded as-is.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Rough token estimate for a text: ~4 chars per token. Always
/// labelled an estimate at the surface that shows it.
pub fn estimate_tokens(text: &str) -> u64 {
    (text.chars().count() as u64).div_ceil(4)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageTotals {
    pub turns: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

impl UsageTotals {
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UsageLedger {
    #[serde(default)]
    by_chat: BTreeMap<String, UsageTotals>,
    #[serde(default)]
    by_model: BTreeMap<String, UsageTotals>,
}

impl UsageLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one exchange: user text in, assistant text out.
    pub fn record_exchange(
        &mut self,
        chat_id: &str,
        model: &str,
        user_text: &str,
        assistant_text: &str,
    ) {
        self.record_exact(
            chat_id,
            model,
            estimate_tokens(user_text),
            estimate_tokens(assistant_text),
        );
    }

    /// Record provider-reported exact token counts.
    pub fn record_exact(&mut self, chat_id: &str, model: &str, input: u64, output: u64) {
        let chat = self.by_chat.entry(chat_id.to_string()).or_default();
        chat.turns += 1;
        chat.input_tokens += input;
        chat.output_tokens += output;
        let mdl = self.by_model.entry(model.to_string()).or_default();
        mdl.turns += 1;
        mdl.input_tokens += input;
        mdl.output_tokens += output;
    }

    pub fn for_chat(&self, chat_id: &str) -> UsageTotals {
        self.by_chat.get(chat_id).cloned().unwrap_or_default()
    }

    pub fn for_model(&self, model: &str) -> UsageTotals {
        self.by_model.get(model).cloned().unwrap_or_default()
    }

    pub fn grand_total(&self) -> UsageTotals {
        let mut total = UsageTotals::default();
        for t in self.by_chat.values() {
            total.turns += t.turns;
            total.input_tokens += t.input_tokens;
            total.output_tokens += t.output_tokens;
        }
        total
    }

    /// CSV export (upstream usage-export), one row per chat.
    pub fn export_csv(&self) -> String {
        let mut out = String::from("chat,turns,input_tokens,output_tokens\n");
        for (chat, t) in &self.by_chat {
            out.push_str(&format!(
                "{},{},{},{}\n",
                chat, t.turns, t.input_tokens, t.output_tokens
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_is_chars_over_four_ceiling() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcde"), 2);
    }

    #[test]
    fn ledger_tracks_chat_and_model() {
        let mut ledger = UsageLedger::new();
        ledger.record_exact("c1", "gpt-a", 100, 50);
        ledger.record_exact("c1", "gpt-a", 10, 5);
        ledger.record_exact("c2", "gpt-b", 7, 3);
        assert_eq!(ledger.for_chat("c1").total_tokens(), 165);
        assert_eq!(ledger.for_chat("c1").turns, 2);
        assert_eq!(ledger.for_model("gpt-b").turns, 1);
        assert_eq!(ledger.grand_total().turns, 3);
    }

    #[test]
    fn csv_export_has_header_and_rows() {
        let mut ledger = UsageLedger::new();
        ledger.record_exchange("c1", "m", "hello world", "hi there friend");
        let csv = ledger.export_csv();
        assert!(csv.starts_with("chat,turns,"));
        assert!(csv.contains("c1,1,"));
    }
}
