---
format: 1
title: "DialFailure"
kind: file
sources: [src/connection/session.rs]
commit: "0e54bc5"
summary: "src/connection/session.rs (rust, 319 LOC): defines DialFailure, retry_sleep, JobRegistry."
keywords: [DialFailure, retry_sleep, JobRegistry, dial_once, session, src, connection]
related: [base/src/connection/transport.md]
---

## Purpose

`src/connection/session.rs` is a rust source file (319 LOC). Deterministic facts: 319 lines, 7 extracted symbols, 4 exported. This page is rendered from extraction facts; verify behaviour details in the source ranges named below.

## Public surface

### enum

- `pub(super) enum DialFailure`

### function

- `pub(super) fn retry_sleep(attempt: u32) -> std::time::Duration`
- `pub(super) async fn dial_once(data_dir: &Path, registry: &JobRegistry, jobs_tx: &mpsc::Sender<Vec<String>>, hosted: &Arc<HostedSessions>) -> Result<(), DialFailure>`

### type

- `pub(super) type JobRegistry = Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>`

## How it works

Call/reference edges computed deterministically from symbol occurrences in each function body (order of execution is not asserted):

- `snapshot_jobs` references: `JobRegistry`
- `dial_once` references: `DialFailure`, `JobRegistry`, `hostname`, `snapshot_jobs`, `wire_frame`

## Dependencies

- Imports: `std::collections::HashMap`, `std::path::Path`, `serde_json::Value`, `tokio::sync::mpsc`, `crate::hosted::HostedSessions`, `crate::shell::capability`, `super::connect::dial_door`, `super::transport::split_door`.
- Mentioned in other files: `src/connection/mod.rs`.

## Data and state

- `pub(super) enum DialFailure`
- `pub(super) type JobRegistry = Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>`

## Change recipes

- To change `DialFailure` behaviour: edit `src/connection/session.rs` at the `DialFailure` definition (see Public surface) and check the files listed under Dependencies.
- To change `retry_sleep` behaviour: edit `src/connection/session.rs` at the `retry_sleep` definition (see Public surface) and check the files listed under Dependencies.
- To change `JobRegistry` behaviour: edit `src/connection/session.rs` at the `JobRegistry` definition (see Public surface) and check the files listed under Dependencies.
