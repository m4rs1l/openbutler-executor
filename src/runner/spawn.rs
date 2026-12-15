//! Spawning one daemon-sent command under the plain adapters:
//! resolve the workspace confinement, wrap the shell in the
//! platform boundary, stream output, and race exit against
//! deadline and cancel. The per-job sandbox instruction picks
//! the wrap for this run only: the probed capability pair stays
//! the process default, `plain` spawns unwrapped, and
//! `read-only` binds the workspace read-only where the probed
//! backend supports it (refusing the job where it does not).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use openbutler_protocol::job::{JobResult, JobRun, JobSandbox};
use tokio::sync::mpsc;

use crate::sandbox::NativeSandbox;
use crate::shell::capability;

use super::framing::{emit_result, failed_result, forward_chunks};
#[cfg(windows)]
use super::mxc_run::run_mxc;
use super::output::spawn_reader;

/// The fixed refusal for a read-only job on a machine whose
/// probed backend cannot bind read-only: fail closed, never
/// silently run plain or wrapped.
pub(crate) const READ_ONLY_UNSUPPORTED: &str = "Read-only sandbox is not supported by this machine's sandbox backend; the job was refused rather than run with a weaker boundary.";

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
    let result = run_job_inner(&job, out_tx, &stop, version).await;
    emit_result(out_tx, &result, version).await;
    on_done(&job.job_id);
}

async fn run_job_inner(
    job: &JobRun,
    out_tx: &mpsc::Sender<Vec<u8>>,
    stop: &Arc<AtomicBool>,
    version: u32,
) -> JobResult {
    // The per-job instruction against the probed pair: wrap runs
    // the probed backend, plain runs unwrapped, read-only takes
    // the probed backend's read-only shape — or refuses where
    // the probed backend has no read-only shape at all.
    let probed = capability().boundary;
    let (boundary, read_only) = match job.sandbox {
        JobSandbox::Wrap => (probed, false),
        JobSandbox::Plain => (NativeSandbox::ApprovalGated, false),
        JobSandbox::ReadOnly => match probed {
            NativeSandbox::Bwrap | NativeSandbox::Seatbelt | NativeSandbox::Mxc => (probed, true),
            NativeSandbox::ApprovalGated => {
                return failed_result(&job.job_id, READ_ONLY_UNSUPPORTED.to_owned(), "none");
            }
        },
    };
    let boundary_word = boundary_word(boundary, read_only);
    let root = match std::fs::canonicalize(&job.workspace_root) {
        Ok(root) if root.is_dir() => root,
        _ => {
            return failed_result(
                &job.job_id,
                "The workspace root does not exist on this machine.".to_owned(),
                &boundary_word,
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
                &boundary_word,
            );
        }
    };
    if !cwd.starts_with(&root) {
        return failed_result(
            &job.job_id,
            "The working directory is outside the workspace.".to_owned(),
            &boundary_word,
        );
    }
    let scratch = scratch_root();
    let _ = std::fs::create_dir_all(&scratch);
    let timeout = Duration::from_secs(job.timeout_seconds.max(1));

    #[cfg(windows)]
    if boundary == NativeSandbox::Mxc {
        return run_mxc(
            job,
            out_tx,
            &root,
            &cwd,
            &scratch,
            timeout,
            stop,
            version,
            read_only,
            &boundary_word,
        )
        .await;
    }

    run_spawn(
        job,
        out_tx,
        stop,
        boundary,
        version,
        &cwd,
        &root,
        &scratch,
        timeout,
        read_only,
        &boundary_word,
    )
    .await
}

/// The boundary word a result honestly reports for this run:
/// the backend's wire word, with `-read-only` appended when the
/// run executed under read-only bindings.
fn boundary_word(boundary: NativeSandbox, read_only: bool) -> String {
    let word = boundary.wire_word();
    if read_only {
        format!("{word}-read-only")
    } else {
        word.to_owned()
    }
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
    read_only: bool,
    boundary_word: &str,
) -> JobResult {
    let shell = capability().shell.clone();
    let mut arguments = shell.launcher_args.clone();
    arguments.push(job.command.clone());

    let (program, arguments, spawn_cwd) = wrap(
        boundary,
        &shell.executable,
        arguments,
        cwd,
        root,
        scratch,
        read_only,
    );

    let mut command = tokio::process::Command::new(&program);
    // A direct cmd spawn (plain jobs, and the no-backend path)
    // must carry the command tail verbatim: std's CreateProcess
    // quoting backslash-escapes embedded quotes, which cmd then
    // reads as filename syntax (measured: exit 1 on a quoted
    // redirect target). Raw args put the tail on the command
    // line exactly as written — the same text the MXC path sends.
    #[cfg(windows)]
    if shell.dialect == "cmd" && program == shell.executable {
        for argument in &arguments {
            command.raw_arg(argument);
        }
    } else {
        command.args(&arguments);
    }
    #[cfg(not(windows))]
    command.args(&arguments);
    command
        .current_dir(&spawn_cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    apply_child_env(&mut command, scratch);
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
                boundary_word,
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
        boundary: Some(boundary_word.to_owned()),
    }
}

/// The boundary wrap for one spawn: bwrap on Linux, Seatbelt on
/// macOS, the plain spawn where no backend exists (or where the
/// job asked for no wrap). Read-only runs take the backend's
/// read-only shape.
#[allow(unused_variables)]
fn wrap(
    boundary: NativeSandbox,
    executable: &str,
    arguments: Vec<String>,
    cwd: &Path,
    root: &Path,
    scratch: &Path,
    read_only: bool,
) -> (String, Vec<String>, PathBuf) {
    #[cfg(target_os = "linux")]
    if boundary == NativeSandbox::Bwrap {
        let argv = if read_only {
            crate::sandbox::bwrap_shell_argv_readonly(executable, &arguments, cwd, root, scratch)
        } else {
            crate::sandbox::bwrap_shell_argv(executable, &arguments, cwd, root, scratch)
        };
        // The bwrap process itself starts on the host: the argv's
        // --chdir already selects the in-sandbox working directory,
        // so the host spawn directory is the real cwd — never the
        // sandbox-internal path, which does not exist on the host.
        return ("bwrap".to_owned(), argv, cwd.to_path_buf());
    }
    #[cfg(target_os = "macos")]
    if boundary == NativeSandbox::Seatbelt {
        let profile = if read_only {
            crate::sandbox::seatbelt_profile_readonly(root, scratch)
        } else {
            crate::sandbox::seatbelt_profile(root, scratch)
        };
        let argv = crate::sandbox::seatbelt_shell_argv(&profile, executable, &arguments);
        return ("sandbox-exec".to_owned(), argv, cwd.to_path_buf());
    }
    let _ = (cwd, root, scratch, read_only);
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
