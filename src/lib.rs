//! `openbutler-executor` — the origin executor: a tool-independent
//! runner bridge.
//!
//! The daemon sends one job at a time: a command line, a working
//! directory inside the declared workspace root, optional stdin
//! bytes and a timeout. This process spawns that command under the
//! machine's OS-native sandbox (bubblewrap / Seatbelt / MXC where
//! the platform offers one), streams its output back as bounded
//! chunks, and closes with one terminal result. It knows no tool
//! names, no catalog, no agent concepts: tool semantics — gating,
//! translation of a tool call into a command, result shaping —
//! live entirely on the daemon side.
//!
//! Lifecycle verbs (`--status`, `--shutdown`, `--enable`,
//! `--disable`, `--version`) are process management for client
//! installers, which provision this binary into the shared bin
//! directory at install time and drive it from there. Updates arrive
//! only as part of the whole product set, swapped by the daemon's
//! apply helper; this binary carries no updater.

pub mod cli;
pub(crate) mod connection;
pub(crate) mod credential;
pub(crate) mod hosted;
pub(crate) mod lifecycle;
pub mod platform;
pub(crate) mod runner;
pub(crate) mod sandbox;
pub(crate) mod shell;

/// The platform adapters under their historical flat names:
/// external callers (installers, the bridge test) keep resolving
/// `paths::` and `autostart::` at the crate root.
pub use platform::autostart;
pub use platform::paths;
