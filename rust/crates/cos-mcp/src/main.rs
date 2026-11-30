//! cos-mcp binary: the MCP server over stdio, or over HTTP.
//!
//! Usage:
//! - `cos-mcp` — line-delimited JSON-RPC on stdin/stdout (what
//!   ChatGPT's MCP configuration and the Tauri shell spawn).
//! - `cos-mcp --http 8765` — streamable-HTTP on 127.0.0.1:8765,
//!   `POST /mcp` (what a tunnel exposes).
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
use cos_mcp::{handle_http_request, ToolServer};
use std::io::{BufRead, Read, Write};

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
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--http") {
        let port: u16 = args
            .get(pos + 1)
            .and_then(|p| p.parse().ok())
            .unwrap_or(8765);
        serve_http(&server, port);
    } else {
        serve_stdio(&server);
    }
}

fn serve_stdio(server: &ToolServer) {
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

fn serve_http(server: &ToolServer, port: u16) {
    let listener = match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cos-mcp: cannot bind 127.0.0.1:{port}: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("cos-mcp: MCP over HTTP at http://127.0.0.1:{port}/mcp");
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        // Read until the header terminator, then the body per
        // content-length — enough for JSON-RPC payloads.
        let mut content_length = 0usize;
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf);
                    if content_length == 0 {
                        for line in text.lines() {
                            if let Some(v) =
                                line.to_ascii_lowercase().strip_prefix("content-length:")
                            {
                                content_length = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(head_end) = text.find("\r\n\r\n") {
                        let body_len = text.len() - (head_end + 4);
                        if body_len >= content_length {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
            if buf.len() > 2 * 1024 * 1024 {
                break;
            }
        }
        let request = String::from_utf8_lossy(&buf).into_owned();
        let response = handle_http_request(server, &request);
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }
}
