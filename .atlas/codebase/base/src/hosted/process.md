---
format: 1
title: "InputSender"
kind: file
sources: [src/hosted/process.rs]
commit: "0e54bc5"
summary: "src/hosted/process.rs (rust, 855 LOC): defines InputSender, send, Spawned."
keywords: [InputSender, send, Spawned, spawn_hosted, process, src, hosted]
related: [base/src/hosted/definitions.md, base/src/hosted/mod.md, base/src/hosted/verbs.md]
---

## Purpose

`src/hosted/process.rs` is a rust source file (855 LOC). Deterministic facts: 855 lines, 25 extracted symbols, 4 exported. This page is rendered from extraction facts; verify behaviour details in the source ranges named below.

## Public surface

### enum

- `pub(super) enum InputSender`

### function

- `pub(super) async fn spawn_hosted(definition: &HostedDefinition, workspace_root: &Path, cwd: &Path, session_id: &str, out_tx: &mpsc::Sender<Vec<u8>>, version: u32) -> Result<Spawned, String>`

### method

- `pub(super) fn send(&self, bytes: Vec<u8>) -> Result<(), String>`

### struct

- `pub(super) struct Spawned`

## How it works

Call/reference edges computed deterministically from symbol occurrences in each function body (order of execution is not asserted):

- `spawn_hosted` references: `Spawned`, `scratch_root`, `spawn_hosted_mxc`, `spawn_plain`, `spawn_tcp`, `stdio_fields`
- `wrap_hosted` references: `joined`, `stdio_fields`
- `apply_hosted_env` references: `resolved_pairs`, `stdio_fields`
- `spawn_plain` references: `InputSender`, `Spawned`, `apply_hosted_env`, `kill_tree`, `send`, `stopped`, `wrap_hosted`
- `program_dir` references: `plain_path_text`
- `spawn_hosted_mxc` references: `InputSender`, `Spawned`, `joined`, `plain_path_text`, `program_dir`, `resolved_pairs`, `send`, `stdio_fields`, `stopped`
- `poll_read` references: `ConnStream`
- `poll_write` references: `ConnStream`
- `poll_flush` references: `ConnStream`
- `poll_shutdown` references: `ConnStream`
- `spawn_tcp` references: `ConnStream`, `InputSender`, `Spawned`, `dial_target`, `inject_headers`, `send`, `stopped`, `tls_config`

## Dependencies

- Imports: `std::sync::Arc`, `std::time::Duration`, `tokio::sync::mpsc`, `super::host_frame`, `crate::sandbox::NativeSandbox`, `crate::shell::capability`.
- Mentioned in other files: `src/connection/session.rs`, `src/connection/transport.rs`, `src/hosted/definitions.rs`, `src/hosted/mod.rs`, `src/runner/framing.rs`, `src/runner/mxc_run.rs`, `src/runner/output.rs`, `src/update/download.rs`, `tests/bridge_e2e.rs`.

## Data and state

- `pub(super) enum InputSender`
- `pub(super) struct Spawned`
- `enum ConnStream`

## Change recipes

- To change `InputSender` behaviour: edit `src/hosted/process.rs` at the `InputSender` definition (see Public surface) and check the files listed under Dependencies.
- To change `send` behaviour: edit `src/hosted/process.rs` at the `send` definition (see Public surface) and check the files listed under Dependencies.
- To change `Spawned` behaviour: edit `src/hosted/process.rs` at the `Spawned` definition (see Public surface) and check the files listed under Dependencies.
