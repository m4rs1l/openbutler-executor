//! One run through Windows MXC: the SDK owns spawn, capture and
//! timeout; captured output then travels as the same chunks a
//! streamed run would send.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use openbutler_protocol::job::{JobResult, JobRun};
use tokio::sync::mpsc;

use crate::shell::capability;

use super::framing::{failed_result, forward_chunks};
use super::output::ChildOutput;

/// One run through Windows MXC: the SDK owns spawn, capture and
/// timeout in one shot; the captured output then travels as the
/// same chunks a streamed run would send. Network and UI stay
/// omitted (denied by default); the workspace and scratch trees
/// are the only granted writes — in read-only mode the workspace
/// is a read-only grant instead and only scratch stays writable.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_mxc(
    job: &JobRun,
    out_tx: &mpsc::Sender<Vec<u8>>,
    root: &Path,
    cwd: &Path,
    scratch: &Path,
    timeout: Duration,
    stop: &Arc<AtomicBool>,
    version: u32,
    read_only: bool,
    boundary_word: &str,
) -> JobResult {
    use mxc_sdk::v1::policy::{FilesystemPolicy, UiPolicy};
    use mxc_sdk::v1::{ContainerRequest, SpawnOptions, spawn};

    let shell = capability().shell.clone();
    // The cmd dialect takes the official MXC sample form: quoted
    // interpreter, /d /c, then the command tail unquoted as one
    // string (per-argument quoting breaks cmd /c parsing).
    let cmdline = if shell.dialect == "cmd" {
        format!("\"{}\" /d /c {}", shell.executable, job.command)
    } else {
        match crate::sandbox::mxc_window_commandline(
            &shell.executable,
            &shell.launcher_args,
            &job.command,
        ) {
            Some(cmdline) => cmdline,
            None => {
                return failed_result(
                    &job.job_id,
                    "MXC: the command contains a double quote, which the MXC command-line shape cannot carry without altering it; the run was refused rather than changed."
                        .to_owned(),
                    boundary_word,
                );
            }
        }
    };
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
    let mut request = ContainerRequest::new(cmdline);
    let system32 = format!("{system_root}\\System32");
    let (readwrite_paths, readonly_paths) = if read_only {
        (
            vec![scratch.display().to_string()],
            vec![root.display().to_string(), system32],
        )
    } else {
        (
            vec![root.display().to_string(), scratch.display().to_string()],
            vec![system32],
        )
    };
    request.filesystem = Some(FilesystemPolicy {
        readwrite_paths,
        readonly_paths,
        denied_paths: Vec::new(),
        clear_policy_on_exit: None,
    });
    // MXC refuses Win32-prefixed paths: hand it the plain form.
    let mut working_directory = cwd.display().to_string();
    for prefix in [r"\\?\", r"\\.\"] {
        if working_directory.starts_with(prefix) {
            working_directory = working_directory[prefix.len()..].to_owned();
            break;
        }
    }
    // Win32k must be reachable or USER32-importing workloads
    // (node, PowerShell) die at DLL initialization inside the
    // container (0xC0000142, measured). Clipboard and input
    // injection stay off by default.
    request.ui = Some(UiPolicy {
        disable: false,
        ..Default::default()
    });
    request.working_directory = Some(working_directory);
    request.environment = Some(vec![
        ("SystemRoot".to_owned(), system_root),
        ("LOCALAPPDATA".to_owned(), scratch.display().to_string()),
        ("TEMP".to_owned(), scratch.display().to_string()),
        ("TMP".to_owned(), scratch.display().to_string()),
    ]);
    request.timeout_ms = Some(timeout.as_millis().min(u128::from(u32::MAX)) as u32);

    // The cancellable spawn path (SDK guidance: use spawn when the
    // caller must kill the process while it runs): pipes stream
    // through the same decoder and chunking as the plain spawn,
    // and stop/timeout kill the container process tree.
    let mut process = match spawn(request, SpawnOptions { telemetry: None }) {
        Ok(process) => process,
        Err(error) => {
            return failed_result(&job.job_id, format!("MXC: {error}"), boundary_word);
        }
    };
    // Bounded channel + blocking readers + one forwarder task: the
    // same backpressure shape as the plain spawn. Readers block on
    // `blocking_send` when the door is slow instead of growing an
    // unbounded std channel, and forwarding never gates the deadline
    // or cancel checks below.
    let (chunk_tx, chunk_rx) = mpsc::channel::<(&'static str, String)>(64);
    let mut readers = Vec::new();
    let pipes: [(&'static str, Option<Box<dyn Read + Send>>); 2] = [
        ("stdout", process.take_stdout()),
        ("stderr", process.take_stderr()),
    ];
    for (stream_name, pipe) in pipes {
        let tx = chunk_tx.clone();
        readers.push(tokio::task::spawn_blocking(move || {
            let Some(mut pipe) = pipe else { return };
            let mut decoder = ChildOutput::new();
            let mut buffer = [0u8; 8192];
            loop {
                match pipe.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        let text = decoder.push(&buffer[..count]);
                        if !text.is_empty() && tx.blocking_send((stream_name, text)).is_err() {
                            return;
                        }
                    }
                }
            }
            let tail = decoder.finish();
            if !tail.is_empty() {
                let _ = tx.blocking_send((stream_name, tail));
            }
        }));
    }
    drop(chunk_tx);
    let mut forwarder = tokio::spawn(forward_chunks(
        chunk_rx,
        out_tx.clone(),
        job.job_id.clone(),
        version,
    ));

    let deadline = tokio::time::Instant::now() + timeout;
    let mut timed_out = false;
    let mut cancelled = false;
    let exit_code = loop {
        if stop.load(Ordering::SeqCst) && !cancelled {
            cancelled = true;
            let _ = process.kill();
        }
        if !cancelled && !timed_out && tokio::time::Instant::now() >= deadline {
            timed_out = true;
            let _ = process.kill_for_timeout();
        }
        match process.try_wait() {
            Ok(Some(code)) => break Some(code),
            Ok(None) => {}
            Err(_) => break None,
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    // The container process is out: give the forwarder a short grace
    // to flush buffered chunks, then kill once more so anything still
    // holding a pipe lets go. Readers are awaited only briefly —
    // never joined unboundedly behind a survivor's pipe.
    if tokio::time::timeout(Duration::from_millis(300), &mut forwarder)
        .await
        .is_err()
    {
        let _ = process.kill();
        let _ = tokio::time::timeout(Duration::from_secs(1), &mut forwarder).await;
    }
    for reader in readers {
        let _ = tokio::time::timeout(Duration::from_millis(100), reader).await;
    }

    let (state, error) = if cancelled {
        (
            "cancelled",
            Some("The run was stopped by the user.".to_owned()),
        )
    } else if timed_out {
        (
            "timed_out",
            Some(format!(
                "Command exceeded {} seconds. Cancellation was requested; inspect the target before retrying because external effects may be incomplete.",
                timeout.as_secs()
            )),
        )
    } else {
        ("finished", None)
    };
    JobResult {
        job_id: job.job_id.clone(),
        state: state.to_owned(),
        exit_code: if cancelled || timed_out {
            None
        } else {
            exit_code
        },
        error,
        boundary: Some(boundary_word.to_owned()),
    }
}
