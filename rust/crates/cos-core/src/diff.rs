//! Line diffs: what changed between two versions of a text.
//!
//! Used by the turn-changes view (a turn's text before/after an
//! edit) and checkpoint comparisons. A classic LCS diff — exact,
//! deterministic, and fast enough for chat-sized texts; lines are
//! compared whole, which is how the UI renders them anyway.

/// One line of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffLine {
    Same(String),
    Removed(String),
    Added(String),
}

/// Compute the line diff from `old` to `new`.
pub fn diff_lines(old: &str, new: &str) -> Vec<DiffLine> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let (n, m) = (a.len(), b.len());
    // LCS lengths table.
    let mut lcs = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            out.push(DiffLine::Same(a[i].to_string()));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            out.push(DiffLine::Removed(a[i].to_string()));
            i += 1;
        } else {
            out.push(DiffLine::Added(b[j].to_string()));
            j += 1;
        }
    }
    while i < n {
        out.push(DiffLine::Removed(a[i].to_string()));
        i += 1;
    }
    while j < m {
        out.push(DiffLine::Added(b[j].to_string()));
        j += 1;
    }
    out
}

/// Render a diff in unified style: ' ' same, '-' removed, '+' added.
pub fn render_unified(diff: &[DiffLine]) -> String {
    diff.iter()
        .map(|line| match line {
            DiffLine::Same(text) => format!(" {text}"),
            DiffLine::Removed(text) => format!("-{text}"),
            DiffLine::Added(text) => format!("+{text}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// (added, removed) counts — the "+3 -1" summary chip.
pub fn change_counts(diff: &[DiffLine]) -> (usize, usize) {
    let added = diff.iter().filter(|l| matches!(l, DiffLine::Added(_))).count();
    let removed = diff
        .iter()
        .filter(|l| matches!(l, DiffLine::Removed(_)))
        .count();
    (added, removed)
}
