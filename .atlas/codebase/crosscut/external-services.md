---
format: 1
title: "External services"
kind: crosscut
sources: [src/update/download.rs, src/update/mod.rs, src/connection/connect.rs, src/connection/session.rs, src/hosted/definitions.rs, src/hosted/process.rs, src/sandbox/bwrap.rs, src/sandbox/seatbelt.rs, src/sandbox/mxc.rs, src/runner/spawn.rs]
commit: "0e54bc5"
summary: "Outbound integrations: GitHub Releases update fetch, daemon door, hosted endpoints, OS sandbox and shell subprocesses."
keywords: [RELEASES_API, RELEASES_DOWNLOAD, latest_tag, fetch_verified, dial_door, connect_async, backend.json, bwrap, sandbox-exec, mxc-sdk, reqwest, platform_asset, update_from, tls_config]
related: [crosscut/config-env.md, crosscut/build-test-deploy.md, base/src/update/INDEX.md, base/src/connection/INDEX.md, base/src/sandbox/INDEX.md]
---
## Purpose

Outbound integrations the executor makes at runtime, per integration: client location, endpoint or operation, auth, and the failure behaviour visible in code. CI-only GitHub Actions usage is infrastructure around the repo and is covered in `crosscut/build-test-deploy.md`, not as a runtime dependency.

## Runtime integrations

| Integration | Client code | Endpoint / operation | Auth | Failure behaviour in code |
|---|---|---|---|---|
| GitHub Releases, latest tag | `src/update/download.rs` (`latest_tag`, `RELEASES_API`) via `reqwest::Client` in `src/update/mod.rs` (`update`) | `GET https://api.github.com/repos/m4rs1l/openbutler-executor/releases/latest`, reads `tag_name` | None (public endpoint) | Any send/status/body/JSON failure returns `could not read the latest release: ...`; a missing `tag_name` returns `the latest release carried no tag`. |
| GitHub Releases, asset download | `src/update/download.rs` (`fetch_verified`, `RELEASES_DOWNLOAD`) | `GET {base}/SHA256SUMS` then `GET {base}/{asset_name}` under `https://github.com/m4rs1l/openbutler-executor/releases/download/{tag}` | None (public) | Refuses before extraction when `SHA256SUMS` does not list the asset or the SHA-256 of the downloaded bytes mismatches (`checksum mismatch for ...`); fetch failures return `could not fetch ...` errors. `src/update/mod.rs` (`update_from`) additionally refuses while jobs run, and restores the previous binary if the updated one fails its version/restart probe. |
| Daemon door, WebSocket | `src/connection/connect.rs` (`dial_door`) with `tokio_tungstenite::connect_async` | `ws://{host}:{port}/ws` for the target in `backend.json` in the data directory | Protocol-level authentication after connect (see `src/connection/session.rs`) | 5-second connect timeout; timeout or connect error returns `The OpenButler daemon is not reachable from this machine.` |
| Daemon door, local pipe | `src/connection/connect.rs` (`dial_door`) | Windows named pipe or Unix socket from `openbutler_protocol::endpoint::endpoint_for(data_dir)` | Protocol-level, as after a WebSocket connect | 15 attempts at 200 ms intervals, then the same `daemon is not reachable` error. This is a local socket, not a network service. |
| Hosted endpoint dials | `src/hosted/definitions.rs` (definition records) and `src/hosted/process.rs` (`tls_config`, header injection) | URLs (and headers/env) named by a hosted definition; HTTPS dials use `rustls` with `webpki_roots` plus optional `OB_EXECUTOR_TLS_ROOTS` | Definition-supplied headers and environment; TLS client config uses `with_no_client_auth` | TLS root read/parse failures abort the dial with an error naming the path; the remaining failure surface is `UNVERIFIED:` beyond these code paths. |
| Sandbox subprocesses | `src/sandbox/bwrap.rs` (`bwrap`), `src/sandbox/seatbelt.rs` (`sandbox-exec`), `src/sandbox/mxc.rs` and `src/runner/mxc_run.rs` (`mxc-sdk` crate) | Platform sandbox launchers for spawned commands: Bubblewrap on Linux, Seatbelt `sandbox-exec` on macOS, MXC SDK on Windows | Not applicable (local OS mechanisms) | Platform-gated; absence/failure behaviour of each launcher is `UNVERIFIED:` outside the code paths read for this page. |
| Shell and program subprocesses | `src/shell/resolve.rs` (`resolve_shell`) and `src/runner/spawn.rs` (`Command::new` on the resolved program) | The resolved platform shell or program from an executor command | Not applicable | Shell resolution falls back per platform (Windows pwsh/powershell/cmd chain, Unix `$SHELL`/`/bin/sh`) through the protocol resolver. |

## Notes

- The update fetch is the only internet-facing client in the binary (`reqwest` with `native-tls-vendored` per `Cargo.toml`); the daemon door is a loopback/LAN WebSocket or a local pipe to the owner's own daemon.
- `taskkill` / `kill` subprocesses in `src/runner/spawn.rs` and `src/hosted/process.rs` terminate already-spawned children; they are local process management, not external services.
