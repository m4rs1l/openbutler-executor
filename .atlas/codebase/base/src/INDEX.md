---
format: 1
title: "src directory"
kind: dir
sources: [src]
commit: "0e54bc5"
summary: "src directory: credential, lib and main grouped here; connection, hosted, runner, sandbox, shell, lifecycle, platform and update have their own pages."
keywords: [src, directory, index, executor, persist_origin_credential]
related: []
---

## Contents


Grouped files (no own page):

- `src/credential.rs` - defines `NO_SIGN_IN`, `read_credential_token`, `read_origin_credential`, `persist_origin_credential`.
- `src/lib.rs` - defines no exported symbols.
- `src/main.rs` - defines no exported symbols.

<!-- atlas:index:start -->
base/src/cli.md | entry_main | src/cli.rs | kw: entry_main, cli, src, version, status | src/cli.rs (rust, 171 LOC): defines entry_main.
base/src/connection/INDEX.md | src/connection directory | src/connection | kw: src/connection, directory, connection, index, door | src/connection directory: door dial and protocol constants grouped here; session and transport have their own pages.
base/src/lifecycle/INDEX.md | src/lifecycle directory | src/lifecycle | kw: src/lifecycle, directory, lifecycle, index, serve | src/lifecycle directory: 0 pages, 4 grouped files.
base/src/platform/INDEX.md | src/platform directory | src/platform | kw: src/platform, directory, platform, index, data_dir | src/platform directory: paths, machine id and process helpers grouped here; autostart has its own page.
base/src/runner/INDEX.md | src/runner directory | src/runner | kw: src/runner, directory, runner, index, jobs | src/runner directory: framing and output grouped here; mod, mxc_run and spawn have their own pages.
base/src/sandbox/INDEX.md | src/sandbox directory | src/sandbox | kw: src/sandbox, directory, sandbox, index, NativeSandbox | src/sandbox directory: 0 pages, 4 grouped files.
base/src/shell/INDEX.md | src/shell directory | src/shell | kw: src/shell, directory, shell, index, ResolvedShell | src/shell directory: 0 pages, 3 grouped files.
base/src/update/INDEX.md | src/update directory | src/update | kw: src/update, directory, update, index, self-update | src/update directory: download and install grouped here; update_from has its own page.
<!-- atlas:index:end -->

## How the parts fit

Membership is computed from the plan page assignment; see Contents and the generated catalog block below.
