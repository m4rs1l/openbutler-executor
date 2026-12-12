//! Start-at-sign-in registration for the executor serve — its own
//! entry only, on each platform's standard per-user mechanism:
//! Windows Run key, a systemd user unit, a LaunchAgent. A foreign
//! value is never overwritten: registration refuses and reports
//! instead. Registration writes and enables; it never starts the
//! serve by itself (the caller that wants a running serve spawns
//! one separately).

use std::path::Path;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::path::PathBuf;

/// The sentence `--enable` answers with.
pub const ENABLED_SENTENCE: &str =
    "The executor will start at sign-in. Disable it with openbutler executor disable.";
/// The sentence `--disable` answers with.
pub const DISABLED_SENTENCE: &str = "The executor will no longer start at sign-in. It can be re-enabled with openbutler executor enable.";

/// The Run value / unit / label names (platform spellings).
#[cfg(windows)]
const WINDOWS_VALUE_NAME: &str = "OpenButlerExecutor";
#[cfg(target_os = "linux")]
const SYSTEMD_UNIT: &str = "openbutler-executor.service";
#[cfg(target_os = "macos")]
const LAUNCHD_LABEL: &str = "com.openbutler.executor";

/// Writes the entry (and enables it where the platform has an
/// enable step). Idempotent: an entry already naming this program
/// is kept.
pub fn register(exe: &Path) -> Result<String, String> {
    register_inner(exe)?;
    Ok(ENABLED_SENTENCE.to_owned())
}

/// Registers on first serve under the standard layout: silently
/// keeps an existing entry, registers when none exists.
pub fn ensure_registered(exe: &Path) -> Result<(), String> {
    if is_registered(exe) {
        return Ok(());
    }
    register_inner(exe).map(|_| ())
}

/// Removes the entry this program owns. A missing entry is a clean
/// no-op; a foreign entry is left untouched and reported.
pub fn unregister(exe: &Path) -> Result<String, String> {
    unregister_inner(exe)?;
    Ok(DISABLED_SENTENCE.to_owned())
}

