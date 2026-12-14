---
format: 1
title: "Overview"
kind: overview
sources: [.]
commit: "0e54bc5"
summary: "openbutler-executor: the tool-independent runner bridge that executes daemon commands under the OS-native sandbox and relays hosted servers."
keywords: [overview, executor, daemon, door, sandbox, hosted, jobs, serve, architecture]
related: [glossary.md, crosscut/data-models.md, crosscut/events-jobs.md, crosscut/external-services.md, crosscut/config-env.md, crosscut/build-test-deploy.md, base/src/INDEX.md]
---
## Purpose

`openbutler-executor` is the OpenButler origin executor: the daemon sends one command, the executor runs it under its OS-native sandbox on this machine, and streams the output back (`Cargo.toml` package description). It also hosts locally defined MCP servers (`mcp.yaml` definitions) and relays raw bytes to the daemon, staying tool-blind. Rust crate, 44 source files / 6,657 LOC at commit `0e54bc5`.

## Components

| Component | Where | Owns |
|---|---|---|
| CLI entry | `base/src/cli.md` (`src/cli.rs`, `src/main.rs`) | Process entry point and argument handling for the single `openbutler-executor` binary. |
| Connection | `base/src/connection/INDEX.md` (`src/connection/`) | The door to the daemon: WebSocket to the registered target or local pipe (`dial_door`), the session/redial loop (`dial_once`, `retry_sleep`), framing, and the `JobRegistry`. |
| Runner | `base/src/runner/INDEX.md` (`src/runner/`) | Spawning one command under the selected sandbox boundary and streaming/framing its output back (`run_job` in `spawn.rs`). |
| Sandbox | `base/src/sandbox/INDEX.md` (`src/sandbox/`) | OS-native boundaries: MXC SDK on Windows, Bubblewrap (`bwrap`) on Linux, Seatbelt (`sandbox-exec`) on macOS; `NativeSandbox::detect` picks the boundary. |
| Shell | `base/src/shell/INDEX.md` (`src/shell/`) | Resolving the shell this machine runs commands under (`ResolvedShell`, `resolve_shell`) and the cached (boundary, shell) `Capability` pair reported at hello. |
| Hosted | `base/src/hosted/definitions.md`, `base/src/hosted/mod.md`, `base/src/hosted/process.md`, `base/src/hosted/verbs.md` (`src/hosted/`) | Locally defined hosted servers from `mcp.yaml`: stdio processes spawned under the sandbox wrap and HTTP endpoints dialed locally, with header/env values resolved on this machine; open sessions relay raw bytes. |
| Lifecycle | `base/src/lifecycle/INDEX.md` (`src/lifecycle/`) | The long-running serve loop, status probing (`LifecycleStatus`), and the local state files (`executor.lock`, `executor.pid`, `executor-jobs.json`). |
| Platform | `base/src/platform/INDEX.md` (`src/platform/`) | Machine facts: data directory resolution (`data_dir`), machine id, process helpers, and per-OS autostart registration under `src/platform/autostart/`. |
| Update | `base/src/update/INDEX.md` (`src/update/`) | Checksum-verified self-update from GitHub Releases: refuse while jobs run, swap binary with rollback, restart and version-probe. |
| Credential | `base/src/INDEX.md` (`src/credential.rs`, grouped there) | Persisting and checking the per-origin credential token this machine presents to the daemon. |
| Tests and scripts | `base/tests/INDEX.md`, `base/tests/fixtures/INDEX.md`, `base/scripts/INDEX.md` | Integration suites (including the bridge e2e and the hosted-HTTP fixture) and the release-notes script. |

## How they fit together

1. `serve` (lifecycle) opens the door (connection): a WebSocket to the target in `backend.json`, or a local pipe when no target is registered (`dial_door` in `src/connection/connect.rs`).
2. At hello the executor reports its `Capability` — sandbox boundary plus shell dialect — so the daemon generates commands this machine can actually run (`crosscut/data-models.md`).
3. Each daemon command becomes a job: registered in the `JobRegistry`, spawned by the runner under the sandbox boundary, output streamed back. Jobs outlive the connection that delivered them (`crosscut/events-jobs.md`).
4. Hosted definitions never travel from the daemon: the daemon names a definition id at `host.open`, and this machine spawns/dials it locally and relays raw bytes (`src/hosted/definitions.rs`).
5. Self-update happens only while no jobs run, and rolls back to the previous binary if the new one fails its probe (`src/update/mod.rs`; detail in `crosscut/external-services.md`).

## Where to start reading

- "Why did a command run (or not run) under that boundary?" — `base/src/sandbox/INDEX.md`, then `base/src/shell/INDEX.md`.
- "How does the executor talk to the daemon, and what happens on disconnect?" — `base/src/connection/INDEX.md`, `crosscut/events-jobs.md`.
- "How does a hosted MCP server get dialed/spawned here?" — `base/src/hosted/definitions.md`, `crosscut/external-services.md`.
- "Where does state live, and what survives a restart?" — `crosscut/data-models.md` (Persistence), `base/src/lifecycle/INDEX.md`.
- "How is this built and released?" — `crosscut/build-test-deploy.md`.

## Known limits

- No `crosscut/endpoints.md` or `crosscut/cli-commands.md` pages: the plan has no such units (the survey found no routes or CLI flags; the binary's own entry point is covered by `base/src/cli.md` instead).
- No `crosscut/flows/` pages: the plan includes no flow units, so end-to-end flows are synthesized in the crosscut pages above rather than as standalone flow pages.
- Crosscut detail marked `UNVERIFIED:` in `crosscut/data-models.md`, `crosscut/events-jobs.md`, and `crosscut/external-services.md` is explicitly not established by this handbook.
