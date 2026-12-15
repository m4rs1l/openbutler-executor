//! Seatbelt on macOS: the operational probe, the profile one
//! run is confined by, and the `sandbox-exec` argv.

use std::path::Path;

#[cfg(target_os = "macos")]
pub(super) fn seatbelt_operational() -> bool {
    std::process::Command::new("sandbox-exec")
        .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// The Seatbelt profile for one run: deny-default, the baseline any
/// child needs, system reads, the granted roots read-write, no
/// network. SBPL strings escape backslash, quote and control
/// characters so a path cannot inject rules (last-match-wins).
pub fn seatbelt_profile(workspace_root: &Path, scratch_root: &Path) -> String {
    seatbelt_profile_mode(workspace_root, scratch_root, false)
}

/// The read-only Seatbelt profile for one run: the workspace
/// grants reads only, so every write outside the scratch tree is
/// denied by the profile itself while reads keep working.
pub fn seatbelt_profile_readonly(workspace_root: &Path, scratch_root: &Path) -> String {
    seatbelt_profile_mode(workspace_root, scratch_root, true)
}

fn seatbelt_profile_mode(workspace_root: &Path, scratch_root: &Path, read_only: bool) -> String {
    let quote = |path: &Path| {
        // Seatbelt matches rules against resolved vnode paths: a
        // symlinked spelling (/var/..., /tmp/...) in the rule would
        // miss the granted tree it names. Canonicalize first; a
        // path that does not exist keeps its spelling.
        let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        resolved
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('\t', "\\t")
    };
    let workspace_rule = if read_only {
        format!(
            "(allow file-read*\n (subpath \"{}\"))",
            quote(workspace_root)
        )
    } else {
        format!(
            "(allow file-read* file-write*\n (subpath \"{}\"))",
            quote(workspace_root)
        )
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
 (subpath "/usr")
 (subpath "/opt/homebrew")
 (subpath "/opt/local")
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
{workspace_rule}
(allow file-read* file-write*
 (subpath "{scratch}"))
"#,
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
