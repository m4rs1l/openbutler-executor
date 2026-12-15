//! bubblewrap on Linux: the operational probe and the argv
//! one run is spawned with.

#[cfg(target_os = "linux")]
use std::path::Path;

#[cfg(target_os = "linux")]
pub(super) fn tool_on_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
pub(super) fn bwrap_operational() -> bool {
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

/// The bwrap argv for one run: granted roots bind at their host
/// paths (the same shape MXC grants and Seatbelt allows — the
/// daemon's translated commands carry absolute host paths, and a
/// remapped mount such as `/workspace` made every one of them miss
/// inside), system trees read-only, the rest simply does not exist
/// inside; namespaces unshared (network off), the child dies with
/// its parent. `cwd` stays its host path when it sits under a
/// granted root; anything else (already refused by the scope gate)
/// falls back to the workspace root.
#[cfg(target_os = "linux")]
pub fn bwrap_shell_argv(
    program: &str,
    args: &[String],
    cwd: &Path,
    workspace_root: &Path,
    scratch_root: &Path,
) -> Vec<String> {
    bwrap_argv_mode(program, args, cwd, workspace_root, scratch_root, false)
}

/// The read-only bwrap argv for one run: the workspace binds
/// read-only and only the scratch tree stays writable, so a
/// write inside the workspace is refused by the mount itself
/// while reads and scratch writes keep working.
#[cfg(target_os = "linux")]
pub fn bwrap_shell_argv_readonly(
    program: &str,
    args: &[String],
    cwd: &Path,
    workspace_root: &Path,
    scratch_root: &Path,
) -> Vec<String> {
    bwrap_argv_mode(program, args, cwd, workspace_root, scratch_root, true)
}

#[cfg(target_os = "linux")]
fn bwrap_argv_mode(
    program: &str,
    args: &[String],
    cwd: &Path,
    workspace_root: &Path,
    scratch_root: &Path,
    read_only: bool,
) -> Vec<String> {
    let sandbox_cwd = if cwd.starts_with(workspace_root) || cwd.starts_with(scratch_root) {
        cwd.to_string_lossy().into_owned()
    } else {
        workspace_root.to_string_lossy().into_owned()
    };
    let workspace_text = workspace_root.to_string_lossy();
    let scratch_text = scratch_root.to_string_lossy();
    let workspace_flag = if read_only { "--ro-bind" } else { "--bind-try" };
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
        workspace_flag,
        &workspace_text,
        &workspace_text,
        "--bind-try",
        &scratch_text,
        &scratch_text,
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
