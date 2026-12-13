//! Start-at-sign-in registration for the executor serve — its own
//! entry only, on each platform's standard per-user mechanism:
//! Windows Run key, a systemd user unit, a LaunchAgent. A foreign
//! value is never overwritten: registration refuses and reports
//! instead. Registration writes and enables; it never starts the
//! serve by itself (the caller that wants a running serve spawns
//! one separately).

use std::path::Path;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod unsupported;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::systemd_unit;
#[cfg(target_os = "macos")]
pub use macos::launchd_plist;
#[cfg(windows)]
pub use windows::run_value_command;

/// One platform's sign-in entry: register, probe and remove.
pub(super) trait Platform {
    fn register(exe: &Path) -> Result<(), String>;
    fn is_registered(exe: &Path) -> bool;
    fn unregister(exe: &Path) -> Result<(), String>;
}

#[cfg(windows)]
type Impl = windows::Windows;
#[cfg(target_os = "linux")]
type Impl = linux::Linux;
#[cfg(target_os = "macos")]
type Impl = macos::Macos;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
type Impl = unsupported::Unsupported;

/// The sentence `--enable` answers with.
pub const ENABLED_SENTENCE: &str =
    "The executor will start at sign-in. Disable it with openbutler executor disable.";
/// The sentence `--disable` answers with.
pub const DISABLED_SENTENCE: &str = "The executor will no longer start at sign-in. It can be re-enabled with openbutler executor enable.";

/// Writes the entry (and enables it where the platform has an
/// enable step). Idempotent: an entry already naming this program
/// is kept.
pub fn register(exe: &Path) -> Result<String, String> {
    Impl::register(exe)?;
    Ok(ENABLED_SENTENCE.to_owned())
}

/// Registers on first serve under the standard layout: silently
/// keeps an existing entry, registers when none exists.
pub fn ensure_registered(exe: &Path) -> Result<(), String> {
    if Impl::is_registered(exe) {
        return Ok(());
    }
    Impl::register(exe).map(|_| ())
}

/// Removes the entry this program owns. A missing entry is a clean
/// no-op; a foreign entry is left untouched and reported.
pub fn unregister(exe: &Path) -> Result<String, String> {
    Impl::unregister(exe)?;
    Ok(DISABLED_SENTENCE.to_owned())
}

/// Runs a quiet registration helper; failure to even start it is
/// reported, a nonzero exit is tolerated where the caller says so
/// by ignoring the result.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn run_quiet(program: &str, args: &[&str]) -> Result<(), String> {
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
