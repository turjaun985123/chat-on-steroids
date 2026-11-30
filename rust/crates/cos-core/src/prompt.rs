//! Input history and prompt assembly.
//!
//! - [`InputHistory`] is the composer's memory (upstream
//!   `session/input-history`): what the user typed before, navigable
//!   with up/down, consecutive duplicates collapsed.
//! - [`build_system_prompt`] assembles the instruction block a chat
//!   starts with (upstream `session/prompt` + `skill-prompt`): the
//!   capability rules, the approved folders, the matched skills and
//!   the plugin tools — assembled deterministically so tests can pin
//!   its exact shape.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InputHistory {
    #[serde(default)]
    entries: Vec<String>,
    #[serde(skip)]
    cursor: Option<usize>,
}

impl InputHistory {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a submitted input. Empty text and an exact repeat of
    /// the last entry are ignored.
    pub fn push(&mut self, text: impl Into<String>) {
        let text = text.into();
        if text.trim().is_empty() {
            return;
        }
        if self.entries.last() != Some(&text) {
            self.entries.push(text);
        }
        self.cursor = None;
    }

    /// Step to the previous (older) entry, shell-style.
    pub fn older(&mut self) -> Option<&str> {
        if self.entries.is_empty() {
            return None;
        }
        let next = match self.cursor {
            None => self.entries.len() - 1,
            Some(0) => 0,
            Some(c) => c - 1,
        };
        self.cursor = Some(next);
        self.entries.get(next).map(|s| s.as_str())
    }

    /// Step to the next (newer) entry; past the newest returns None
    /// and resets navigation.
    pub fn newer(&mut self) -> Option<&str> {
        let cursor = self.cursor?;
        if cursor + 1 >= self.entries.len() {
            self.cursor = None;
            return None;
        }
        self.cursor = Some(cursor + 1);
        self.entries.get(cursor + 1).map(|s| s.as_str())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The pieces a system prompt is assembled from.
pub struct PromptParts<'a> {
    pub project_name: &'a str,
    /// (folder, can_write, can_execute) for each approved folder.
    pub grants: &'a [(String, bool, bool)],
    /// (skill name, skill body) for skills matched to this chat.
    pub skills: &'a [(String, String)],
    /// MCP tool names contributed by enabled plugins.
    pub plugin_tools: &'a [String],
}

/// Assemble the system prompt for a chat. The capability section is
/// always present and always first: the model must learn the sandbox
/// rules before anything else.
pub fn build_system_prompt(parts: &PromptParts) -> String {
    let mut out = String::new();
    out.push_str("You are working inside Chat On Steroids on the user's own machine.\n");
    out.push_str(&format!("Project: {}\n", parts.project_name));
    out.push_str("\n## Capability rules\n");
    out.push_str(
        "You may only touch the approved folders below, at the access level shown. \
         Everything else is denied by the host, not by policy text — do not ask the \
         user to widen access casually.\n",
    );
    if parts.grants.is_empty() {
        out.push_str("No folders are approved yet: file and shell tools will be denied.\n");
    }
    for (root, write, exec) in parts.grants {
        let level = match (write, exec) {
            (true, true) => "read + write + execute",
            (true, false) => "read + write",
            (false, _) => "read only",
        };
        out.push_str(&format!("- {root} — {level}\n"));
    }
    if !parts.skills.is_empty() {
        out.push_str("\n## Skills\n");
        for (name, body) in parts.skills {
            out.push_str(&format!("\n### {name}\n{body}\n"));
        }
    }
    if !parts.plugin_tools.is_empty() {
        out.push_str("\n## Plugin tools\n");
        out.push_str(&parts.plugin_tools.join(", "));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_dedups_and_navigates() {
        let mut history = InputHistory::new();
        history.push("first");
        history.push("first");
        history.push("second");
        history.push("  ");
        assert_eq!(history.len(), 2);
        assert_eq!(history.older(), Some("second"));
        assert_eq!(history.older(), Some("first"));
        assert_eq!(history.older(), Some("first"));
        assert_eq!(history.newer(), Some("second"));
        assert_eq!(history.newer(), None);
        assert_eq!(history.older(), Some("second"));
    }

    #[test]
    fn prompt_lists_rules_grants_skills_tools() {
        let grants = vec![
            ("/code".to_string(), true, true),
            ("/docs".to_string(), false, false),
        ];
        let skills = vec![(
            "weather-brief".to_string(),
            "Compose the briefing.".to_string(),
        )];
        let tools = vec!["alpha_run".to_string()];
        let prompt = build_system_prompt(&PromptParts {
            project_name: "Demo",
            grants: &grants,
            skills: &skills,
            plugin_tools: &tools,
        });
        assert!(prompt.contains("Project: Demo"));
        assert!(prompt.contains("- /code — read + write + execute"));
        assert!(prompt.contains("- /docs — read only"));
        assert!(prompt.contains("### weather-brief"));
        assert!(prompt.contains("alpha_run"));
        // Rules come before skills.
        assert!(prompt.find("Capability rules").unwrap() < prompt.find("## Skills").unwrap());
    }

    #[test]
    fn prompt_without_grants_says_denied() {
        let prompt = build_system_prompt(&PromptParts {
            project_name: "Empty",
            grants: &[],
            skills: &[],
            plugin_tools: &[],
        });
        assert!(prompt.contains("will be denied"));
    }
}
