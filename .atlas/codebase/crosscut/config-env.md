---
format: 1
title: "Configuration and environment"
kind: crosscut
sources: [src/hosted/process.rs, src/platform/paths.rs, src/runner/mod.rs, src/runner/mxc_run.rs, src/runner/spawn.rs, src/sandbox/bwrap.rs, src/sandbox/mxc.rs, src/shell/resolve.rs, src/update/mod.rs, tests/fixtures/hosted-http.mjs]
commit: "0e54bc5"
summary: "Environment variables read by openbutler-executor, with defaults and meaning."
keywords: [OPENBUTLER_DATA_DIR, data_dir, OB_EXECUTOR_TLS_ROOTS, tls_config, OPENBUTLER_EXECUTOR_UPDATE_BASE, OPENBUTLER_EXECUTOR_UPDATE_VERSION, resolve_shell, PATHEXT, SystemRoot, environment, home_dir, default_data_dir, is_standard_layout, pathext_extensions]
related: [crosscut/external-services.md, crosscut/build-test-deploy.md, base/src/platform/INDEX.md, base/src/update/INDEX.md]
---
## Purpose

Every environment variable the executor reads, traced to its reader in source. All of them are optional: each read site supplies a default or treats a missing value as "unset".

## Environment variables

| Variable | Required by | Required | Default | Meaning |
|---|---|---|---|---|
| `OPENBUTLER_DATA_DIR` | `src/platform/paths.rs` (`data_dir`, `is_standard_layout`) | No | Platform default `openbutlerd` directory | Overrides the data directory when set and non-empty; an empty value is treated as unset. |
| `LOCALAPPDATA` | `src/platform/paths.rs` (`default_data_dir`, Windows) | No | `home_dir()/AppData/Local` | Base for the default data directory on Windows. |
| `XDG_DATA_HOME` | `src/platform/paths.rs` (`default_data_dir`, non-Windows/non-macOS) | No | `home_dir()/.local/share` | Base for the default data directory on other Unix systems. |
| `HOME` | `src/platform/paths.rs` (`home_dir`) | No | `USERPROFILE`, then `/` | User home directory for default paths. |
| `USERPROFILE` | `src/platform/paths.rs` (`home_dir`) | No | `/` when `HOME` is also unset | Windows fallback for the home directory. |
| `OB_EXECUTOR_TLS_ROOTS` | `src/hosted/process.rs` (`tls_config`) | No | No extra roots | Path to a PEM file whose certificates are added to the public web roots (`webpki_roots`) for dialed HTTPS hosted endpoints. A read or parse failure aborts that dial with an error. |
| `OPENBUTLER_EXECUTOR_UPDATE_BASE` | `src/update/mod.rs` (`update`) | No | GitHub Releases download base | Test seam: when set and non-empty, self-update fetches from this base URL instead of the GitHub release. |
| `OPENBUTLER_EXECUTOR_UPDATE_VERSION` | `src/update/mod.rs` (`update`) | No | `test` (only read when the update base override is set) | Release tag / expected version for the update-base seam. |
| `PATH` | `src/shell/resolve.rs` (`probe`), `src/hosted/process.rs`, `src/runner/mod.rs`, `src/sandbox/bwrap.rs` | No | No `PATH` means lookups fail / probes return false | Program, shell, and `bwrap` lookup; also part of the environment forwarded to hosted/runner processes. |
| `PATHEXT` | `src/shell/resolve.rs` (`pathext_extensions`, Windows) | No | `.EXE;.CMD;.BAT;.COM` | Executable extensions tried when probing `PATH` entries on Windows. |
| `SHELL` | `src/shell/resolve.rs` (`resolve_shell`) | No | `/bin/sh` on Unix (per the `resolve_shell` doc comment) | Preferred shell executable on Unix, passed to the protocol shell resolver. |
| `SystemRoot` | `src/hosted/process.rs`, `src/runner/mxc_run.rs`, `src/runner/spawn.rs`, `src/sandbox/mxc.rs` | No | `C:\Windows` | Windows system root used when building MXC / spawned-process environments. |
| `OB_TEST_PORT` | `tests/fixtures/hosted-http.mjs` | Test only | `NaN` port if unset | Port for the hosted-relay e2e fixture HTTP server. |
| `OB_TEST_HEADERS_OUT` | `tests/fixtures/hosted-http.mjs` | Test only | No file written | File the fixture appends received-request records to, so tests can verify injected headers. |

## Notes

- Hosted definitions can also name environment entries to forward into a hosted process; those names come from `src/hosted/definitions.rs` records at runtime, not from a fixed variable list, so they are not table rows here.
- No config file is read for these variables; the settings surface above is the process environment plus the platform defaults in `src/platform/paths.rs`.
