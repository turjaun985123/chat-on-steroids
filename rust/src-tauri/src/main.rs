// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Tauri 2 shell for Chat On Steroids (Rust rebuild).
//!
//! The shell is deliberately thin: it owns no business logic. State
//! lives in cos-core, tools live in cos-mcp, and these commands are
//! intents over them — the same split the upstream Electron app has
//! between its main process and renderer, without the Node runtime.

use cos_core::{CapabilitySet, FolderGrant, Project, Store};
use std::sync::Mutex;
use tauri::State;

struct AppState {
    store: Mutex<Store>,
    caps: Mutex<CapabilitySet>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            store: Mutex::new(Store::new()),
            caps: Mutex::new(CapabilitySet::new()),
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
    if let Ok(mut store) = state.store.lock() {
        store.add_project(project);
        return store.projects.clone();
    }
    Vec::new()
}

/// Approve a folder for chat access. This is the ONLY way a folder
/// becomes reachable by the MCP tools from the UI.
#[tauri::command]
fn grant_folder(
    state: State<'_, AppState>,
    root: String,
    can_write: bool,
    can_execute: bool,
) -> usize {
    if let Ok(mut caps) = state.caps.lock() {
        caps.grant(FolderGrant::new(root, can_write, can_execute));
        return caps.grants().len();
    }
    0
}

#[tauri::command]
fn check_access(state: State<'_, AppState>, path: String, write: bool) -> bool {
    let access = if write {
        cos_core::Access::Write
    } else {
        cos_core::Access::Read
    };
    state
        .caps
        .lock()
        .map(|caps| caps.is_allowed(path, access))
        .unwrap_or(false)
}

fn main() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            list_projects,
            add_project,
            grant_folder,
            check_access
        ])
        .run(tauri::generate_context!())
        .expect("error while running Chat On Steroids");
}
