//! Capability sandbox: the security core of Chat On Steroids.
//!
//! A chat may only touch folders the user explicitly approved, and only
//! in the way they approved (read, write, execute). Every file and shell
//! tool in cos-mcp checks here first. Paths are canonicalised before the
//! check so `..`, symlinks and relative tricks cannot escape a grant.

use std::path::{Path, PathBuf};

/// What a tool wants to do with a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    Read,
    Write,
    Execute,
}

/// One user-approved folder and what may happen inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderGrant {
    root: PathBuf,
    can_write: bool,
    can_execute: bool,
}

impl FolderGrant {
    /// Create a grant for `root`. The root is canonicalised when it
    /// exists so later checks compare real paths, not spellings.
    pub fn new(root: impl AsRef<Path>, can_write: bool, can_execute: bool) -> Self {
        let root = root.as_ref();
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        Self {
            root,
            can_write,
            can_execute,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn can_write(&self) -> bool {
        self.can_write
    }

    pub fn can_execute(&self) -> bool {
        self.can_execute
    }

    fn permits(&self, access: Access) -> bool {
        match access {
            Access::Read => true,
            Access::Write => self.can_write,
            Access::Execute => self.can_execute,
        }
    }

    fn contains(&self, canonical: &Path) -> bool {
        canonical == self.root || canonical.starts_with(&self.root)
    }
}

/// The full set of folders the user has approved.
#[derive(Debug, Clone, Default)]
pub struct CapabilitySet {
    grants: Vec<FolderGrant>,
}

impl CapabilitySet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn grant(&mut self, grant: FolderGrant) {
        self.grants.push(grant);
    }

    pub fn grants(&self) -> &[FolderGrant] {
        &self.grants
    }

    /// True when some grant covers `path` for `access`.
    /// Fails closed: unparseable or unapproved paths are denied.
    pub fn is_allowed(&self, path: impl AsRef<Path>, access: Access) -> bool {
        let Some(canonical) = canonicalise_lenient(path.as_ref()) else {
            return false;
        };
        self.grants
            .iter()
            .any(|g| g.contains(&canonical) && g.permits(access))
    }
}

/// Canonicalise a path that may not exist yet (e.g. a file about to be
/// written): canonicalise the deepest existing ancestor, then re-append
/// the remaining components. Returns None when no ancestor exists.
fn canonicalise_lenient(path: &Path) -> Option<PathBuf> {
    if let Ok(c) = path.canonicalize() {
        return Some(c);
    }
    let mut ancestor = path.parent()?;
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(c) = ancestor.canonicalize() {
            let mut out = c;
            for part in tail.iter().rev() {
                out.push(part);
            }
            return Some(out);
        }
        tail.push(ancestor.file_name()?.to_os_string());
        ancestor = ancestor.parent()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cos-core-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn read_inside_grant_allowed_outside_denied() {
        let dir = temp_dir("read");
        let file = dir.join("a.txt");
        fs::write(&file, "hi").expect("write fixture");
        let mut caps = CapabilitySet::new();
        caps.grant(FolderGrant::new(&dir, false, false));
        assert!(caps.is_allowed(&file, Access::Read));
        assert!(caps.is_allowed(&dir, Access::Read));
        assert!(!caps.is_allowed("/etc/hostname", Access::Read));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_requires_write_grant() {
        let dir = temp_dir("write");
        let mut caps = CapabilitySet::new();
        caps.grant(FolderGrant::new(&dir, false, false));
        assert!(!caps.is_allowed(dir.join("new.txt"), Access::Write));
        let mut caps2 = CapabilitySet::new();
        caps2.grant(FolderGrant::new(&dir, true, false));
        assert!(caps2.is_allowed(dir.join("new.txt"), Access::Write));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dotdot_escape_is_denied() {
        let dir = temp_dir("escape");
        let sub = dir.join("sub");
        fs::create_dir_all(&sub).expect("mkdir sub");
        let mut caps = CapabilitySet::new();
        caps.grant(FolderGrant::new(&sub, true, true));
        let escape = sub.join("..").join("secret.txt");
        assert!(!caps.is_allowed(&escape, Access::Read));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn execute_requires_execute_grant() {
        let dir = temp_dir("exec");
        let mut caps = CapabilitySet::new();
        caps.grant(FolderGrant::new(&dir, true, false));
        assert!(!caps.is_allowed(&dir, Access::Execute));
        let _ = fs::remove_dir_all(&dir);
    }
}
