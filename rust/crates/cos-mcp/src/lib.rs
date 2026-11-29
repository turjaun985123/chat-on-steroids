//! cos-mcp: the MCP server that gives ChatGPT local hands.
//!
//! Speaks JSON-RPC 2.0 (the MCP wire format) over any line-delimited
//! transport — stdio for local spawning (see the `cos-mcp` binary), a
//! streamable-HTTP front-end in a later wave. Every tool call is gated
//! by the cos-core capability sandbox: a path outside the user's
//! approved folders is an error, never a silent success.
//!
//! Tools: `fs_read`, `fs_write`, `fs_list`, `fs_search`, `fs_edit`,
//! `shell_run`, `git_status`, `git_diff`, `git_log`,
//! `checkpoint_create`, `checkpoint_list`, `checkpoint_restore`.

use cos_core::{checkpoint, Access, CapabilitySet};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// MCP protocol version this server speaks.
pub const PROTOCOL_VERSION: &str = "2025-03-26";

const MAX_OUTPUT_BYTES: usize = 64 * 1024;
const MAX_SEARCH_HITS: usize = 200;
const SKIP_DIRS: [&str; 4] = [".git", "target", "node_modules", checkpoint::CHECKPOINT_DIR];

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
                if let Some(parent) = Path::new(&path).parent() {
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
            "fs_search" => {
                let path = arg_str(args, "path")?;
                let query = arg_str(args, "query")?;
                self.require(&path, Access::Read)?;
                let mut hits = Vec::new();
                let mut files = Vec::new();
                collect_files(Path::new(&path), &mut files);
                for file in files {
                    if hits.len() >= MAX_SEARCH_HITS {
                        break;
                    }
                    let Ok(text) = std::fs::read_to_string(&file) else {
                        continue;
                    };
                    for (i, line) in text.lines().enumerate() {
                        if line.contains(&query) {
                            hits.push(format!("{}:{}: {}", file.display(), i + 1, line.trim()));
                            if hits.len() >= MAX_SEARCH_HITS {
                                break;
                            }
                        }
                    }
                }
                Ok(hits.join("\n"))
            }
            "fs_edit" => {
                let path = arg_str(args, "path")?;
                let old = arg_str(args, "old")?;
                let new = arg_str(args, "new")?;
                self.require(&path, Access::Write)?;
                let text =
                    std::fs::read_to_string(&path).map_err(|e| format!("read failed: {e}"))?;
                let count = text.matches(&old).count();
                if count == 0 {
                    return Err("edit failed: old text not found".to_string());
                }
                let updated = text.replace(&old, &new);
                std::fs::write(&path, updated).map_err(|e| format!("write failed: {e}"))?;
                Ok(format!("replaced {count} occurrence(s)"))
            }
            "shell_run" => {
                let command = arg_str(args, "command")?;
                let cwd = arg_str(args, "cwd")?;
                self.require(&cwd, Access::Execute)?;
                let timeout = args
                    .get("timeout_secs")
                    .and_then(Value::as_u64)
                    .unwrap_or(30)
                    .min(600);
                run_shell(&command, Path::new(&cwd), timeout)
            }
            "git_status" => self.git(args, &["status", "--short", "--branch"]),
            "git_diff" => self.git(args, &["diff", "--stat"]),
            "git_log" => {
                let n = args
                    .get("count")
                    .and_then(Value::as_u64)
                    .unwrap_or(10)
                    .min(100);
                let fmt = format!("--max-count={n}");
                self.git(args, &["log", "--oneline", &fmt])
            }
            "checkpoint_create" => {
                let path = arg_str(args, "path")?;
                let id = arg_str(args, "id")?;
                self.require(&path, Access::Write)?;
                let ckpt = checkpoint::create(Path::new(&path), &id)
                    .map_err(|e| format!("checkpoint failed: {e}"))?;
                Ok(format!(
                    "checkpoint {} saved {} file(s)",
                    ckpt.id,
                    ckpt.files.len()
                ))
            }
            "checkpoint_list" => {
                let path = arg_str(args, "path")?;
                self.require(&path, Access::Read)?;
                Ok(checkpoint::list(Path::new(&path)).join("\n"))
            }
            "checkpoint_restore" => {
                let path = arg_str(args, "path")?;
                let id = arg_str(args, "id")?;
                self.require(&path, Access::Write)?;
                let n = checkpoint::restore(Path::new(&path), &id)
                    .map_err(|e| format!("restore failed: {e}"))?;
                Ok(format!("restored {n} file(s) from checkpoint {id}"))
            }
            other => Err(format!("unknown tool: {other}")),
        }
    }

    fn git(&self, args: &Value, git_args: &[&str]) -> Result<String, String> {
        let cwd = arg_str(args, "cwd")?;
        self.require(&cwd, Access::Execute)?;
        let out = Command::new("git")
            .args(git_args)
            .current_dir(&cwd)
            .output()
            .map_err(|e| format!("git failed to start: {e}"))?;
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        if out.status.success() {
            Ok(truncate(text))
        } else {
            Err(format!("git exited {}: {}", out.status, truncate(text)))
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

/// Recursively collect files under `dir`, skipping VCS/vendor dirs.
fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) {
                collect_files(&path, out);
            }
        } else if path.is_file() {
            out.push(path);
        }
    }
}

