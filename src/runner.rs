//! Running one daemon-sent command: resolve the platform shell,
//! confine the working directory to the declared workspace root,
//! spawn under the OS-native sandbox, stream output, and close
//! with one terminal result. The command text is opaque — this
//! module never interprets it.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use openbutler_protocol::envelope::DaemonRequest;
use openbutler_protocol::job::{JOB_OUTPUT, JOB_RESULT, JobOutput, JobResult, JobRun};
use serde::Serialize;
use tokio::sync::mpsc;

use crate::OUTPUT_CHUNK_BYTES;
use crate::sandbox::NativeSandbox;

/// One resolved shell: executable, launcher flags, dialect key
/// (`powershell` / `cmd` / `posix`) reported at hello so the daemon
/// generates commands in the dialect this machine will run.
#[derive(Debug, Clone)]
pub struct ResolvedShell {
    pub executable: String,
    pub launcher_args: Vec<String>,
    pub dialect: &'static str,
}

#[cfg(windows)]
fn pathext_extensions() -> Vec<String> {
    std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_owned())
        .split(';')
        .filter(|extension| !extension.is_empty())
        .map(|extension| extension.to_ascii_lowercase())
        .collect()
}

/// Whether `name` resolves here: a path as-is, else any PATH entry
/// holding it (with PATHEXT extensions on Windows). Mirrors the
/// daemon's stat probe; the decision on top of it is the protocol
/// kernel's, shared once.
fn probe(name: &str) -> bool {
    if name.contains('/') || name.contains('\\') {
        return Path::new(name).exists();
    }
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&paths) {
        if dir.join(name).exists() {
            return true;
        }
        #[cfg(windows)]
        for extension in pathext_extensions() {
            if dir.join(format!("{name}{extension}")).exists() {
                return true;
            }
        }
    }
    false
}

/// The shell this machine runs commands under: pwsh, else
/// powershell, else cmd on Windows; `$SHELL`, else `/bin/sh`, on
/// unix.
pub fn resolve_shell() -> ResolvedShell {
    let shell_env = std::env::var("SHELL").ok();
    let auto =
        openbutler_protocol::shell::resolve_auto(cfg!(windows), shell_env.as_deref(), &probe);
    ResolvedShell {
        executable: auto.executable,
        launcher_args: auto.launcher_args,
        dialect: auto.dialect,
    }
}

/// The shell dialect key for the hello frame: the dialect of the
/// shell runs actually execute under (see [`capability`]).
pub fn shell_dialect_key() -> &'static str {
    capability().shell.dialect
}

/// The one (boundary, shell) pair this process runs commands
/// under, probed once at startup and fixed for the process life.
/// The pair is a capability fact, not a runtime choice: the shell
/// is the interpreter the chosen boundary can actually spawn
/// (under MXC that is the unpackaged System32 cmd.exe — packaged
/// MSIX interpreters are categorically refused by the SDK), and
/// it is reported at hello so the daemon generates commands in
/// the dialect that will really run here.
pub struct Capability {
    pub boundary: NativeSandbox,
    pub shell: ResolvedShell,
}

/// The process capability pair (probed once, cached).
pub fn capability() -> &'static Capability {
    static CACHE: std::sync::OnceLock<Capability> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        let boundary = NativeSandbox::detect();
        let shell = if boundary == NativeSandbox::Mxc {
            mxc_shell()
        } else {
            resolve_shell()
        };
        Capability { boundary, shell }
    })
}

/// The interpreter MXC runs accept: the OS-provided cmd.exe at its
/// absolute System32 path (the official MXC sample shape). MSIX
/// packaged interpreters (Store pwsh) are refused by the SDK
/// outright, so they are never MXC shell candidates.
#[cfg(windows)]
pub fn mxc_shell() -> ResolvedShell {
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
    ResolvedShell {
        executable: Path::new(&system_root)
            .join("System32")
            .join("cmd.exe")
            .display()
            .to_string(),
        launcher_args: vec!["/d".to_owned(), "/c".to_owned()],
        dialect: "cmd",
    }
}

#[cfg(not(windows))]
pub fn mxc_shell() -> ResolvedShell {
    resolve_shell()
}

/// The command line the MXC probe runs: the resolved shell with a
/// trivial command, built exactly like a real run.
#[cfg(windows)]
pub fn mxc_probe_commandline() -> String {
    let shell = mxc_shell();
    format!("\"{}\" /d /c exit 0", shell.executable)
}

