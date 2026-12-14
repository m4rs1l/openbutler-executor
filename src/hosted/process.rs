//! Spawning one hosted server: the same OS-native boundary wrap a
//! job run uses (bubblewrap / Seatbelt / MXC), stdin and stdout
//! piped for the relay, stderr inherited to the serve's own log.
//! The session task owns both directions: input frames land on the
//! child's stdin, stdout chunks travel back as `host.data` frames,
//! and the close flag kills the tree — the process never outlives
//! its session.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine as _;
use openbutler_protocol::job::{HOST_CLOSED, HOST_DATA, HostClosed, HostData};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use super::definitions::HostedDefinition;
use super::host_frame;
use crate::sandbox::NativeSandbox;
use crate::shell::capability;

/// Where input bytes go: the session task's bounded channel.
pub(super) enum InputSender {
    Tokio(mpsc::Sender<Vec<u8>>),
}

impl InputSender {
    pub(super) fn send(&self, bytes: Vec<u8>) -> Result<(), String> {
        match self {
            Self::Tokio(sender) => sender
                .try_send(bytes)
                .map_err(|_| "the hosted server input queue is full".to_owned()),
        }
    }
}

/// One live hosted process: how to feed it, how to stop it, and
/// the boundary word its spawn actually ran under.
pub(super) struct Spawned {
    pub boundary: &'static str,
    pub input: InputSender,
    pub stop: Arc<AtomicBool>,
}

/// The granted scratch tree a hosted process's temp variables
/// point at (the same tree job runs use).
fn scratch_root() -> PathBuf {
    std::env::temp_dir().join("openbutler-executor-scratch")
}

/// Spawns one hosted server for one relay session.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_hosted(
    definition: &HostedDefinition,
    workspace_root: &Path,
    cwd: &Path,
    session_id: &str,
    out_tx: &mpsc::Sender<Vec<u8>>,
    version: u32,
) -> Result<Spawned, String> {
    let scratch = scratch_root();
    let _ = std::fs::create_dir_all(&scratch);
    // Windows hosted processes spawn plain, never through MXC:
    // measured on this platform, MXC kills workload binaries at
    // DLL initialization (0xC0000142 — node and .NET hosts alike)
    // before their first instruction, while shell job runs under
    // the same boundary work. A hosted server that cannot start
    // is worse than an honest `none`: the boundary word reports
    // the plain spawn, and the daemon's gate still requires
    // approval for every MCP call.
    #[cfg(windows)]
    let boundary = NativeSandbox::ApprovalGated;
    #[cfg(not(windows))]
    let boundary = capability().boundary;
    #[cfg(windows)]
    {
        if definition.command.contains('"') || definition.args.iter().any(|arg| arg.contains('"')) {
            return Err(
                "the hosted command contains a double quote, which the Windows shell shape \
                 cannot carry without altering it; the spawn was refused rather than changed"
                    .to_owned(),
            );
        }
    }
    spawn_plain(
        definition,
        workspace_root,
        cwd,
        &scratch,
        session_id,
        out_tx,
        version,
        boundary,
    )
}

/// The definition env references resolved against this process's
/// environment: a missing variable is omitted with a log line,
/// never an empty secret.
fn resolved_pairs(definition: &HostedDefinition) -> Vec<(String, String)> {
    definition
        .env_refs
        .iter()
        .filter_map(|(name, variable)| match std::env::var(variable) {
            Ok(value) => Some((name.clone(), value)),
            Err(_) => {
                eprintln!(
                    "openbutler-executor: hosted server {} environment variable {variable} is not set; omitting {name}",
                    definition.id
                );
                None
            }
        })
        .collect()
}

fn joined(definition: &HostedDefinition) -> String {
    if definition.args.is_empty() {
        definition.command.clone()
    } else {
        format!("{} {}", definition.command, definition.args.join(" "))
    }
}

/// The boundary wrap for one plain spawn: bwrap on Linux, Seatbelt
/// on macOS, direct exec elsewhere except Windows, where the
/// resolved shell carries the command so `.cmd` shims resolve
/// the way job runs resolve them.
#[allow(unused_variables)]
fn wrap_hosted(
    boundary: NativeSandbox,
    definition: &HostedDefinition,
    cwd: &Path,
    workspace_root: &Path,
    scratch: &Path,
) -> (String, Vec<String>, PathBuf) {
    #[cfg(not(windows))]
    let (program, arguments) = (definition.command.clone(), definition.args.clone());
    #[cfg(windows)]
    let (program, arguments) = {
        let shell = capability().shell.clone();
        let mut args = shell.launcher_args;
        args.push(joined(definition));
        (shell.executable, args)
    };
    #[cfg(target_os = "linux")]
    if boundary == NativeSandbox::Bwrap {
        let argv = crate::sandbox::bwrap_shell_argv(
            &definition.command,
            &definition.args,
            cwd,
            workspace_root,
            scratch,
        );
        return ("bwrap".to_owned(), argv, cwd.to_path_buf());
    }
    #[cfg(target_os = "macos")]
    if boundary == NativeSandbox::Seatbelt {
        let profile = crate::sandbox::seatbelt_profile(workspace_root, scratch);
        let argv =
            crate::sandbox::seatbelt_shell_argv(&profile, &definition.command, &definition.args);
        return ("sandbox-exec".to_owned(), argv, cwd.to_path_buf());
    }
    (program, arguments, cwd.to_path_buf())
}

