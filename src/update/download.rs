//! Fetching a release: the latest-tag lookup and the
//! checksum-verified asset download. A mismatch refuses
//! before a byte is extracted.

use sha2::{Digest, Sha256};

/// Where executor releases live (the latest-release API resolves
/// the tag).
const RELEASES_API: &str =
    "https://api.github.com/repos/m4rs1l/openbutler-executor/releases/latest";
pub(super) const RELEASES_DOWNLOAD: &str =
    "https://github.com/m4rs1l/openbutler-executor/releases/download";

/// The executor-only asset name for one release tag.
pub(super) fn platform_asset(tag: &str) -> String {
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

pub(super) async fn latest_tag(client: &reqwest::Client) -> Result<String, String> {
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

/// Downloads the asset and its `SHA256SUMS`, refusing on any
/// checksum mismatch before a byte is extracted.
pub(super) async fn fetch_verified(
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
