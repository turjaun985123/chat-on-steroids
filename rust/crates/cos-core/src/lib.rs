//! cos-core: the pure-Rust heart of Chat On Steroids.
//!
//! Everything the app can do is decided here, with no Tauri or UI
//! dependency, so the whole surface is unit-testable in CI:
//! - [`capability`]: which folders a chat may touch, and how.
//! - [`store`]: projects, chats and their durable JSON persistence.
//! - [`session`]: Goal/Loop state machine and Compact & Resume snapshots.

pub mod capability;
pub mod catalog;
pub mod chat_ops;
pub mod checkpoint;
pub mod diagnostics;
pub mod diff;
pub mod loop_runner;
pub mod notify_policy;
pub mod prompt;
pub mod quota;
pub mod remote;
pub mod sound;
pub mod recovery;
pub mod session;
pub mod store;
pub mod summarize;
pub mod turns;
pub mod usage;
pub mod worker;

pub use capability::{Access, CapabilitySet, FolderGrant};
pub use catalog::{Pet, PluginManifest, Skill};
pub use checkpoint::Checkpoint;
pub use recovery::{RecoveryEvent, RecoveryLog};
pub use session::{compact_snapshot, CompactSnapshot, Goal, GoalStatus, Step};
pub use store::{Chat, Project, Store};
pub use turns::{Role, Turn, TurnLog};
pub use usage::UsageLedger;
pub use worker::{Worker, WorkerPool, WorkerStatus};
