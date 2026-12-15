//! The OS-native boundary for one spawned command: bubblewrap on
//! Linux, Seatbelt on macOS, Windows MXC where the platform offers
//! it. Detection is fail-honest: a missing binary, an unreadable
//! build number or a failed proving run answers `ApprovalGated` —
//! only a backend that demonstrably confined a process may claim
//! protection. The verdict is cached per process.

#[cfg(target_os = "macos")]
use std::path::Path;

pub(crate) mod bwrap;
#[cfg(windows)]
pub(crate) mod mxc;
#[cfg(target_os = "macos")]
pub(crate) mod seatbelt;

#[cfg(target_os = "linux")]
pub(crate) use bwrap::{bwrap_shell_argv, bwrap_shell_argv_readonly};
#[cfg(windows)]
pub(crate) use mxc::mxc_window_commandline;
#[cfg(target_os = "macos")]
pub(crate) use seatbelt::{seatbelt_profile, seatbelt_profile_readonly, seatbelt_shell_argv};

/// The boundary backend this machine actually has.
// `Bwrap`/`Seatbelt` are constructed only by the Linux/macOS
// `detect_platform` impls, so they read as dead on Windows.
#[allow(dead_code)]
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

    /// Detection for this machine, cached: platform probes plus one
    /// real proving run under the same shape a spawn uses.
    pub fn detect() -> Self {
        static CACHE: std::sync::OnceLock<NativeSandbox> = std::sync::OnceLock::new();
        *CACHE.get_or_init(|| {
            let detected = detect_platform();
            #[cfg(windows)]
            if detected == Self::Mxc && !mxc::mxc_operational() {
                return Self::ApprovalGated;
            }
            #[cfg(target_os = "linux")]
            if detected == Self::Bwrap && !bwrap::bwrap_operational() {
                return Self::ApprovalGated;
            }
            #[cfg(target_os = "macos")]
            if detected == Self::Seatbelt && !seatbelt::seatbelt_operational() {
                return Self::ApprovalGated;
            }
            detected
        })
    }
}

#[cfg(target_os = "linux")]
fn detect_platform() -> NativeSandbox {
    if bwrap::tool_on_path("bwrap") {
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
