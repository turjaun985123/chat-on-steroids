//! Turns: the conversation recorder.
//!
//! Upstream records every turn of every chat (its `session/recorder`,
//! `turn-changes`, `branch-history` files) so a chat can be reviewed,
//! exported, forked at a turn, and resumed honestly. This module is
//! that record: an append-only, per-chat turn log with roles, tool
//! attribution, markdown export and branch points.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    User,
    Assistant,
    Tool,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub index: usize,
    pub role: Role,
    pub text: String,
    pub ts_unix: u64,
    /// Set when role == Tool: which tool produced this turn.
    #[serde(default)]
    pub tool_name: Option<String>,
}

/// A fork point: the chat branched at this turn index under a label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchPoint {
    pub turn_index: usize,
    pub label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnLog {
    pub chat_id: String,
    #[serde(default)]
    pub turns: Vec<Turn>,
    #[serde(default)]
    pub branches: Vec<BranchPoint>,
    #[serde(default)]
    pub bookmarks: Vec<usize>,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl TurnLog {
    pub fn new(chat_id: impl Into<String>) -> Self {
        Self {
            chat_id: chat_id.into(),
            turns: Vec::new(),
            branches: Vec::new(),
            bookmarks: Vec::new(),
        }
    }

    /// Append a turn; returns its index. Indices are dense and stable
    /// — exports, branches and bookmarks all refer to them.
    pub fn record(&mut self, role: Role, text: impl Into<String>) -> usize {
        self.record_tool(role, text, None)
    }

    pub fn record_tool(
        &mut self,
        role: Role,
        text: impl Into<String>,
        tool_name: Option<String>,
    ) -> usize {
        let index = self.turns.len();
        self.turns.push(Turn {
            index,
            role,
            text: text.into(),
            ts_unix: now_unix(),
            tool_name,
        });
        index
    }

    pub fn turns_since(&self, index: usize) -> &[Turn] {
        if index >= self.turns.len() {
            &[]
        } else {
            &self.turns[index..]
        }
    }

    pub fn branch_at(&mut self, turn_index: usize, label: impl Into<String>) -> bool {
        if turn_index >= self.turns.len() {
            return false;
        }
        self.branches.push(BranchPoint {
            turn_index,
            label: label.into(),
        });
        true
    }

    pub fn toggle_bookmark(&mut self, turn_index: usize) -> bool {
        if turn_index >= self.turns.len() {
            return false;
        }
        if let Some(pos) = self.bookmarks.iter().position(|&b| b == turn_index) {
            self.bookmarks.remove(pos);
        } else {
            self.bookmarks.push(turn_index);
            self.bookmarks.sort_unstable();
        }
        true
    }

    /// What changed between turn `from` and the end: counts by role
    /// plus the tool names used — upstream's turn-changes summary.
    pub fn changes_since(&self, from: usize) -> TurnChanges {
        let mut changes = TurnChanges::default();
        for turn in self.turns_since(from) {
            match turn.role {
                Role::User => changes.user += 1,
                Role::Assistant => changes.assistant += 1,
                Role::Tool => {
                    changes.tool += 1;
                    if let Some(name) = &turn.tool_name {
                        if !changes.tools_used.contains(name) {
                            changes.tools_used.push(name.clone());
                        }
                    }
                }
                Role::System => changes.system += 1,
            }
        }
        changes
    }

    /// Standalone HTML page export of the conversation (upstream's
    /// page-export): one self-contained file, escaped text, no
    /// external assets.
    pub fn export_html(&self, title: &str) -> String {
        fn esc(text: &str) -> String {
            text.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        }
        let mut out = String::from("<!doctype html><html><head><meta charset=\"utf-8\"><title>");
        out.push_str(&esc(title));
        out.push_str(
            "</title><style>body{font-family:system-ui;max-width:760px;margin:2rem auto;padding:0 1rem}.turn{margin:1rem 0}.who{font-size:.75em;text-transform:uppercase;opacity:.65}</style></head><body><h1>",
        );
        out.push_str(&esc(title));
        out.push_str("</h1>");
        for turn in &self.turns {
            let who = match turn.role {
                Role::User => "You",
                Role::Assistant => "ChatGPT",
                Role::Tool => "Tool",
                Role::System => "System",
            };
            out.push_str(&format!(
                "<div class=\"turn\"><div class=\"who\">{} · turn {}</div><p>{}</p></div>",
                who,
                turn.index,
                esc(&turn.text).replace('\n', "<br>")
            ));
        }
        out.push_str("</body></html>");
        out
    }

    /// Markdown export of the whole conversation (upstream feature).
    pub fn export_markdown(&self, title: &str) -> String {
        let mut out = format!("# {title}\n\nchat: {}\n", self.chat_id);
        for turn in &self.turns {
            let who = match turn.role {
                Role::User => "You",
                Role::Assistant => "ChatGPT",
                Role::Tool => "Tool",
                Role::System => "System",
            };
            out.push_str(&format!(
                "\n## {} · turn {}\n\n{}\n",
                who, turn.index, turn.text
            ));
            if let Some(tool) = &turn.tool_name {
                out.push_str(&format!("\n_via {tool}_\n"));
            }
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnChanges {
    pub user: usize,
    pub assistant: usize,
    pub tool: usize,
    pub system: usize,
    pub tools_used: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log() -> TurnLog {
        let mut log = TurnLog::new("c1");
        log.record(Role::User, "build it");
        log.record(Role::Assistant, "on it");
        log.record_tool(Role::Tool, "exit 0", Some("shell_run".into()));
        log.record(Role::Assistant, "done");
        log
    }

    #[test]
    fn indices_are_dense_and_since_slices() {
        let log = log();
        assert_eq!(log.turns.len(), 4);
        assert_eq!(log.turns_since(2).len(), 2);
        assert_eq!(log.turns_since(99).len(), 0);
        assert_eq!(log.turns[3].index, 3);
    }

    #[test]
    fn changes_count_roles_and_tools() {
        let changes = log().changes_since(1);
        assert_eq!(changes.assistant, 2);
        assert_eq!(changes.tool, 1);
        assert_eq!(changes.tools_used, vec!["shell_run"]);
    }

    #[test]
    fn branches_and_bookmarks_validate_indices() {
        let mut log = log();
        assert!(log.branch_at(2, "try-other-way"));
        assert!(!log.branch_at(42, "nope"));
        assert!(log.toggle_bookmark(1));
        assert!(log.toggle_bookmark(1));
        assert!(log.bookmarks.is_empty());
    }

    #[test]
    fn html_export_escapes_and_contains_turns() {
        let mut log = TurnLog::new("c1");
        log.record(Role::User, "a <script> & b");
        let html = log.export_html("T<x>");
        assert!(html.contains("a &lt;script&gt; &amp; b"));
        assert!(html.contains("<title>T&lt;x&gt;</title>"));
        assert!(!html.contains("<script>"));
    }

    #[test]
    fn markdown_export_contains_turns() {
        let md = log().export_markdown("My Chat");
        assert!(md.contains("# My Chat"));
        assert!(md.contains("build it"));
        assert!(md.contains("_via shell_run_"));
    }
}
