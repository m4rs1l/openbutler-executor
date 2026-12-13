//! The serve's local state files: the advisory lock, the pid
//! record and the running-jobs snapshot a later update reads
//! to learn whether the binary is idle.

use std::path::{Path, PathBuf};

use crate::platform::process::pid_alive;

/// Windows `ERROR_LOCK_VIOLATION` (os error 33): opening a file
/// another process holds a byte-range lock on fails with this code.
pub(super) const ERROR_LOCK_VIOLATION: i32 = 33;

fn lock_path(data_dir: &Path) -> PathBuf {
    data_dir.join("executor.lock")
}

pub(super) fn pid_path(data_dir: &Path) -> PathBuf {
    data_dir.join("executor.pid")
}

fn jobs_state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("executor-jobs.json")
}

pub(super) fn open_lock(data_dir: &Path) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(data_dir)?;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path(data_dir))
}

pub(super) fn read_pid_file(data_dir: &Path) -> Option<u64> {
    std::fs::read_to_string(pid_path(data_dir))
        .ok()?
        .trim()
        .parse()
        .ok()
}

pub(super) fn write_pid_file(data_dir: &Path, pid: u64) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    std::fs::write(pid_path(data_dir), format!("{pid}\n"))
}

/// Records the currently running job ids for this process
/// (atomic temp-plus-rename).
pub fn write_jobs_state(data_dir: &Path, running: &[String]) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|error| error.to_string())?;
    let text = serde_json::json!({
        "pid": u64::from(std::process::id()),
        "jobs": running,
    })
    .to_string();
    let staging = data_dir.join("executor-jobs.json.tmp");
    std::fs::write(&staging, text).map_err(|error| error.to_string())?;
    std::fs::rename(&staging, jobs_state_path(data_dir)).map_err(|error| error.to_string())
}

fn read_jobs_state(data_dir: &Path) -> Option<(u64, Vec<String>)> {
    let text = std::fs::read_to_string(jobs_state_path(data_dir)).ok()?;
    let state: serde_json::Value = serde_json::from_str(&text).ok()?;
    let pid = state.get("pid")?.as_u64()?;
    let jobs = state
        .get("jobs")?
        .as_array()
        .map(|jobs| {
            jobs.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Some((pid, jobs))
}

/// Whether the running serve's jobs state is known-fresh: the file
/// parses, names the pid file's pid, and that pid lives.
pub fn jobs_state_known(data_dir: &Path) -> bool {
    match read_jobs_state(data_dir) {
        Some((pid, _)) => read_pid_file(data_dir) == Some(pid) && pid_alive(pid),
        None => false,
    }
}

/// The jobs the live serve reports running.
pub fn jobs_running(data_dir: &Path) -> Vec<String> {
    match read_jobs_state(data_dir) {
        Some((pid, jobs)) if read_pid_file(data_dir) == Some(pid) && pid_alive(pid) => jobs,
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn jobs_state_from_a_dead_pid_reads_idle() {
        let dir = std::env::temp_dir().join(format!("ob-exec-jobs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(
            dir.join("executor-jobs.json"),
            r#"{"pid":999999999,"jobs":["job-1"]}"#,
        )
        .expect("stale state");
        std::fs::write(dir.join("executor.pid"), "999999999\n").expect("pid file");
        assert!(jobs_running(&dir).is_empty(), "a dead serve is never busy");
        assert!(!jobs_state_known(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
