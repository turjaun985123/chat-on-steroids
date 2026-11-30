//! Worktree bookkeeping: parsing `git worktree list --porcelain`.
//!
//! The MCP git_worktree tools shell out to git; the porcelain
//! format is the stable machine-readable one, and parsing it here
//! (pure, in the bridge's git-adjacent helpers) keeps the tool
//! handlers thin and the format knowledge in one place.

/// One worktree from porcelain output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: String,
    /// HEAD commit (full hash), empty for a bare entry.
    pub head: String,
    /// Branch ref (e.g. "refs/heads/main"), None when detached.
    pub branch: Option<String>,
    pub bare: bool,
    pub detached: bool,
    pub locked: bool,
    pub prunable: bool,
}

/// Parse the whole porcelain listing.
pub fn parse_worktree_list(output: &str) -> Vec<Worktree> {
    let mut result = Vec::new();
    let mut current: Option<Worktree> = None;
    let mut flush = |current: &mut Option<Worktree>, result: &mut Vec<Worktree>| {
        if let Some(w) = current.take() {
            result.push(w);
        }
    };
    for line in output.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            flush(&mut current, &mut result);
            current = Some(Worktree {
                path: path.trim().to_string(),
                head: String::new(),
                branch: None,
                bare: false,
                detached: false,
                locked: false,
                prunable: false,
            });
            continue;
        }
        let Some(w) = current.as_mut() else { continue };
        if let Some(head) = line.strip_prefix("HEAD ") {
            w.head = head.trim().to_string();
        } else if let Some(branch) = line.strip_prefix("branch ") {
            w.branch = Some(branch.trim().to_string());
        } else if line == "bare" {
            w.bare = true;
        } else if line == "detached" {
            w.detached = true;
        } else if line.starts_with("locked") {
            w.locked = true;
        } else if line.starts_with("prunable") {
            w.prunable = true;
        }
    }
    flush(&mut current, &mut result);
    result
}

/// The short branch name for display ("main"), or "(detached)".
pub fn display_branch(w: &Worktree) -> String {
    match &w.branch {
        Some(refname) => refname
            .strip_prefix("refs/heads/")
            .unwrap_or(refname)
            .to_string(),
        None => "(detached)".to_string(),
    }
}
