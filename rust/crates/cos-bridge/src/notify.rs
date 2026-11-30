//! Phone notifications and remote commands.
//!
//! Two channels, both user-owned:
//! - **ntfy**: POST to a topic on an ntfy server (default ntfy.sh).
//! - **Telegram**: the user's own bot, created with @BotFather.
//!
//! A notification fires when a chat finishes, needs the human, or
//! fails. From Telegram the user can also send commands — `/status`,
//! `/stop`, `/pause`, `/deny` — and that list is deliberately closed:
//! **approving something remotely is impossible by design**, so the
//! parser maps `/allow` (and anything unknown) to `Forbidden` /
//! `Unknown`, never to an approval.

use serde_json::json;

/// Something that can deliver a phone notification.
pub trait Notifier {
    fn notify(&self, title: &str, body: &str) -> Result<(), String>;
}

/// ntfy channel: a topic on a server.
pub struct NtfyNotifier {
    pub server: String,
    pub topic: String,
    /// When false, only the title is sent — chat names and answers
    /// stay on the machine (upstream privacy toggle).
    pub include_details: bool,
}

impl NtfyNotifier {
    pub fn new(topic: impl Into<String>) -> Self {
        Self {
            server: "https://ntfy.sh".to_string(),
            topic: topic.into(),
            include_details: false,
        }
    }

    pub fn endpoint(&self) -> String {
        format!("{}/{}", self.server.trim_end_matches('/'), self.topic)
    }
}

impl Notifier for NtfyNotifier {
    fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        let text = if self.include_details { body } else { "" };
        ureq::post(&self.endpoint())
            .set("Title", title)
            .send_string(text)
            .map_err(|e| format!("ntfy failed: {e}"))?;
        Ok(())
    }
}

/// Telegram channel: the user's own bot talking to one chat.
pub struct TelegramNotifier {
    pub bot_token: String,
    pub chat_id: String,
    pub include_details: bool,
}

impl TelegramNotifier {
    pub fn endpoint(&self) -> String {
        format!("https://api.telegram.org/bot{}/sendMessage", self.bot_token)
    }
}

impl Notifier for TelegramNotifier {
    fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        let text = if self.include_details {
            format!("{title}\n{body}")
        } else {
            title.to_string()
        };
        ureq::post(&self.endpoint())
            .send_json(json!({ "chat_id": self.chat_id, "text": text }))
            .map_err(|e| format!("telegram failed: {e}"))?;
        Ok(())
    }
}

/// What a Telegram message asks the app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteCommand {
    Status,
    Stop,
    Pause,
    Deny,
    /// Remote approval is forbidden by design.
    Forbidden,
    Unknown,
}

/// Parse a Telegram message into a command. The grammar is closed:
/// only the four listed commands exist.
pub fn parse_remote_command(text: &str) -> RemoteCommand {
    let first = text.split_whitespace().next().unwrap_or("");
    match first {
        "/status" => RemoteCommand::Status,
        "/stop" => RemoteCommand::Stop,
        "/pause" => RemoteCommand::Pause,
        "/deny" => RemoteCommand::Deny,
        "/allow" | "/approve" | "/yes" => RemoteCommand::Forbidden,
        _ => RemoteCommand::Unknown,
    }
}

/// One incoming Telegram update, already command-parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelegramUpdate {
    pub update_id: u64,
    pub chat_id: String,
    pub text: String,
    pub command: RemoteCommand,
}

/// Parse a Telegram `getUpdates` response body into updates.
/// Non-message updates and malformed entries are skipped, never
/// fatal — the steering loop must survive whatever Telegram sends.
pub fn parse_telegram_updates(body: &str) -> Vec<TelegramUpdate> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(results) = value.get("result").and_then(|r| r.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in results {
        let Some(update_id) = item.get("update_id").and_then(|v| v.as_u64()) else {
            continue;
        };
        let Some(message) = item.get("message") else {
            continue;
        };
        let Some(text) = message.get("text").and_then(|v| v.as_str()) else {
            continue;
        };
        let chat_id = message
            .get("chat")
            .and_then(|c| c.get("id"))
            .map(|id| id.to_string())
            .unwrap_or_default();
        out.push(TelegramUpdate {
            update_id,
            chat_id,
            text: text.to_string(),
            command: parse_remote_command(text),
        });
    }
    out
}

/// The `offset` to pass to the next getUpdates call: one past the
/// highest update seen, so each update is handled exactly once.
pub fn next_update_offset(updates: &[TelegramUpdate]) -> Option<u64> {
    updates.iter().map(|u| u.update_id).max().map(|m| m + 1)
}

/// Fetch one batch of Telegram updates (the network half of the
/// steering loop; parsing stays in `parse_telegram_updates`).
pub fn fetch_telegram_updates(bot_token: &str, offset: u64) -> Result<String, String> {
    let url =
        format!("https://api.telegram.org/bot{bot_token}/getUpdates?timeout=0&offset={offset}");
    let response = ureq::get(&url)
        .call()
        .map_err(|e| format!("telegram poll failed: {e}"))?;
    response
        .into_string()
        .map_err(|e| format!("telegram poll failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntfy_endpoint_joins_server_and_topic() {
        let n = NtfyNotifier::new("my-alerts");
        assert_eq!(n.endpoint(), "https://ntfy.sh/my-alerts");
    }

    #[test]
    fn telegram_endpoint_contains_method() {
        let t = TelegramNotifier {
            bot_token: "TOKEN".into(),
            chat_id: "42".into(),
            include_details: false,
        };
        assert_eq!(
            t.endpoint(),
            "https://api.telegram.org/botTOKEN/sendMessage"
        );
    }

    #[test]
    fn telegram_updates_parse_and_offset_advances() {
        let body = r#"{"ok":true,"result":[
          {"update_id":10,"message":{"text":"/status","chat":{"id":42}}},
          {"update_id":11,"message":{"text":"/allow everything","chat":{"id":42}}},
          {"update_id":12,"edited_message":{"text":"/stop"}},
          {"update_id":13,"message":{"chat":{"id":42}}}
        ]}"#;
        let updates = parse_telegram_updates(body);
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0].command, RemoteCommand::Status);
        assert_eq!(updates[0].chat_id, "42");
        assert_eq!(updates[1].command, RemoteCommand::Forbidden);
        assert_eq!(next_update_offset(&updates), Some(12));
        assert!(parse_telegram_updates("not json").is_empty());
    }

    #[test]
    fn remote_commands_parse_and_allow_is_forbidden() {
        assert_eq!(parse_remote_command("/status"), RemoteCommand::Status);
        assert_eq!(parse_remote_command("/stop now"), RemoteCommand::Stop);
        assert_eq!(parse_remote_command("/pause"), RemoteCommand::Pause);
        assert_eq!(parse_remote_command("/deny"), RemoteCommand::Deny);
        assert_eq!(parse_remote_command("/allow"), RemoteCommand::Forbidden);
        assert_eq!(parse_remote_command("/approve"), RemoteCommand::Forbidden);
        assert_eq!(parse_remote_command("hello"), RemoteCommand::Unknown);
    }
}
