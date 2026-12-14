---
format: 1
title: "mod"
kind: file
sources: [src/runner/mod.rs]
commit: "0e54bc5"
summary: "src/runner/mod.rs (rust, 267 LOC): defines no exported symbols."
keywords: [mod, src, runner, jobs, output]
related: [base/src/runner/mxc_run.md, base/src/runner/spawn.md]
---

## Purpose

`src/runner/mod.rs` is a rust source file (267 LOC). Deterministic facts: 267 lines, 7 extracted symbols, 0 exported. This page is rendered from extraction facts; verify behaviour details in the source ranges named below.

## Public surface

No exported symbols detected in `src/runner/mod.rs`.

## How it works

Call/reference edges computed deterministically from symbol occurrences in each function body (order of execution is not asserted):

- `the_sandbox_confines_writes_to_the_workspace` references: `bwrap_on_path`
- `a_flooding_command_times_out` references: `collect_dir`, `run_and_collect`
- `a_background_grandchild_does_not_hold_the_run` references: `collect_dir`, `run_and_collect`

## Dependencies

- Imports: `std::sync::Arc`, `std::sync::atomic::AtomicBool`, `std::time::Duration`, `openbutler_protocol::envelope::DaemonRequest`, `serde_json::Value`, `tokio::sync::mpsc`, `crate::shell::capability`, `super::run_job`.

## Change recipes

- To change `src/runner/mod.rs`: edit the file directly; no exported symbols were detected.
