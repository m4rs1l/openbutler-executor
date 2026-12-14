---
format: 1
title: "run_mxc"
kind: file
sources: [src/runner/mxc_run.rs]
commit: "0e54bc5"
summary: "src/runner/mxc_run.rs (rust, 199 LOC): defines run_mxc."
keywords: [run_mxc, mxc_run, src, runner, mxc]
related: [base/src/runner/mod.md, base/src/runner/spawn.md]
---

## Purpose

`src/runner/mxc_run.rs` is a rust source file (199 LOC). Deterministic facts: 199 lines, 1 extracted symbols, 1 exported. This page is rendered from extraction facts; verify behaviour details in the source ranges named below.

## Public surface

### function

- `pub(super) async fn run_mxc(job: &JobRun, out_tx: &mpsc::Sender<Vec<u8>>, root: &Path, cwd: &Path, scratch: &Path, timeout: Duration, stop: &Arc<AtomicBool>, version: u32) -> JobResult`

## How it works

Call/reference edges computed deterministically from symbol occurrences in each function body (order of execution is not asserted):

- No intra-file symbol references detected.

## Dependencies

- Imports: `std::io::Read`, `std::path::Path`, `std::sync::Arc`, `std::time::Duration`, `tokio::sync::mpsc`, `crate::shell::capability`, `super::output::ChildOutput`.
- Mentioned in other files: `src/runner/spawn.rs`.

## Change recipes

- To change `run_mxc` behaviour: edit `src/runner/mxc_run.rs` at the `run_mxc` definition (see Public surface) and check the files listed under Dependencies.
