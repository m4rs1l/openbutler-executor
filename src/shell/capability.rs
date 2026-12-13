//! The one (boundary, shell) pair this process runs commands
//! under, probed once at startup and fixed for the process
//! life. The composition lives here so neither the sandbox nor
//! shell resolution depends on the other.

use crate::sandbox::NativeSandbox;

use super::resolve::{ResolvedShell, resolve_shell};

/// The one (boundary, shell) pair this process runs commands
/// under, probed once at startup and fixed for the process life.
/// The pair is a capability fact, not a runtime choice: the shell
/// is the interpreter the chosen boundary can actually spawn
/// (under MXC that is the unpackaged System32 cmd.exe — packaged
/// MSIX interpreters are categorically refused by the SDK), and
/// it is reported at hello so the daemon generates commands in
/// the dialect that will really run here.
pub struct Capability {
    pub boundary: NativeSandbox,
    pub shell: ResolvedShell,
}

/// The process capability pair (probed once, cached).
pub fn capability() -> &'static Capability {
    static CACHE: std::sync::OnceLock<Capability> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        let boundary = NativeSandbox::detect();
        #[cfg(windows)]
        let shell = if boundary == NativeSandbox::Mxc {
            crate::sandbox::mxc::mxc_shell()
        } else {
            resolve_shell()
        };
        #[cfg(not(windows))]
        let shell = resolve_shell();
        Capability { boundary, shell }
    })
}
