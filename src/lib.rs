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
//! `--disable`, `--update`, `--version`) are process management for
//! client installers, which provision this binary into the shared
//! bin directory at install time and drive it from there.

pub mod autostart;
pub mod credential;
pub mod dial;
pub mod entry;
pub mod lifecycle;
pub mod paths;
pub mod runner;
pub mod sandbox;
pub mod update;

/// The refusal for a machine that never signed in: no session token
/// on disk means there is nothing to authenticate the origin with.
pub const NO_SIGN_IN: &str =
    "The executor has no sign-in on this machine. Run openbutler login first.";

/// The executor-door wire versions this binary speaks. The daemon
/// picks the highest common version at hello; no overlap refuses
/// with the daemon's sentence naming the side to update.
pub const PROTOCOL_MIN: u32 = openbutler_protocol::job::EXECUTOR_PROTOCOL_VERSION;
/// See [`PROTOCOL_MIN`].
pub const PROTOCOL_MAX: u32 = openbutler_protocol::job::EXECUTOR_PROTOCOL_VERSION;

/// The output frame cap: chunks never grow past this many bytes
/// (char-boundary safe).
pub(crate) const OUTPUT_CHUNK_BYTES: usize = 4096;
