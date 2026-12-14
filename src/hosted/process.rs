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

use super::definitions::{HostedDefinition, HostedKind};
use super::host_frame;
use crate::sandbox::NativeSandbox;
use crate::shell::capability;

/// Where input bytes go: an async channel for plain spawns, a
/// blocking channel for the MXC stdin writer thread.
pub(super) enum InputSender {
    Tokio(mpsc::Sender<Vec<u8>>),
    #[cfg(windows)]
    Std(std::sync::mpsc::SyncSender<Vec<u8>>),
}

impl InputSender {
    pub(super) fn send(&self, bytes: Vec<u8>) -> Result<(), String> {
        match self {
            Self::Tokio(sender) => sender
                .try_send(bytes)
                .map_err(|_| "the hosted server input queue is full".to_owned()),
            #[cfg(windows)]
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
pub(super) async fn spawn_hosted(
    definition: &HostedDefinition,
    workspace_root: &Path,
    cwd: &Path,
    session_id: &str,
    out_tx: &mpsc::Sender<Vec<u8>>,
    version: u32,
) -> Result<Spawned, String> {
    if let HostedKind::Http { url, headers } = &definition.kind {
        return spawn_tcp(url, headers, &definition.id, session_id, out_tx, version).await;
    }
    let scratch = scratch_root();
    let _ = std::fs::create_dir_all(&scratch);
    let boundary = capability().boundary;
    #[cfg(windows)]
    {
        let (cmd_name, cmd_args, _) = stdio_fields(definition);
        if cmd_name.contains('"') || cmd_args.iter().any(|arg| arg.contains('"')) {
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
fn resolved_pairs(
    id: &str,
    env_refs: &std::collections::BTreeMap<String, String>,
) -> Vec<(String, String)> {
    env_refs
        .iter()
        .filter_map(|(name, variable)| match std::env::var(variable) {
            Ok(value) => Some((name.clone(), value)),
            Err(_) => {
                eprintln!(
                    "openbutler-executor: hosted server {} environment variable {variable} is not set; omitting {name}",
                    id
                );
                None
            }
        })
        .collect()
}

#[cfg(windows)]
fn joined(command: &str, args: &[String]) -> String {
    if args.is_empty() {
        command.to_owned()
    } else {
        format!("{command} {}", args.join(" "))
    }
}

/// The stdio fields of a definition at the spawn sites that only
/// ever run for stdio (HTTP definitions dial instead).
fn stdio_fields(
    definition: &HostedDefinition,
) -> (&str, &[String], &std::collections::BTreeMap<String, String>) {
    match &definition.kind {
        HostedKind::Stdio {
            command,
            args,
            env_refs,
            ..
        } => (command.as_str(), args.as_slice(), env_refs),
        HostedKind::Http { .. } => unreachable!("stdio spawn for an http definition"),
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
    let (cmd_name, cmd_args, _) = stdio_fields(definition);
    #[cfg(not(windows))]
    let (program, arguments) = (cmd_name.to_owned(), cmd_args.to_vec());
    #[cfg(windows)]
    let (program, arguments) = {
        let shell = capability().shell.clone();
        let mut args = shell.launcher_args;
        args.push(joined(cmd_name, cmd_args));
        (shell.executable, args)
    };
    #[cfg(target_os = "linux")]
    if boundary == NativeSandbox::Bwrap {
        let argv =
            crate::sandbox::bwrap_shell_argv(cmd_name, cmd_args, cwd, workspace_root, scratch);
        return ("bwrap".to_owned(), argv, cwd.to_path_buf());
    }
    #[cfg(target_os = "macos")]
    if boundary == NativeSandbox::Seatbelt {
        let profile = crate::sandbox::seatbelt_profile(workspace_root, scratch);
        let argv = crate::sandbox::seatbelt_shell_argv(&profile, cmd_name, cmd_args);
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
    let (_, _, env_refs) = stdio_fields(definition);
    for (name, value) in resolved_pairs(&definition.id, env_refs) {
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
    let (cmd_name, cmd_args, _) = stdio_fields(definition);
    let cmdline = format!(
        "\"{}\" /d /c {}",
        shell.executable,
        joined(cmd_name, cmd_args)
    );
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
    let mut readonly_paths = vec![system_root.clone()];
    if let Some(dir) = program_dir(cmd_name) {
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
    environment.extend(resolved_pairs(&definition.id, stdio_fields(definition).2));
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

/// The dial target of an http definition's URL: the host and port
/// this machine connects to. The path is the sidecar's business —
/// the executor never parses the request beyond its head.
fn dial_target(url: &str) -> Option<(String, u16, bool)> {
    let (rest, tls, default_port) = if let Some(rest) = url.strip_prefix("https://") {
        (rest, true, 443)
    } else {
        (url.strip_prefix("http://")?, false, 80)
    };
    let authority = rest.split('/').next()?;
    let authority = authority.rsplit('@').next()?;
    if let Some(after) = authority.strip_prefix('[') {
        let close = after.find(']')?;
        let host = &after[..close];
        if host.is_empty() {
            return None;
        }
        let port = match after[close + 1..].strip_prefix(':') {
            Some(port) => port.parse().ok()?,
            None if after[close + 1..].is_empty() => default_port,
            None => return None,
        };
        return Some((host.to_owned(), port, tls));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() => Some((host.to_owned(), port.parse().ok()?, tls)),
        Some(_) => None,
        None if !authority.is_empty() => Some((authority.to_owned(), default_port, tls)),
        None => None,
    }
}

/// One dialed connection: plain TCP, or TLS over TCP when the
/// definition's URL is https. The executor relays bytes either
/// way; only the transport encryption differs.
enum ConnStream {
    Plain(tokio::net::TcpStream),
    Tls(Box<tokio_rustls::client::TlsStream<tokio::net::TcpStream>>),
}

impl tokio::io::AsyncRead for ConnStream {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            ConnStream::Plain(stream) => std::pin::Pin::new(stream).poll_read(cx, buffer),
            ConnStream::Tls(stream) => std::pin::Pin::new(stream).poll_read(cx, buffer),
        }
    }
}

impl tokio::io::AsyncWrite for ConnStream {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        match self.get_mut() {
            ConnStream::Plain(stream) => std::pin::Pin::new(stream).poll_write(cx, buf),
            ConnStream::Tls(stream) => std::pin::Pin::new(stream).poll_write(cx, buf),
        }
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            ConnStream::Plain(stream) => std::pin::Pin::new(stream).poll_flush(cx),
            ConnStream::Tls(stream) => std::pin::Pin::new(stream).poll_flush(cx),
        }
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            ConnStream::Plain(stream) => std::pin::Pin::new(stream).poll_shutdown(cx),
            ConnStream::Tls(stream) => std::pin::Pin::new(stream).poll_shutdown(cx),
        }
    }
}

/// The TLS client configuration for one dialed https endpoint:
/// the public web roots, plus any private CA bundle named by
/// `OB_EXECUTOR_TLS_ROOTS` (a LAN server with an internal CA is a
/// first-class setup here, not a test-only path).
#[expect(
    deprecated,
    reason = "rustls 0.23 ring provider: installed once here; the builder_with_provider form still needs a hand-built provider struct"
)]
fn tls_config(server_id: &str) -> Result<Arc<rustls::ClientConfig>, String> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Ok(path) = std::env::var("OB_EXECUTOR_TLS_ROOTS") {
        let pem = std::fs::read(&path)
            .map_err(|error| format!("reading extra TLS roots {path} failed: {error}"))?;
        let certs: Vec<_> = rustls_pemfile::certs(&mut &pem[..])
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("parsing extra TLS roots {path} failed: {error}"))?;
        let before = roots.len();
        roots.add_parsable_certificates(certs);
        eprintln!(
            "openbutler-executor: hosted server {server_id} TLS trusts {} extra root(s) from {path}",
            roots.len() - before
        );
    }
    Ok(Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ))
}

/// Inserts the locally resolved header lines at the end of the
/// first HTTP request head in `head`, keeping any body bytes that
/// arrived with it. None while the head terminator has not arrived
/// yet; the caller bounds the accumulated head.
fn inject_headers(head: &[u8], lines: &[u8]) -> Option<Vec<u8>> {
    let at = head.windows(4).position(|window| window == b"\r\n\r\n")?;
    let mut out = Vec::with_capacity(head.len() + lines.len());
    out.extend_from_slice(&head[..at + 2]);
    out.extend_from_slice(lines);
    out.extend_from_slice(&head[at + 2..]);
    Some(out)
}

/// Opens one dialed HTTP endpoint for a relay session: connects
/// to the definition's address and relays raw bytes both ways.
/// The session task owns the write side — with header injection
/// on the first request head, values resolved here so they never
/// leave this machine — a reader task forwards response bytes as
/// data frames, and the stop flag ends both.
async fn spawn_tcp(
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
    server_id: &str,
    session_id: &str,
    out_tx: &mpsc::Sender<Vec<u8>>,
    version: u32,
) -> Result<Spawned, String> {
    let (host, port, tls) = dial_target(url)
        .ok_or_else(|| format!("hosted server {server_id} has no dialable http address"))?;
    let plain = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::net::TcpStream::connect((host.as_str(), port)),
    )
    .await
    .map_err(|_| format!("connecting to {host}:{port} timed out"))?
    .map_err(|error| format!("connecting to {host}:{port} failed: {error}"))?;
    let _ = plain.set_nodelay(true);
    let conn = if tls {
        let config = tls_config(server_id)?;
        let domain = rustls::pki_types::ServerName::try_from(host.clone())
            .map_err(|error| format!("invalid TLS server name {host}: {error}"))?;
        let tls_stream = tokio::time::timeout(
            Duration::from_secs(10),
            tokio_rustls::TlsConnector::from(config).connect(domain, plain),
        )
        .await
        .map_err(|_| format!("TLS handshake with {host}:{port} timed out"))?
        .map_err(|error| format!("TLS handshake with {host}:{port} failed: {error}"))?;
        ConnStream::Tls(Box::new(tls_stream))
    } else {
        ConnStream::Plain(plain)
    };
    let (mut read_half, mut write_half) = tokio::io::split(conn);

