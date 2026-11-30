//! Diagnostics bundle: the one report a user can send with a bug.
//!
//! Upstream can export a diagnostics text: versions, counts, grant
//! summary (paths redacted to folder names — never full paths in a
//! shareable report), and recent state. This builds that text from
//! plain values the shell fills in; keeping it pure means the
//! redaction rule lives in exactly one tested place.

/// Inputs for the report. Counts and names only — the shell must
/// not pass secrets, tokens, or message contents here.
pub struct DiagInput {
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub project_count: usize,
    pub chat_count: usize,
    pub total_turns: usize,
    pub bookmarked_turns: usize,
    /// Approved folder *names* (last path component only).
    pub grant_names: Vec<String>,
    pub mcp_tool_count: usize,
    pub telegram_configured: bool,
    pub ntfy_configured: bool,
    pub notify_details: bool,
}

/// Redact a path to its last component for a shareable report.
pub fn redact_path(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rsplit(['/', '\\']).next() {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => "(root)".to_string(),
    }
}

/// Render the diagnostics report as plain text.
pub fn render_report(input: &DiagInput) -> String {
    let mut out = String::new();
    out.push_str("Chat On Steroids (Rust) — diagnostics\n");
    out.push_str(&format!("version: {}\n", input.app_version));
    out.push_str(&format!("platform: {} / {}\n", input.os, input.arch));
    out.push_str(&format!("projects: {}\n", input.project_count));
    out.push_str(&format!("chats: {}\n", input.chat_count));
    out.push_str(&format!(
        "turns: {} (bookmarked {})\n",
        input.total_turns, input.bookmarked_turns
    ));
    out.push_str(&format!("mcp tools: {}\n", input.mcp_tool_count));
    out.push_str(&format!(
        "approved folders: {}\n",
        if input.grant_names.is_empty() {
            "(none)".to_string()
        } else {
            input.grant_names.join(", ")
        }
    ));
    out.push_str(&format!(
        "notifications: telegram={} ntfy={} include_details={}\n",
        input.telegram_configured, input.ntfy_configured, input.notify_details
    ));
    out
}
