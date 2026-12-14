---
format: 1
title: "Glossary"
kind: glossary
sources: [.]
commit: "0e54bc5"
summary: "Domain terms as used in openbutler-executor code and handbook pages, each with its defining file or symbol."
keywords: [glossary, door, job, hosted definition, capability, NativeSandbox, dialect, data_dir, backend target, autostart]
related: [overview.md, crosscut/data-models.md, crosscut/events-jobs.md, base/src/INDEX.md]
---
## Terms

| Term | Meaning (defining file / symbol) |
|---|---|
| Door | The connection transport to the daemon abstracted as one stream: a WebSocket to the registered target, or a local pipe (`Door` in `src/connection/transport.rs`). Not a UI door/gate. |
| Serve | The long-running executor mode that holds the door open and runs jobs (`serve` in `src/lifecycle/serve.rs`). |
| Job | One daemon-delivered command execution, tracked by id in the `JobRegistry` (`src/connection/session.rs`); a job outlives the connection that delivered it. |
| JobRegistry | `Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>` of running jobs by id, shared across redials (`src/connection/session.rs`). |
| Hosted definition | A locally written hosted-server entry from `mcp.yaml`; the daemon names its `id` but never sends the definition (`HostedDefinition` / `HostedKind` in `src/hosted/definitions.rs`). |
| Hosted session | One open relay to a hosted server (spawned stdio process or dialed HTTP endpoint), held by `HostedSessions` (`src/hosted/mod.rs`). |
| Capability | The one (sandbox boundary, shell) pair probed once at startup and fixed for the process life, reported at hello (`Capability` in `src/shell/capability.rs`). |
| Boundary / NativeSandbox | The OS-native sandbox mechanism this machine runs commands under — MXC, Bubblewrap, or Seatbelt — as the `NativeSandbox` enum (`src/sandbox/mod.rs`). "Boundary" alone in code/comments means this sandbox boundary, not a network boundary. |
| Shell dialect | The command dialect this machine will run — `powershell`, `cmd`, or `posix` — from `ResolvedShell.dialect` (`src/shell/resolve.rs`), reported so the daemon generates matching commands. |
| Data dir | The machine-local state directory resolved from `OPENBUTLER_DATA_DIR` or the platform default (`data_dir` in `src/platform/paths.rs`); holds `executor.lock`, `executor.pid`, `executor-jobs.json`, `mcp.yaml`, `backend.json`. |
| Backend target | The registered daemon address (`host`/`port`) in `backend.json`, read by `dial_door` (`src/connection/connect.rs`) to open the WebSocket door. |
| Credential / origin | The per-origin credential token persisted on this machine and checked against the origin at session setup (`src/credential.rs`, `persist_origin_credential`). |
| Autostart | Sign-in auto-start registration for the executor, with per-OS implementations (`Platform` trait and Linux/macOS/Windows/Unsupported types in `src/platform/autostart/`). |
| MXC / bwrap / Seatbelt | The three sandbox wraps: MXC SDK on Windows (`src/sandbox/mxc.rs`), Bubblewrap `bwrap` on Linux (`src/sandbox/bwrap.rs`), Seatbelt `sandbox-exec` on macOS (`src/sandbox/seatbelt.rs`). |
| Lifecycle status | The serve's reported state (`LifecycleStatus` in `src/lifecycle/probe.rs`), read by status probes and by the self-update path. |
| Jobs snapshot | The `{pid, jobs}` record in `executor-jobs.json` (`write_jobs_state` / `jobs_running` in `src/lifecycle/state.rs`); how a later process learns whether the executor is idle. |

## Usage notes

- "Hosted" always means hosted *by this machine* for the daemon (definitions are local); it never means the daemon hosts the executor.
- "Door" is transport vocabulary (`dial_door`, `split_door`); "session" likewise usually means the daemon connection session in `src/connection/session.rs`, while "hosted session" means a hosted-server relay in `src/hosted/`. Code usually qualifies which one it means.
