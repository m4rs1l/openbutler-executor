//! Windows start-at-sign-in: the per-user Run key. A foreign
//! value is never overwritten.

use std::path::Path;

use super::Platform;

#[cfg(windows)]
const WINDOWS_VALUE_NAME: &str = "OpenButlerExecutor";
#[cfg(target_os = "linux")]
const SYSTEMD_UNIT: &str = "openbutler-executor.service";
#[cfg(target_os = "macos")]
const LAUNCHD_LABEL: &str = "com.openbutler.executor";

pub(super) struct Windows;

impl Platform for Windows {
    fn register(exe: &Path) -> Result<(), String> {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
            .map_err(|error| format!("the Run key: {error}"))?;
        match key.get_value::<String, _>(WINDOWS_VALUE_NAME) {
            Ok(existing) if names_this_program(&existing, exe) => Ok(()),
            Ok(existing) => Err(format!(
                "The Run value \"{WINDOWS_VALUE_NAME}\" already belongs to another command (\"{existing}\"); OpenButler left it unchanged."
            )),
            Err(_) => key
                .set_value(WINDOWS_VALUE_NAME, &run_value_command(exe))
                .map_err(|error| format!("the Run value: {error}")),
        }
    }

    fn is_registered(exe: &Path) -> bool {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;
        let Ok(key) = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
        else {
            return false;
        };
        key.get_value::<String, _>(WINDOWS_VALUE_NAME)
            .map(|existing| names_this_program(&existing, exe))
            .unwrap_or(false)
    }

    fn unregister(exe: &Path) -> Result<(), String> {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
            .map_err(|error| format!("the Run key: {error}"))?;
        match key.get_value::<String, _>(WINDOWS_VALUE_NAME) {
            Ok(existing) if names_this_program(&existing, exe) => key
                .delete_value(WINDOWS_VALUE_NAME)
                .map_err(|error| format!("the Run value: {error}")),
            Ok(existing) => Err(format!(
                "The Run value \"{WINDOWS_VALUE_NAME}\" belongs to another command (\"{existing}\"); OpenButler left it unchanged."
            )),
            Err(_) => Ok(()),
        }
    }
}

/// The Run value text: the quoted program path, no arguments (the
/// standalone binary's default mode is the serve).
pub fn run_value_command(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Whether a stored Run value names this program (its path, or any
/// `openbutler-executor` stem — a moved install still owns it).
fn names_this_program(existing: &str, exe: &Path) -> bool {
    existing.contains(&exe.display().to_string()) || existing.contains("openbutler-executor")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn the_run_value_is_the_quoted_program_without_arguments() {
        assert_eq!(
            run_value_command(Path::new(r"C:\bin\openbutler-executor.exe")),
            "\"C:\\bin\\openbutler-executor.exe\""
        );
    }
}
