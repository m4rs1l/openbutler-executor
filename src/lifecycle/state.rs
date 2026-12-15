//! The serve's local state files: the advisory lock, the pid
//! record and the running-jobs snapshot the serve itself keeps
//! current while it runs.

use std::path::{Path, PathBuf};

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
