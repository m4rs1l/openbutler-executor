---
format: 1
title: "src/runner directory"
kind: dir
sources: [src/runner]
commit: "0e54bc5"
summary: "src/runner directory: framing and output grouped here; mod, mxc_run and spawn have their own pages."
keywords: [src/runner, directory, runner, index, jobs]
related: []
---

## Contents


Grouped files (no own page):

- `src/runner/framing.rs` - defines `OUTPUT_CHUNK_BYTES`, `forward_chunks`, `emit_result`, `failed_result`.
- `src/runner/output.rs` - defines `ChildOutput`, `new`, `push`, `finish`, `spawn_reader`.

<!-- atlas:index:start -->
base/src/runner/mod.md | mod | src/runner/mod.rs | kw: mod, src, runner, jobs, output | src/runner/mod.rs (rust, 267 LOC): defines no exported symbols.
base/src/runner/mxc_run.md | run_mxc | src/runner/mxc_run.rs | kw: run_mxc, mxc_run, src, runner, mxc | src/runner/mxc_run.rs (rust, 199 LOC): defines run_mxc.
base/src/runner/spawn.md | run_job | src/runner/spawn.rs | kw: run_job, spawn, src, runner, sandbox | src/runner/spawn.rs (rust, 307 LOC): defines run_job.
<!-- atlas:index:end -->

## How the parts fit

Membership is computed from the plan page assignment; see Contents and the generated catalog block below.
