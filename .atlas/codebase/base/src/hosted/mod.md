---
format: 1
title: "HostedSessions"
kind: file
sources: [src/hosted/mod.rs]
commit: "0e54bc5"
summary: "src/hosted/mod.rs (rust, 214 LOC): defines HostedSessions, load, reload."
keywords: [HostedSessions, load, reload, infos, open, input, close, close_all, host_frame, mod, src, hosted]
related: [base/src/hosted/definitions.md, base/src/hosted/process.md, base/src/hosted/verbs.md]
---

## Purpose

`src/hosted/mod.rs` is a rust source file (214 LOC). Deterministic facts: 214 lines, 10 extracted symbols, 9 exported. This page is rendered from extraction facts; verify behaviour details in the source ranges named below.

## Public surface

### function

- `pub fn reload(&self, data_dir: &Path) -> Vec<HostedServerInfo>`
- `pub fn infos(&self) -> Vec<HostedServerInfo>`
- `pub async fn open(&self, open: &HostOpen, out_tx: &mpsc::Sender<Vec<u8>>, version: u32) -> Result<String, String>`
- `pub fn input(&self, session_id: &str, bytes: Vec<u8>) -> Result<(), String>`
- `pub fn close(&self, session_id: &str)`
- `pub fn close_all(&self)`
- `pub(super) fn host_frame<T: Serialize>(action: &str, payload: &T, version: u32, envelope_id: &str) -> Option<Vec<u8>>`

### method

- `pub fn load(data_dir: &Path) -> Arc<Self>`

### struct

- `pub(crate) struct HostedSessions`

## How it works

Call/reference edges computed deterministically from symbol occurrences in each function body (order of execution is not asserted):

- `reload` references: `infos`
- `open` references: `SessionEntry`, `close`, `input`
- `close_all` references: `SessionEntry`

## Dependencies

- Imports: `std::collections::HashMap`, `std::path::Path`, `openbutler_protocol::envelope::DaemonRequest`, `serde::Serialize`, `tokio::sync::mpsc`.
- Mentioned in other files: `src/connection/connect.rs`, `src/connection/mod.rs`, `src/connection/session.rs`, `src/credential.rs`, `src/hosted/definitions.rs`, `src/hosted/process.rs`, `src/lifecycle/state.rs`, `src/platform/autostart/macos.rs`, `src/platform/machine_id.rs`, `src/runner/mod.rs`.

## Data and state

- `struct SessionEntry`
- `pub(crate) struct HostedSessions`

## Change recipes

- To change `HostedSessions` behaviour: edit `src/hosted/mod.rs` at the `HostedSessions` definition (see Public surface) and check the files listed under Dependencies.
- To change `load` behaviour: edit `src/hosted/mod.rs` at the `load` definition (see Public surface) and check the files listed under Dependencies.
- To change `reload` behaviour: edit `src/hosted/mod.rs` at the `reload` definition (see Public surface) and check the files listed under Dependencies.
