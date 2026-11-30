//! Tunnel setup: exposing the local MCP server to ChatGPT.
//!
//! Upstream supports a Cloudflare quick tunnel, ngrok, or a custom
//! command; in every case the app builds the command line, runs it,
//! and watches the output for the public URL. This module is the
//! pure part: the command lines, and the URL extraction from the
//! tools' output formats. Spawning stays in the shell.

/// Which tunnel provider to use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelKind {
    /// `cloudflared tunnel --url http://localhost:PORT` (quick tunnel).
    Cloudflare,
    /// `ngrok http PORT`.
    Ngrok,
    /// A user-supplied command, split on whitespace.
    Custom(String),
}

/// Build the (program, args) command line for a tunnel to `port`.
pub fn tunnel_command(kind: &TunnelKind, port: u16) -> (String, Vec<String>) {
    match kind {
        TunnelKind::Cloudflare => (
            "cloudflared".to_string(),
            vec![
                "tunnel".to_string(),
                "--url".to_string(),
                format!("http://localhost:{port}"),
            ],
        ),
        TunnelKind::Ngrok => ("ngrok".to_string(), vec!["http".to_string(), port.to_string()]),
        TunnelKind::Custom(cmd) => {
            let mut parts = cmd.split_whitespace().map(str::to_string);
            let program = parts.next().unwrap_or_default();
            (program, parts.collect())
        }
    }
}

/// The MCP endpoint URL ChatGPT should be given, for a tunnel base.
pub fn mcp_endpoint(tunnel_base: &str) -> String {
    format!("{}/mcp", tunnel_base.trim_end_matches('/'))
}

/// Extract the public URL from a line of tunnel output.
/// cloudflared prints `https://something.trycloudflare.com`;
/// ngrok prints `Forwarding https://something.ngrok-free.app -> ...`.
pub fn extract_tunnel_url(line: &str) -> Option<String> {
    for token in line.split_whitespace() {
        let token = token.trim_matches(|c| c == '"' || c == ',');
        if token.starts_with("https://")
            && (token.contains("trycloudflare.com")
                || token.contains("ngrok"))
        {
            return Some(token.to_string());
        }
    }
    None
}
