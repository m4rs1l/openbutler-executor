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

/// Where input bytes go: an async channel for plain spawns, a
/// blocking channel for the MXC stdin writer thread.
pub(super) enum InputSender {
    Tokio(mpsc::Sender<Vec<u8>>),
    Std(std::sync::mpsc::SyncSender<Vec<u8>>),
}

impl InputSender {
    pub(super) fn send(&self, bytes: Vec<u8>) -> Result<(), String> {
        match self {
            Self::Tokio(sender) => sender
                .try_send(bytes)
                .map_err(|_| "the hosted server input queue is full".to_owned()),
            Self::Std(sender) => sender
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
        if boundary == NativeSandbox::Mxc {
            return spawn_hosted_mxc(
                definition,
                workspace_root,
                cwd,
                &scratch,
                session_id,
                out_tx,
                version,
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

#[cfg(windows)]
fn plain_path_text(path: &Path) -> String {
    let mut text = path.display().to_string();
    for prefix in [r"\\?\", r"\\.\"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = rest.to_owned();
            break;
        }
    }
    text
}

/// The directory holding the resolved program, granted read-only
/// inside MXC so the workload binary itself can load.
#[cfg(windows)]
fn program_dir(program: &str) -> Option<String> {
    let candidate = |dir: &Path| -> Option<PathBuf> {
        for suffix in ["", ".exe", ".cmd", ".bat"] {
            let path = dir.join(format!("{program}{suffix}"));
            if path.is_file() {
                return Some(path);
            }
        }
        None
    };
    let found = if program.contains('\\') || program.contains('/') {
        let path = Path::new(program);
        path.is_file().then(|| path.to_path_buf())
    } else {
        std::env::var_os("PATH")
            .and_then(|paths| std::env::split_paths(&paths).find_map(|dir| candidate(&dir)))
    };
    found
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .map(|dir| plain_path_text(&dir))
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn spawn_hosted_mxc(
    definition: &HostedDefinition,
    workspace_root: &Path,
    cwd: &Path,
    scratch: &Path,
    session_id: &str,
    out_tx: &mpsc::Sender<Vec<u8>>,
    version: u32,
) -> Result<Spawned, String> {
    use mxc_sdk::v1::policy::{FilesystemPolicy, UiPolicy};
    use mxc_sdk::v1::{ContainerRequest, SpawnOptions, spawn};
    use std::io::{Read as _, Write as _};

    let shell = capability().shell.clone();
    // The cmd dialect takes the official MXC sample form: quoted
    // interpreter, /d /c, then the command tail unquoted.
    let cmdline = format!("\"{}\" /d /c {}", shell.executable, joined(definition));
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
    let mut readonly_paths = vec![system_root.clone()];
    if let Some(dir) = program_dir(&definition.command) {
        readonly_paths.push(dir);
    }
    let mut request = ContainerRequest::new(cmdline);
    request.filesystem = Some(FilesystemPolicy {
        readwrite_paths: vec![plain_path_text(workspace_root), plain_path_text(scratch)],
        readonly_paths,
        denied_paths: Vec::new(),
        clear_policy_on_exit: None,
    });
    // Win32k must be reachable or every USER32-importing workload
    // (node, .NET hosts) dies at DLL initialization inside the
    // container (0xC0000142, measured; MXC's own samples set this).
    // Clipboard stays none and input injection stays off.
    request.ui = Some(UiPolicy {
        disable: false,
        ..Default::default()
    });
    request.working_directory = Some(plain_path_text(cwd));
    let mut environment = vec![
        ("SystemRoot".to_owned(), system_root),
        ("LOCALAPPDATA".to_owned(), plain_path_text(scratch)),
        ("TEMP".to_owned(), plain_path_text(scratch)),
        ("TMP".to_owned(), plain_path_text(scratch)),
    ];
    for key in ["PATH", "PATHEXT", "COMSPEC"] {
        if let Ok(value) = std::env::var(key) {
            environment.push((key.to_owned(), value));
        }
    }
    environment.extend(resolved_pairs(definition));
    request.environment = Some(environment);

    let mut process = spawn(request, SpawnOptions { telemetry: None })
        .map_err(|error| format!("MXC: {error}"))?;
    let Some(mut stdin) = process.take_stdin() else {
        return Err("MXC stdin is unavailable".to_owned());
    };
    let Some(mut stdout) = process.take_stdout() else {
        return Err("MXC stdout is unavailable".to_owned());
    };
    if let Some(mut stderr) = process.take_stderr() {
        // The serve's log is the only place a dying server explains
        // itself; keep the first chunks, drop the rest.
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            let mut logged = 0usize;
            loop {
                match stderr.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        if logged < 4096 {
                            eprintln!(
                                "openbutler-executor: hosted server stderr: {}",
                                String::from_utf8_lossy(&buffer[..count])
                            );
                            logged += count;
                        }
                    }
                }
            }
        });
    }

    let (input_tx, input_rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        while let Ok(bytes) = input_rx.recv() {
            if stdin.write_all(&bytes).is_err() || stdin.flush().is_err() {
                break;
            }
        }
    });

    let reader_tx = out_tx.clone();
    let reader_sid = session_id.to_owned();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        loop {
            match stdout.read(&mut buffer) {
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
                        && reader_tx.blocking_send(frame).is_err()
                    {
                        break;
                    }
                }
            }
        }
    });

    let stop = Arc::new(AtomicBool::new(false));
    let task_stop = Arc::clone(&stop);
    let task_tx = out_tx.clone();
    let task_sid = session_id.to_owned();
    tokio::spawn(async move {
        let mut exit_code: Option<i32> = None;
        loop {
            if task_stop.load(Ordering::SeqCst) {
                let _ = process.kill();
                break;
            }
            match process.try_wait() {
                Ok(Some(code)) => {
                    exit_code = Some(code);
                    break;
                }
                Ok(None) => {}
                Err(_) => break,
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        if exit_code.is_none() {
            let _ = process.kill();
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
        boundary: "mxc",
        input: InputSender::Std(input_tx),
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
