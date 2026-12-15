# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.3] - 2026-12-15

### Added

- Hosted definitions changed on this machine are reported to the
  daemon in place (`executor.hosted-changed`): a definition added
  or removed while the serve runs reaches the next session
  without an executor restart.

### Fixed

- Seatbelt granted roots are canonicalized before quoting so
  symlinked spellings match the resolved paths the sandbox sees,
  and system reads now cover the whole /usr tree plus the
  Homebrew prefixes.

## [0.1.2] - 2026-12-14

### Added

- HTTP origin servers: an `http` definition dials its address
  (plain HTTP or TLS, web roots plus an optional private CA
  bundle) and relays raw bytes; locally resolved header values
  are injected at the first request head and never leave this
  machine.
- Local MCP definition writer verbs (`mcp list|add|remove`) with
  coded refusals; definitions reload at every subscribe and
  carry a config hash so changed definitions reopen sessions.

### Fixed

- Job frames are stamped with the negotiated executor-door
  version (v3), and cancellation is a typed payload the pump
  honors at that version.
- Linux confinement actually engages: the bwrap probe now runs
  the real shell argv, the host working directory is correct,
  and temp roots point inside the sandbox.
- Flood and background-grandchild runs can no longer starve the
  deadline check or block a worker: bounded channels, one
  forwarder, process-group kill after a short drain grace.
  The MXC path is cancellable through the SDK spawn handle and
  enables the UI policy so USER32-importing workloads
  initialize inside the container.
- Jobs-state writes are serialized through one writer and never
  report an empty list while jobs run.

## [0.1.2] - 2026-12-14

### Added

- HTTP origin servers: an `http` definition dials its address
  (plain HTTP or TLS, web roots plus an optional private CA
  bundle) and relays raw bytes; locally resolved header values
  are injected at the first request head and never leave this
  machine.
- Local MCP definition writer verbs (`mcp list|add|remove`) with
  coded refusals; definitions reload at every subscribe and
  carry a config hash so changed definitions reopen sessions.

### Fixed

- Job frames are stamped with the negotiated executor-door
  version (v3), and cancellation is a typed payload the pump
  honors at that version.
- Linux confinement actually engages: the bwrap probe now runs
  the real shell argv, the host working directory is correct,
  and temp roots point inside the sandbox.
- Flood and background-grandchild runs can no longer starve the
  deadline check or block a worker: bounded channels, one
  forwarder, process-group kill after a short drain grace.
  The MXC path is cancellable through the SDK spawn handle and
  enables the UI policy so USER32-importing workloads
  initialize inside the container.
- Jobs-state writes are serialized through one writer and never
  report an empty list while jobs run.

## [Unreleased]

## [0.1.1] - 2026-12-13

### Changed

- Shell resolution delegates to the protocol kernel (one flag
  table, one auto walk); the probe is PATHEXT-aware and `$SHELL`
  is checked for existence like the daemon's.
- The dependency on openbutler-protocol is pinned by git rev, so
  a clean clone builds without a sibling checkout.

### Fixed

- The MXC command-line builder refuses parts containing a double
  quote (fail-closed) instead of stripping quotes and running a
  different command than the daemon sent.
- `machine.json` identity is claimed by exclusive create, so
  concurrent first use agrees on one id.

## [0.1.0] - 2026-12-12

### Added

- First release of the standalone origin executor, written from
  scratch as a tool-independent runner bridge: the daemon sends
  one command, the executor runs it under the platform's OS-native
  sandbox and streams the output back. No tool names, catalog or
  agent concepts exist in this binary; tool translation and result
  shaping are the daemon's side of the wire.
