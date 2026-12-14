//! The dial and the pump: connect to the daemon's door (the local
//! pipe, or the registered target's WebSocket), negotiate the
//! executor-door wire version at hello, authenticate with the
//! stored session token, subscribe this machine's origin, and
//! pump: every `job.run` spawns one runner, every `job.cancel`
//! flips its stop flag, and a closed door ends the pump.
//! Transient unreachability redials with capped backoff; refusals
//! end the serve with the daemon's sentence unchanged.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;

pub(crate) mod connect;
pub(crate) mod session;
pub(crate) mod transport;

use session::{DialFailure, JobRegistry, dial_once, retry_sleep};

/// The executor-door wire versions this binary speaks. The daemon
/// picks the highest common version at hello; no overlap refuses
/// with the daemon's sentence naming the side to update.
pub const PROTOCOL_MIN: u32 = openbutler_protocol::job::EXECUTOR_PROTOCOL_VERSION;
/// See [`PROTOCOL_MIN`].
pub const PROTOCOL_MAX: u32 = openbutler_protocol::job::EXECUTOR_PROTOCOL_VERSION;

/// Dials, authenticates, subscribes and pumps until the door
/// closes. Transient unreachability retries with backoff; a clean
/// pump end (daemon restart) redials from the shortest backoff; a
/// refusal ends with the daemon's sentence unchanged.
pub async fn dial_and_subscribe(data_dir: &Path) -> Result<(), String> {
    // One registry and one jobs-state writer for the whole serve:
    // jobs outlive any single connection (a daemon restart redials
    // while they run), and every snapshot — start, finish,
    // disconnect — serializes through this one writer, so the
    // staging file can never race itself.
    let registry: JobRegistry = Arc::new(Mutex::new(HashMap::new()));
    // Hosted sessions likewise: definitions load once per serve,
    // and a redial re-reports them at subscribe.
    let hosted = crate::hosted::HostedSessions::load(data_dir);
    let (jobs_tx, mut jobs_rx) = mpsc::channel::<Vec<String>>(128);
    let jobs_dir = data_dir.to_path_buf();
    let jobs_writer = tokio::spawn(async move {
        while let Some(running) = jobs_rx.recv().await {
            if let Err(error) = crate::lifecycle::write_jobs_state(&jobs_dir, &running) {
                eprintln!("openbutler-executor: jobs state not written: {error}");
            }
        }
    });
    let mut attempt: u32 = 0;
    let sentence = loop {
        match dial_once(data_dir, &registry, &jobs_tx, &hosted).await {
            Ok(()) => {
                attempt = 0;
                tokio::time::sleep(retry_sleep(attempt)).await;
            }
            Err(DialFailure::Refused(sentence)) => break sentence,
            Err(DialFailure::Unreachable) => {
                tokio::time::sleep(retry_sleep(attempt)).await;
                attempt = attempt.saturating_add(1);
            }
        }
    };
    drop(jobs_tx);
    let _ = jobs_writer.await;
    Err(sentence)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn retry_backoff_doubles_to_a_cap() {
        assert_eq!(retry_sleep(0), std::time::Duration::from_secs(1));
        assert_eq!(retry_sleep(1), std::time::Duration::from_secs(2));
        assert_eq!(retry_sleep(4), std::time::Duration::from_secs(16));
        assert_eq!(retry_sleep(99), std::time::Duration::from_secs(30));
    }

    #[tokio::test]
    async fn a_missing_credential_fails_before_any_frame() {
        let dir = std::env::temp_dir().join(format!("ob-exec-dial-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let error = dial_and_subscribe(&dir)
            .await
            .expect_err("no credential means no dial");
        assert_eq!(error, crate::credential::NO_SIGN_IN);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
