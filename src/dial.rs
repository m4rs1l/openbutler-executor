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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use openbutler_protocol::envelope::{DaemonRequest, DaemonResponse};
use openbutler_protocol::job::{
    EXECUTOR_HELLO, EXECUTOR_SUBSCRIBE, ExecutorSubscribeAck, HelloRequest, JOB_CANCEL, JOB_RUN,
    JobCancel, JobRun,
};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::PROTOCOL_MAX;
use crate::PROTOCOL_MIN;
use crate::credential::{persist_origin_credential, read_credential_token, read_origin_credential};
use crate::runner::capability;

/// The door the dialer speaks: the local pipe, or the registered
/// target's WebSocket. Both carry the same newline frames.
enum Door {
    #[cfg(windows)]
    Pipe(Box<tokio::net::windows::named_pipe::NamedPipeClient>),
    #[cfg(unix)]
    Pipe(Box<tokio::net::UnixStream>),
    Ws(
        Box<
            tokio_tungstenite::WebSocketStream<
                tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
            >,
        >,
    ),
}

enum DoorReaderInner {
    #[cfg(windows)]
    Pipe(tokio::io::ReadHalf<tokio::net::windows::named_pipe::NamedPipeClient>),
    #[cfg(unix)]
    Pipe(tokio::io::ReadHalf<tokio::net::UnixStream>),
    Ws(
        futures_util::stream::SplitStream<
            tokio_tungstenite::WebSocketStream<
                tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
            >,
        >,
    ),
}

enum DoorWriter {
    #[cfg(windows)]
    Pipe(tokio::io::WriteHalf<tokio::net::windows::named_pipe::NamedPipeClient>),
    #[cfg(unix)]
    Pipe(tokio::io::WriteHalf<tokio::net::UnixStream>),
    Ws(
        futures_util::stream::SplitSink<
            tokio_tungstenite::WebSocketStream<
                tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
            >,
            tokio_tungstenite::tungstenite::Message,
        >,
    ),
}

struct DoorReader {
    inner: DoorReaderInner,
    buffer: Vec<u8>,
}

impl DoorReader {
    async fn fill(&mut self) -> bool {
        use tokio::io::AsyncReadExt;
        let mut chunk = [0u8; 8192];
        match &mut self.inner {
            #[cfg(windows)]
            DoorReaderInner::Pipe(half) => match half.read(&mut chunk).await {
                Ok(0) | Err(_) => false,
                Ok(count) => {
                    self.buffer.extend_from_slice(&chunk[..count]);
                    true
                }
            },
            #[cfg(unix)]
            DoorReaderInner::Pipe(half) => match half.read(&mut chunk).await {
                Ok(0) | Err(_) => false,
                Ok(count) => {
                    self.buffer.extend_from_slice(&chunk[..count]);
                    true
                }
            },
            DoorReaderInner::Ws(stream) => {
                use futures_util::StreamExt;
                match stream.next().await {
                    Some(Ok(tokio_tungstenite::tungstenite::Message::Text(text))) => {
                        self.buffer.extend_from_slice(text.as_bytes());
                        true
                    }
                    Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(bytes))) => {
                        self.buffer.extend_from_slice(&bytes);
                        true
                    }
                    Some(Ok(_)) => true,
                    _ => false,
                }
            }
        }
    }

    async fn recv_frame(&mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(pos) = self.buffer.iter().position(|byte| *byte == b'\n') {
                return Some(self.buffer.drain(..=pos).collect());
            }
            if !self.fill().await {
                return if self.buffer.is_empty() {
                    None
                } else {
                    Some(std::mem::take(&mut self.buffer))
                };
            }
        }
    }
}

/// Splits a connected door into its read and write halves. The
/// reader owns the byte buffer for the connection's whole life, so
/// coalesced frames survive across reads.
fn split_door(door: Door) -> (DoorReader, DoorWriter) {
    match door {
        #[cfg(windows)]
        Door::Pipe(stream) => {
            let (reader, writer) = tokio::io::split(*stream);
            (
                DoorReader {
                    inner: DoorReaderInner::Pipe(reader),
                    buffer: Vec::new(),
                },
                DoorWriter::Pipe(writer),
            )
        }
        #[cfg(unix)]
        Door::Pipe(stream) => {
            let (reader, writer) = tokio::io::split(*stream);
            (
                DoorReader {
                    inner: DoorReaderInner::Pipe(reader),
                    buffer: Vec::new(),
                },
                DoorWriter::Pipe(writer),
            )
        }
        Door::Ws(stream) => {
            let (writer, reader) = futures_util::StreamExt::split(*stream);
            (
                DoorReader {
                    inner: DoorReaderInner::Ws(reader),
                    buffer: Vec::new(),
                },
                DoorWriter::Ws(writer),
            )
        }
    }
}

