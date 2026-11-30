//! Checkpoints: named, restorable snapshots of a working folder.
//!
//! Upstream takes checkpoints so a chat's work can be rolled back.
//! A checkpoint copies the folder's files (excluding `.git` and the
//! checkpoint store itself) into `.cos-checkpoints/<id>/` next to a
//! JSON manifest. Restore copies them back; files created after the
//! checkpoint are left alone (restore is not a delete).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CHECKPOINT_DIR: &str = ".cos-checkpoints";
const SKIP_DIRS: [&str; 3] = [".git", "target", CHECKPOINT_DIR];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub id: String,
    pub root: PathBuf,
    pub created_unix: u64,
    /// File paths relative to the root, sorted.
    pub files: Vec<String>,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn collect_files(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            collect_files(&path, base, out)?;
        } else if path.is_file() {
            out.push(path.strip_prefix(base).unwrap_or(&path).to_path_buf());
        }
    }
    Ok(())
}

/// Create a checkpoint of `root` under `id`. Errors when `id` is taken.
pub fn create(root: &Path, id: &str) -> std::io::Result<Checkpoint> {
    let store = root.join(CHECKPOINT_DIR).join(id);
    if store.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("checkpoint already exists: {id}"),
        ));
    }
    let mut rel_files = Vec::new();
    collect_files(root, root, &mut rel_files)?;
    rel_files.sort();
    let mut names = Vec::new();
    for rel in &rel_files {
        let dest = store.join(rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(root.join(rel), &dest)?;
        names.push(rel.to_string_lossy().replace('\\', "/"));
    }
    let checkpoint = Checkpoint {
        id: id.to_string(),
        root: root.to_path_buf(),
        created_unix: now_unix(),
        files: names,
    };
    let manifest = serde_json::to_string_pretty(&checkpoint)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(store.join("manifest.json"), manifest)?;
    Ok(checkpoint)
}

/// List checkpoint ids stored for `root`, sorted.
pub fn list(root: &Path) -> Vec<String> {
    let dir = root.join(CHECKPOINT_DIR);
    let mut ids = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                ids.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    ids.sort();
    ids
}

/// Read one checkpoint's manifest.
pub fn get(root: &Path, id: &str) -> std::io::Result<Checkpoint> {
    let text = std::fs::read_to_string(root.join(CHECKPOINT_DIR).join(id).join("manifest.json"))?;
    serde_json::from_str(&text).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Restore the checkpoint's files over the working folder.
/// Returns how many files were written.
pub fn restore(root: &Path, id: &str) -> std::io::Result<usize> {
    let checkpoint = get(root, id)?;
    let store = root.join(CHECKPOINT_DIR).join(id);
    let mut written = 0;
    for rel in &checkpoint.files {
        let dest = root.join(rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(store.join(rel), &dest)?;
        written += 1;
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cos-ckpt-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).expect("mkdir");
        fs::write(dir.join("a.txt"), "alpha").expect("write a");
        fs::write(dir.join("sub/b.txt"), "beta").expect("write b");
        dir
    }

    #[test]
    fn create_list_restore_roundtrip() {
        let root = temp_root("roundtrip");
        let ckpt = create(&root, "c1").expect("create");
        assert_eq!(ckpt.files, vec!["a.txt", "sub/b.txt"]);
        assert_eq!(list(&root), vec!["c1"]);
        fs::write(root.join("a.txt"), "CHANGED").expect("mutate");
        let n = restore(&root, "c1").expect("restore");
        assert_eq!(n, 2);
        assert_eq!(
            fs::read_to_string(root.join("a.txt")).expect("read"),
            "alpha"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn duplicate_id_is_an_error() {
        let root = temp_root("dup");
        create(&root, "c1").expect("first");
        assert!(create(&root, "c1").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn checkpoint_store_is_not_snapshotted() {
        let root = temp_root("selfskip");
        create(&root, "c1").expect("first");
        let second = create(&root, "c2").expect("second");
        assert_eq!(second.files, vec!["a.txt", "sub/b.txt"]);
        let _ = fs::remove_dir_all(&root);
    }
}
