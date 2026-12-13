//! Resolving the platform shell a command runs under: the
//! executable, its launcher flags and the dialect key reported
//! at hello so the daemon generates commands in the dialect
//! this machine will run.

use std::path::Path;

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
