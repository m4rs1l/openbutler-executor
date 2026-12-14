---
format: 1
title: "Events and jobs"
kind: crosscut
sources: [src/connection/mod.rs, src/connection/session.rs, src/hosted/mod.rs, src/hosted/verbs.rs, src/lifecycle/serve.rs, src/lifecycle/state.rs, src/runner/mod.rs]
commit: "0e54bc5"
summary: "No queue, cron, or scheduler: daemon frames over one connection drive runner jobs and hosted sessions; JobRegistry tracks running jobs."
keywords: [JobRegistry, snapshot_jobs, dial_once, retry_sleep, jobs_running, write_jobs_state, hosted verbs, no cron, no queue, HostedSessions, DialFailure]
related: [crosscut/data-models.md, crosscut/external-services.md, base/src/connection/INDEX.md, base/src/runner/INDEX.md, base/src/lifecycle/INDEX.md]
---
## Purpose

How work arrives and is tracked. Negative result first: there is no external queue, broker, cron, or scheduler in this crate, and no scheduled work of any kind. The synchronous path is: the daemon sends frames over the executor's single long-lived connection (the "door"); the executor runs each command as a job under its sandbox and streams output back; hosted-server sessions relay raw bytes both ways.

## Jobs

| Aspect | What the code does |
|---|---|
| Producer | The daemon, over the door connection (`src/connection/session.rs` `dial_once`, `src/connection/connect.rs` `dial_door`). |
| Registry | `JobRegistry = Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>` (`src/connection/session.rs`), created in `src/connection/mod.rs`; running jobs by id, per-job shared flag. |
| Lifetime | A job outlives the connection that delivered it: the registry is shared across redials (`src/connection/session.rs` doc comment on `JobRegistry`). |
| State publication | `snapshot_jobs` collects the registry's ids and sends them over the `jobs_tx` channel (`src/connection/session.rs`); the serve loop persists snapshots to `executor-jobs.json` via `write_jobs_state` (`src/lifecycle/state.rs`). |
| Idle checks | Self-update refuses while `jobs_running` (read back from `executor-jobs.json`, `src/lifecycle/state.rs`) is non-empty; a missing/stale jobs state also refuses (`src/update/mod.rs`). |
| Handler | Command execution lives in `src/runner/` (spawn under sandbox, stream output); see `base/src/runner/INDEX.md`. |

Payload shapes for jobs and frames are the wire types in `crosscut/data-models.md` and the protocol crate; delivery is push over the one connection, with no ack/nack queue semantics visible in this crate: UNVERIFIED beyond the connection code paths named above.

## Reconnection

- `dial_once` talks to the daemon over the door; on failure the caller retries with `retry_sleep`: 1s doubling to a 30s ceiling, no total cap while the process lives (`src/connection/session.rs`).
- The initial door dial itself retries 15 times at 200 ms intervals (`src/connection/connect.rs` `dial_door`).

## Hosted sessions

- Open hosted sessions are held by `HostedSessions` (`src/hosted/mod.rs`) and driven by the hosted verbs (`src/hosted/verbs.rs`): a stdio server is a spawned process relaying raw bytes, an HTTP server is a dialed endpoint relaying raw bytes (see `crosscut/data-models.md` for `HostedDefinition` / `HostedKind`).
- Session lifecycle is request-driven (open/write/close verbs from the daemon); there is no background reaper visible in the surveyed code: UNVERIFIED.

## Scheduled work

None. No cron, timers-as-schedules, or interval jobs exist in this crate; the only timers are retry/backoff sleeps (`retry_sleep`, the 200 ms door-dial retries, and the 5 s WebSocket connect timeout in `src/connection/connect.rs`).
