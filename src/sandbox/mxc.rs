//! Windows MXC: the shell a run accepts, the proving probe,
//! and the one command-line shape a run uses.

use std::path::Path;

use crate::shell::resolve::ResolvedShell;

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

#[cfg(windows)]
pub fn mxc_probe_commandline() -> String {
    let shell = mxc_shell();
    format!("\"{}\" /d /c exit 0", shell.executable)
}

#[cfg(windows)]
pub(super) fn mxc_operational() -> bool {
    use mxc_sdk::v1::policy::FilesystemPolicy;
    use mxc_sdk::v1::{ContainerRequest, RunOptions, run};
    let temp = std::env::temp_dir();
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
    let mut request = ContainerRequest::new(mxc_probe_commandline());
    request.filesystem = Some(FilesystemPolicy {
        readwrite_paths: vec![temp.display().to_string()],
        readonly_paths: vec![format!("{system_root}\\System32")],
        denied_paths: Vec::new(),
        clear_policy_on_exit: None,
    });
    request.working_directory = Some(temp.display().to_string());
    request.environment = Some(vec![
        ("SystemRoot".to_owned(), system_root),
        ("LOCALAPPDATA".to_owned(), temp.display().to_string()),
        ("TEMP".to_owned(), temp.display().to_string()),
        ("TMP".to_owned(), temp.display().to_string()),
    ]);
    request.timeout_ms = Some(10_000);
    run(request, RunOptions { telemetry: None })
        .map(|execution| matches!(execution.outcome, mxc_sdk::v1::WaitResult::Exited(_)))
        .unwrap_or(false)
}

/// Builds the one MXC command line a run uses. A double quote
/// anywhere in the parts refuses (`None`): the quoted shape
/// cannot carry one without altering the text, and silently
/// stripping quotes would run a different command than the one
/// that was approved. Callers fail closed on `None`.
#[cfg(windows)]
pub fn mxc_window_commandline(
    executable: &str,
    launcher_args: &[String],
    command: &str,
) -> Option<String> {
    if executable.contains('"')
        || launcher_args.iter().any(|flag| flag.contains('"'))
        || command.contains('"')
    {
        return None;
    }
    let mut cmdline = String::from("\"");
    cmdline.push_str(executable);
    cmdline.push('\u{22}');
    for flag in launcher_args {
        cmdline.push_str(" \"");
        cmdline.push_str(flag);
        cmdline.push('\u{22}');
    }
    cmdline.push_str(" \"");
    cmdline.push_str(command);
    cmdline.push('\u{22}');
    Some(cmdline)
}

#[cfg(all(test, windows))]
mod tests {
    use super::mxc_window_commandline;

    #[test]
    fn mxc_commandline_refuses_quotes_instead_of_stripping_them() {
        let flags = vec!["/d".to_owned(), "/c".to_owned()];
        assert_eq!(
            mxc_window_commandline("cmd.exe", &flags, "echo hi").as_deref(),
            Some("\"cmd.exe\" \"/d\" \"/c\" \"echo hi\"")
        );
        assert_eq!(
            mxc_window_commandline("cmd.exe", &flags, "echo \"hi\""),
            None,
            "a quoted command is refused, never silently altered"
        );
    }
}
