---
format: 1
title: "Data models"
kind: crosscut
sources: [src/hosted/definitions.rs, src/hosted/mod.rs, src/hosted/process.rs, src/shell/capability.rs, src/shell/resolve.rs, src/connection/session.rs, src/connection/transport.rs, src/runner/output.rs, src/sandbox/mod.rs, src/lifecycle/probe.rs, src/lifecycle/state.rs, src/platform/autostart/mod.rs]
commit: "0e54bc5"
summary: "Core data shapes, the full type inventory, and where state persists: no database, in-memory registries plus JSON state files."
keywords: [HostedDefinition, HostedKind, Capability, ResolvedShell, JobRegistry, NativeSandbox, HostedSessions, ChildOutput, data_dir, executor-jobs.json, no database, Door, LifecycleStatus, HostedWriteError]
related: [crosscut/events-jobs.md, crosscut/config-env.md, base/src/hosted/definitions.md, base/src/shell/INDEX.md, base/src/connection/INDEX.md]
---
## Purpose

The executor's data shapes: process-boundary structs that cross between the daemon, hosted servers, and spawned commands, plus the persistence boundary. There is no database in this crate (`Cargo.toml` declares no database dependency) and there are no migrations; durable state is a handful of files under the data directory (see Persistence).

## Key shapes

| Model | Defined in | Fields (name: type) | Key / constraint notes |
|---|---|---|---|
| `HostedDefinition` | `src/hosted/definitions.rs` | `id: String`, `kind: HostedKind` | One locally defined hosted server from `mcp.yaml` in the data directory; the daemon only names an `id`, it never sends a definition. Env/header entries are references (host variable names), never values. |
| `HostedKind` | `src/hosted/definitions.rs` | `Stdio { command: String, args: Vec<String>, env_refs: BTreeMap<String, String>, cwd: Option<String> }` / `Http { url: String, headers: BTreeMap<String, String> }` | `Stdio` spawns under the sandbox wrap; `Http` dials the definition's URL authority and injects resolved headers locally. |
| `Capability` | `src/shell/capability.rs` | `boundary: NativeSandbox`, `shell: ResolvedShell` | Probed once at startup and cached in a `OnceLock`; fixed for the process life and reported at hello. |
| `ResolvedShell` | `src/shell/resolve.rs` | `executable: String`, `launcher_args: Vec<String>`, `dialect: &'static str` | `dialect` is `powershell` / `cmd` / `posix`, reported so the daemon generates commands in the dialect this machine runs. |
| `JobRegistry` | `src/connection/session.rs` | `Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>` | Running jobs by id, shared across redials; a job outlives the connection that delivered it. Process-local only. |
| `HostedSessions` | `src/hosted/mod.rs` | Fields `UNVERIFIED:` (not read for this page) | Registry of open hosted sessions behind the hosted verbs. |
| `ChildOutput` | `src/runner/output.rs` | Fields `UNVERIFIED:` (not read for this page) | Output shape for spawned commands; see `base/src/runner/INDEX.md`. |

## Type inventory

Types detected by extraction across the repository, grouped by area. `Impl` rows in the raw extraction are the per-platform selection aliases in `src/platform/autostart/mod.rs`, listed once here.

| Area | Types |
|---|---|
| Connection (`src/connection/`) | `DialFailure` (enum, `session.rs`), `JobRegistry` (type, `session.rs`), `Door` (enum, `transport.rs`), `DoorReader` (struct, `transport.rs`), `DoorReaderInner` (enum, `transport.rs`), `DoorWriter` (enum, `transport.rs`) |
| Hosted (`src/hosted/`) | `HostedDefinition` (struct), `HostedKind` (enum), `HostedWriteError` (enum) in `definitions.rs`; `HostedSessions` (struct), `SessionEntry` (struct) in `mod.rs`; `ConnStream` (enum), `InputSender` (enum), `Spawned` (struct) in `process.rs` |
| Runner / sandbox / shell | `ChildOutput` (struct, `src/runner/output.rs`), `NativeSandbox` (enum, `src/sandbox/mod.rs`), `Capability` (struct, `src/shell/capability.rs`), `ResolvedShell` (struct, `src/shell/resolve.rs`) |
| Lifecycle / platform | `LifecycleStatus` (enum, `src/lifecycle/probe.rs`); autostart platform types `Linux`, `Macos`, `Windows`, `Unsupported` (structs) and the `Platform` trait / `Impl` selection in `src/platform/autostart/` |
| Tests | `DoorStream`, `ServerDoor` (types in `tests/bridge_e2e.rs`) |

## Persistence

- No database and no migrations. Nothing to run, order, or roll back.
- In-memory, lost on process exit: `JobRegistry` and `HostedSessions` (and the cached `Capability`).
- Durable files under the data directory (`data_dir` in `src/platform/paths.rs`, default `openbutlerd` under the per-user local data root):
  - `executor.lock` — advisory lock file (`src/lifecycle/state.rs`, `open_lock`).
  - `executor.pid` — pid record of the running serve (`write_pid_file`).
  - `executor-jobs.json` — `{pid, jobs}` running-jobs snapshot, written atomically via temp-plus-rename (`write_jobs_state`); read back by `jobs_running` / `jobs_state_known`, which treat a dead or mismatched pid as idle/unknown.
  - `mcp.yaml` — locally written hosted server definitions (per the module doc in `src/hosted/definitions.rs`).
  - `backend.json` — registered daemon target read by the connection door.
- No caches beyond the process-local `Capability` `OnceLock`: no TTL, no eviction, no cross-process cache.
