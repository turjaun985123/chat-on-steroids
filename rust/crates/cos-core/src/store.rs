//! Projects and chats: the durable organisational model.
//!
//! Mirrors the upstream app: chats live in projects, a project's folder
//! is where its chats work, and extra folders can be attached as
//! read-only context (they never become the working folder and never
//! widen what a chat may touch — that is the capability layer's job).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A project: a working folder plus the chats that work in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    /// The folder chats in this project work in.
    pub root: PathBuf,
    /// Extra folders ChatGPT may read for context. Never writable
    /// working folders; see the module docs.
    #[serde(default)]
    pub context_folders: Vec<PathBuf>,
}

/// One conversation. Model and effort are chosen per chat, as upstream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    pub project_id: String,
    pub title: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

/// The whole store, persisted as one JSON document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub chats: Vec<Chat>,
}

impl Store {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_project(&mut self, project: Project) {
        self.projects.push(project);
    }

    pub fn add_chat(&mut self, chat: Chat) {
        self.chats.push(chat);
    }

    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    pub fn chats_in_project(&self, project_id: &str) -> Vec<&Chat> {
        self.chats
            .iter()
            .filter(|c| c.project_id == project_id)
            .collect()
    }

    /// Move a chat to another project (upstream supports this from the
    /// chat menu and by drag-and-drop, with undo at the UI layer).
    pub fn move_chat(&mut self, chat_id: &str, to_project: &str) -> bool {
        if !self.projects.iter().any(|p| p.id == to_project) {
            return false;
        }
        match self.chats.iter_mut().find(|c| c.id == chat_id) {
            Some(chat) => {
                chat.project_id = to_project.to_string();
                true
            }
            None => false,
        }
    }

    pub fn save(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(path, json)
    }

    pub fn load(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        serde_json::from_str(&text)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Store {
        let mut store = Store::new();
        store.add_project(Project {
            id: "p1".into(),
            name: "One".into(),
            root: PathBuf::from("/tmp/one"),
            context_folders: vec![PathBuf::from("/tmp/shared")],
        });
        store.add_project(Project {
            id: "p2".into(),
            name: "Two".into(),
            root: PathBuf::from("/tmp/two"),
            context_folders: vec![],
        });
        store.add_chat(Chat {
            id: "c1".into(),
            project_id: "p1".into(),
            title: "Hello".into(),
            model: Some("gpt-test".into()),
            effort: None,
        });
        store
    }

    #[test]
    fn chats_group_by_project() {
        let store = fixture();
        assert_eq!(store.chats_in_project("p1").len(), 1);
        assert_eq!(store.chats_in_project("p2").len(), 0);
    }

    #[test]
    fn move_chat_validates_target() {
        let mut store = fixture();
        assert!(store.move_chat("c1", "p2"));
        assert_eq!(store.chats_in_project("p2").len(), 1);
        assert!(!store.move_chat("c1", "nope"));
        assert!(!store.move_chat("nope", "p1"));
    }

    #[test]
    fn save_load_roundtrip() {
        let store = fixture();
        let path = std::env::temp_dir().join(format!("cos-store-test-{}.json", std::process::id()));
        store.save(&path).expect("save");
        let loaded = Store::load(&path).expect("load");
        assert_eq!(store, loaded);
        let _ = std::fs::remove_file(&path);
    }
}
