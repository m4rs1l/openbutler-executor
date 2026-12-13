//! The serve operations: take the lock, record the pid,
//! register the sign-in entry, then dial and pump until the
//! process ends — and the shutdown that signals a verified
//! serve and clears the pid file.

use std::path::Path;

use super::probe::LifecycleStatus;

/// The serve's entry: take the lock, record the pid, register the
/// sign-in entry under the standard layout (reported, never
/// fatal), then dial and pump until the process ends.
pub async fn serve(data_dir: &Path) -> Result<(), String> {
    use fs2::FileExt;
    let file = match super::state::open_lock(data_dir) {
        Ok(file) => file,
        Err(error)
            if error.raw_os_error() == Some(super::state::ERROR_LOCK_VIOLATION)
                || error.kind() == std::io::ErrorKind::PermissionDenied =>
        {
            let pid = super::state::read_pid_file(data_dir).unwrap_or(0);
            return Err(format!(
                "The origin executor is already running (pid {pid})."
            ));
        }
        Err(error) => return Err(format!("the executor lock: {error}")),
    };
    match file.try_lock_exclusive() {
        Err(error)
            if error.kind() == std::io::ErrorKind::WouldBlock
                || error.raw_os_error() == Some(super::state::ERROR_LOCK_VIOLATION) =>
        {
            let pid = super::state::read_pid_file(data_dir).unwrap_or(0);
            return Err(format!(
                "The origin executor is already running (pid {pid})."
            ));
        }
        Err(error) => return Err(format!("the executor lock: {error}")),
        Ok(()) => {}
    }
    super::state::write_pid_file(data_dir, u64::from(std::process::id()))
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
    let _ = std::fs::remove_file(super::state::pid_path(data_dir));
    result
}

/// `--shutdown`: signal the verified serve and clear the pid file.
/// An unverifiable pid (crash leftover, OS reuse) is never
/// signalled.
pub fn shutdown(data_dir: &Path) -> Result<LifecycleStatus, String> {
    let Some(pid) = super::state::read_pid_file(data_dir) else {
        return Ok(LifecycleStatus::Stopped);
    };
    if !crate::platform::process::is_executor_process(pid) {
        let _ = std::fs::remove_file(super::state::pid_path(data_dir));
        return Ok(LifecycleStatus::Stopped);
    }
    if !crate::platform::process::terminate(pid) {
        let _ = std::fs::remove_file(super::state::pid_path(data_dir));
        return Ok(LifecycleStatus::Stopped);
    }
    for _ in 0..100 {
        if !crate::platform::process::is_executor_process(pid) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = std::fs::remove_file(super::state::pid_path(data_dir));
    Ok(LifecycleStatus::Running(pid))
}