    let header_lines: Vec<u8> = headers
        .iter()
        .filter_map(|(name, variable)| match std::env::var(variable) {
            Ok(value) => Some(format!("{name}: {value}\r\n")),
            Err(_) => {
                eprintln!(
                    "openbutler-executor: hosted server {server_id} header {name} environment variable {variable} is not set; omitting it"
                );
                None
            }
        })
        .collect::<String>()
        .into_bytes();

    let (eof_tx, mut eof_rx) = tokio::sync::oneshot::channel::<()>();
    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();
    let reader_tx = out_tx.clone();
    let reader_sid = session_id.to_owned();
    tokio::spawn(async move {
        let mut buffer = [0u8; 8192];
        loop {
            tokio::select! {
                read = read_half.read(&mut buffer) => match read {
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
                },
                _ = &mut cancel_rx => break,
            }
        }
        let _ = eof_tx.send(());
    });

    let (input_tx, mut input_rx) = mpsc::channel::<Vec<u8>>(64);
    let stop = Arc::new(AtomicBool::new(false));
    let task_stop = Arc::clone(&stop);
    let task_tx = out_tx.clone();
    let task_sid = session_id.to_owned();
    tokio::spawn(async move {
        let mut head: Vec<u8> = Vec::new();
        let mut injected = header_lines.is_empty();
        let mut input_open = true;
        let mut ended_by_eof = false;
        let mut stopped = false;
        let mut cancel_tx = Some(cancel_tx);
        'outer: loop {
            if task_stop.load(Ordering::SeqCst) {
                stopped = true;
                break;
            }
            tokio::select! {
                input = input_rx.recv(), if input_open => match input {
                    Some(bytes) => {
                        if injected {
                            if write_half.write_all(&bytes).await.is_err() {
                                break 'outer;
                            }
                        } else {
                            head.extend_from_slice(&bytes);
                            if head.len() > 65536 {
                                eprintln!(
                                    "openbutler-executor: hosted server {task_sid} request head exceeded 64 KiB before its terminator; closing"
                                );
                                break 'outer;
                            }
                            if let Some(out) = inject_headers(&head, &header_lines) {
                                if write_half.write_all(&out).await.is_err() {
                                    break 'outer;
                                }
                                let _ = write_half.flush().await;
                                head.clear();
                                injected = true;
                            }
                        }
                    }
                    None => {
                        input_open = false;
                    }
                },
                eof = &mut eof_rx => {
                    let _ = eof;
                    ended_by_eof = true;
                    break;
                }
            }
        }
        if let Some(cancel) = cancel_tx.take() {
            let _ = cancel.send(());
        }
        let _ = write_half.flush().await;
        let closed = HostClosed {
            session_id: task_sid.clone(),
            error: if ended_by_eof && !stopped {
                None
            } else {
                Some("hosted server stopped".to_owned())
            },
        };
        if let Some(frame) = host_frame(HOST_CLOSED, &closed, version, &task_sid) {
            let _ = task_tx.send(frame).await;
        }
    });

    Ok(Spawned {
        boundary: "direct",
        input: InputSender::Tokio(input_tx),
        stop,
    })
}
