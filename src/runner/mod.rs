//! Running one daemon-sent command: resolve the platform shell,
//! confine the working directory to the declared workspace root,
//! spawn under the OS-native sandbox, stream output, and close
//! with one terminal result. The command text is opaque — this
//! module never interprets it.

pub(crate) mod framing;
#[cfg(windows)]
pub(crate) mod mxc_run;
pub(crate) mod output;
pub(crate) mod spawn;

pub(crate) use spawn::run_job;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    #[cfg(unix)]
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    #[cfg(unix)]
    use std::time::Duration;

    use openbutler_protocol::envelope::DaemonRequest;
    use openbutler_protocol::job::{JOB_OUTPUT, JOB_RESULT, JobRun};
    #[cfg(unix)]
    use serde_json::Value;
    use tokio::sync::mpsc;

    use crate::shell::capability;

    use super::run_job;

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
    }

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
                let request: DaemonRequest = serde_json::from_slice(&frame).expect("frame parses");
                match request.action.as_str() {
                    JOB_OUTPUT => {
                        if let Some(chunk) = request.payload.get("chunk").and_then(Value::as_str) {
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
        let (output, state, elapsed) = run_and_collect(&dir, "sleep 5 & echo started", 30).await;
        assert_eq!(state, "finished");
        assert!(output.contains("started"), "output: {output}");
        assert!(
            elapsed < Duration::from_secs(4),
            "the run ended with the shell, not the sleeper: {elapsed:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