/// Run a shell command in `cwd` with a hard timeout; combined output
/// is capped so a chatty command cannot flood the conversation.
fn run_shell(command: &str, cwd: &Path, timeout_secs: u64) -> Result<String, String> {
    let mut cmd = shell_command(command);
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("command failed to start: {e}"))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() > Duration::from_secs(timeout_secs) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("command timed out after {timeout_secs}s"));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(format!("command wait failed: {e}")),
        }
    };
    let mut buf = Vec::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_end(&mut buf);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_end(&mut buf);
    }
    Ok(format!(
        "exit {}\n{}",
        status.code().unwrap_or(-1),
        truncate(String::from_utf8_lossy(&buf).into_owned())
    ))
}

#[cfg(unix)]
fn shell_command(command: &str) -> Command {
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(command);
    cmd
}

#[cfg(windows)]
fn shell_command(command: &str) -> Command {
    let mut cmd = Command::new("cmd");
    cmd.arg("/C").arg(command);
    cmd
}

fn truncate(mut text: String) -> String {
    if text.len() > MAX_OUTPUT_BYTES {
        text.truncate(MAX_OUTPUT_BYTES);
        text.push_str("\n[output truncated]");
    }
    text
}

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("missing string argument: {key}"))
}

fn tool_definitions() -> Value {
    let obj = |props: Value, required: Value| json!({ "type": "object", "properties": props, "required": required });
    let path = json!({ "path": { "type": "string" } });
    json!([
        { "name": "fs_read", "description": "Read a text file inside an approved folder.", "inputSchema": obj(path.clone(), json!(["path"])) },
        { "name": "fs_write", "description": "Write a text file inside a folder approved for writing.", "inputSchema": obj(json!({ "path": { "type": "string" }, "content": { "type": "string" } }), json!(["path", "content"])) },
        { "name": "fs_list", "description": "List entries of a directory inside an approved folder.", "inputSchema": obj(path.clone(), json!(["path"])) },
        { "name": "fs_search", "description": "Search text across files inside an approved folder.", "inputSchema": obj(json!({ "path": { "type": "string" }, "query": { "type": "string" } }), json!(["path", "query"])) },
        { "name": "fs_edit", "description": "Replace exact text in a file inside a folder approved for writing.", "inputSchema": obj(json!({ "path": { "type": "string" }, "old": { "type": "string" }, "new": { "type": "string" } }), json!(["path", "old", "new"])) },
        { "name": "shell_run", "description": "Run a shell command in a folder approved for execution. Returns exit code and combined output.", "inputSchema": obj(json!({ "command": { "type": "string" }, "cwd": { "type": "string" }, "timeout_secs": { "type": "integer" } }), json!(["command", "cwd"])) },
        { "name": "git_status", "description": "git status of a repo inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "git_diff", "description": "git diff --stat of a repo inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "git_log", "description": "Recent git history (oneline) of a repo inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" }, "count": { "type": "integer" } }), json!(["cwd"])) },
        { "name": "checkpoint_create", "description": "Snapshot a folder approved for writing into a named checkpoint.", "inputSchema": obj(json!({ "path": { "type": "string" }, "id": { "type": "string" } }), json!(["path", "id"])) },
        { "name": "checkpoint_list", "description": "List checkpoints of an approved folder.", "inputSchema": obj(path.clone(), json!(["path"])) },
        { "name": "checkpoint_restore", "description": "Restore a checkpoint over a folder approved for writing.", "inputSchema": obj(json!({ "path": { "type": "string" }, "id": { "type": "string" } }), json!(["path", "id"])) }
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

    fn server_with(dir: &Path, write: bool, exec: bool) -> ToolServer {
        let mut caps = CapabilitySet::new();
        caps.grant(FolderGrant::new(dir, write, exec));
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

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cos-mcp-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        dir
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
        let dir = temp_dir("rw");
        let server = server_with(&dir, true, false);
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
        let dir = temp_dir("outside");
        let server = server_with(&dir, true, false);
        let r = call(&server, "fs_read", json!({ "path": "/etc/hostname" }));
        assert_eq!(r["result"]["isError"], true);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_and_edit_tools_work() {
        let dir = temp_dir("search");
        let server = server_with(&dir, true, false);
        fs::write(dir.join("a.rs"), "fn main() {}\n// needle here\n").expect("fixture");
        let s = call(
            &server,
            "fs_search",
            json!({ "path": dir.to_string_lossy(), "query": "needle" }),
        );
        assert_eq!(s["result"]["isError"], false);
        assert!(s["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .contains("a.rs:2"));
        let e = call(
            &server,
            "fs_edit",
            json!({ "path": dir.join("a.rs").to_string_lossy(), "old": "needle", "new": "found" }),
        );
        assert_eq!(
            e["result"]["content"][0]["text"],
            "replaced 1 occurrence(s)"
        );
        let missing = call(
            &server,
            "fs_edit",
            json!({ "path": dir.join("a.rs").to_string_lossy(), "old": "absent", "new": "x" }),
        );
        assert_eq!(missing["result"]["isError"], true);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shell_run_needs_execute_grant() {
        let dir = temp_dir("shell");
        let no_exec = server_with(&dir, true, false);
        let denied = call(
            &no_exec,
            "shell_run",
            json!({ "command": "echo hi", "cwd": dir.to_string_lossy() }),
        );
        assert_eq!(denied["result"]["isError"], true);
        let with_exec = server_with(&dir, true, true);
        let ok = call(
            &with_exec,
            "shell_run",
            json!({ "command": "echo hi-from-shell", "cwd": dir.to_string_lossy() }),
        );
        assert_eq!(ok["result"]["isError"], false);
        assert!(ok["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .contains("hi-from-shell"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn checkpoint_tools_roundtrip() {
        let dir = temp_dir("ckpt");
        let server = server_with(&dir, true, false);
        fs::write(dir.join("work.txt"), "v1").expect("fixture");
        let c = call(
            &server,
            "checkpoint_create",
            json!({ "path": dir.to_string_lossy(), "id": "snap1" }),
        );
        assert_eq!(c["result"]["isError"], false);
        fs::write(dir.join("work.txt"), "v2").expect("mutate");
        let r = call(
            &server,
            "checkpoint_restore",
            json!({ "path": dir.to_string_lossy(), "id": "snap1" }),
        );
        assert_eq!(r["result"]["isError"], false);
        assert_eq!(
            fs::read_to_string(dir.join("work.txt")).expect("read"),
            "v1"
        );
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
