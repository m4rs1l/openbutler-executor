//! The executor's local lifecycle: the serve holds `executor.lock`
//! for its whole life (an OS advisory lock the kernel releases when
//! the process dies, so a crash never leaves a stale "running"),
//! records its pid in `executor.pid`, and keeps the currently
//! running job ids in `executor-jobs.json` so a later update knows
//! whether the binary is idle.

use std::path::{Path, PathBuf};

/// Windows `ERROR_LOCK_VIOLATION` (os error 33): opening a file
/// another process holds a byte-range lock on fails with this code.
const ERROR_LOCK_VIOLATION: i32 = 33;

pub fn lock_path(data_dir: &Path) -> PathBuf {
    data_dir.join("executor.lock")
}

pub fn pid_path(data_dir: &Path) -> PathBuf {
    data_dir.join("executor.pid")
}

pub fn jobs_state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("executor-jobs.json")
}

/// What the local lifecycle answers, with the fixed sentence each
/// state renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleStatus {
    Running(u64),
    Stopped,
}

impl LifecycleStatus {
    pub fn sentence(self) -> String {
        match self {
            LifecycleStatus::Running(pid) => {
                format!("Background executor running (pid {pid}).")
            }
            LifecycleStatus::Stopped => "Background executor is not running.".to_owned(),
        }
    }
}

fn open_lock(data_dir: &Path) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(data_dir)?;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path(data_dir))
}

fn read_pid_file(data_dir: &Path) -> Option<u64> {
    std::fs::read_to_string(pid_path(data_dir))
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn write_pid_file(data_dir: &Path, pid: u64) -> std::io::Result<()> {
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

fn pid_alive(pid: u64) -> bool {
    let Ok(mut system) = sysinfo::System::new() else {
        return false;
    };
    let target = sysinfo::Pid::from_u32(pid as u32);
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[target]), true);
    system.process(target).is_some()
}

/// Whether `pid` is alive AND really this binary — the pid file is
/// data, not proof: a crashed run's leftover and a pid the OS reused
/// for another process both read as false. Identity by executable
/// path stem OR process name, either sufficing: Linux truncates
/// comm to 15 chars (`openbutler-exec`) and test harnesses run
/// hashed copies whose stems carry a hash suffix.
fn is_executor_process(pid: u64) -> bool {
    let Ok(mut system) = sysinfo::System::new() else {
        return false;
    };
    let target = sysinfo::Pid::from_u32(pid as u32);
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[target]), true);
    let Some(process) = system.process(target) else {
        return false;
    };
    let stem = process
        .exe()
        .and_then(|path| path.file_stem())
        .map(|stem| stem.to_string_lossy().to_lowercase());
    let name = process.name().to_string_lossy().to_lowercase();
    let stem_ok = stem
        .as_deref()
        .map(|stem| stem == "openbutler-executor" || stem.starts_with("openbutler-executor-"))
        .unwrap_or(false);
    stem_ok
        || name == "openbutler-executor"
        || name == "openbutler-executor.exe"
        || name == "openbutler-exec"
}

/// The status probe: the pid file names the serve and the process
/// is verified — the lock file is never opened here.
pub fn status(data_dir: &Path) -> LifecycleStatus {
    match read_pid_file(data_dir) {
        Some(pid) if is_executor_process(pid) => LifecycleStatus::Running(pid),
        _ => LifecycleStatus::Stopped,
    }
}

/// The serve's entry: take the lock, record the pid, register the
/// sign-in entry under the standard layout (reported, never
/// fatal), then dial and pump until the process ends.
pub async fn serve(data_dir: &Path) -> Result<(), String> {
    use fs2::FileExt;
    let file = match open_lock(data_dir) {
        Ok(file) => file,
        Err(error)
            if error.raw_os_error() == Some(ERROR_LOCK_VIOLATION)
                || error.kind() == std::io::ErrorKind::PermissionDenied =>
        {
            let pid = read_pid_file(data_dir).unwrap_or(0);
            return Err(format!(
                "The origin executor is already running (pid {pid})."
            ));
        }
        Err(error) => return Err(format!("the executor lock: {error}")),
    };
    match file.try_lock_exclusive() {
        Err(error)
            if error.kind() == std::io::ErrorKind::WouldBlock
                || error.raw_os_error() == Some(ERROR_LOCK_VIOLATION) =>
        {
            let pid = read_pid_file(data_dir).unwrap_or(0);
            return Err(format!(
                "The origin executor is already running (pid {pid})."
            ));
        }
        Err(error) => return Err(format!("the executor lock: {error}")),
        Ok(()) => {}
    }
    write_pid_file(data_dir, u64::from(std::process::id()))
        .map_err(|error| format!("the executor pid: {error}"))?;
    if crate::paths::is_standard_layout()
        && let Ok(exe) = std::env::current_exe()
        && let Err(error) = crate::autostart::ensure_registered(&exe)
    {
        eprintln!("openbutler-executor: start-at-sign-in was not registered: {error}");
    }
    // `_held` keeps the lock for the whole dial; the process exit
    // releases it, and the pid file is cleared so the next status
    // reads the truth.
    let _held = file;
    let result = crate::connection::dial_and_subscribe(data_dir).await;
    let _ = std::fs::remove_file(pid_path(data_dir));
    result
}

/// `--shutdown`: signal the verified serve and clear the pid file.
/// An unverifiable pid (crash leftover, OS reuse) is never
/// signalled.
pub fn shutdown(data_dir: &Path) -> Result<LifecycleStatus, String> {
    let Some(pid) = read_pid_file(data_dir) else {
        return Ok(LifecycleStatus::Stopped);
    };
    if !is_executor_process(pid) {
        let _ = std::fs::remove_file(pid_path(data_dir));
        return Ok(LifecycleStatus::Stopped);
    }
    let Ok(mut system) = sysinfo::System::new() else {
        return Ok(LifecycleStatus::Stopped);
    };
    let target = sysinfo::Pid::from_u32(pid as u32);
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[target]), true);
    let Some(process) = system.process(target) else {
        let _ = std::fs::remove_file(pid_path(data_dir));
        return Ok(LifecycleStatus::Stopped);
    };
    if !process.kill() {
        let _ = std::fs::remove_file(pid_path(data_dir));
        return Ok(LifecycleStatus::Stopped);
    }
    for _ in 0..100 {
        if !is_executor_process(pid) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = std::fs::remove_file(pid_path(data_dir));
    Ok(LifecycleStatus::Running(pid))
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

    #[test]
    fn status_on_a_clean_dir_is_stopped() {
        let dir = std::env::temp_dir().join(format!("ob-exec-status-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(status(&dir), LifecycleStatus::Stopped);
    }
}
