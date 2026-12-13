//! The executor's local lifecycle: the serve holds
//! `executor.lock` for its whole life (an OS advisory lock the
//! kernel releases when the process dies, so a crash never
//! leaves a stale "running"), records its pid in
//! `executor.pid`, and keeps the currently running job ids in
//! `executor-jobs.json` so a later update knows whether the
//! binary is idle.

pub(crate) mod probe;
pub(crate) mod serve;
pub(crate) mod state;

pub(crate) use probe::{LifecycleStatus, status};
pub(crate) use serve::{serve, shutdown};
pub(crate) use state::{jobs_running, jobs_state_known, write_jobs_state};
