//! Fetching a release through the shared `openbutler-update`
//! core: the latest-tag lookup and the checksum-verified asset
//! download. A mismatch refuses before a byte is extracted.

/// Where executor releases live (the latest-release API resolves
/// the tag).
const RELEASES_API: &str = "https://api.github.com/repos/m4rs1l/openbutler-executor";
pub(super) const RELEASES_DOWNLOAD: &str =
    "https://github.com/m4rs1l/openbutler-executor/releases/download";

/// Bounded-fetch ceilings for release assets and the index.
const MAX_ASSET_BYTES: u64 = 128 * 1024 * 1024;
const RELEASE_INDEX_BYTES: u64 = 1024 * 1024;

fn user_agent() -> String {
    format!("openbutler-executor/{}", env!("CARGO_PKG_VERSION"))
}

/// The HTTP client every update fetch rides on. The shared core
/// builds it with this binary's User-Agent: GitHub's API rejects
/// UA-less requests with 403, which is exactly what a bare
/// `Client::new()` sends.
pub(super) fn http_client() -> Result<reqwest::Client, String> {
    openbutler_update::http_client(&user_agent(), None)
}

/// The executor-only asset name for one release tag.
pub(super) fn platform_asset(tag: &str) -> String {
    openbutler_update::platform_asset_name("openbutler-executor", tag)
}

pub(super) async fn latest_tag(client: &reqwest::Client) -> Result<String, String> {
    openbutler_update::latest_tag(
        client,
        RELEASES_API,
        Some(&user_agent()),
        RELEASE_INDEX_BYTES,
    )
    .await
    .map_err(|error| format!("could not read the latest release: {error}"))
}

/// Downloads the asset and its `SHA256SUMS` through the shared
/// core, refusing on any checksum mismatch.
pub(super) async fn fetch_verified(
    client: &reqwest::Client,
    base_url: &str,
    asset_name: &str,
) -> Result<Vec<u8>, String> {
    openbutler_update::fetch_verified(
        client,
        base_url,
        asset_name,
        MAX_ASSET_BYTES,
        Some(&user_agent()),
    )
    .await
}