impl DoorWriter {
    async fn send_frame(&mut self, frame: &[u8]) -> Result<(), String> {
        use tokio::io::AsyncWriteExt;
        match self {
            #[cfg(windows)]
            DoorWriter::Pipe(writer) => {
                writer
                    .write_all(frame)
                    .await
                    .map_err(|error| format!("the executor pipe: {error}"))?;
                writer
                    .flush()
                    .await
                    .map_err(|error| format!("the executor pipe: {error}"))
            }
            #[cfg(unix)]
            DoorWriter::Pipe(writer) => {
                writer
                    .write_all(frame)
                    .await
                    .map_err(|error| format!("the executor pipe: {error}"))?;
                writer
                    .flush()
                    .await
                    .map_err(|error| format!("the executor pipe: {error}"))
            }
            DoorWriter::Ws(writer) => {
                use futures_util::SinkExt;
                writer
                    .send(tokio_tungstenite::tungstenite::Message::Text(
                        String::from_utf8_lossy(frame).into_owned().into(),
                    ))
                    .await
                    .map_err(|error| format!("the executor door: {error}"))
            }
        }
    }
}

/// The door this machine dials: the registered target's WebSocket
/// when one exists, the local pipe otherwise.
async fn dial_door(data_dir: &Path) -> Result<Door, String> {
    let unreachable = "The OpenButler daemon is not reachable from this machine.";
    let target_path = data_dir.join("backend.json");
    if target_path.exists() {
        let text = std::fs::read_to_string(&target_path)
            .map_err(|error| format!("the registered target: {error}"))?;
        let target: openbutler_protocol::backend::BackendTarget = serde_json::from_str(&text)
            .map_err(|error| format!("the registered target: {error}"))?;
        let url = format!("ws://{}:{}/ws", target.host, target.port);
        let connected = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            tokio_tungstenite::connect_async(&url),
        )
        .await
        .map_err(|_| unreachable.to_owned())?
        .map_err(|_| unreachable.to_owned())?;
        return Ok(Door::Ws(Box::new(connected.0)));
    }
    let endpoint = openbutler_protocol::endpoint::endpoint_for(data_dir);
    let name = endpoint.socket_name();
    // The daemon may be mid-restart: a short retry covers the gap
    // without hanging an unattended executor.
    #[cfg(windows)]
    {
        for _ in 0..15 {
            match tokio::net::windows::named_pipe::ClientOptions::new().open(&name) {
                Ok(client) => return Ok(Door::Pipe(Box::new(client))),
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(200)).await,
            }
        }
        Err(unreachable.to_owned())
    }
    #[cfg(unix)]
    {
        for _ in 0..15 {
            match tokio::net::UnixStream::connect(&name).await {
                Ok(stream) => return Ok(Door::Pipe(Box::new(stream))),
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(200)).await,
            }
        }
        Err(unreachable.to_owned())
    }
}

fn wire_frame(request: &DaemonRequest) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(request).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

/// Why one dial attempt ended: transient unreachability retries
/// with backoff; a refusal ends the serve with the daemon's
/// sentence unchanged.
enum DialFailure {
    Unreachable,
    Refused(String),
}

/// The wait before retry attempt `attempt` (0-based): 1s doubling
/// to a 30s ceiling, no total cap while the process lives.
pub fn retry_sleep(attempt: u32) -> std::time::Duration {
    std::time::Duration::from_secs((1u64 << attempt.min(6)).min(30))
}

fn hostname() -> String {
    sysinfo::System::host_name().unwrap_or_default()
}

/// Running jobs by id, shared across redials: a job outlives the
/// connection that delivered it, so its registry must too.
type JobRegistry = Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>;

/// The registry's current job ids, as one jobs-state snapshot.
fn snapshot_jobs(registry: &JobRegistry) -> Vec<String> {
    registry
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .keys()
        .cloned()
        .collect()
}

async fn dial_once(
    data_dir: &Path,
    registry: &JobRegistry,
    jobs_tx: &mpsc::Sender<Vec<String>>,
) -> Result<(), DialFailure> {
    // The credential fails before any byte leaves.
    let token = read_credential_token(data_dir)
        .ok_or_else(|| DialFailure::Refused(crate::NO_SIGN_IN.to_owned()))?;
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
        capabilities: vec!["cancel".to_owned()],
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
    let mut subscribe = DaemonRequest::new(
        uuid::Uuid::new_v4().simple().to_string(),
        EXECUTOR_SUBSCRIBE,
    )
    .with("originId", origin.clone())
    .with("originLabel", hostname())
    .with(
        "originPlatform",
        format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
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
    loop {
        let Some(bytes) = reader.recv_frame().await else {
            break;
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
        match dial_once(data_dir, &registry, &jobs_tx).await {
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
        assert_eq!(error, crate::NO_SIGN_IN);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
