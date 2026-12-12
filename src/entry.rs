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

/// Runs one invocation and answers with its exit code.
pub fn entry_main(args: Vec<String>) -> i32 {
    let name = program_name();
    let data_dir = crate::paths::data_dir();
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
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    eprintln!("{name}: could not start the executor runtime: {error}");
                    return 1;
                }
            };
            match runtime.block_on(crate::update::update(&data_dir, &exe)) {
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
        _ => {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    eprintln!("{name}: could not start the executor runtime: {error}");
                    return 1;
                }
            };
            match runtime.block_on(crate::lifecycle::serve(&data_dir)) {
                Ok(()) => 0,
                Err(message) => {
                    eprintln!("{name}: {message}");
                    1
                }
            }
        }
    }
}