/// Incremental output decoder: UTF-8 first with an incomplete tail
/// carried to the next read; the moment a sequence is invalid the
/// stream follows the system ANSI code page (a Windows child writes
/// its locale encoding, where the dotless i is a lone byte).
struct ChildOutput {
    pending: Vec<u8>,
    ansi: bool,
    code_page: u16,
}

impl ChildOutput {
    fn new() -> Self {
        Self {
            pending: Vec::new(),
            ansi: false,
            code_page: system_code_page(),
        }
    }

    fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        if self.ansi {
            return decode_ansi(std::mem::take(&mut self.pending), self.code_page);
        }
        match std::str::from_utf8(&self.pending) {
            Ok(text) => {
                let owned = text.to_owned();
                self.pending.clear();
                owned
            }
            Err(error) => match error.error_len() {
                Some(_) => {
                    self.ansi = true;
                    decode_ansi(std::mem::take(&mut self.pending), self.code_page)
                }
                None => {
                    let good = error.valid_up_to();
                    let text = String::from_utf8_lossy(&self.pending[..good]).into_owned();
                    self.pending.drain(..good);
                    text
                }
            },
        }
    }

    fn finish(&mut self) -> String {
        let pending = std::mem::take(&mut self.pending);
        if pending.is_empty() {
            return String::new();
        }
        if self.ansi {
            return decode_ansi(pending, self.code_page);
        }
        String::from_utf8_lossy(&pending).into_owned()
    }
}

fn decode_ansi(bytes: Vec<u8>, code_page: u16) -> String {
    match codepage::to_encoding(code_page) {
        Some(encoding) => encoding.decode_without_bom_handling(&bytes).0.into_owned(),
        None => String::from_utf8_lossy(&bytes).into_owned(),
    }
}

#[cfg(windows)]
fn system_code_page() -> u16 {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Control\Nls\CodePage")
        .and_then(|key| key.get_value::<String, _>("ACP"))
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(65001)
}

#[cfg(not(windows))]
fn system_code_page() -> u16 {
    65001
}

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
async fn forward_chunks(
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

/// Resolves when the cancel flag flips. The flag is the dial pump's
/// plain `AtomicBool`, so this is a short poll beside the
/// event-driven arms: up to 25 ms of cancel latency while a silent
/// command runs, immediate once output flows.
async fn stopped(stop: Arc<AtomicBool>) {
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// One pipe reader task: decoded chunks into the bounded channel,
/// ending at EOF or when the receiver hangs up.
fn spawn_reader<R>(
    pipe: Option<R>,
    stream_name: &'static str,
    tx: mpsc::Sender<(&'static str, String)>,
) -> Option<tokio::task::JoinHandle<()>>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    let mut pipe = pipe?;
    Some(tokio::spawn(async move {
        use tokio::io::AsyncReadExt;

        let mut decoder = ChildOutput::new();
        let mut buffer = [0u8; 8192];
        loop {
            match pipe.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let text = decoder.push(&buffer[..count]);
                    if !text.is_empty() && tx.send((stream_name, text)).await.is_err() {
                        return;
                    }
                }
            }
        }
        let tail = decoder.finish();
        if !tail.is_empty() {
            let _ = tx.send((stream_name, tail)).await;
        }
    }))
}

async fn emit_result(out_tx: &mpsc::Sender<Vec<u8>>, result: &JobResult, version: u32) {
    if let Some(frame) = job_frame(JOB_RESULT, result, version) {
        let _ = out_tx.send(frame).await;
    }
}

fn failed_result(job_id: &str, error: String, boundary: &str) -> JobResult {
    JobResult {
        job_id: job_id.to_owned(),
        state: "failed".to_owned(),
        exit_code: None,
        error: Some(error),
        boundary: Some(boundary.to_owned()),
    }
}

/// The granted scratch tree a run's temp variables point at.
fn scratch_root() -> PathBuf {
    std::env::temp_dir().join("openbutler-executor-scratch")
}

/// Runs one daemon-sent command end to end and closes with exactly
/// one terminal result frame.
pub async fn run_job(
    job: JobRun,
    out_tx: &mpsc::Sender<Vec<u8>>,
    stop: Arc<AtomicBool>,
    version: u32,
    on_done: impl FnOnce(&str),
) {
    let boundary = capability().boundary;
    let result = run_job_inner(&job, out_tx, &stop, boundary, version).await;
    emit_result(out_tx, &result, version).await;
    on_done(&job.job_id);
}

