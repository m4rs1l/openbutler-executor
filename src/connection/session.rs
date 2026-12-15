//! One dial attempt: authenticate before any byte leaves,
//! negotiate the executor-door wire version at hello, subscribe
//! this machine's origin, then pump jobs until the door closes.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use openbutler_protocol::envelope::{DaemonRequest, DaemonResponse};
use openbutler_protocol::job::{
    EXECUTOR_HELLO, EXECUTOR_HOSTED_CHANGED, EXECUTOR_SUBSCRIBE, ExecutorSubscribeAck, HOST_CLOSE,
    HOST_INPUT, HOST_OPEN, HOST_OPENED, HelloRequest, HostClose, HostInput, HostOpen, HostOpened,
    JOB_CANCEL, JOB_RUN, JobCancel, JobRun,
};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::credential::{
    NO_SIGN_IN, persist_origin_credential, read_credential_token, read_origin_credential,
};
use base64::Engine as _;

use crate::hosted::HostedSessions;
use crate::shell::capability;

use super::connect::dial_door;
use super::transport::split_door;
use super::{PROTOCOL_MAX, PROTOCOL_MIN};

fn wire_frame(request: &DaemonRequest) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(request).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

/// (modified-at, length) of the hosted definitions file, or `None`
/// when it does not exist: the pump tick's change signal.
fn definitions_stamp(data_dir: &Path) -> Option<(std::time::SystemTime, u64)> {
    let metadata =
        std::fs::metadata(crate::hosted::definitions::definitions_path(data_dir)).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

/// Why one dial attempt ended: transient unreachability retries
/// with backoff; a refusal ends the serve with the daemon's
/// sentence unchanged.
pub(super) enum DialFailure {
    Unreachable,
    Refused(String),
}

/// The wait before retry attempt `attempt` (0-based): 1s doubling
/// to a 30s ceiling, no total cap while the process lives.
pub(super) fn retry_sleep(attempt: u32) -> std::time::Duration {
    std::time::Duration::from_secs((1u64 << attempt.min(6)).min(30))
}

fn hostname() -> String {
    sysinfo::System::host_name().unwrap_or_default()
}

/// Running jobs by id, shared across redials: a job outlives the
/// connection that delivered it, so its registry must too.
pub(super) type JobRegistry = Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>;

/// The registry's current job ids, as one jobs-state snapshot.
fn snapshot_jobs(registry: &JobRegistry) -> Vec<String> {
    registry
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .keys()
        .cloned()
        .collect()
}

pub(super) async fn dial_once(
    data_dir: &Path,
    registry: &JobRegistry,
    jobs_tx: &mpsc::Sender<Vec<String>>,
    hosted: &Arc<HostedSessions>,
) -> Result<(), DialFailure> {
    // The credential fails before any byte leaves.
    let token = read_credential_token(data_dir)
        .ok_or_else(|| DialFailure::Refused(NO_SIGN_IN.to_owned()))?;
    let door = dial_door(data_dir)
        .await
        .map_err(|_| DialFailure::Unreachable)?;
    let (mut reader, mut writer) = split_door(door);

    // Hello first: declare the wire range, the shell dialect this
    // machine runs commands in, and the job features implemented.
    let hello = HelloRequest {
        protocol_min: PROTOCOL_MIN,
        protocol_max: PROTOCOL_MAX,
        executor_version: env!("CARGO_PKG_VERSION").to_owned(),
        capabilities: vec!["cancel".to_owned(), "hosted".to_owned()],
        shell: capability().shell.dialect.to_owned(),
        sandbox: capability().boundary.wire_word().to_owned(),
    };
    let mut hello_request =
        DaemonRequest::new(uuid::Uuid::new_v4().simple().to_string(), EXECUTOR_HELLO);
    hello_request.payload = serde_json::to_value(&hello)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    writer
        .send_frame(&wire_frame(&hello_request))
        .await
        .map_err(|_| DialFailure::Unreachable)?;
    let hello_answer = reader.recv_frame().await.ok_or(DialFailure::Unreachable)?;
    let hello_response: DaemonResponse = serde_json::from_slice(&hello_answer).map_err(|_| {
        DialFailure::Refused("The daemon refused the executor handshake.".to_owned())
    })?;
    let chosen_version = match hello_response {
        DaemonResponse::Success { result, .. } => result
            .get("chosenVersion")
            .and_then(Value::as_u64)
            .map(|version| version as u32)
            .ok_or_else(|| {
                DialFailure::Refused("The daemon refused the executor handshake.".to_owned())
            })?,
        DaemonResponse::Failure { error, .. } => {
            return Err(DialFailure::Refused(error));
        }
    };

    let mut auth = DaemonRequest::new("auth-handshake", "auth").with("token", token);
    auth.version = chosen_version;
    writer
        .send_frame(&wire_frame(&auth))
        .await
        .map_err(|_| DialFailure::Unreachable)?;
    let answer = reader.recv_frame().await.ok_or(DialFailure::Unreachable)?;
    let response: DaemonResponse = serde_json::from_slice(&answer).map_err(|_| {
        DialFailure::Refused("The daemon sent an unreadable handshake answer.".to_owned())
    })?;
    match response {
        DaemonResponse::Success { result, .. }
            if result.get("authenticated").and_then(Value::as_bool) == Some(true) => {}
        DaemonResponse::Failure { error, .. } => return Err(DialFailure::Refused(error)),
        _ => {
            return Err(DialFailure::Refused(
                "The daemon refused the executor handshake.".to_owned(),
            ));
        }
    }

    // Subscribe this machine's origin. The per-origin credential
    // minted at first enrollment travels on every later claim.
    let origin = crate::paths::machine_id(data_dir);
    // Stamp before the reload below: a write landing between the
    // two is then either reported at subscribe or noticed by the
    // pump tick — never silently missed.
    let mut last_stamp = definitions_stamp(data_dir);
    let initial_hosted = hosted.reload(data_dir);
    let mut subscribe = DaemonRequest::new(
        uuid::Uuid::new_v4().simple().to_string(),
        EXECUTOR_SUBSCRIBE,
    )
    .with("originId", origin.clone())
    .with("originLabel", hostname())
    .with(
        "originPlatform",
        format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
    )
    .with(
        "hostedServers",
        serde_json::to_value(&initial_hosted).unwrap_or(serde_json::Value::Null),
    );
    subscribe.version = chosen_version;
    if let Some(credential) = read_origin_credential(data_dir, &origin) {
        subscribe = subscribe.with("originCredential", credential);
    }
    writer
        .send_frame(&wire_frame(&subscribe))
        .await
        .map_err(|_| DialFailure::Unreachable)?;
    let answer = reader.recv_frame().await.ok_or(DialFailure::Unreachable)?;
    let response: DaemonResponse = serde_json::from_slice(&answer).map_err(|_| {
        DialFailure::Refused("The daemon sent an unreadable subscribe answer.".to_owned())
    })?;
    match response {
        DaemonResponse::Success { result, .. } => {
            let ack: ExecutorSubscribeAck = serde_json::from_value(result).map_err(|_| {
                DialFailure::Refused("The daemon sent an unreadable subscribe answer.".to_owned())
            })?;
            if !ack.subscribed {
                return Err(DialFailure::Refused(
                    "The daemon refused the executor subscription.".to_owned(),
                ));
            }
            if let Some(credential) = ack.origin_credential {
                persist_origin_credential(data_dir, &origin, &credential)
                    .map_err(DialFailure::Refused)?;
            }
        }
        DaemonResponse::Failure { error, .. } => return Err(DialFailure::Refused(error)),
    }

    // The pump: jobs write while this loop keeps receiving; a run
    // spawns its runner, a cancel flips the runner's stop flag, a
    // closed reader is the clean end of the serve.
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(64);
    let writer_task = tokio::spawn(async move {
        while let Some(frame) = out_rx.recv().await {
            if writer.send_frame(&frame).await.is_err() {
                break;
            }
        }
    });
    // The registry is shared across redials (see dial_and_subscribe).
    // A one-second tick watches the definitions file: the CLI writer
    // runs as a separate short-lived process, so a definition added
    // while this serve runs reaches the daemon only when the file
    // stamp changes and the refreshed list is reported in place.
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.tick().await;
    let mut last_sent = serde_json::to_value(&initial_hosted).unwrap_or(serde_json::Value::Null);
    loop {
        let bytes = tokio::select! {
            maybe = reader.recv_frame() => {
                let Some(bytes) = maybe else { break };
                bytes
            }
            _ = tick.tick() => {
                let stamp = definitions_stamp(data_dir);
                if stamp != last_stamp {
                    last_stamp = stamp;
                    let infos = hosted.reload(data_dir);
                    let value =
                        serde_json::to_value(&infos).unwrap_or(serde_json::Value::Null);
                    if value != last_sent {
                        last_sent = value.clone();
                        let mut frame = DaemonRequest::new(
                            uuid::Uuid::new_v4().simple().to_string(),
                            EXECUTOR_HOSTED_CHANGED,
                        )
                        .with("hostedServers", value);
                        frame.version = chosen_version;
                        let _ = out_tx.send(wire_frame(&frame)).await;
                    }
                }
                continue;
            }
        };
        let Ok(request) = serde_json::from_slice::<DaemonRequest>(&bytes) else {
            continue;
        };
        if request.version != chosen_version {
            continue;
        }
        match request.action.as_str() {
            JOB_RUN => {
                let Ok(run) = serde_json::from_value::<JobRun>(Value::Object(request.payload))
                else {
                    continue;
                };
                let stop = Arc::new(AtomicBool::new(false));
                registry
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(run.job_id.clone(), stop.clone());
                if let Err(error) = jobs_tx.send(snapshot_jobs(registry)).await {
                    eprintln!("openbutler-executor: jobs state not written: {error}");
                }
                let out_tx = out_tx.clone();
                let registry = Arc::clone(registry);
                let done_jobs = jobs_tx.clone();
                tokio::spawn(async move {
                    crate::runner::run_job(run, &out_tx, stop, chosen_version, |job_id| {
                        let remaining = {
                            let mut jobs = registry
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            jobs.remove(job_id);
                            jobs.keys().cloned().collect::<Vec<String>>()
                        };
                        // Full-state snapshot into the single writer.
                        // try_send because this closure is synchronous
                        // inside the runner; a dropped intermediate is
                        // corrected by the next snapshot (start, finish
                        // and disconnect all send the whole list).
                        let _ = done_jobs.try_send(remaining);
                    })
                    .await;
                });
            }
            HOST_OPEN => {
                let Ok(open) = serde_json::from_value::<HostOpen>(Value::Object(request.payload))
                else {
                    continue;
                };
                let hosted = Arc::clone(hosted);
                let out_tx = out_tx.clone();
                tokio::spawn(async move {
                    let (ok, error, boundary) =
                        match hosted.open(&open, &out_tx, chosen_version).await {
                            Ok(boundary) => (true, None, Some(boundary)),
                            Err(error) => (false, Some(error), None),
                        };
                    let opened = HostOpened {
                        session_id: open.session_id.clone(),
                        ok,
                        error,
                        boundary,
                    };
                    if let Some(frame) = crate::hosted::host_frame(
                        HOST_OPENED,
                        &opened,
                        chosen_version,
                        &open.session_id,
                    ) {
                        let _ = out_tx.send(frame).await;
                    }
                });
            }
            HOST_INPUT => {
                let Ok(input) = serde_json::from_value::<HostInput>(Value::Object(request.payload))
                else {
                    continue;
                };
                match base64::engine::general_purpose::STANDARD.decode(&input.data_base64) {
                    Ok(bytes) => {
                        if let Err(error) = hosted.input(&input.session_id, bytes) {
                            eprintln!("openbutler-executor: hosted input dropped: {error}");
                        }
                    }
                    Err(_error) => {
                        eprintln!(
                            "openbutler-executor: hosted input for session {} was not base64; dropped",
                            input.session_id
                        );
                    }
                }
            }
            HOST_CLOSE => {
                let Ok(close) = serde_json::from_value::<HostClose>(Value::Object(request.payload))
                else {
                    continue;
                };
                hosted.close(&close.session_id);
            }
            JOB_CANCEL => {
                // The job id travels in the typed payload; a cancel
                // for an unknown or finished job changes nothing.
                let Ok(cancel) =
                    serde_json::from_value::<JobCancel>(Value::Object(request.payload))
                else {
                    continue;
                };
                let named = cancel.job_id;
                if let Some(stop) = registry
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(&named)
                {
                    stop.store(true, Ordering::SeqCst);
                }
            }
            _ => {}
        }
    }
    // Hosted processes do not outlive the connection that opened
    // them: the daemon side closes its sessions on disconnect, and
    // the executor side ends every process with the pump.
    hosted.close_all();
    // The jobs outlive this connection (they keep running in their
    // spawned tasks): persist the registry's real snapshot, never an
    // empty list — update reads this file to learn whether the serve
    // is busy, and a disconnect must not declare it idle.
    if let Err(error) = jobs_tx.send(snapshot_jobs(registry)).await {
        eprintln!("openbutler-executor: jobs state not written: {error}");
    }
    drop(out_tx);
    let _ = writer_task.await;
    Ok(())
}
