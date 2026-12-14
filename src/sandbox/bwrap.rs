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

/// The bwrap argv for one run: granted roots bind (the workspace
/// read-write, scratch read-write), system trees read-only, the
/// rest simply does not exist inside; namespaces unshared (network
/// off), the child dies with its parent. `cwd` maps under the
/// workspace or scratch mount.
#[cfg(target_os = "linux")]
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
