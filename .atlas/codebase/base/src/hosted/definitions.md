---
format: 1
title: "HostedDefinition"
kind: file
sources: [src/hosted/definitions.rs]
commit: "0e54bc5"
summary: "src/hosted/definitions.rs (rust, 593 LOC): defines HostedDefinition, HostedKind, transport."
keywords: [HostedDefinition, HostedKind, transport, url, config_hash, definitions_path, load_definitions, MAX_HOSTED_SERVERS, HostedWriteError, code, message, add_definition, remove_definition, definitions, src]
related: [base/src/hosted/mod.md, base/src/hosted/process.md, base/src/hosted/verbs.md]
---

## Purpose

`src/hosted/definitions.rs` is a rust source file (593 LOC). Deterministic facts: 593 lines, 28 extracted symbols, 13 exported. This page is rendered from extraction facts; verify behaviour details in the source ranges named below.

## Public surface

### const

- `pub const MAX_HOSTED_SERVERS: usize = 16`

### enum

- `pub enum HostedKind`
- `pub enum HostedWriteError`

### function

- `pub fn url(&self) -> Option<&str>`
- `pub fn config_hash(definition: &HostedDefinition) -> String`
- `pub fn definitions_path(data_dir: &Path) -> std::path::PathBuf`
- `pub fn load_definitions(data_dir: &Path) -> Vec<HostedDefinition>`
- `pub fn message(&self) -> String`
- `pub fn add_definition(data_dir: &Path, definition: &HostedDefinition) -> Result<(), HostedWriteError>`
- `pub fn remove_definition(data_dir: &Path, id: &str) -> Result<(), HostedWriteError>`

### method

- `pub fn transport(&self) -> &'static str`
- `pub fn code(&self) -> &'static str`

### struct

- `pub struct HostedDefinition`

## How it works

Call/reference edges computed deterministically from symbol occurrences in each function body (order of execution is not asserted):

- `transport` references: `HostedKind`
- `url` references: `HostedKind`
- `config_hash` references: `HostedDefinition`, `definition_value`
- `http_authority` references: `url`, `valid_port`
- `parse_definition` references: `HostedDefinition`, `HostedKind`, `http_authority`, `transport`, `url`, `valid_env_name`, `valid_header_name`, `valid_id`
- `load_definitions` references: `HostedDefinition`, `definitions_path`, `parse_definition`
- `code` references: `message`
- `message` references: `MAX_HOSTED_SERVERS`
- `load_document` references: `HostedWriteError`, `definitions_path`
- `save_document` references: `HostedWriteError`, `definitions_path`, `parse_definition`
- `definition_value` references: `HostedDefinition`, `HostedKind`, `transport`, `url`
- `add_definition` references: `HostedDefinition`, `HostedWriteError`, `MAX_HOSTED_SERVERS`, `definition_value`, `load_document`, `parse_definition`, `save_document`
- `remove_definition` references: `HostedWriteError`, `load_document`, `save_document`
- `a_stdio_definition_loads_with_refs_unresolved` references: `HostedKind`, `dir_with`, `load_definitions`, `transport`
- `http_entries_and_invalid_entries_are_skipped_loudly` references: `dir_with`, `load_definitions`, `transport`, `url`
- `an_http_definition_loads_with_header_refs_and_https_loads_too` references: `HostedKind`, `dir_with`, `load_definitions`, `transport`, `url`
- `a_missing_file_is_an_empty_set_and_garbage_is_too` references: `load_definitions`
- `parse_refuses_closed_schema_violations` references: `parse_definition`, `transport`, `url`

## Dependencies

- Imports: `std::collections::BTreeMap`, `std::path::Path`, `serde_json::Value`, `super::*`, `serde_json::json`.
- Mentioned in other files: `src/cli.rs`, `src/connection/connect.rs`, `src/connection/mod.rs`, `src/connection/session.rs`, `src/hosted/mod.rs`, `src/hosted/process.rs`, `src/hosted/verbs.rs`, `src/lifecycle/state.rs`, `src/runner/mxc_run.rs`, `src/runner/output.rs`.

## Data and state

- `pub struct HostedDefinition`
- `pub enum HostedKind`
- `pub enum HostedWriteError`

## Change recipes

- To change `HostedDefinition` behaviour: edit `src/hosted/definitions.rs` at the `HostedDefinition` definition (see Public surface) and check the files listed under Dependencies.
- To change `HostedKind` behaviour: edit `src/hosted/definitions.rs` at the `HostedKind` definition (see Public surface) and check the files listed under Dependencies.
- To change `transport` behaviour: edit `src/hosted/definitions.rs` at the `transport` definition (see Public surface) and check the files listed under Dependencies.