async fn run_job_inner(
    job: &JobRun,
    out_tx: &mpsc::Sender<Vec<u8>>,
    stop: &Arc<AtomicBool>,
    boundary: NativeSandbox,
    version: u32,
) -> JobResult {
    let root = match std::fs::canonicalize(&job.workspace_root) {
        Ok(root) if root.is_dir() => root,
        _ => {
            return failed_result(
                &job.job_id,
                "The workspace root does not exist on this machine.".to_owned(),
                boundary.wire_word(),
            );
        }
    };
    let cwd_path = match &job.cwd {
        Some(cwd) if !cwd.is_empty() => {
            if Path::new(cwd).is_absolute() {
                PathBuf::from(cwd)
            } else {
                root.join(cwd)
            }
        }
        _ => root.clone(),
    };
    let cwd = match std::fs::canonicalize(&cwd_path) {
        Ok(dir) if dir.is_dir() => dir,
        _ => {
            return failed_result(
                &job.job_id,
                "The working directory does not exist on this machine.".to_owned(),
                boundary.wire_word(),
            );
        }
    };
    if !cwd.starts_with(&root) {
        return failed_result(
            &job.job_id,
            "The working directory is outside the workspace.".to_owned(),
            boundary.wire_word(),
        );
    }
    let scratch = scratch_root();
    let _ = std::fs::create_dir_all(&scratch);
    let timeout = Duration::from_secs(job.timeout_seconds.max(1));

    #[cfg(windows)]
    if boundary == NativeSandbox::Mxc {
        return run_mxc(job, out_tx, &root, &cwd, &scratch, timeout, stop, version).await;
    }

    run_spawn(
        job, out_tx, stop, boundary, version, &cwd, &root, &scratch, timeout,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn run_spawn(
    job: &JobRun,
    out_tx: &mpsc::Sender<Vec<u8>>,
    stop: &Arc<AtomicBool>,
    boundary: NativeSandbox,
    version: u32,
    cwd: &Path,
    root: &Path,
    scratch: &Path,
    timeout: Duration,
) -> JobResult {
    let shell = capability().shell.clone();
    let mut arguments = shell.launcher_args.clone();
    arguments.push(job.command.clone());

    let (program, arguments, spawn_cwd) =
        wrap(boundary, &shell.executable, arguments, cwd, root, scratch);

    let mut command = tokio::process::Command::new(&program);
    command
        .args(&arguments)
        .current_dir(&spawn_cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    apply_child_env(&mut command, scratch);
    #[cfg(target_os = "linux")]
    if boundary == NativeSandbox::Bwrap {
        // Inside the sandbox the host scratch path does not exist;
        // the temp roots point at the scratch mount instead.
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

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return failed_result(
                &job.job_id,
                format!("could not start the command: {error}"),
                boundary.wire_word(),
            );
        }
    };
    let pid = child.id();

    // Bounded channel, async readers, one forwarder task: a flooding
    // child fills at most 64 chunks in memory and then waits on its
    // pipe, while the select below keeps owning the deadline and
    // the cancel flag. Nothing here polls output with try_recv.
    let (chunk_tx, chunk_rx) = mpsc::channel::<(&'static str, String)>(64);
    let mut reader_tasks = Vec::new();
    if let Some(task) = spawn_reader(child.stdout.take(), "stdout", chunk_tx.clone()) {
        reader_tasks.push(task);
    }
    if let Some(task) = spawn_reader(child.stderr.take(), "stderr", chunk_tx.clone()) {
        reader_tasks.push(task);
    }
    drop(chunk_tx);
    let mut forwarder = tokio::spawn(forward_chunks(
        chunk_rx,
        out_tx.clone(),
        job.job_id.clone(),
        version,
    ));

    // Exit, deadline and cancel race in one select: whichever lands
    // first ends the run, and the loser's future is simply dropped.
    let (state, exit_code) = tokio::select! {
        status = child.wait() => match status {
            Ok(status) => ("finished", status.code()),
            Err(_) => ("failed", None),
        },
        _ = tokio::time::sleep(timeout) => {
            if let Some(pid) = pid {
                kill_tree(pid);
            }
            ("timed_out", None)
        }
        _ = stopped(stop.clone()) => {
            if let Some(pid) = pid {
                kill_tree(pid);
            }
            ("cancelled", None)
        }
    };
    // Reap when the wait arm lost the race (cached when it won).
    let _ = child.wait().await;

    // Buffered output drains through the forwarder within a short
    // grace; anything still holding a pipe after that — a surviving
    // background descendant — gets the process-group kill, so the
    // run ends with the shell, never behind its grandchildren.
    if tokio::time::timeout(Duration::from_millis(300), &mut forwarder)
        .await
        .is_err()
    {
        if let Some(pid) = pid {
            kill_tree(pid);
        }
        let _ = tokio::time::timeout(Duration::from_secs(1), &mut forwarder).await;
    }
    for reader in reader_tasks {
        let _ = tokio::time::timeout(Duration::from_millis(100), reader).await;
    }

    JobResult {
        job_id: job.job_id.clone(),
        state: state.to_owned(),
        exit_code,
        error: match state {
            "timed_out" => Some(format!(
                "Command exceeded {} seconds. Cancellation was requested; inspect the target before retrying because external effects may be incomplete.",
                timeout.as_secs()
            )),
            "cancelled" => Some("The run was stopped by the user.".to_owned()),
            _ => None,
        },
        boundary: Some(boundary.wire_word().to_owned()),
    }
}

/// The boundary wrap for one spawn: bwrap on Linux, Seatbelt on
/// macOS, the plain spawn where no backend exists.
#[allow(unused_variables)]
fn wrap(
    boundary: NativeSandbox,
    executable: &str,
    arguments: Vec<String>,
    cwd: &Path,
    root: &Path,
    scratch: &Path,
) -> (String, Vec<String>, PathBuf) {
    #[cfg(target_os = "linux")]
    if boundary == NativeSandbox::Bwrap {
        let argv = crate::sandbox::bwrap_shell_argv(executable, &arguments, cwd, root, scratch);
        // The bwrap process itself starts on the host: the argv's
        // --chdir already selects the in-sandbox working directory,
        // so the host spawn directory is the real cwd — never the
        // sandbox-internal path, which does not exist on the host.
        return ("bwrap".to_owned(), argv, cwd.to_path_buf());
    }
    #[cfg(target_os = "macos")]
    if boundary == NativeSandbox::Seatbelt {
        let profile = crate::sandbox::seatbelt_profile(root, scratch);
        let argv = crate::sandbox::seatbelt_shell_argv(&profile, executable, &arguments);
        return ("sandbox-exec".to_owned(), argv, cwd.to_path_buf());
    }
    let _ = (cwd, root, scratch);
    (executable.to_owned(), arguments, cwd.to_path_buf())
}

/// The child environment: an explicit allowlist mirroring the MXC
/// construction. This process's environment never reaches a child
/// wholesale; temp roots point at the granted scratch tree.
fn apply_child_env(builder: &mut tokio::process::Command, scratch: &Path) {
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
    let scratch_text = scratch.display().to_string();
    builder.env("TEMP", &scratch_text);
    builder.env("TMP", &scratch_text);
    builder.env("TMPDIR", &scratch_text);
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
}

/// One run through Windows MXC: the SDK owns spawn, capture and
/// timeout in one shot; the captured output then travels as the
/// same chunks a streamed run would send. Network and UI stay
/// omitted (denied by default); the workspace and scratch trees
/// are the only granted writes.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
async fn run_mxc(
    job: &JobRun,
    out_tx: &mpsc::Sender<Vec<u8>>,
    root: &Path,
    cwd: &Path,
    scratch: &Path,
    timeout: Duration,
    stop: &Arc<AtomicBool>,
    version: u32,
) -> JobResult {
    use mxc_sdk::v1::policy::FilesystemPolicy;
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
                    "mxc",
                );
            }
        }
    };
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
    let mut request = ContainerRequest::new(cmdline);
    request.filesystem = Some(FilesystemPolicy {
        readwrite_paths: vec![root.display().to_string(), scratch.display().to_string()],
        readonly_paths: vec![format!("{system_root}\\System32")],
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
            return failed_result(&job.job_id, format!("MXC: {error}"), "mxc");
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
        boundary: Some("mxc".to_owned()),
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

    #[test]
    fn decoder_carries_a_split_character() {
        let mut decoder = ChildOutput::new();
        let bytes = "a\u{11f}".as_bytes();
        let first = decoder.push(&bytes[..2]);
        let second = decoder.push(&bytes[2..]);
        assert_eq!(first + &second + &decoder.finish(), "a\u{11f}");
    }

    #[cfg(target_os = "linux")]
    fn bwrap_on_path() -> bool {
        std::env::var_os("PATH").is_some_and(|paths| {
            std::env::split_paths(&paths).any(|dir| dir.join("bwrap").is_file())
        })
    }

    /// The sandbox boundary is real, not a label: a run may write
    /// inside the workspace root and must fail writing outside it
    /// (where the platform offers a boundary at all — the result's
    /// own `boundary` word says which case ran).
    #[tokio::test]
    async fn the_sandbox_confines_writes_to_the_workspace() {
        let stamp = std::process::id();
        let ws = std::env::temp_dir().join(format!("ob-exec-sandbox-ws-{stamp}"));
        let outside = std::env::temp_dir().join(format!("ob-exec-sandbox-out-{stamp}"));
        for dir in [&ws, &outside] {
            let _ = std::fs::remove_dir_all(dir);
            std::fs::create_dir_all(dir).expect("dir");
        }
        let shell = capability().shell.clone();
        let inside = ws.join("inside.txt");
        let evil = outside.join("evil.txt");
        let write_cmd = |target: &std::path::Path| -> String {
            if shell.dialect == "powershell" {
                format!("Set-Content -LiteralPath '{}' -Value ok", target.display())
            } else if shell.dialect == "cmd" {
                format!("echo ok> \"{}\"", target.display())
            } else {
                format!("printf ok > '{}'", target.display())
            }
        };
        let run_one = |target: std::path::PathBuf, job_id: String| {
            let ws = ws.clone();
            let command = write_cmd(&target);
            async move {
                let (tx, mut rx) = mpsc::channel::<Vec<u8>>(64);
                let job = JobRun {
                    job_id: job_id.clone(),
                    command,
                    cwd: None,
                    workspace_root: ws.display().to_string(),
                    timeout_seconds: 30,
                };
                run_job(
                    job,
                    &tx,
                    Arc::new(AtomicBool::new(false)),
                    openbutler_protocol::job::EXECUTOR_PROTOCOL_VERSION,
                    |_| {},
                )
                .await;
                let mut boundary = String::new();
                let mut state = String::new();
                let mut exit_code = None;
                while let Ok(frame) = rx.try_recv() {
                    let request: DaemonRequest =
                        serde_json::from_slice(&frame).expect("frame parses");
                    if request.action == JOB_RESULT {
                        boundary = request.payload["boundary"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned();
                        state = request.payload["state"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned();
                        exit_code = request.payload["exitCode"].as_i64();
                    }
                }
                (boundary, state, exit_code)
            }
        };

        let (boundary, state, exit_code) =
            run_one(inside.clone(), "job-sandbox-in".to_owned()).await;
        eprintln!("SANDBOX inside-write boundary={boundary} state={state} exit={exit_code:?}");
        assert_eq!(state, "finished", "inside write finishes: {state}");
        assert_eq!(exit_code, Some(0), "inside write exits clean");
        assert!(inside.is_file(), "inside file was written");

        let (boundary2, state2, exit2) = run_one(evil.clone(), "job-sandbox-out".to_owned()).await;
        eprintln!("SANDBOX outside-write boundary={boundary2} state={state2} exit={exit2:?}");
        if boundary == "mxc" || boundary == "bwrap" || boundary == "seatbelt" {
            assert!(
                !evil.exists(),
                "the sandbox must refuse the outside write (boundary {boundary})"
            );
            assert_ne!(exit2, Some(0), "outside write must not succeed");
        } else {
            // On Linux with bubblewrap installed the boundary is not
            // optional: the probe must detect it. (A probe whose argv
            // binds no system trees reports `none` on every machine
            // and silently disables confinement.)
            #[cfg(target_os = "linux")]
            assert!(
                !bwrap_on_path(),
                "bwrap is installed but the run reported no boundary"
            );
            eprintln!("SANDBOX no boundary on this machine; confinement not assertable");
        }
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[tokio::test]
    async fn a_simple_command_streams_and_finishes() {
        let dir = std::env::temp_dir().join(format!("ob-exec-run-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let (tx, mut rx) = mpsc::channel::<Vec<u8>>(16);
        let shell = capability().shell.clone();
        let command = if shell.dialect == "powershell" {
            "Write-Output hello-bridge".to_owned()
        } else {
            "echo hello-bridge".to_owned()
        };
        let job = JobRun {
            job_id: "job-test-1".to_owned(),
            command,
            cwd: None,
            workspace_root: dir.display().to_string(),
            timeout_seconds: 30,
        };
        run_job(
            job,
            &tx,
            Arc::new(AtomicBool::new(false)),
            openbutler_protocol::job::EXECUTOR_PROTOCOL_VERSION,
            |_| {},
        )
        .await;
        let mut saw_output = false;
        let mut saw_result = false;
        while let Ok(frame) = rx.try_recv() {
            let request: DaemonRequest = serde_json::from_slice(&frame).expect("frame parses");
            if request.action == JOB_OUTPUT {
                saw_output = true;
            }
            if request.action == JOB_RESULT {
                saw_result = true;
                assert_eq!(request.payload["state"], "finished");
                assert_eq!(request.payload["exitCode"], 0);
            }
        }
        assert!(saw_output, "output streamed");
        assert!(saw_result, "terminal result sent");
        let _ = std::fs::remove_dir_all(&dir);

        /// Runs one job while a drain task collects every frame, so a
        /// flooding child never blocks on the (bounded) door channel
        /// the way the post-hoc try_recv drains used to. Returns the
        /// concatenated output, the terminal state and the wall time.
        #[cfg(unix)]
        async fn run_and_collect(
            dir: &Path,
            command: &str,
            timeout_seconds: u64,
        ) -> (String, String, std::time::Duration) {
            let (tx, mut rx) = mpsc::channel::<Vec<u8>>(64);
            let drain = tokio::spawn(async move {
                let mut output = String::new();
                let mut state = String::new();
                while let Some(frame) = rx.recv().await {
                    let request: DaemonRequest =
                        serde_json::from_slice(&frame).expect("frame parses");
                    match request.action.as_str() {
                        JOB_OUTPUT => {
                            if let Some(chunk) =
                                request.payload.get("chunk").and_then(Value::as_str)
                            {
                                output.push_str(chunk);
                            }
                        }
                        JOB_RESULT => {
                            state = request
                                .payload
                                .get("state")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned();
                        }
                        _ => {}
                    }
                }
                (output, state)
            });
            let started = std::time::Instant::now();
            let job = JobRun {
                job_id: "job-collect".to_owned(),
                command: command.to_owned(),
                cwd: None,
                workspace_root: dir.display().to_string(),
                timeout_seconds,
            };
            run_job(
                job,
                &tx,
                Arc::new(AtomicBool::new(false)),
                openbutler_protocol::job::EXECUTOR_PROTOCOL_VERSION,
                |_| {},
            )
            .await;
            let elapsed = started.elapsed();
            drop(tx);
            let (output, state) = drain.await.expect("drain task");
            (output, state, elapsed)
        }

        #[cfg(unix)]
        fn collect_dir(tag: &str) -> PathBuf {
            let dir = std::env::temp_dir().join(format!("ob-exec-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("dir");
            dir
        }

        /// A flooding child is stopped by its deadline: the bounded
        /// channel backpressures its pipe while the wait loop keeps
        /// owning the clock. The old unbounded channel plus try_recv
        /// drain never re-checked the deadline and grew without bound.
        #[cfg(unix)]
        #[tokio::test]
        async fn a_flooding_command_times_out() {
            let dir = collect_dir("flood");
            let (_output, state, elapsed) = run_and_collect(&dir, "yes", 1).await;
            assert_eq!(state, "timed_out");
            assert!(
                elapsed < Duration::from_secs(10),
                "the deadline ended the flood promptly: {elapsed:?}"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A background grandchild inheriting the pipes must not hold
        /// the run after the shell exits: the run finishes with the
        /// shell (plus the short drain grace), not with the sleeper.
        #[cfg(unix)]
        #[tokio::test]
        async fn a_background_grandchild_does_not_hold_the_run() {
            let dir = collect_dir("grandchild");
            let (output, state, elapsed) =
                run_and_collect(&dir, "sleep 5 & echo started", 30).await;
            assert_eq!(state, "finished");
            assert!(output.contains("started"), "output: {output}");
            assert!(
                elapsed < Duration::from_secs(4),
                "the run ended with the shell, not the sleeper: {elapsed:?}"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
