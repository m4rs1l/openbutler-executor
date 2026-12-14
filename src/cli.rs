//! The binary's entrypoint: the default mode serves (dial, pump,
//! run commands until the door closes); `--status` and
//! `--shutdown` answer the lifecycle verbs clients relay;
//! `--enable`/`--disable` manage the sign-in entry; `--update`
//! runs the checksum-verified self-update; `--version` names the
//! program for install-time probes. The data directory comes from
//! `OPENBUTLER_DATA_DIR`, which clients set on the child. Exit
//! classes: 0 ok, 2 status-not-running, 1 failure.

/// The name this process reports: its own binary stem.
fn program_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "openbutler-executor".to_owned())
}

/// Builds the multi-thread runtime the async verbs run on.
fn block_on<F: std::future::Future>(future: F) -> Result<F::Output, String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("could not start the executor runtime: {error}"))?;
    Ok(runtime.block_on(future))
}

/// Runs one invocation and answers with its exit code.
pub fn entry_main(args: Vec<String>) -> i32 {
    entry_main_with_dir(args, crate::paths::data_dir())
}

/// The dispatch over an explicit data directory (the test seam:
/// exit classes are pinned without mutating the environment,
/// which this crate's `unsafe_code = "forbid"` lint rules out).
fn entry_main_with_dir(args: Vec<String>, data_dir: std::path::PathBuf) -> i32 {
    if args.first().map(|arg| arg.as_str()) == Some("mcp") {
        return crate::hosted::verbs::run_mcp_verb(&args[1..], &data_dir);
    }
    let name = program_name();
    let mut mode = "serve";
    for arg in &args {
        match arg.as_str() {
            "--status" => mode = "status",
            "--shutdown" => mode = "shutdown",
            "--enable" => mode = "enable",
            "--disable" => mode = "disable",
            "--update" => mode = "update",
            "--version" => {
                println!("{name} {}", env!("CARGO_PKG_VERSION"));
                return 0;
            }
            other => {
                eprintln!("{name} executor: unknown argument `{other}`");
                return 1;
            }
        }
    }
    match mode {
        "status" => {
            let status = crate::lifecycle::status(&data_dir);
            println!("{}", status.sentence());
            match status {
                crate::lifecycle::LifecycleStatus::Running(_) => 0,
                crate::lifecycle::LifecycleStatus::Stopped => 2,
            }
        }
        "shutdown" => match crate::lifecycle::shutdown(&data_dir) {
            Ok(crate::lifecycle::LifecycleStatus::Running(pid)) => {
                println!("Origin executor stopped (pid {pid}).");
                0
            }
            Ok(crate::lifecycle::LifecycleStatus::Stopped) => {
                println!("Background executor is not running.");
                2
            }
            Err(message) => {
                eprintln!("{name}: {message}");
                1
            }
        },
        "enable" => {
            let Ok(exe) = std::env::current_exe() else {
                eprintln!("{name}: could not locate its own executable");
                return 1;
            };
            match crate::autostart::register(&exe) {
                Ok(sentence) => {
                    println!("{sentence}");
                    0
                }
                Err(message) => {
                    eprintln!("{name}: {message}");
                    1
                }
            }
        }
        "disable" => {
            let Ok(exe) = std::env::current_exe() else {
                eprintln!("{name}: could not locate its own executable");
                return 1;
            };
            // Stop first: a serve that refuses to stop keeps its
            // registration, so the disable can be retried whole.
            if let Err(message) = crate::lifecycle::shutdown(&data_dir) {
                eprintln!("{name}: {message}");
                return 1;
            }
            match crate::autostart::unregister(&exe) {
                Ok(sentence) => {
                    println!("{sentence}");
                    0
                }
                Err(message) => {
                    eprintln!("{name}: {message}");
                    1
                }
            }
        }
        "update" => {
            let Ok(exe) = std::env::current_exe() else {
                eprintln!("{name}: could not locate its own executable");
                return 1;
            };
            match block_on(crate::update::update(&data_dir, &exe)) {
                Ok(Ok(sentence)) => {
                    println!("{sentence}");
                    0
                }
                Ok(Err(message)) | Err(message) => {
                    eprintln!("{name}: {message}");
                    1
                }
            }
        }
        _ => match block_on(crate::lifecycle::serve(&data_dir)) {
            Ok(Ok(())) => 0,
            Ok(Err(message)) | Err(message) => {
                eprintln!("{name}: {message}");
                1
            }
        },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    /// The dispatch exit classes on a clean data directory:
    /// `--version` answers 0, an unknown flag refuses with 1,
    /// and `--status` on a directory with no serve reads 2
    /// (not-running).
    #[test]
    fn dispatch_exit_classes_on_a_clean_dir() {
        let dir = std::env::temp_dir().join(format!("ob-exec-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        assert_eq!(
            entry_main_with_dir(vec!["--version".to_owned()], dir.clone()),
            0
        );
        assert_eq!(
            entry_main_with_dir(vec!["--bogus".to_owned()], dir.clone()),
            1
        );
        assert_eq!(
            entry_main_with_dir(vec!["--status".to_owned()], dir.clone()),
            2,
            "a clean dir reads stopped"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