/// The child environment: the same explicit allowlist job runs
/// use, plus this definition's resolved references and the
/// granted scratch tree as the temp roots.
fn apply_hosted_env(
    builder: &mut tokio::process::Command,
    definition: &HostedDefinition,
    scratch: &Path,
) {
    builder.env_clear();
    for key in [
        "PATH",
        "PATHEXT",
        "COMSPEC",
        "HOME",
        "USERPROFILE",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "TZ",
    ] {
        if let Ok(value) = std::env::var(key) {
            builder.env(key, value);
        }
    }
    #[cfg(windows)]
    {
        let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
        builder.env("SystemRoot", system_root);
        builder.env("LOCALAPPDATA", scratch.display().to_string());
    }
    for (name, value) in resolved_pairs(definition) {
        builder.env(name, value);
    }
    let scratch_text = scratch.display().to_string();
    builder.env("TEMP", &scratch_text);
    builder.env("TMP", &scratch_text);
    builder.env("TMPDIR", &scratch_text);
}

#[allow(clippy::too_many_arguments)]
fn spawn_plain(
    definition: &HostedDefinition,
    workspace_root: &Path,
    cwd: &Path,
    scratch: &Path,
    session_id: &str,
    out_tx: &mpsc::Sender<Vec<u8>>,
    version: u32,
    boundary: NativeSandbox,
) -> Result<Spawned, String> {
    let (program, arguments, spawn_cwd) =
        wrap_hosted(boundary, definition, cwd, workspace_root, scratch);
    let mut command = tokio::process::Command::new(&program);
    command
        .args(&arguments)
        .current_dir(&spawn_cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .kill_on_drop(true);
    apply_hosted_env(&mut command, definition, scratch);
    #[cfg(target_os = "linux")]
    if boundary == NativeSandbox::Bwrap {
        command.env("TMPDIR", "/scratch");
        command.env("TEMP", "/scratch");
        command.env("TMP", "/scratch");
    }
    #[cfg(unix)]
    {
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not start the hosted server: {error}"))?;
    let pid = child.id();
    let Some(mut stdin) = child.stdin.take() else {
        return Err("the hosted server stdin is unavailable".to_owned());
    };
    let Some(mut stdout) = child.stdout.take() else {
        return Err("the hosted server stdout is unavailable".to_owned());
    };

    // Stdout bytes relay back as data frames, chunked at read size.
    let reader_tx = out_tx.clone();
    let reader_sid = session_id.to_owned();
    tokio::spawn(async move {
        let mut buffer = [0u8; 8192];
        loop {
            match stdout.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let frame = host_frame(
                        HOST_DATA,
                        &HostData {
                            session_id: reader_sid.clone(),
                            data_base64: base64::engine::general_purpose::STANDARD
                                .encode(&buffer[..count]),
                        },
                        version,
                        &reader_sid,
                    );
                    if let Some(frame) = frame
                        && reader_tx.send(frame).await.is_err()
                    {
                        break;
                    }
                }
            }
        }
    });

    let (input_tx, mut input_rx) = mpsc::channel::<Vec<u8>>(64);
    let stop = Arc::new(AtomicBool::new(false));
    let task_stop = Arc::clone(&stop);
    let task_tx = out_tx.clone();
    let task_sid = session_id.to_owned();
    tokio::spawn(async move {
        let mut exit_code: Option<i32> = None;
        loop {
            tokio::select! {
                input = input_rx.recv() => match input {
                    Some(bytes) => {
                        if stdin.write_all(&bytes).await.is_err() || stdin.flush().await.is_err() {
                            break;
                        }
                    }
                    None => break,
                },
                status = child.wait() => {
                    exit_code = status.ok().and_then(|status| status.code());
                    break;
                }
                _ = stopped(task_stop.clone()) => break,
            }
        }
        if exit_code.is_none() {
            if let Some(pid) = pid {
                kill_tree(pid);
            }
            let _ = child.wait().await;
        }
        let closed = HostClosed {
            session_id: task_sid.clone(),
            error: match exit_code {
                Some(0) => None,
                Some(code) => Some(format!("hosted server exited with code {code}")),
                None => Some("hosted server stopped".to_owned()),
            },
        };
        if let Some(frame) = host_frame(HOST_CLOSED, &closed, version, &task_sid) {
            let _ = task_tx.send(frame).await;
        }
    });

    Ok(Spawned {
        boundary: boundary.wire_word(),
        input: InputSender::Tokio(input_tx),
        stop,
    })
}

fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        // The child leads its own process group (process_group(0) at
        // spawn), so a negative pid signals the whole tree.
        let _ = std::process::Command::new("kill")
            .args(["-KILL", &format!("-{pid}")])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = pid;
    }
}

/// Resolves when the session's stop flag flips (the same short
/// poll job runs use beside their event-driven arms).
async fn stopped(stop: Arc<AtomicBool>) {
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}
