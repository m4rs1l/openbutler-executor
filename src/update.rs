//! Executor self-update: fetch the checksum-verified executor
//! asset from this repository's releases, refuse while jobs run,
//! swap through the rename-and-rollback pattern, restart and
//! verify. All update logic lives in the binary; installers and
//! clients only invoke the verb. Direction matters: an executor
//! behind updates itself; an executor ahead of the daemon is
//! never downgraded by this path (the daemon's hello refusal
//! names the other direction).

use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};

/// Where executor releases live (the latest-release API resolves
/// the tag).
const RELEASES_API: &str =
    "https://api.github.com/repos/m4rs1l/openbutler-executor/releases/latest";
const RELEASES_DOWNLOAD: &str = "https://github.com/m4rs1l/openbutler-executor/releases/download";

/// The executor-only asset name for one release tag.
fn platform_asset(tag: &str) -> String {
    let os = match std::env::consts::OS {
        "linux" => "linux",
        "macos" => "darwin",
        "windows" => "windows",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("openbutler-executor-{tag}-{os}-{arch}.tar.gz")
}

/// Updates this executor in place. Returns the sentence the caller
/// prints.
pub async fn update(data_dir: &Path, exe: &Path) -> Result<String, String> {
    if let Ok(base) = std::env::var("OPENBUTLER_EXECUTOR_UPDATE_BASE")
        && !base.is_empty()
    {
        let tag = std::env::var("OPENBUTLER_EXECUTOR_UPDATE_VERSION")
            .unwrap_or_else(|_| "test".to_owned());
        return update_from(data_dir, exe, &base, &platform_asset(&tag), &tag).await;
    }
    let client = reqwest::Client::new();
    let tag = latest_tag(&client).await?;
    let bare = tag.strip_prefix('v').unwrap_or(&tag).to_owned();
    let base = format!("{RELEASES_DOWNLOAD}/{tag}");
    update_from(data_dir, exe, &base, &platform_asset(&bare), &bare).await
}

async fn latest_tag(client: &reqwest::Client) -> Result<String, String> {
    let text = client
        .get(RELEASES_API)
        .send()
        .await
        .map_err(|error| format!("could not read the latest release: {error}"))?
        .error_for_status()
        .map_err(|error| format!("could not read the latest release: {error}"))?
        .text()
        .await
        .map_err(|error| format!("could not read the latest release: {error}"))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "could not read the latest release".to_owned())?;
    value
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "the latest release carried no tag".to_owned())
}

/// The update flow against an explicit release directory (the test
/// seam and the production path share it). `expected_version` is
/// the release version the started binary must report back.
pub async fn update_from(
    data_dir: &Path,
    exe: &Path,
    base_url: &str,
    asset_name: &str,
    expected_version: &str,
) -> Result<String, String> {
    if !crate::lifecycle::jobs_running(data_dir).is_empty() {
        return Err(
            "The executor is running jobs. Wait for them to finish, then update.".to_owned(),
        );
    }
    let was_running = matches!(
        crate::lifecycle::status(data_dir),
        crate::lifecycle::LifecycleStatus::Running(_)
    );
    if was_running && !crate::lifecycle::jobs_state_known(data_dir) {
        return Err(
            "Could not verify the executor is idle (jobs state missing or stale). Restart the executor, then update."
                .to_owned(),
        );
    }
    let client = reqwest::Client::new();
    let bytes = fetch_verified(&client, base_url, asset_name).await?;
    let staged = exe.with_extension("new");
    extract_executor(&bytes, &staged)?;
    make_executable(&staged)?;
    // Idle recheck immediately before the kill: a job that started
    // during the download must refuse here, not die mid-flight.
    if !crate::lifecycle::jobs_running(data_dir).is_empty() {
        let _ = std::fs::remove_file(&staged);
        return Err(
            "The executor is running jobs. Wait for them to finish, then update.".to_owned(),
        );
    }
    if was_running {
        crate::lifecycle::shutdown(data_dir)?;
    }
    let backup = swap_binary(exe, &staged)?;
    // The version probe runs either way: a replacement that cannot
    // even report itself rolls back before anyone relies on it.
    let verified = version_probe(exe, expected_version).and_then(|()| {
        if was_running {
            spawn_serve(exe, data_dir).and_then(|_child| wait_running(data_dir))
        } else {
            Ok(())
        }
    });
    match verified {
        Ok(()) if was_running => Ok(format!(
            "Executor updated to {expected_version}. Previous build kept as {}.",
            backup.display()
        )),
        Ok(()) => Ok(format!(
            "Executor updated. The executor was stopped and stays stopped. Previous build kept as {}.",
            backup.display()
        )),
        Err(_) => {
            restore_binary(exe, &backup);
            if was_running {
                let _ = spawn_serve(exe, data_dir);
            }
            Err("The updated executor did not start; the previous build was restored.".to_owned())
        }
    }
}

