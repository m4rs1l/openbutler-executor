//! Where this machine keeps executor state: the data directory
//! and the home directory. One resolution rule — the
//! environment, then the platform convention — matching the
//! daemon's, so both processes agree on the same directory.

use std::path::PathBuf;

/// The machine identity, re-exported under its historical
/// `paths::` home: external callers resolve it there.
pub use super::machine_id::machine_id;

/// Resolves the data directory: `OPENBUTLER_DATA_DIR` when set and
/// non-empty, otherwise the platform default.
pub fn data_dir() -> PathBuf {
    let dir = std::env::var_os("OPENBUTLER_DATA_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_data_dir);
    absolute_path(dir)
}

pub fn absolute_path(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        return path;
    }
    std::env::current_dir()
        .map(|current| current.join(&path))
        .unwrap_or(path)
}

/// The platform default data directory (`openbutlerd` under the
/// per-user local data root).
pub fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData").join("Local"));
        base.join("openbutlerd")
    }
    #[cfg(target_os = "macos")]
    {
        home_dir()
            .join("Library")
            .join("Application Support")
            .join("openbutlerd")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".local").join("share"));
        base.join("openbutlerd")
    }
}

/// The user's home directory (`HOME` / `USERPROFILE`, then `/`).
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Whether the resolved data directory is the standard layout one:
/// no override, or an override naming the default directory itself.
/// Autostart registration only ever happens under this layout, so a
/// test or custom data directory never registers a sign-in entry
/// pointing at a scratch tree.
pub fn is_standard_layout() -> bool {
    match std::env::var_os("OPENBUTLER_DATA_DIR") {
        None => true,
        Some(value) if value.is_empty() => true,
        Some(_) => data_dir() == absolute_path(default_data_dir()),
    }
}
