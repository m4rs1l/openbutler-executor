//! The OS-native boundary for one spawned command: bubblewrap on
//! Linux, Seatbelt on macOS, Windows MXC where the platform offers
//! it. Detection is fail-honest: a missing binary, an unreadable
//! build number or a failed proving run answers `ApprovalGated` —
//! only a backend that demonstrably confined a process may claim
//! protection. The verdict is cached per process.

use std::path::Path;

/// The boundary backend this machine actually has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeSandbox {
    Bwrap,
    Seatbelt,
    Mxc,
    ApprovalGated,
}

impl NativeSandbox {
    /// The wire word for a finished run's boundary fact.
    pub fn wire_word(self) -> &'static str {
        match self {
            Self::Bwrap => "bwrap",
            Self::Seatbelt => "seatbelt",
            Self::Mxc => "mxc",
            Self::ApprovalGated => "none",
        }
    }

    pub fn has_boundary(self) -> bool {
        self != Self::ApprovalGated
    }

    /// Detection for this machine, cached: platform probes plus one
    /// real proving run under the same shape a spawn uses.
    pub fn detect() -> Self {
        static CACHE: std::sync::OnceLock<NativeSandbox> = std::sync::OnceLock::new();
        *CACHE.get_or_init(|| {
            let detected = detect_platform();
            #[cfg(windows)]
            if detected == Self::Mxc && !mxc_operational() {
                return Self::ApprovalGated;
            }
            #[cfg(target_os = "linux")]
            if detected == Self::Bwrap && !bwrap_operational() {
                return Self::ApprovalGated;
            }
            #[cfg(target_os = "macos")]
            if detected == Self::Seatbelt && !seatbelt_operational() {
                return Self::ApprovalGated;
            }
            detected
        })
    }
}

#[cfg(target_os = "linux")]
fn detect_platform() -> NativeSandbox {
    if tool_on_path("bwrap") {
        NativeSandbox::Bwrap
    } else {
        NativeSandbox::ApprovalGated
    }
}

#[cfg(target_os = "macos")]
fn detect_platform() -> NativeSandbox {
    if Path::new("/usr/bin/sandbox-exec").is_file() {
        NativeSandbox::Seatbelt
    } else {
        NativeSandbox::ApprovalGated
    }
}

