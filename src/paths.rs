//! Where this machine keeps executor state: the data directory,
//! the machine identity, and the home directory. One resolution
//! rule — the environment, then the platform convention — matching
//! the daemon's, so both processes agree on the same directory.

use std::path::{Path, PathBuf};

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

/// The install's machine identity: 32 hex characters recorded in
/// `machine.json`, created on first use and stable for the life of
/// the install — the origin id workspace records carry. A corrupt
/// file is regenerated and the old bytes survive as
/// `machine.json.bak`.
pub fn machine_id(data_dir: &Path) -> String {
    let path = data_dir.join("machine.json");
    if let Ok(text) = std::fs::read_to_string(&path) {
        let valid = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|value| {
                value
                    .get("id")
                    .and_then(|id| id.as_str())
                    .map(str::to_owned)
            })
            .filter(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        if let Some(id) = valid {
            return id;
        }
        let _ = std::fs::rename(&path, data_dir.join("machine.json.bak"));
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let _ = std::fs::create_dir_all(data_dir);
    let _ = std::fs::write(&path, serde_json::json!({ "id": id }).to_string());
    id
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn machine_id_is_stable_and_hex() {
        let dir = std::env::temp_dir().join(format!("ob-exec-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = machine_id(&dir);
        assert_eq!(first.len(), 32);
        assert!(first.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(machine_id(&dir), first, "the identity is stable");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn machine_id_regenerates_a_corrupt_file_and_keeps_the_bytes() {
        let dir = std::env::temp_dir().join(format!("ob-exec-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("machine.json"), b"not json").expect("corrupt fixture");
        let id = machine_id(&dir);
        assert_eq!(id.len(), 32);
        assert_eq!(
            std::fs::read(dir.join("machine.json.bak")).expect("backup kept"),
            b"not json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
