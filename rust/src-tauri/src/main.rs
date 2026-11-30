// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Tauri 2 shell for Chat On Steroids (Rust rebuild).
//!
//! The shell is deliberately thin: it owns no business logic. State
//! lives in cos-core, tools live in cos-mcp, and these commands are
//! intents over them — the same split the upstream Electron app has
//! between its main process and renderer, without the Node runtime.
//!
//! Persistence: the project/chat store and the folder grants are
//! saved as JSON in the app data directory and reloaded at startup,
//! so projects and approvals survive restarts (grants are data the
//! user chose; nothing here widens them).

use cos_bridge::notify::Notifier;
use cos_bridge::{NtfyNotifier, Pairing, TelegramNotifier};
use cos_core::{
    Access, CapabilitySet, Chat, FolderGrant, Project, Role, Store, Turn, TurnLog, UsageLedger,
    Worker, WorkerPool,
};
use cos_mcp::ToolServer;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Manager, State};

struct AppState {
    store: Mutex<Store>,
    caps: Mutex<CapabilitySet>,
    data_dir: Mutex<PathBuf>,
    workers: Mutex<WorkerPool>,
    /// Notification channels. The Telegram bot token lives ONLY in
    /// memory — it is never written to the store files.
    ntfy_topic: Mutex<Option<String>>,
    telegram: Mutex<Option<(String, String)>>,
    /// Next Telegram getUpdates offset (steering loop cursor).
    telegram_offset: Mutex<u64>,
    /// Privacy toggle: include chat details in notifications.
    notify_details: Mutex<bool>,
    pairing: Mutex<Option<Pairing>>,
    /// Per-chat turn logs (the session recorder) and usage ledger.
    turn_logs: Mutex<std::collections::HashMap<String, TurnLog>>,
    usage: Mutex<UsageLedger>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            store: Mutex::new(Store::new()),
            caps: Mutex::new(CapabilitySet::new()),
            data_dir: Mutex::new(PathBuf::new()),
            workers: Mutex::new(WorkerPool::default()),
            ntfy_topic: Mutex::new(None),
            telegram: Mutex::new(None),
            telegram_offset: Mutex::new(0),
            notify_details: Mutex::new(false),
            pairing: Mutex::new(None),
            turn_logs: Mutex::new(std::collections::HashMap::new()),
            usage: Mutex::new(UsageLedger::new()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GrantRecord {
    root: String,
    can_write: bool,
    can_execute: bool,
}

#[derive(Debug, Clone, Serialize)]
struct GrantInfo {
    root: String,
    can_write: bool,
    can_execute: bool,
}

fn persist(state: &AppState) {
    let Ok(dir) = state.data_dir.lock() else {
        return;
    };
    if dir.as_os_str().is_empty() {
        return;
    }
    if let Ok(store) = state.store.lock() {
        let _ = store.save(dir.join("store.json"));
    }
    if let Ok(caps) = state.caps.lock() {
        let records: Vec<GrantRecord> = caps
            .grants()
            .iter()
            .map(|g| GrantRecord {
                root: g.root().to_string_lossy().into_owned(),
                can_write: g.can_write(),
                can_execute: g.can_execute(),
            })
            .collect();
        if let Ok(json) = serde_json::to_string_pretty(&records) {
            let _ = std::fs::write(dir.join("grants.json"), json);
        }
    }
}

#[tauri::command]
fn list_projects(state: State<'_, AppState>) -> Vec<Project> {
    state
        .store
        .lock()
        .map(|s| s.projects.clone())
        .unwrap_or_default()
}

#[tauri::command]
fn add_project(state: State<'_, AppState>, project: Project) -> Vec<Project> {
    let projects = if let Ok(mut store) = state.store.lock() {
        store.add_project(project);
        store.projects.clone()
    } else {
        Vec::new()
    };
    persist(&state);
    projects
}

#[tauri::command]
fn list_chats(state: State<'_, AppState>, project_id: String) -> Vec<Chat> {
    state
        .store
        .lock()
        .map(|s| {
            s.chats_in_project(&project_id)
                .into_iter()
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

#[tauri::command]
fn add_chat(state: State<'_, AppState>, chat: Chat) -> Vec<Chat> {
    let project_id = chat.project_id.clone();
    let chats = if let Ok(mut store) = state.store.lock() {
        store.add_chat(chat);
        store
            .chats_in_project(&project_id)
            .into_iter()
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    persist(&state);
    chats
}

#[tauri::command]
fn move_chat(state: State<'_, AppState>, chat_id: String, to_project: String) -> bool {
    let moved = state
        .store
        .lock()
        .map(|mut s| s.move_chat(&chat_id, &to_project))
        .unwrap_or(false);
    if moved {
        persist(&state);
    }
    moved
}

/// Approve a folder for chat access. This is the ONLY way a folder
/// becomes reachable by the MCP tools from the UI.
#[tauri::command]
fn grant_folder(
    state: State<'_, AppState>,
    root: String,
    can_write: bool,
    can_execute: bool,
) -> Vec<GrantInfo> {
    if let Ok(mut caps) = state.caps.lock() {
        caps.grant(FolderGrant::new(root, can_write, can_execute));
    }
    persist(&state);
    list_grants(state)
}

#[tauri::command]
fn list_grants(state: State<'_, AppState>) -> Vec<GrantInfo> {
    state
        .caps
        .lock()
        .map(|caps| {
            caps.grants()
                .iter()
                .map(|g| GrantInfo {
                    root: g.root().to_string_lossy().into_owned(),
                    can_write: g.can_write(),
                    can_execute: g.can_execute(),
                })
                .collect()
        })
        .unwrap_or_default()
}

#[tauri::command]
fn check_access(state: State<'_, AppState>, path: String, write: bool) -> bool {
    let access = if write { Access::Write } else { Access::Read };
    state
        .caps
        .lock()
        .map(|caps| caps.is_allowed(path, access))
        .unwrap_or(false)
}

/// Run one MCP tool through the same ToolServer the external MCP
/// clients use, with the shell's current grants. Returns the raw
/// JSON-RPC response line so the UI renders exactly what a chat sees.
#[tauri::command]
fn call_tool(state: State<'_, AppState>, name: String, arguments: serde_json::Value) -> String {
    let Ok(caps) = state.caps.lock() else {
        return String::new();
    };
    let server = ToolServer::new(caps.clone());
    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": name, "arguments": arguments }
    });
    server.handle_line(&request.to_string())
}

#[tauri::command]
fn list_workers(state: State<'_, AppState>) -> Vec<Worker> {
    state
        .workers
        .lock()
        .map(|p| p.workers.clone())
        .unwrap_or_default()
}

#[tauri::command]
fn add_worker(
    state: State<'_, AppState>,
    name: String,
    brief: String,
    commands: Vec<String>,
) -> Vec<Worker> {
    if let Ok(mut pool) = state.workers.lock() {
        let mut worker = Worker::new(format!("w-{}", pool.workers.len() + 1), name, brief);
        worker.commands = commands;
        pool.add(worker);
        return pool.workers.clone();
    }
    Vec::new()
}

/// Run all queued workers in `cwd` (which must hold an execute grant).
/// Returns how many workers ran.
#[tauri::command]
fn run_workers(state: State<'_, AppState>, cwd: String) -> usize {
    let (Ok(mut pool), Ok(caps)) = (state.workers.lock(), state.caps.lock()) else {
        return 0;
    };
    pool.run_pending(&caps, std::path::Path::new(&cwd))
}

/// Compact & Resume: snapshot the chat + worker history as JSON,
/// ready to seed a fresh chat.
#[tauri::command]
fn compact_chat(state: State<'_, AppState>, chat_id: String, summary: String) -> String {
    let summaries = state
        .workers
        .lock()
        .map(|p| p.summaries())
        .unwrap_or_default();
    let snapshot = cos_core::compact_snapshot(chat_id, summary, summaries, None);
    serde_json::to_string_pretty(&snapshot).unwrap_or_default()
}

#[tauri::command]
fn configure_ntfy(state: State<'_, AppState>, topic: String) -> bool {
    if let Ok(mut slot) = state.ntfy_topic.lock() {
        *slot = Some(topic);
        return true;
    }
    false
}

#[tauri::command]
fn configure_telegram(state: State<'_, AppState>, bot_token: String, chat_id: String) -> bool {
    if let Ok(mut slot) = state.telegram.lock() {
        *slot = Some((bot_token, chat_id));
        return true;
    }
    false
}

/// Send a phone notification on every configured channel.
/// Returns one result line per channel ("ntfy: ok", ...).
#[tauri::command]
fn send_notification(state: State<'_, AppState>, title: String, body: String) -> Vec<String> {
    let include_details = state.notify_details.lock().map(|d| *d).unwrap_or(false);
    let mut results = Vec::new();
    if let Ok(slot) = state.ntfy_topic.lock() {
        if let Some(topic) = slot.as_ref() {
            let mut notifier = NtfyNotifier::new(topic.clone());
            notifier.include_details = include_details;
            results.push(match notifier.notify(&title, &body) {
                Ok(()) => "ntfy: ok".to_string(),
                Err(e) => format!("ntfy: {e}"),
            });
        }
    }
    if let Ok(slot) = state.telegram.lock() {
        if let Some((token, chat_id)) = slot.as_ref() {
            let notifier = TelegramNotifier {
                bot_token: token.clone(),
                chat_id: chat_id.clone(),
                include_details,
            };
            results.push(match notifier.notify(&title, &body) {
                Ok(()) => "telegram: ok".to_string(),
                Err(e) => format!("telegram: {e}"),
            });
        }
    }
    if results.is_empty() {
        results.push("no notification channel configured".to_string());
    }
    results
}

/// Start a pairing: returns the code to send to your bot / enter in
/// the extension. Valid once, for a few minutes.
#[tauri::command]
fn pairing_code(state: State<'_, AppState>) -> String {
    let pairing = Pairing::generate();
    let code = pairing.code().to_string();
    if let Ok(mut slot) = state.pairing.lock() {
        *slot = Some(pairing);
    }
    code
}

#[tauri::command]
fn verify_pairing(state: State<'_, AppState>, code: String) -> bool {
    if let Ok(mut slot) = state.pairing.lock() {
        if let Some(pairing) = slot.as_mut() {
            if pairing.verify(&code) {
                pairing.consume();
                return true;
            }
        }
    }
    false
}

#[tauri::command]
fn list_plugins(dir: String) -> Vec<cos_core::PluginManifest> {
    cos_core::catalog::discover_plugins(std::path::Path::new(&dir))
}

#[tauri::command]
fn list_skills(dir: String) -> Vec<cos_core::Skill> {
    cos_core::catalog::discover_skills(std::path::Path::new(&dir))
}

#[tauri::command]
fn list_pets(dir: String) -> Vec<cos_core::Pet> {
    cos_core::catalog::discover_pets(std::path::Path::new(&dir))
}

fn parse_role(role: &str) -> Role {
    match role {
        "assistant" => Role::Assistant,
        "tool" => Role::Tool,
        "system" => Role::System,
        _ => Role::User,
    }
}

/// Record one turn in a chat's log (the session recorder). User and
/// assistant turns also feed the usage ledger.
#[tauri::command]
fn record_turn(
    state: State<'_, AppState>,
    chat_id: String,
    role: String,
    text: String,
    model: String,
) -> Vec<Turn> {
    let parsed = parse_role(&role);
    let mut turns = Vec::new();
    if let Ok(mut logs) = state.turn_logs.lock() {
        let log = logs
            .entry(chat_id.clone())
            .or_insert_with(|| TurnLog::new(chat_id.clone()));
        log.record(parsed, text.clone());
        turns = log.turns.clone();
    }
    if parsed == Role::Assistant {
        if let Ok(mut usage) = state.usage.lock() {
            usage.record_exchange(&chat_id, &model, "", &text);
        }
    }
    persist_session(&state);
    turns
}

/// Save turn logs + usage to the app data dir (they load again at
/// startup in setup) — the recorder must survive restarts.
fn persist_session(state: &State<'_, AppState>) {
    let Ok(dir) = state.data_dir.lock().map(|d| d.clone()) else {
        return;
    };
    if let Ok(logs) = state.turn_logs.lock() {
        if let Ok(text) = serde_json::to_string(&*logs) {
            let _ = std::fs::write(dir.join("turns.json"), text);
        }
    }
    if let Ok(usage) = state.usage.lock() {
        if let Ok(text) = serde_json::to_string(&*usage) {
            let _ = std::fs::write(dir.join("usage.json"), text);
        }
    }
}

#[tauri::command]
fn list_turns(state: State<'_, AppState>, chat_id: String) -> Vec<Turn> {
    state
        .turn_logs
        .lock()
        .map(|logs| {
            logs.get(&chat_id)
                .map(|l| l.turns.clone())
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

#[tauri::command]
fn export_chat_markdown(state: State<'_, AppState>, chat_id: String, title: String) -> String {
    state
        .turn_logs
        .lock()
        .map(|logs| {
            logs.get(&chat_id)
                .map(|l| l.export_markdown(&title))
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

#[tauri::command]
fn export_chat_html(state: State<'_, AppState>, chat_id: String, title: String) -> String {
    state
        .turn_logs
        .lock()
        .map(|logs| {
            logs.get(&chat_id)
                .map(|l| l.export_html(&title))
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

/// Extractive summary of a chat (the Compact engine's summariser).
#[tauri::command]
fn summarize_chat(state: State<'_, AppState>, chat_id: String, max_sentences: usize) -> String {
    state
        .turn_logs
        .lock()
        .map(|logs| {
            logs.get(&chat_id)
                .map(|l| cos_core::summarize::summarize_turns(&l.turns, max_sentences))
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

/// Search a chat's turns (indices of matches, case-insensitive).
#[tauri::command]
fn search_chat_turns(state: State<'_, AppState>, chat_id: String, query: String) -> Vec<usize> {
    state
        .turn_logs
        .lock()
        .map(|logs| {
            logs.get(&chat_id)
                .map(|l| cos_core::chat_ops::search_turns(l, &query))
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

#[tauri::command]
fn toggle_chat_bookmark(state: State<'_, AppState>, chat_id: String, index: usize) -> Vec<usize> {
    let mut result = Vec::new();
    if let Ok(mut logs) = state.turn_logs.lock() {
        if let Some(log) = logs.get_mut(&chat_id) {
            log.toggle_bookmark(index);
            result = log.bookmarks.clone();
        }
    }
    persist_session(&state);
    result
}

#[tauri::command]
fn list_chat_bookmarks(state: State<'_, AppState>, chat_id: String) -> Vec<usize> {
    state
        .turn_logs
        .lock()
        .map(|logs| {
            logs.get(&chat_id)
                .map(|l| l.bookmarks.clone())
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

/// Usage totals as JSON: { grand, csv } for the usage panel.
#[tauri::command]
fn usage_report(state: State<'_, AppState>) -> String {
    state
        .usage
        .lock()
        .map(|usage| {
            let grand = usage.grand_total();
            serde_json::json!({
                "turns": grand.turns,
                "input_tokens": grand.input_tokens,
                "output_tokens": grand.output_tokens,
                "csv": usage.export_csv()
            })
            .to_string()
        })
        .unwrap_or_default()
}

/// Diagnostics report (redacted, shareable) from live app state.
#[tauri::command]
fn diagnostics_report(state: State<'_, AppState>) -> String {
    let (projects, chats, grant_names) = state
        .store
        .lock()
        .map(|s| {
            (
                s.projects.len(),
                s.chats.len(),
                s.projects
                    .iter()
                    .map(|p| cos_core::diagnostics::redact_path(&p.root.to_string_lossy()))
                    .collect::<Vec<_>>(),
            )
        })
        .unwrap_or((0, 0, Vec::new()));
    let (total_turns, bookmarked) = state
        .turn_logs
        .lock()
        .map(|logs| {
            (
                logs.values().map(|l| l.turns.len()).sum::<usize>(),
                logs.values().map(|l| l.bookmarks.len()).sum::<usize>(),
            )
        })
        .unwrap_or((0, 0));
    let input = cos_core::diagnostics::DiagInput {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        project_count: projects,
        chat_count: chats,
        total_turns,
        bookmarked_turns: bookmarked,
        grant_names,
        mcp_tool_count: 36,
        telegram_configured: state.telegram.lock().map(|t| t.is_some()).unwrap_or(false),
        ntfy_configured: state.ntfy_topic.lock().map(|t| t.is_some()).unwrap_or(false),
        notify_details: state.notify_details.lock().map(|d| *d).unwrap_or(false),
    };
    cos_core::diagnostics::render_report(&input)
}

/// Unified diff of a stored turn against proposed new text.
#[tauri::command]
fn turn_diff(state: State<'_, AppState>, chat_id: String, index: usize, new_text: String) -> String {
    let old = state
        .turn_logs
        .lock()
        .ok()
        .and_then(|logs| {
            logs.get(&chat_id)
                .and_then(|l| l.turns.iter().find(|t| t.index == index))
                .map(|t| t.text.clone())
        })
        .unwrap_or_default();
    let diff = cos_core::diff::diff_lines(&old, &new_text);
    let (added, removed) = cos_core::diff::change_counts(&diff);
    format!("+{added} -{removed}\n{}", cos_core::diff::render_unified(&diff))
}

/// The ChatGPT page-automation plan for a prompt, as JSON.
#[tauri::command]
fn page_plan(prompt: String) -> String {
    serde_json::to_string_pretty(&cos_bridge::page::send_and_read_plan(&prompt))
        .unwrap_or_default()
}

/// Loop runner decision for a goal JSON (what would Loop do next?).
#[tauri::command]
fn loop_decision(goal_json: String, attempts: u32) -> String {
    let goal: cos_core::session::Goal = match serde_json::from_str(&goal_json) {
        Ok(g) => g,
        Err(e) => return format!("invalid goal JSON: {e}"),
    };
    let policy = cos_core::loop_runner::RetryPolicy::default();
    format!("{:?}", cos_core::loop_runner::next_action(&goal, attempts, &policy))
}

/// Parse a phone remote-control command into the allowlist.
#[tauri::command]
fn remote_command_parse(text: String) -> String {
    format!("{:?}", cos_core::remote::parse_remote_command(&text))
}

/// Build the tunnel command line for a provider kind + port.
#[tauri::command]
fn tunnel_command(kind: String, port: u16) -> String {
    let kind = match kind.as_str() {
        "ngrok" => cos_bridge::tunnel::TunnelKind::Ngrok,
        "cloudflare" => cos_bridge::tunnel::TunnelKind::Cloudflare,
        other => cos_bridge::tunnel::TunnelKind::Custom(other.to_string()),
    };
    let (program, args) = cos_bridge::tunnel::tunnel_command(&kind, port);
    format!("{program} {}", args.join(" "))
}

/// Privacy setting: whether notifications may include chat details
/// (default off — titles only).
#[tauri::command]
fn set_notify_details(state: State<'_, AppState>, include: bool) -> bool {
    if let Ok(mut slot) = state.notify_details.lock() {
        *slot = include;
        return true;
    }
    false
}

/// Poll the Telegram bot once for steering commands. Only messages
/// from the configured chat count; each update is consumed exactly
/// once via the stored offset. Remote approval stays Forbidden —
/// the parser enforces it, this loop only reports what arrived.
#[tauri::command]
fn telegram_poll_once(state: State<'_, AppState>) -> Vec<String> {
    let Some((token, chat_id)) = state.telegram.lock().ok().and_then(|slot| slot.clone()) else {
        return vec!["telegram not configured".to_string()];
    };
    let offset = state.telegram_offset.lock().map(|o| *o).unwrap_or(0);
    let body = match cos_bridge::notify::fetch_telegram_updates(&token, offset) {
        Ok(text) => text,
        Err(e) => return vec![e],
    };
    let updates = cos_bridge::notify::parse_telegram_updates(&body);
    if let Some(next) = cos_bridge::notify::next_update_offset(&updates) {
        if let Ok(mut slot) = state.telegram_offset.lock() {
            *slot = next;
        }
    }
    updates
        .iter()
        .filter(|u| u.chat_id == chat_id)
        .map(|u| format!("{:?}: {}", u.command, u.text))
        .collect()
}

/// Check GitHub for a newer rust-v* release of the fork.
#[tauri::command]
fn check_update() -> String {
    let current = env!("CARGO_PKG_VERSION");
    match cos_bridge::updates::fetch_releases("turjaun985123", "chat-on-steroids") {
        Ok(body) => match cos_bridge::updates::newest_rust_tag(&body) {
            Some(tag) if cos_bridge::updates::is_newer(current, &tag) => {
                format!("update available: {tag} (you run {current})")
            }
            Some(tag) => format!("up to date: {tag} (you run {current})"),
            None => format!("no rust-v* release found (you run {current})"),
        },
        Err(e) => e,
    }
}

/// Invoke a skill by name from a directory: returns the skill's
/// prompt body (its SKILL.md without front matter).
#[tauri::command]
fn invoke_skill(dir: String, name: String) -> String {
    let skills = cos_core::catalog::discover_skills(std::path::Path::new(&dir));
    match skills.iter().find(|s| s.name == name) {
        Some(skill) => cos_core::catalog::skill_body(skill)
            .unwrap_or_else(|| format!("skill '{name}' has an empty body")),
        None => format!("no skill named '{name}' in {dir}"),
    }
}

fn main() {
    tauri::Builder::default()
        .manage(AppState::default())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let state = app.state::<AppState>();
            if let Ok(mut d) = state.data_dir.lock() {
                *d = dir.clone();
            }
            if let Ok(loaded) = Store::load(dir.join("store.json")) {
                if let Ok(mut store) = state.store.lock() {
                    *store = loaded;
                }
            }
            if let Ok(text) = std::fs::read_to_string(dir.join("grants.json")) {
                if let Ok(records) = serde_json::from_str::<Vec<GrantRecord>>(&text) {
                    if let Ok(mut caps) = state.caps.lock() {
                        for r in records {
                            caps.grant(FolderGrant::new(r.root, r.can_write, r.can_execute));
                        }
                    }
                }
            }
            if let Ok(text) = std::fs::read_to_string(dir.join("turns.json")) {
                if let Ok(logs) =
                    serde_json::from_str::<std::collections::HashMap<String, TurnLog>>(&text)
                {
                    if let Ok(mut slot) = state.turn_logs.lock() {
                        *slot = logs;
                    }
                }
            }
            if let Ok(text) = std::fs::read_to_string(dir.join("usage.json")) {
                if let Ok(usage) = serde_json::from_str::<UsageLedger>(&text) {
                    if let Ok(mut slot) = state.usage.lock() {
                        *slot = usage;
                    }
                }
            }
            // System tray: Show / Quit. The app keeps running in the
            // tray like upstream, so notifications and the MCP host
            // stay alive with the window closed.
            {
                use tauri::menu::{Menu, MenuItem};
                use tauri::tray::TrayIconBuilder;
                let show = MenuItem::with_id(app, "show", "Show", true, None::<&str>)?;
                let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&show, &quit])?;
                let mut tray = TrayIconBuilder::new()
                    .menu(&menu)
                    .tooltip("Chat On Steroids")
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "quit" => app.exit(0),
                        "show" => {
                            if let Some(window) = app.get_webview_window("main") {
                                let _ = window.show();
                                let _ = window.set_focus();
                            }
                        }
                        _ => {}
                    });
                if let Some(icon) = app.default_window_icon() {
                    tray = tray.icon(icon.clone());
                }
                let _ = tray.build(app);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_projects,
            add_project,
            list_chats,
            add_chat,
            move_chat,
            grant_folder,
            list_grants,
            check_access,
            call_tool,
            list_workers,
            add_worker,
            run_workers,
            compact_chat,
            configure_ntfy,
            configure_telegram,
            send_notification,
            pairing_code,
            verify_pairing,
            list_plugins,
            list_skills,
            list_pets,
            record_turn,
            list_turns,
            export_chat_markdown,
            export_chat_html,
            summarize_chat,
            usage_report,
            search_chat_turns,
            toggle_chat_bookmark,
            list_chat_bookmarks,
            telegram_poll_once,
            check_update,
            invoke_skill,
            set_notify_details,
            loop_decision,
            remote_command_parse,
            tunnel_command,
            diagnostics_report,
            turn_diff,
            page_plan
        ])
        .run(tauri::generate_context!())
        .expect("error while running Chat On Steroids");
}