#[cfg(windows)]
fn detect_platform() -> NativeSandbox {
    // The SDK support query is the authority (the official MXC
    // quickstart pattern): ProcessContainer available makes MXC
    // a candidate; the operational probe then proves a real
    // spawn under the exact run shape.
    let support = mxc_sdk::v1::platform_support();
    if support.is_supported
        && support
            .available_methods
            .iter()
            .any(|method| method == "processcontainer")
    {
        NativeSandbox::Mxc
    } else {
        NativeSandbox::ApprovalGated
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn detect_platform() -> NativeSandbox {
    NativeSandbox::ApprovalGated
}

#[cfg(target_os = "linux")]
fn bwrap_operational() -> bool {
    // The probe runs the exact argv shape a real spawn uses
    // (`bwrap_shell_argv`): a hand-rolled minimal argv binds no system
    // trees, so `/bin/true` would not exist inside and every machine
    // would probe as boundary-less. The host working directory is the
    // temp dir itself — a real host path, never a sandbox-internal one.
    let temp = std::env::temp_dir();
    let argv = bwrap_shell_argv("/bin/true", &[], &temp, &temp, &temp);
    std::process::Command::new("bwrap")
        .args(&argv)
        .current_dir(&temp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn seatbelt_operational() -> bool {
    std::process::Command::new("sandbox-exec")
        .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(windows)]
fn mxc_operational() -> bool {
    use mxc_sdk::v1::policy::FilesystemPolicy;
    use mxc_sdk::v1::{ContainerRequest, RunOptions, run};
    let temp = std::env::temp_dir();
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
    let mut request = ContainerRequest::new(crate::runner::mxc_probe_commandline());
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
#[cfg(target_os = "linux")]
fn tool_on_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
        .unwrap_or(false)
}

/// The bwrap argv for one run: granted roots bind (the workspace
/// read-write, scratch read-write), system trees read-only, the
/// rest simply does not exist inside; namespaces unshared (network
/// off), the child dies with its parent. `cwd` maps under the
/// workspace or scratch mount.
pub fn bwrap_shell_argv(
    program: &str,
    args: &[String],
    cwd: &Path,
    workspace_root: &Path,
    scratch_root: &Path,
) -> Vec<String> {
    fn map_inside(cwd: &Path, root: &Path, mount: &str) -> Option<String> {
        let relative = cwd.strip_prefix(root).ok()?;
        let mut mapped = mount.to_owned();
        for component in relative.components() {
            mapped.push('/');
            mapped.push_str(&component.as_os_str().to_string_lossy());
        }
        Some(mapped)
    }
    let sandbox_cwd = map_inside(cwd, workspace_root, "/workspace")
        .or_else(|| map_inside(cwd, scratch_root, "/scratch"))
        .unwrap_or_else(|| "/workspace".to_owned());
    let mut argv: Vec<String> = [
        "--ro-bind",
        "/usr",
        "/usr",
        "--ro-bind",
        "/lib",
        "/lib",
        "--ro-bind",
        "/lib64",
        "/lib64",
        "--ro-bind",
        "/bin",
        "/bin",
        "--ro-bind",
        "/sbin",
        "/sbin",
        "--ro-bind",
        "/etc",
        "/etc",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
        "--bind-try",
        &workspace_root.to_string_lossy(),
        "/workspace",
        "--bind-try",
        &scratch_root.to_string_lossy(),
        "/scratch",
        "--chdir",
        &sandbox_cwd,
        "--unshare-all",
        "--die-with-parent",
        program,
    ]
    .iter()
    .map(|part| (*part).to_owned())
    .collect();
    argv.extend(args.iter().cloned());
    argv
}

/// The Seatbelt profile for one run: deny-default, the baseline any
/// child needs, system reads, the granted roots read-write, no
/// network. SBPL strings escape backslash, quote and control
/// characters so a path cannot inject rules (last-match-wins).
pub fn seatbelt_profile(workspace_root: &Path, scratch_root: &Path) -> String {
    let quote = |path: &Path| {
        path.display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('\t', "\\t")
    };
    format!(
        r#"(version 1)
(deny default)
(allow process-fork)
(allow process-exec)
(allow signal (target self))
(allow sysctl-read)
(allow file-read-metadata)
(allow mach-lookup
 (global-name "com.apple.system.notification_center")
 (global-name "com.apple.system.logger")
 (global-name "com.apple.distributed_notifications@Uv3")
 (global-name "com.apple.CoreServices.coreservicesd")
 (global-name "com.apple.FSEvents"))
(allow file-read-data (literal "/"))
(allow file-read*
 (subpath "/bin")
 (subpath "/sbin")
 (subpath "/usr/bin")
 (subpath "/usr/sbin")
 (subpath "/usr/lib")
 (subpath "/usr/libexec")
 (subpath "/usr/share")
 (subpath "/System")
 (subpath "/Library")
 (subpath "/private/var/db/timezone")
 (subpath "/private/var/db/dyld")
 (subpath "/private/var/select")
 (subpath "/private/etc"))
(allow file-read* file-write*
 (literal "/dev/null")
 (literal "/dev/zero")
 (literal "/dev/random")
 (literal "/dev/urandom"))
(allow file-read* file-write*
 (subpath "{workspace}"))
(allow file-read* file-write*
 (subpath "{scratch}"))
"#,
        workspace = quote(workspace_root),
        scratch = quote(scratch_root),
    )
}

/// The `sandbox-exec` invocation for one run.
pub fn seatbelt_shell_argv(profile: &str, program: &str, args: &[String]) -> Vec<String> {
    let mut argv = vec![
        "/usr/bin/sandbox-exec".to_owned(),
        "-p".to_owned(),
        profile.to_owned(),
    ];
    argv.push(program.to_owned());
    argv.extend(args.iter().cloned());
    argv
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
