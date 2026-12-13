//! Wire framing for run output: one chunk frame as the wire
//! spells it, output split into bounded char-safe pieces, and
//! the single terminal result frame that closes a run.

use openbutler_protocol::envelope::DaemonRequest;
use openbutler_protocol::job::{JOB_OUTPUT, JOB_RESULT, JobOutput, JobResult};
use serde::Serialize;
use tokio::sync::mpsc;

/// The output frame cap: chunks never grow past this many bytes
/// (char-boundary safe).
pub(super) const OUTPUT_CHUNK_BYTES: usize = 4096;

/// One chunk frame as the wire spells it (camelCase payload
/// flattened into the envelope, newline-delimited).
fn job_frame<T: Serialize>(action: &str, payload: &T, version: u32) -> Option<Vec<u8>> {
    let value = serde_json::to_value(payload).ok()?;
    let mut frame = DaemonRequest::new(uuid::Uuid::new_v4().simple().to_string(), action);
    frame.version = version;
    frame.payload = value.as_object()?.clone();
    let mut bytes = serde_json::to_vec(&frame).ok()?;
    bytes.push(b'\n');
    Some(bytes)
}

/// Output split into wire-sized pieces on char boundaries.
fn bounded_chunks(text: &str, max_bytes: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut end = rest.len().min(max_bytes);
        while end > 0 && !rest.is_char_boundary(end) {
            end -= 1;
        }
        let (head, tail) = rest.split_at(end);
        chunks.push(head.to_owned());
        rest = tail;
    }
    chunks
}

async fn emit_output(
    out_tx: &mpsc::Sender<Vec<u8>>,
    job_id: &str,
    seq: &mut u64,
    stream: &str,
    text: &str,
    version: u32,
) -> bool {
    for chunk in bounded_chunks(text, OUTPUT_CHUNK_BYTES) {
        let output = JobOutput {
            job_id: job_id.to_owned(),
            seq: *seq,
            stream: stream.to_owned(),
            chunk,
        };
        let Some(frame) = job_frame(JOB_OUTPUT, &output, version) else {
            return false;
        };
        if out_tx.send(frame).await.is_err() {
            return false;
        }
        *seq += 1;
    }
    true
}

/// Moves decoded chunks to the door as output frames in one task.
/// Backpressure lands here, on the readers' bounded channel: the
/// wait loop that owns deadline and cancel never blocks on a slow
/// door, and the child never blocks on a full pipe while its
/// deadline runs out. When the door is gone the rest is drained
/// and dropped so readers unblock and end.
pub(super) async fn forward_chunks(
    mut chunk_rx: mpsc::Receiver<(&'static str, String)>,
    out_tx: mpsc::Sender<Vec<u8>>,
    job_id: String,
    version: u32,
) {
    let mut seq: u64 = 0;
    while let Some((stream, text)) = chunk_rx.recv().await {
        if !emit_output(&out_tx, &job_id, &mut seq, stream, &text, version).await {
            while chunk_rx.recv().await.is_some() {}
            return;
        }
    }
}

pub(super) async fn emit_result(out_tx: &mpsc::Sender<Vec<u8>>, result: &JobResult, version: u32) {
    if let Some(frame) = job_frame(JOB_RESULT, result, version) {
        let _ = out_tx.send(frame).await;
    }
}

pub(super) fn failed_result(job_id: &str, error: String, boundary: &str) -> JobResult {
    JobResult {
        job_id: job_id.to_owned(),
        state: "failed".to_owned(),
        exit_code: None,
        error: Some(error),
        boundary: Some(boundary.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn chunks_never_exceed_the_cap_or_split_a_character() {
        let text = "a".repeat(5000) + "ş";
        let chunks = bounded_chunks(&text, 4096);
        assert!(chunks.iter().all(|c| c.len() <= 4096));
        assert_eq!(chunks.concat(), text);
    }
}
