//! Installing a fetched release: stage the binary, swap it
//! in through rename-and-rollback, restart and verify.

use std::path::Path;
use std::time::Duration;

/// The started binary must report the expected version before the
/// update counts as applied.
pub(super) fn version_probe(exe: &Path, expected_version: &str) -> Result<(), String> {
    let output = std::process::Command::new(exe)
        .arg("--version")
        .output()
        .map_err(|error| format!("could not run the updated executor: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    if text.contains(expected_version) {
        Ok(())
    } else {
        Err(format!(
            "the updated executor reports `{text}`, expected version {expected_version}"
        ))
    }
}

/// Extracts the executor binary from the verified tar.gz asset.
pub(super) fn extract_executor(asset: &[u8], staged: &Path) -> Result<(), String> {
    let decoder = flate2::read::GzDecoder::new(asset);
    let mut archive = tar::Archive::new(decoder);
    for entry in archive
        .entries()
        .map_err(|error| format!("could not read the executor asset: {error}"))?
    {
        let mut entry =
            entry.map_err(|error| format!("could not read the executor asset: {error}"))?;
        let is_executor = entry
            .path()
            .ok()
            .and_then(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .map(|name| name == "openbutler-executor" || name == "openbutler-executor.exe")
            .unwrap_or(false);
        if is_executor {
            entry
                .unpack(staged)
                .map_err(|error| format!("could not stage the executor binary: {error}"))?;
            return Ok(());
        }
    }
    Err("the executor asset does not contain the executor binary.".to_owned())
}

/// Starts the serve detached, the way a client spawns it.
pub(super) fn spawn_serve(exe: &Path, data_dir: &Path) -> Result<std::process::Child, String> {
    let mut command = std::process::Command::new(exe);
    command
        .env("OPENBUTLER_DATA_DIR", data_dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.spawn().map_err(|error| error.to_string())
}

/// Polls status until the serve reports running (5s budget).
pub(super) fn wait_running(data_dir: &Path) -> Result<(), String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if matches!(
            crate::lifecycle::status(data_dir),
            crate::lifecycle::LifecycleStatus::Running(_)
        ) {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err("the executor did not come up".to_owned());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Moves `staged` into place at `exe`, keeping the previous binary
/// beside it as `.old` and returning that backup path. The rename
/// works even while the old binary runs (Windows locks the running
/// image against overwrite, not against rename-away).
pub(super) fn swap_binary(exe: &Path, staged: &Path) -> Result<std::path::PathBuf, String> {
    let backup = exe.with_extension("old");
    let _ = std::fs::remove_file(&backup);
    std::fs::rename(exe, &backup)
        .map_err(|error| format!("could not set the old binary aside: {error}"))?;
    if let Err(error) = std::fs::rename(staged, exe) {
        let _ = std::fs::rename(&backup, exe);
        return Err(format!("could not install the new binary: {error}"));
    }
    Ok(backup)
}

pub(super) fn restore_binary(exe: &Path, backup: &Path) {
    let _ = std::fs::remove_file(exe);
    let _ = std::fs::rename(backup, exe);
}

pub(super) fn make_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|error| error.to_string())
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}
