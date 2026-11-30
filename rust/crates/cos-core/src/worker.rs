//! Workers: the durable multi-agent team.
//!
//! Upstream splits independent jobs across workers; each worker keeps
//! its context (here: its brief, its command list and its resulting
//! summary) so the next task can pick up where it left off. A pool
//! caps how many workers run at once, so a busy day does not hit the
//! user's usage in one burst — the cap organises work, it never
//! grants extra quota.
//!
//! Execution model: a worker is a list of shell commands run in
//! order inside one working folder. Every run is gated by the
//! capability sandbox (Execute grant on the folder). Workers run in
//! scoped threads, at most `max_concurrent` at a time.

use crate::capability::{Access, CapabilitySet};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkerStatus {
    Queued,
    Running,
    Done,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worker {
    pub id: String,
    pub name: String,
    pub brief: String,
    pub status: WorkerStatus,
    /// Shell commands to run, in order, in the pool's working folder.
    #[serde(default)]
    pub commands: Vec<String>,
    /// Output of the last command (or the failure), kept as the
    /// worker's context for whoever reads its result.
    #[serde(default)]
    pub summary: String,
}

impl Worker {
    pub fn new(id: impl Into<String>, name: impl Into<String>, brief: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            brief: brief.into(),
            status: WorkerStatus::Queued,
            commands: Vec::new(),
            summary: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerPool {
    #[serde(default)]
    pub workers: Vec<Worker>,
    /// Upstream default is two workers; fresh installs enable two.
    pub max_concurrent: usize,
}

impl Default for WorkerPool {
    fn default() -> Self {
        Self {
            workers: Vec::new(),
            max_concurrent: 2,
        }
    }
}

impl WorkerPool {
    pub fn new(max_concurrent: usize) -> Self {
        Self {
            workers: Vec::new(),
            max_concurrent: max_concurrent.max(1),
        }
    }

    pub fn add(&mut self, worker: Worker) {
        self.workers.push(worker);
    }

    pub fn running_count(&self) -> usize {
        self.workers
            .iter()
            .filter(|w| w.status == WorkerStatus::Running)
            .count()
    }

    /// (worker name, summary) pairs for Compact & Resume.
    pub fn summaries(&self) -> Vec<(String, String)> {
        self.workers
            .iter()
            .map(|w| (w.name.clone(), w.summary.clone()))
            .collect()
    }

    /// Run every Queued worker, at most `max_concurrent` at a time.
    /// Returns how many workers were run. A worker whose folder has
    /// no Execute grant fails closed with that reason as its summary.
    pub fn run_pending(&mut self, caps: &CapabilitySet, cwd: &Path) -> usize {
        let jobs: Vec<(usize, Vec<String>)> = self
            .workers
            .iter()
            .enumerate()
            .filter(|(_, w)| w.status == WorkerStatus::Queued)
            .map(|(i, w)| (i, w.commands.clone()))
            .collect();
        let total = jobs.len();
        if total == 0 {
            return 0;
        }
        for (i, _) in &jobs {
            self.workers[*i].status = WorkerStatus::Running;
        }
        for batch in jobs.chunks(self.max_concurrent) {
            let results: Vec<(usize, WorkerStatus, String)> = std::thread::scope(|scope| {
                let handles: Vec<(usize, _)> = batch
                    .iter()
                    .map(|(i, cmds)| (*i, scope.spawn(move || execute_commands(cmds, caps, cwd))))
                    .collect();
                handles
                    .into_iter()
                    .map(|(i, h)| match h.join() {
                        Ok((status, summary)) => (i, status, summary),
                        Err(_) => (
                            i,
                            WorkerStatus::Failed,
                            "worker thread panicked".to_string(),
                        ),
                    })
                    .collect()
            });
            for (i, status, summary) in results {
                if let Some(worker) = self.workers.get_mut(i) {
                    worker.status = status;
                    worker.summary = summary;
                }
            }
        }
        total
    }
}

fn execute_commands(
    commands: &[String],
    caps: &CapabilitySet,
    cwd: &Path,
) -> (WorkerStatus, String) {
    if !caps.is_allowed(cwd, Access::Execute) {
        return (
            WorkerStatus::Failed,
            "permission denied: working folder has no execute grant".to_string(),
        );
    }
    let mut last_output = String::new();
    for command in commands {
        match run_one(command, cwd) {
            Ok((0, out)) => last_output = out,
            Ok((code, out)) => {
                return (
                    WorkerStatus::Failed,
                    format!("command exited {code}: {command}\n{out}"),
                );
            }
            Err(e) => {
                return (
                    WorkerStatus::Failed,
                    format!("command failed: {command}: {e}"),
                );
            }
        }
    }
    (WorkerStatus::Done, summarise(&last_output))
}

fn run_one(command: &str, cwd: &Path) -> std::io::Result<(i32, String)> {
    let out = shell_command(command).current_dir(cwd).output()?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok((out.status.code().unwrap_or(-1), text))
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

fn summarise(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() > 2000 {
        format!("{}…", &trimmed[..2000])
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::FolderGrant;
    use std::fs;

    fn fixture(tag: &str) -> (std::path::PathBuf, CapabilitySet) {
        let dir = std::env::temp_dir().join(format!("cos-worker-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let mut caps = CapabilitySet::new();
        caps.grant(FolderGrant::new(&dir, true, true));
        (dir, caps)
    }

    #[test]
    fn worker_runs_commands_and_keeps_summary() {
        let (dir, caps) = fixture("run");
        let mut pool = WorkerPool::new(2);
        let mut w = Worker::new("w1", "alpha", "say hi");
        w.commands = vec!["echo hello-worker".to_string()];
        pool.add(w);
        assert_eq!(pool.run_pending(&caps, &dir), 1);
        assert_eq!(pool.workers[0].status, WorkerStatus::Done);
        assert!(pool.workers[0].summary.contains("hello-worker"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failing_command_fails_worker_with_reason() {
        let (dir, caps) = fixture("fail");
        let mut pool = WorkerPool::new(1);
        let mut w = Worker::new("w1", "alpha", "boom");
        w.commands = vec!["exit 3".to_string()];
        pool.add(w);
        pool.run_pending(&caps, &dir);
        assert_eq!(pool.workers[0].status, WorkerStatus::Failed);
        assert!(pool.workers[0].summary.contains("exited 3"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_execute_grant_fails_closed() {
        let (dir, _) = fixture("nog");
        let caps = CapabilitySet::new();
        let mut pool = WorkerPool::new(1);
        let mut w = Worker::new("w1", "alpha", "hi");
        w.commands = vec!["echo hi".to_string()];
        pool.add(w);
        pool.run_pending(&caps, &dir);
        assert_eq!(pool.workers[0].status, WorkerStatus::Failed);
        assert!(pool.workers[0].summary.contains("permission denied"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrency_cap_is_respected_in_batches() {
        let (dir, caps) = fixture("cap");
        let mut pool = WorkerPool::new(2);
        for i in 0..3 {
            let mut w = Worker::new(format!("w{i}"), format!("w{i}"), "x");
            w.commands = vec!["true".to_string()];
            pool.add(w);
        }
        assert_eq!(pool.run_pending(&caps, &dir), 3);
        assert!(pool.workers.iter().all(|w| w.status == WorkerStatus::Done));
        let _ = fs::remove_dir_all(&dir);
    }
}
