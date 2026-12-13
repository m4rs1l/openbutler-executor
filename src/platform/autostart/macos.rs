//! macOS start-at-sign-in: a LaunchAgent plist loaded by
//! launchd.

use std::path::{Path, PathBuf};

use super::{Platform, run_quiet};

#[cfg(target_os = "macos")]
const LAUNCHD_LABEL: &str = "com.openbutler.executor";

pub(super) struct Macos;

impl Platform for Macos {
    fn register(exe: &Path) -> Result<(), String> {
        let path = plist_path();
        if path.is_file()
            && let Ok(text) = std::fs::read_to_string(&path)
            && text.contains(&exe.display().to_string())
        {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("the plist directory: {error}"))?;
        }
        std::fs::write(&path, launchd_plist(exe)).map_err(|error| format!("the plist: {error}"))?;
        // Loading an already-loaded agent fails; the plist on disk is
        // the registration, so a load failure here is not fatal.
        let _ = run_quiet("launchctl", &["load", &path.display().to_string()]);
        Ok(())
    }

    fn is_registered(exe: &Path) -> bool {
        let path = plist_path();
        path.is_file()
            && std::fs::read_to_string(&path)
                .map(|text| text.contains(&exe.display().to_string()))
                .unwrap_or(false)
    }

    fn unregister(_exe: &Path) -> Result<(), String> {
        let path = plist_path();
        let _ = run_quiet("launchctl", &["unload", &path.display().to_string()]);
        if path.exists() {
            std::fs::remove_file(&path).map_err(|error| format!("the plist: {error}"))?;
        }
        Ok(())
    }
}

fn plist_path() -> PathBuf {
    crate::paths::home_dir()
        .join("Library")
        .join("LaunchAgents")
        .join("com.openbutler.executor.plist")
}

/// The LaunchAgent plist for the serve.
pub fn launchd_plist(exe: &Path) -> String {
    let program = escape_xml(&exe.display().to_string());
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>Label</key>\n\t<string>{LAUNCHD_LABEL}</string>\n\t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>{program}</string>\n\t</array>\n\t<key>RunAtLoad</key>\n\t<true/>\n\t<key>KeepAlive</key>\n\t<true/>\n\t<key>ThrottleInterval</key>\n\t<integer>10</integer>\n</dict>\n</plist>\n"
    )
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_plist_names_the_label_and_escapes_the_path() {
        let plist = launchd_plist(Path::new("/Volumes/A&B/openbutler-executor"));
        assert!(plist.contains("<string>com.openbutler.executor</string>"));
        assert!(plist.contains("/Volumes/A&amp;B/openbutler-executor"));
        assert!(plist.contains("<key>ThrottleInterval</key>"));
    }
}
