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

pub mod desktop;

use cos_core::{checkpoint, Access, CapabilitySet};
use serde_json::{json, Value};
use std::io::{BufRead, Read};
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
    /// Open terminal sessions: id -> working folder. A terminal is a
    /// durable cwd + environment identity; commands run in it one at
    /// a time, like the upstream workspace terminal.
    terms: std::sync::Mutex<std::collections::HashMap<String, PathBuf>>,
}

impl ToolServer {
    pub fn new(caps: CapabilitySet) -> Self {
        Self {
            caps,
            server_name: "chat-on-steroids-rust".to_string(),
            terms: std::sync::Mutex::new(std::collections::HashMap::new()),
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
            "fs_glob" => {
                let path = arg_str(args, "path")?;
                let pattern = arg_str(args, "pattern")?;
                self.require(&path, Access::Read)?;
                let mut files = Vec::new();
                collect_files(Path::new(&path), &mut files);
                let mut hits: Vec<String> = files
                    .iter()
                    .filter(|f| glob_match(&pattern, &f.to_string_lossy()))
                    .map(|f| f.to_string_lossy().into_owned())
                    .collect();
                hits.sort();
                hits.truncate(500);
                Ok(hits.join("\n"))
            }
            "fs_tree" => {
                let path = arg_str(args, "path")?;
                self.require(&path, Access::Read)?;
                let max_depth = args
                    .get("depth")
                    .and_then(Value::as_u64)
                    .unwrap_or(3)
                    .min(8) as usize;
                let mut out = Vec::new();
                tree_walk(Path::new(&path), 0, max_depth, &mut out);
                Ok(out.join("\n"))
            }
            "desktop_act" => {
                let cwd = arg_str(args, "cwd")?;
                self.require(&cwd, Access::Execute)?;
                let action = cos_bridge::computer::parse_action(args)?;
                let argv = cos_bridge::computer::xdotool_args(&action);
                let out = Command::new("xdotool")
                    .args(&argv)
                    .current_dir(&cwd)
                    .output()
                    .map_err(|e| format!("xdotool unavailable: {e}"))?;
                if out.status.success() {
                    Ok(format!("desktop action done: {}", argv.join(" ")))
                } else {
                    Err(format!(
                        "xdotool failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ))
                }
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
                    // Stream line by line: a search must never load a
                    // whole file into memory (memory-efficiency rule).
                    let Ok(handle) = std::fs::File::open(&file) else {
                        continue;
                    };
                    let reader = std::io::BufReader::new(handle);
                    for (i, line) in reader.lines().enumerate() {
                        let Ok(line) = line else { break };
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
            "fs_stat" => {
                let path = arg_str(args, "path")?;
                self.require(&path, Access::Read)?;
                let meta = std::fs::metadata(&path).map_err(|e| format!("stat failed: {e}"))?;
                Ok(format!(
                    "type={} bytes={} readonly={}",
                    if meta.is_dir() { "dir" } else { "file" },
                    meta.len(),
                    meta.permissions().readonly()
                ))
            }
            "fs_mkdir" => {
                let path = arg_str(args, "path")?;
                self.require(&path, Access::Write)?;
                std::fs::create_dir_all(&path).map_err(|e| format!("mkdir failed: {e}"))?;
                Ok(format!("created {path}"))
            }
            "fs_delete" => {
                let path = arg_str(args, "path")?;
                self.require(&path, Access::Write)?;
                let recursive = args
                    .get("recursive")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let meta = std::fs::metadata(&path).map_err(|e| format!("delete failed: {e}"))?;
                if meta.is_dir() {
                    if recursive {
                        std::fs::remove_dir_all(&path)
                    } else {
                        std::fs::remove_dir(&path)
                    }
                } else {
                    std::fs::remove_file(&path)
                }
                .map_err(|e| format!("delete failed: {e}"))?;
                Ok(format!("deleted {path}"))
            }
            "fs_copy" => {
                let from = arg_str(args, "from")?;
                let to = arg_str(args, "to")?;
                self.require(&from, Access::Read)?;
                self.require(&to, Access::Write)?;
                let n = std::fs::copy(&from, &to).map_err(|e| format!("copy failed: {e}"))?;
                Ok(format!("copied {n} bytes"))
            }
            "fs_move" => {
                let from = arg_str(args, "from")?;
                let to = arg_str(args, "to")?;
                self.require(&from, Access::Write)?;
                self.require(&to, Access::Write)?;
                std::fs::rename(&from, &to).map_err(|e| format!("move failed: {e}"))?;
                Ok(format!("moved {from} -> {to}"))
            }
            "fs_read_range" => {
                let path = arg_str(args, "path")?;
                self.require(&path, Access::Read)?;
                let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(200)
                    .min(5000) as usize;
                // Streamed skip/take: never a whole-file load.
                let handle = std::fs::File::open(&path).map_err(|e| format!("read failed: {e}"))?;
                let reader = std::io::BufReader::new(handle);
                let slice: Vec<String> = reader
                    .lines()
                    .skip(offset)
                    .take(limit)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| format!("read failed: {e}"))?;
                Ok(slice.join("\n"))
            }
            "term_open" => {
                let cwd = arg_str(args, "cwd")?;
                self.require(&cwd, Access::Execute)?;
                let id = format!(
                    "term-{}",
                    self.terms.lock().map(|t| t.len() + 1).unwrap_or(1)
                );
                if let Ok(mut terms) = self.terms.lock() {
                    terms.insert(id.clone(), PathBuf::from(&cwd));
                }
                Ok(id)
            }
            "term_exec" => {
                let id = arg_str(args, "session")?;
                let command = arg_str(args, "command")?;
                let cwd = {
                    let terms = self.terms.lock().map_err(|_| "terminal lock poisoned")?;
                    terms
                        .get(&id)
                        .cloned()
                        .ok_or_else(|| format!("unknown terminal: {id}"))?
                };
                // `cd` inside a terminal moves that terminal, like a real shell.
                if let Some(rest) = command.trim().strip_prefix("cd ") {
                    let target = cwd.join(rest.trim());
                    self.require(target.to_string_lossy().as_ref(), Access::Execute)?;
                    let canon = target
                        .canonicalize()
                        .map_err(|e| format!("cd failed: {e}"))?;
                    if let Ok(mut terms) = self.terms.lock() {
                        terms.insert(id, canon.clone());
                    }
                    return Ok(format!("cwd: {}", canon.display()));
                }
                run_shell(&command, &cwd, 30)
            }
            "term_close" => {
                let id = arg_str(args, "session")?;
                if let Ok(mut terms) = self.terms.lock() {
                    terms.remove(&id);
                }
                Ok(format!("closed {id}"))
            }
            "desktop_screenshot" => {
                let path = arg_str(args, "path")?;
                self.require(&path, Access::Write)?;
                let parent = Path::new(&path)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.require(&parent, Access::Execute)?;
                let path_env = std::env::var("PATH").unwrap_or_default();
                let Some((tool, template)) = desktop::available_screenshot_tool(&path_env) else {
                    return Err(
                        "no screenshot tool installed (need one of: grim, scrot, maim, import)"
                            .to_string(),
                    );
                };
                let argv: Vec<String> = template
                    .iter()
                    .map(|a| a.replace("{path}", &path))
                    .collect();
                let out = Command::new(tool)
                    .args(&argv)
                    .output()
                    .map_err(|e| format!("screenshot failed to start: {e}"))?;
                if !out.status.success() {
                    return Err(format!(
                        "screenshot tool {tool} failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
                let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                Ok(format!(
                    "screenshot saved to {path} ({bytes} bytes, via {tool})"
                ))
            }
            "desktop_screen_size" => {
                let cwd = arg_str(args, "cwd")?;
                self.require(&cwd, Access::Execute)?;
                let out = Command::new("xrandr")
                    .current_dir(&cwd)
                    .output()
                    .map_err(|e| format!("xrandr unavailable: {e}"))?;
                match desktop::parse_xrandr_size(&String::from_utf8_lossy(&out.stdout)) {
                    Some((w, h)) => Ok(format!("{w}x{h}")),
                    None => Err("could not parse screen size from xrandr".to_string()),
                }
            }
            "desktop_active_window" => {
                let cwd = arg_str(args, "cwd")?;
                self.require(&cwd, Access::Execute)?;
                let out = Command::new("xdotool")
                    .args(["getactivewindow", "getwindowname"])
                    .current_dir(&cwd)
                    .output()
                    .map_err(|e| format!("xdotool unavailable: {e}"))?;
                match desktop::parse_active_window(&String::from_utf8_lossy(&out.stdout)) {
                    Some(name) => Ok(name),
                    None => Err("no active window reported".to_string()),
                }
            }
            "git_stash_list" => self.git(args, &["stash", "list"]),
            "git_tag_list" => self.git(args, &["tag", "--list"]),
            "clipboard_get" => {
                let cwd = arg_str(args, "cwd")?;
                self.require(&cwd, Access::Execute)?;
                let path_env = std::env::var("PATH").unwrap_or_default();
                let Some((tool, argv)) =
                    desktop::available_from(&desktop::CLIPBOARD_READERS, &path_env)
                else {
                    return Err(
                        "no clipboard tool installed (need xclip or xsel)".to_string()
                    );
                };
                let out = Command::new(tool)
                    .args(argv)
                    .current_dir(&cwd)
                    .output()
                    .map_err(|e| format!("clipboard read failed to start: {e}"))?;
                if out.status.success() {
                    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
                } else {
                    Err("clipboard read failed".to_string())
                }
            }
            "clipboard_set" => {
                let cwd = arg_str(args, "cwd")?;
                let text = arg_str(args, "text")?;
                self.require(&cwd, Access::Execute)?;
                let path_env = std::env::var("PATH").unwrap_or_default();
                let Some((tool, argv)) =
                    desktop::available_from(&desktop::CLIPBOARD_WRITERS, &path_env)
                else {
                    return Err(
                        "no clipboard tool installed (need xclip or xsel)".to_string()
                    );
                };
                let mut child = Command::new(tool)
                    .args(argv)
                    .current_dir(&cwd)
                    .stdin(Stdio::piped())
                    .spawn()
                    .map_err(|e| format!("clipboard write failed to start: {e}"))?;
                if let Some(mut stdin) = child.stdin.take() {
                    use std::io::Write as _;
                    let _ = stdin.write_all(text.as_bytes());
                }
                let status = child
                    .wait()
                    .map_err(|e| format!("clipboard write failed: {e}"))?;
                if status.success() {
                    Ok("clipboard updated".to_string())
                } else {
                    Err("clipboard write failed".to_string())
                }
            }
            "git_remote_list" => self.git(args, &["remote", "-v"]),
            "git_branch" => self.git(args, &["branch", "--format=%(refname:short)"]),
            "git_worktree_list" => self.git(args, &["worktree", "list", "--porcelain"]),
            "git_worktree_add" => {
                let cwd = arg_str(args, "cwd")?;
                let path = arg_str(args, "path")?;
                let branch = arg_str(args, "branch")?;
                self.require(&path, Access::Write)?;
                self.git_raw(&cwd, &["worktree", "add", &path, &branch])
            }
            "git_worktree_remove" => {
                let cwd = arg_str(args, "cwd")?;
                let path = arg_str(args, "path")?;
                self.require(&path, Access::Write)?;
                self.git_raw(&cwd, &["worktree", "remove", &path])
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
        self.git_raw(&cwd, git_args)
    }

    fn git_raw(&self, cwd: &str, git_args: &[&str]) -> Result<String, String> {
        self.require(cwd, Access::Execute)?;
        let out = Command::new("git")
            .args(git_args)
            .current_dir(cwd)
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
/// Minimal glob match: `*` matches any run (including `/`),
/// `?` matches one character. Anchored at both ends.
fn glob_match(pattern: &str, text: &str) -> bool {
    fn inner(p: &[char], t: &[char]) -> bool {
        if p.is_empty() {
            return t.is_empty();
        }
        match p[0] {
            '*' => {
                for skip in 0..=t.len() {
                    if inner(&p[1..], &t[skip..]) {
                        return true;
                    }
                }
                false
            }
            '?' => !t.is_empty() && inner(&p[1..], &t[1..]),
            c => !t.is_empty() && t[0] == c && inner(&p[1..], &t[1..]),
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    inner(&p, &t)
}

/// Indented directory tree walk for `fs_tree`.
fn tree_walk(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<String>) {
    if depth > max_depth || out.len() > 1000 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if path.is_dir() {
            if SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            out.push(format!("{}{}/", "  ".repeat(depth), name));
            tree_walk(&path, depth + 1, max_depth, out);
        } else {
            out.push(format!("{}{}", "  ".repeat(depth), name));
        }
    }
}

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
        { "name": "fs_glob", "description": "Find files matching a glob pattern (* and ?) under an approved folder.", "inputSchema": obj(json!({ "path": { "type": "string" }, "pattern": { "type": "string" } }), json!(["path", "pattern"])) },
        { "name": "fs_tree", "description": "Print a directory tree (depth-capped) inside an approved folder.", "inputSchema": obj(json!({ "path": { "type": "string" }, "depth": { "type": "integer" } }), json!(["path"])) },
        { "name": "desktop_act", "description": "Perform a desktop action via xdotool (click/type/key/move/scroll), run inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" }, "kind": { "type": "string" }, "x": { "type": "integer" }, "y": { "type": "integer" }, "text": { "type": "string" }, "chord": { "type": "string" }, "clicks": { "type": "integer" }, "button": { "type": "integer" } }), json!(["cwd", "kind"])) },
        { "name": "fs_search", "description": "Search text across files inside an approved folder.", "inputSchema": obj(json!({ "path": { "type": "string" }, "query": { "type": "string" } }), json!(["path", "query"])) },
        { "name": "fs_edit", "description": "Replace exact text in a file inside a folder approved for writing.", "inputSchema": obj(json!({ "path": { "type": "string" }, "old": { "type": "string" }, "new": { "type": "string" } }), json!(["path", "old", "new"])) },
        { "name": "shell_run", "description": "Run a shell command in a folder approved for execution. Returns exit code and combined output.", "inputSchema": obj(json!({ "command": { "type": "string" }, "cwd": { "type": "string" }, "timeout_secs": { "type": "integer" } }), json!(["command", "cwd"])) },
        { "name": "git_status", "description": "git status of a repo inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "git_diff", "description": "git diff --stat of a repo inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "git_log", "description": "Recent git history (oneline) of a repo inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" }, "count": { "type": "integer" } }), json!(["cwd"])) },
        { "name": "checkpoint_create", "description": "Snapshot a folder approved for writing into a named checkpoint.", "inputSchema": obj(json!({ "path": { "type": "string" }, "id": { "type": "string" } }), json!(["path", "id"])) },
        { "name": "checkpoint_list", "description": "List checkpoints of an approved folder.", "inputSchema": obj(path.clone(), json!(["path"])) },
        { "name": "checkpoint_restore", "description": "Restore a checkpoint over a folder approved for writing.", "inputSchema": obj(json!({ "path": { "type": "string" }, "id": { "type": "string" } }), json!(["path", "id"])) },
        { "name": "fs_stat", "description": "Type and size of a path inside an approved folder.", "inputSchema": obj(path.clone(), json!(["path"])) },
        { "name": "fs_mkdir", "description": "Create a directory (with parents) inside a folder approved for writing.", "inputSchema": obj(path.clone(), json!(["path"])) },
        { "name": "fs_delete", "description": "Delete a file, an empty directory, or (recursive=true) a whole tree inside a folder approved for writing.", "inputSchema": obj(json!({ "path": { "type": "string" }, "recursive": { "type": "boolean" } }), json!(["path"])) },
        { "name": "fs_copy", "description": "Copy a file between approved folders.", "inputSchema": obj(json!({ "from": { "type": "string" }, "to": { "type": "string" } }), json!(["from", "to"])) },
        { "name": "fs_move", "description": "Move or rename a file inside folders approved for writing.", "inputSchema": obj(json!({ "from": { "type": "string" }, "to": { "type": "string" } }), json!(["from", "to"])) },
        { "name": "fs_read_range", "description": "Read a line range of a text file inside an approved folder.", "inputSchema": obj(json!({ "path": { "type": "string" }, "offset": { "type": "integer" }, "limit": { "type": "integer" } }), json!(["path"])) },
        { "name": "term_open", "description": "Open a durable terminal session in a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "term_exec", "description": "Run a command in an open terminal session (cd moves the session).", "inputSchema": obj(json!({ "session": { "type": "string" }, "command": { "type": "string" } }), json!(["session", "command"])) },
        { "name": "term_close", "description": "Close a terminal session.", "inputSchema": obj(json!({ "session": { "type": "string" } }), json!(["session"])) },
        { "name": "desktop_screenshot", "description": "Take a screenshot (Linux: grim/scrot/maim/import chain) saved inside a folder approved for writing.", "inputSchema": obj(path.clone(), json!(["path"])) },
        { "name": "desktop_screen_size", "description": "Current screen size via xrandr, run inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "desktop_active_window", "description": "Title of the active window via xdotool, run inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "git_stash_list", "description": "List stashes of a repo inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "git_tag_list", "description": "List tags of a repo inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "clipboard_get", "description": "Read the clipboard (xclip/xsel chain), run inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "clipboard_set", "description": "Write text to the clipboard (xclip/xsel chain), run inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" }, "text": { "type": "string" } }), json!(["cwd", "text"])) },
        { "name": "git_remote_list", "description": "List remotes of a repo inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "git_branch", "description": "List branches of a repo inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "git_worktree_list", "description": "List git worktrees of a repo inside a folder approved for execution.", "inputSchema": obj(json!({ "cwd": { "type": "string" } }), json!(["cwd"])) },
        { "name": "git_worktree_add", "description": "Add a git worktree (path needs a write grant, repo an execute grant).", "inputSchema": obj(json!({ "cwd": { "type": "string" }, "path": { "type": "string" }, "branch": { "type": "string" } }), json!(["cwd", "path", "branch"])) },
        { "name": "git_worktree_remove", "description": "Remove a git worktree.", "inputSchema": obj(json!({ "cwd": { "type": "string" }, "path": { "type": "string" } }), json!(["cwd", "path"])) }
    ])
}

/// Minimal streamable-HTTP transport: takes one raw HTTP request,
/// runs its body as a JSON-RPC line, returns the raw HTTP response.
/// Only `POST /mcp` is served; everything else is a 404. The binary
/// (main.rs) is a thin socket loop around this, so the transport is
/// unit-testable without sockets.
pub fn handle_http_request(server: &ToolServer, request: &str) -> String {
    let mut parts = request.splitn(2, "\r\n\r\n");
    let head = parts.next().unwrap_or("");
    let body = parts.next().unwrap_or("");
    let first_line = head.lines().next().unwrap_or("");
    if !first_line.starts_with("POST /mcp") {
        return http_response(404, "application/json", "{\"error\":\"not found\"}");
    }
    let response = server.handle_line(body.trim());
    http_response(200, "application/json", &response)
}

fn http_response(status: u16, content_type: &str, body: &str) -> String {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Error",
    };
    format!(
        "HTTP/1.1 {status} {reason}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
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
    fn fs_extended_tools_work() {
        let dir = temp_dir("ext");
        let server = server_with(&dir, true, false);
        let sub = dir.join("sub");
        let mk = call(
            &server,
            "fs_mkdir",
            json!({ "path": sub.to_string_lossy() }),
        );
        assert_eq!(mk["result"]["isError"], false);
        fs::write(sub.join("f.txt"), "l1\nl2\nl3\nl4").expect("fixture");
        let range = call(
            &server,
            "fs_read_range",
            json!({ "path": sub.join("f.txt").to_string_lossy(), "offset": 1, "limit": 2 }),
        );
        assert_eq!(range["result"]["content"][0]["text"], "l2\nl3");
        let copied = dir.join("copy.txt");
        let cp = call(
            &server,
            "fs_copy",
            json!({ "from": sub.join("f.txt").to_string_lossy(), "to": copied.to_string_lossy() }),
        );
        assert_eq!(cp["result"]["isError"], false);
        let stat = call(
            &server,
            "fs_stat",
            json!({ "path": copied.to_string_lossy() }),
        );
        assert!(stat["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .contains("type=file"));
        let del = call(
            &server,
            "fs_delete",
            json!({ "path": copied.to_string_lossy() }),
        );
        assert_eq!(del["result"]["isError"], false);
        assert!(!copied.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn terminal_session_keeps_cwd() {
        let dir = temp_dir("term");
        let server = server_with(&dir, true, true);
        fs::create_dir_all(dir.join("inner")).expect("mkdir inner");
        let open = call(
            &server,
            "term_open",
            json!({ "cwd": dir.to_string_lossy() }),
        );
        let id = open["result"]["content"][0]["text"]
            .as_str()
            .expect("id")
            .to_string();
        let cd = call(
            &server,
            "term_exec",
            json!({ "session": id, "command": "cd inner" }),
        );
        assert_eq!(cd["result"]["isError"], false);
        let pwd = call(
            &server,
            "term_exec",
            json!({ "session": id, "command": "pwd" }),
        );
        assert!(pwd["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .contains("inner"));
        let bad = call(
            &server,
            "term_exec",
            json!({ "session": "nope", "command": "pwd" }),
        );
        assert_eq!(bad["result"]["isError"], true);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_transport_serves_mcp_post() {
        let server = ToolServer::new(CapabilitySet::new());
        let req = "POST /mcp HTTP/1.1\r\nhost: localhost\r\ncontent-length: 40\r\n\r\n{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"ping\"}";
        let res = handle_http_request(&server, req);
        assert!(res.starts_with("HTTP/1.1 200 OK"));
        assert!(res.contains("\"id\":5"));
        let not_found = handle_http_request(&server, "GET / HTTP/1.1\r\n\r\n");
        assert!(not_found.starts_with("HTTP/1.1 404"));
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