/// The started binary must report the expected version before the
/// update counts as applied.
fn version_probe(exe: &Path, expected_version: &str) -> Result<(), String> {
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

/// Downloads the asset and its `SHA256SUMS`, refusing on any
/// checksum mismatch before a byte is extracted.
async fn fetch_verified(
    client: &reqwest::Client,
    base_url: &str,
    asset_name: &str,
) -> Result<Vec<u8>, String> {
    let base = base_url.trim_end_matches('/');
    let sums = client
        .get(format!("{base}/SHA256SUMS"))
        .send()
        .await
        .map_err(|error| format!("could not fetch SHA256SUMS: {error}"))?
        .error_for_status()
        .map_err(|error| format!("could not fetch SHA256SUMS: {error}"))?
        .bytes()
        .await
        .map_err(|error| format!("could not fetch SHA256SUMS: {error}"))?;
    let sums_text = String::from_utf8_lossy(&sums);
    let expected = sums_text
        .lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            match (parts.next(), parts.next()) {
                (Some(hash), Some(name)) if name == asset_name => Some(hash.to_owned()),
                _ => None,
            }
        })
        .ok_or_else(|| format!("SHA256SUMS does not list {asset_name}."))?;
    let bytes = client
        .get(format!("{base}/{asset_name}"))
        .send()
        .await
        .map_err(|error| format!("could not fetch {asset_name}: {error}"))?
        .error_for_status()
        .map_err(|error| format!("could not fetch {asset_name}: {error}"))?
        .bytes()
        .await
        .map_err(|error| format!("could not fetch {asset_name}: {error}"))?;
    let actual: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !actual.eq_ignore_ascii_case(&expected) {
        return Err(format!(
            "checksum mismatch for {asset_name} (expected {expected}, got {actual})."
        ));
    }
    Ok(bytes.to_vec())
}

/// Extracts the executor binary from the verified tar.gz asset.
fn extract_executor(asset: &[u8], staged: &Path) -> Result<(), String> {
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
fn spawn_serve(exe: &Path, data_dir: &Path) -> Result<std::process::Child, String> {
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
fn wait_running(data_dir: &Path) -> Result<(), String> {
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
fn swap_binary(exe: &Path, staged: &Path) -> Result<std::path::PathBuf, String> {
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

fn restore_binary(exe: &Path, backup: &Path) {
    let _ = std::fs::remove_file(exe);
    let _ = std::fs::rename(backup, exe);
}

fn make_executable(path: &Path) -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::update_from;
    use sha2::{Digest, Sha256};
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::path::PathBuf;

    fn sha256_hex(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn asset_tar(extra_name: &str, payload: &[u8]) -> Vec<u8> {
        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(payload.len() as u64);
        header.set_mode(0o755);
        builder
            .append_data(&mut header, extra_name, payload)
            .expect("tar entry");
        builder.finish().expect("tar finish");
        builder
            .into_inner()
            .expect("tar bytes")
            .finish()
            .expect("gz finish")
    }

    /// Serves the given files over loopback HTTP until dropped.
    fn serve_files(files: HashMap<String, Vec<u8>>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let port = listener.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut request = [0u8; 4096];
                let read = stream.read(&mut request).unwrap_or(0);
                let text = String::from_utf8_lossy(&request[..read]);
                let path = text
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .trim_start_matches('/')
                    .to_owned();
                let body = files.get(&path).cloned().unwrap_or_default();
                let status = if files.contains_key(&path) {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ob-executor-update-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[tokio::test]
    async fn update_refuses_while_jobs_are_running() {
        let dir = temp_dir("busy");
        std::fs::write(
            dir.join("executor.pid"),
            format!("{}\n", std::process::id()),
        )
        .expect("pid file");
        crate::lifecycle::write_jobs_state(&dir, &["job-1".to_owned()]).expect("jobs state");
        let exe = dir.join("openbutler-executor");
        std::fs::write(&exe, b"original").expect("exe fixture");
        let error = update_from(
            &dir,
            &exe,
            "http://127.0.0.1:9",
            "openbutler-executor-test.tar.gz",
            "test",
        )
        .await
        .expect_err("busy executor refuses before any fetch");
        assert!(error.contains("running jobs"), "{error}");
        assert_eq!(std::fs::read(&exe).expect("exe reads"), b"original");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn update_rejects_checksum_mismatch_without_touching_the_binary() {
        let dir = temp_dir("checksum");
        let asset_name = "openbutler-executor-test.tar.gz";
        let asset = asset_tar("openbutler-executor", b"replacement");
        let mut files = HashMap::new();
        files.insert(asset_name.to_owned(), asset);
        files.insert(
            "SHA256SUMS".to_owned(),
            format!("{}  {asset_name}\n", "0".repeat(64)).into_bytes(),
        );
        let base = serve_files(files);
        let exe = dir.join("openbutler-executor");
        std::fs::write(&exe, b"original").expect("exe fixture");
        let error = update_from(&dir, &exe, &base, asset_name, "test")
            .await
            .expect_err("a checksum mismatch refuses");
        assert!(error.contains("checksum"), "{error}");
        assert_eq!(std::fs::read(&exe).expect("exe reads"), b"original");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn failed_swap_restores_the_previous_binary() {
        let dir = temp_dir("rollback");
        let asset_name = "openbutler-executor-test.tar.gz";
        let asset = asset_tar("openbutler-executor", b"not a real executable");
        let mut files = HashMap::new();
        files.insert(asset_name.to_owned(), asset.clone());
        files.insert(
            "SHA256SUMS".to_owned(),
            format!("{}  {asset_name}\n", sha256_hex(&asset)).into_bytes(),
        );
        let base = serve_files(files);
        let exe = dir.join("openbutler-executor");
        std::fs::write(&exe, b"original-bytes").expect("exe fixture");
        let error = update_from(&dir, &exe, &base, asset_name, "test")
            .await
            .expect_err("a garbage replacement cannot serve");
        assert!(error.contains("restored"), "{error}");
        assert_eq!(std::fs::read(&exe).expect("exe reads"), b"original-bytes");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
