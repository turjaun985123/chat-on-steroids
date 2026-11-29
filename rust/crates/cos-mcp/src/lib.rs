//! cos-mcp: the MCP server that gives ChatGPT local hands.
//!
//! Speaks JSON-RPC 2.0 (the MCP wire format) over any line-delimited
//! transport — stdio for local spawning, a streamable-HTTP front-end in
//! a later wave. Every tool call is gated by the cos-core capability
//! sandbox: a path outside the user's approved folders is an error,
//! never a silent success.
//!
//! Wave-1 tools: `fs_read`, `fs_write`, `fs_list`. Shell/terminal, git
//! and checkpoint tools land in Wave 2 behind the same gate.

use cos_core::{Access, CapabilitySet};
use serde_json::{json, Value};

/// MCP protocol version this server speaks.
pub const PROTOCOL_VERSION: &str = "2025-03-26";

/// A tool server bound to one capability set.
pub struct ToolServer {
    caps: CapabilitySet,
    server_name: String,
}

impl ToolServer {
    pub fn new(caps: CapabilitySet) -> Self {
        Self {
            caps,
            server_name: "chat-on-steroids-rust".to_string(),
        }
    }

    /// Handle one JSON-RPC request line; returns the response line.
    /// Notifications (no `id`) return an empty string.
    pub fn handle_line(&self, line: &str) -> String {
        let req: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => return error_response(Value::Null, -32700, &format!("parse error: {e}")),
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(Value::Null);
        if id.is_null() {
            return String::new();
        }
        match method {
            "initialize" => ok_response(
                id,
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": self.server_name, "version": env!("CARGO_PKG_VERSION") }
                }),
            ),
            "ping" => ok_response(id, json!({})),
            "tools/list" => ok_response(id, json!({ "tools": tool_definitions() })),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                match self.call_tool(name, &args) {
                    Ok(text) => ok_response(
                        id,
                        json!({ "content": [{ "type": "text", "text": text }], "isError": false }),
                    ),
                    Err(msg) => ok_response(
                        id,
                        json!({ "content": [{ "type": "text", "text": msg }], "isError": true }),
                    ),
                }
            }
            other => error_response(id, -32601, &format!("method not found: {other}")),
        }
    }

    fn call_tool(&self, name: &str, args: &Value) -> Result<String, String> {
        match name {
            "fs_read" => {
                let path = arg_str(args, "path")?;
                self.require(&path, Access::Read)?;
                std::fs::read_to_string(path).map_err(|e| format!("read failed: {e}"))
            }
            "fs_write" => {
                let path = arg_str(args, "path")?;
                let content = arg_str(args, "content")?;
                self.require(&path, Access::Write)?;
                if let Some(parent) = std::path::Path::new(&path).parent() {
                    std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
                }
                let bytes = content.len();
                std::fs::write(path, content).map_err(|e| format!("write failed: {e}"))?;
                Ok(format!("wrote {bytes} bytes"))
            }
            "fs_list" => {
                let path = arg_str(args, "path")?;
                self.require(&path, Access::Read)?;
                let mut names: Vec<String> = Vec::new();
                let entries = std::fs::read_dir(path).map_err(|e| format!("list failed: {e}"))?;
                for entry in entries {
                    let entry = entry.map_err(|e| format!("list failed: {e}"))?;
                    names.push(entry.file_name().to_string_lossy().into_owned());
                }
                names.sort();
                Ok(names.join("\n"))
            }
            other => Err(format!("unknown tool: {other}")),
        }
    }

    fn require(&self, path: &str, access: Access) -> Result<(), String> {
        if self.caps.is_allowed(path, access) {
            Ok(())
        } else {
            Err(format!(
                "permission denied: {path} is outside the approved folders or the access was not granted"
            ))
        }
    }
}

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("missing string argument: {key}"))
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "fs_read",
            "description": "Read a text file inside an approved folder.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }
        },
        {
            "name": "fs_write",
            "description": "Write a text file inside a folder approved for writing.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"]
            }
        },
        {
            "name": "fs_list",
            "description": "List entries of a directory inside an approved folder.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }
        }
    ])
}

fn ok_response(id: Value, result: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

fn error_response(id: Value, code: i64, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cos_core::FolderGrant;
    use std::fs;

    fn server_with(dir: &std::path::Path) -> ToolServer {
        let mut caps = CapabilitySet::new();
        caps.grant(FolderGrant::new(dir, true, false));
        ToolServer::new(caps)
    }

    fn call(server: &ToolServer, name: &str, args: Value) -> Value {
        let req = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": args }
        });
        let out = server.handle_line(&req.to_string());
        serde_json::from_str(&out).expect("response is json")
    }

    #[test]
    fn initialize_reports_protocol() {
        let server = ToolServer::new(CapabilitySet::new());
        let out =
            server.handle_line(r#"{"jsonrpc":"2.0","id":7,"method":"initialize","params":{}}"#);
        let v: Value = serde_json::from_str(&out).expect("json");
        assert_eq!(v["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(v["id"], 7);
    }

    #[test]
    fn write_then_read_roundtrip_inside_grant() {
        let dir = std::env::temp_dir().join(format!("cos-mcp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let server = server_with(&dir);
        let file = dir.join("note.txt");
        let w = call(
            &server,
            "fs_write",
            json!({ "path": file.to_string_lossy(), "content": "hello rust" }),
        );
        assert_eq!(w["result"]["isError"], false);
        let r = call(
            &server,
            "fs_read",
            json!({ "path": file.to_string_lossy() }),
        );
        assert_eq!(r["result"]["content"][0]["text"], "hello rust");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_outside_grant_is_an_error_not_a_leak() {
        let dir = std::env::temp_dir().join(format!("cos-mcp-test2-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("mkdir");
        let server = server_with(&dir);
        let r = call(&server, "fs_read", json!({ "path": "/etc/hostname" }));
        assert_eq!(r["result"]["isError"], true);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_method_and_tool_are_errors() {
        let server = ToolServer::new(CapabilitySet::new());
        let out = server.handle_line(r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#);
        let v: Value = serde_json::from_str(&out).expect("json");
        assert_eq!(v["error"]["code"], -32601);
        let r = call(&server, "nope", json!({}));
        assert_eq!(r["result"]["isError"], true);
    }
}
