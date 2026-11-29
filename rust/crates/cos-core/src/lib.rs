//! cos-core: the pure-Rust heart of Chat On Steroids.
//!
//! Everything the app can do is decided here, with no Tauri or UI
//! dependency, so the whole surface is unit-testable in CI:
//! - [`capability`]: which folders a chat may touch, and how.
//! - [`store`]: projects, chats and their durable JSON persistence.
//! - [`session`]: Goal/Loop state machine and Compact & Resume snapshots.

pub mod capability;
pub mod checkpoint;
pub mod session;
pub mod store;

pub use capability::{Access, CapabilitySet, FolderGrant};
pub use checkpoint::Checkpoint;
pub use session::{CompactSnapshot, Goal, GoalStatus, Step};
pub use store::{Chat, Project, Store};
