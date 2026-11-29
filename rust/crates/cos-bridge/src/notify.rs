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
    let first = text.trim().split_whitespace().next().unwrap_or("");
    match first {
        "/status" => RemoteCommand::Status,
        "/stop" => RemoteCommand::Stop,
        "/pause" => RemoteCommand::Pause,
        "/deny" => RemoteCommand::Deny,
        "/allow" | "/approve" | "/yes" => RemoteCommand::Forbidden,
        _ => RemoteCommand::Unknown,
    }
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
