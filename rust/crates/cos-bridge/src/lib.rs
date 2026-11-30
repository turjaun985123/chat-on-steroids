//! cos-bridge: how Chat On Steroids talks to the outside world.
//!
//! - [`native_messaging`]: the Chrome extension bridge protocol
//!   (4-byte little-endian length-prefixed JSON), used by the native
//!   messaging host the browser spawns.
//! - [`notify`]: phone notifications via ntfy or the user's own
//!   Telegram bot, plus the remote-command rules — a phone can ask
//!   for status, stop or pause a chat, and deny an approval.
//!   **Nothing can be allowed remotely.** That is an upstream safety
//!   rule and it is enforced in the parser, not just the UI.
//! - [`pairing`]: the short code flow that links a Telegram bot or a
//!   browser to this machine.

pub mod codex;
pub mod computer;
pub mod native_messaging;
pub mod notify;
pub mod page;
pub mod pairing;
pub mod tunnel;
pub mod updates;
pub mod worktrees;

pub use codex::{OutboundQueue, TurnTracker};
pub use notify::{NtfyNotifier, RemoteCommand, TelegramNotifier};
pub use pairing::Pairing;
