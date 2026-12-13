//! Linux start-at-sign-in: a systemd user unit, enabled
//! under the user manager.

use std::path::{Path, PathBuf};

use super::{Platform, run_quiet};

#[cfg(target_os = "linux")]
const SYSTEMD_UNIT: &str = "openbutler-executor.service";
#[cfg(target_os = "macos")]
const LAUNCHD_LABEL: &str = "com.openbutler.executor";

pub(super) struct Linux;

impl Platform for Linux {
    fn register(exe: &Path) -> Result<(), String> {
        let path = unit_path();
        if path.is_file()
            && let Ok(text) = std::fs::read_to_string(&path)
            && text.contains(&exe.display().to_string())
        {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("the unit directory: {error}"))?;
        }
        std::fs::write(&path, systemd_unit(exe))
            .map_err(|error| format!("the unit file: {error}"))?;
        run_quiet("systemctl", &["--user", "enable", SYSTEMD_UNIT])
    }

    fn is_registered(exe: &Path) -> bool {
        let path = unit_path();
        path.is_file()
            && std::fs::read_to_string(&path)
                .map(|text| text.contains(&exe.display().to_string()))
                .unwrap_or(false)
    }

    fn unregister(_exe: &Path) -> Result<(), String> {
        let _ = run_quiet("systemctl", &["--user", "disable", SYSTEMD_UNIT]);
        let path = unit_path();
        if path.exists() {
            std::fs::remove_file(&path).map_err(|error| format!("the unit file: {error}"))?;
        }
        Ok(())
    }
}

fn unit_path() -> PathBuf {
    crate::paths::home_dir()
        .join(".config")
        .join("systemd")
        .join("user")
        .join(SYSTEMD_UNIT)
}

/// The systemd user unit for the serve.
pub fn systemd_unit(exe: &Path) -> String {
    format!(
        "[Unit]\nDescription=OpenButler origin executor\nAfter=network-online.target\n\n[Service]\nExecStart=\"{}\"\nRestart=on-failure\nRestartSec=10\n\n[Install]\nWantedBy=default.target\n",
        exe.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn the_unit_restarts_with_a_delay_under_the_user_manager() {
        let unit = systemd_unit(Path::new("/opt/ob/openbutler-executor"));
        assert!(unit.contains("ExecStart=\"/opt/ob/openbutler-executor\""));
        assert!(unit.contains("RestartSec=10"));
        assert!(unit.contains("WantedBy=default.target"));
    }
}