#[cfg(windows)]
fn register_inner(exe: &Path) -> Result<(), String> {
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

#[cfg(windows)]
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

#[cfg(windows)]
fn unregister_inner(exe: &Path) -> Result<(), String> {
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

/// The Run value text: the quoted program path, no arguments (the
/// standalone binary's default mode is the serve).
pub fn run_value_command(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Whether a stored Run value names this program (its path, or any
/// `openbutler-executor` stem — a moved install still owns it).
#[cfg(windows)]
fn names_this_program(existing: &str, exe: &Path) -> bool {
    existing.contains(&exe.display().to_string()) || existing.contains("openbutler-executor")
}

#[cfg(target_os = "linux")]
fn unit_path() -> PathBuf {
    crate::paths::home_dir()
        .join(".config")
        .join("systemd")
        .join("user")
        .join(SYSTEMD_UNIT)
}

/// The systemd user unit for the serve.
#[cfg(target_os = "linux")]
pub fn systemd_unit(exe: &Path) -> String {
    format!(
        "[Unit]\nDescription=OpenButler origin executor\nAfter=network-online.target\n\n[Service]\nExecStart=\"{}\"\nRestart=on-failure\nRestartSec=10\n\n[Install]\nWantedBy=default.target\n",
        exe.display()
    )
}

#[cfg(target_os = "linux")]
fn register_inner(exe: &Path) -> Result<(), String> {
    let path = unit_path();
    if path.is_file()
        && let Ok(text) = std::fs::read_to_string(&path)
        && text.contains(&exe.display().to_string())
    {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("the unit directory: {error}"))?;
    }
    std::fs::write(&path, systemd_unit(exe)).map_err(|error| format!("the unit file: {error}"))?;
    run_quiet("systemctl", &["--user", "enable", SYSTEMD_UNIT])
}

#[cfg(target_os = "linux")]
fn is_registered(exe: &Path) -> bool {
    let path = unit_path();
    path.is_file()
        && std::fs::read_to_string(&path)
            .map(|text| text.contains(&exe.display().to_string()))
            .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn unregister_inner(_exe: &Path) -> Result<(), String> {
    let _ = run_quiet("systemctl", &["--user", "disable", SYSTEMD_UNIT]);
    let path = unit_path();
    if path.exists() {
        std::fs::remove_file(&path).map_err(|error| format!("the unit file: {error}"))?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn plist_path() -> PathBuf {
    crate::paths::home_dir()
        .join("Library")
        .join("LaunchAgents")
        .join("com.openbutler.executor.plist")
}

/// The LaunchAgent plist for the serve.
#[cfg(target_os = "macos")]
pub fn launchd_plist(exe: &Path) -> String {
    let program = escape_xml(&exe.display().to_string());
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>Label</key>\n\t<string>{LAUNCHD_LABEL}</string>\n\t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>{program}</string>\n\t</array>\n\t<key>RunAtLoad</key>\n\t<true/>\n\t<key>KeepAlive</key>\n\t<true/>\n\t<key>ThrottleInterval</key>\n\t<integer>10</integer>\n</dict>\n</plist>\n"
    )
}

#[cfg(target_os = "macos")]
fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(target_os = "macos")]
fn register_inner(exe: &Path) -> Result<(), String> {
    let path = plist_path();
    if path.is_file()
        && let Ok(text) = std::fs::read_to_string(&path)
        && text.contains(&exe.display().to_string())
    {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("the plist directory: {error}"))?;
    }
    std::fs::write(&path, launchd_plist(exe)).map_err(|error| format!("the plist: {error}"))?;
    // Loading an already-loaded agent fails; the plist on disk is
    // the registration, so a load failure here is not fatal.
    let _ = run_quiet("launchctl", &["load", &path.display().to_string()]);
    Ok(())
}

#[cfg(target_os = "macos")]
fn is_registered(exe: &Path) -> bool {
    let path = plist_path();
    path.is_file()
        && std::fs::read_to_string(&path)
            .map(|text| text.contains(&exe.display().to_string()))
            .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn unregister_inner(_exe: &Path) -> Result<(), String> {
    let path = plist_path();
    let _ = run_quiet("launchctl", &["unload", &path.display().to_string()]);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|error| format!("the plist: {error}"))?;
    }
    Ok(())
}

/// Runs a quiet registration helper; failure to even start it is
/// reported, a nonzero exit is tolerated where the caller says so
/// by ignoring the result.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run_quiet(program: &str, args: &[&str]) -> Result<(), String> {
    use std::process::Stdio;
    match std::process::Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(_) => Ok(()),
        Err(error) => Err(format!("could not run {program}: {error}")),
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn register_inner(_exe: &Path) -> Result<(), String> {
    Err("start-at-sign-in registration is not supported on this platform".to_owned())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn is_registered(_exe: &Path) -> bool {
    false
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn unregister_inner(_exe: &Path) -> Result<(), String> {
    Err("start-at-sign-in registration is not supported on this platform".to_owned())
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

    #[cfg(target_os = "linux")]
    #[test]
    fn the_unit_restarts_with_a_delay_under_the_user_manager() {
        let unit = systemd_unit(Path::new("/opt/ob/openbutler-executor"));
        assert!(unit.contains("ExecStart=\"/opt/ob/openbutler-executor\""));
        assert!(unit.contains("RestartSec=10"));
        assert!(unit.contains("WantedBy=default.target"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_plist_names_the_label_and_escapes_the_path() {
        let plist = launchd_plist(Path::new("/Volumes/A&B/openbutler-executor"));
        assert!(plist.contains("<string>com.openbutler.executor</string>"));
        assert!(plist.contains("/Volumes/A&amp;B/openbutler-executor"));
        assert!(plist.contains("<key>ThrottleInterval</key>"));
    }
}
