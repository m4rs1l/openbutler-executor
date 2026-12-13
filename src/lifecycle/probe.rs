//! What the local lifecycle answers about the serve: running
//! (verified pid) or stopped, with the fixed sentence each
//! state renders. The pid file names the serve and the process
//! is verified — the lock file is never opened here.

use std::path::Path;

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

/// The status probe: the pid file names the serve and the process
/// is verified — the lock file is never opened here.
pub fn status(data_dir: &Path) -> LifecycleStatus {
    match super::state::read_pid_file(data_dir) {
        Some(pid) if crate::platform::process::is_executor_process(pid) => {
            LifecycleStatus::Running(pid)
        }
        _ => LifecycleStatus::Stopped,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn status_on_a_clean_dir_is_stopped() {
        let dir = std::env::temp_dir().join(format!("ob-exec-status-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(status(&dir), LifecycleStatus::Stopped);
    }
}
