---
format: 1
title: "run_job"
kind: file
sources: [src/runner/spawn.rs]
commit: "0e54bc5"
summary: "src/runner/spawn.rs (rust, 307 LOC): defines run_job."
keywords: [run_job, spawn, src, runner, sandbox]
related: [base/src/runner/mod.md, base/src/runner/mxc_run.md]
---

## Purpose

`src/runner/spawn.rs` is a rust source file (307 LOC). Deterministic facts: 307 lines, 8 extracted symbols, 1 exported. This page is rendered from extraction facts; verify behaviour details in the source ranges named below.

## Public surface

### function

- `pub async fn run_job(job: JobRun, out_tx: &mpsc::Sender<Vec<u8>>, stop: Arc<AtomicBool>, version: u32, on_done: impl FnOnce(&str))`

## How it works

Call/reference edges computed deterministically from symbol occurrences in each function body (order of execution is not asserted):

- `run_job` references: `run_job_inner`
- `run_job_inner` references: `run_spawn`, `scratch_root`
- `run_spawn` references: `apply_child_env`, `kill_tree`, `stopped`, `wrap`

## Dependencies

- Imports: `std::sync::Arc`, `std::time::Duration`, `tokio::sync::mpsc`, `crate::sandbox::NativeSandbox`, `crate::shell::capability`, `super::mxc_run::run_mxc`, `super::output::spawn_reader`.
- Mentioned in other files: `src/connection/session.rs`, `src/runner/mod.rs`.

## Change recipes

- To change `run_job` behaviour: edit `src/runner/spawn.rs` at the `run_job` definition (see Public surface) and check the files listed under Dependencies.
