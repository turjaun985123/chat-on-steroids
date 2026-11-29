//! cos-mcp binary: the MCP server over stdio.
//!
//! Spawn this from ChatGPT's MCP configuration (or the Tauri shell)
//! and speak line-delimited JSON-RPC on stdin/stdout.
//!
//! Approved folders come from the environment — the same grants the
//! desktop UI manages:
//! - `COS_GRANT_RO`  comma-separated read-only folders
//! - `COS_GRANT_RW`  comma-separated read+write folders
//! - `COS_GRANT_RWX` comma-separated read+write+execute folders
//!
//! With no grants the server still starts, but every tool call is
//! denied: fail closed, never open.

use cos_core::{CapabilitySet, FolderGrant};
use cos_mcp::ToolServer;
use std::io::{BufRead, Write};

fn grants_from_env(caps: &mut CapabilitySet) {
    for (var, write, exec) in [
        ("COS_GRANT_RO", false, false),
        ("COS_GRANT_RW", true, false),
        ("COS_GRANT_RWX", true, true),
    ] {
        if let Ok(list) = std::env::var(var) {
            for path in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                caps.grant(FolderGrant::new(path, write, exec));
            }
        }
    }
}

fn main() {
    let mut caps = CapabilitySet::new();
    grants_from_env(&mut caps);
    let server = ToolServer::new(caps);
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let response = server.handle_line(&line);
        if !response.is_empty() {
            let _ = writeln!(stdout, "{response}");
            let _ = stdout.flush();
        }
    }
}
