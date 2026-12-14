---
format: 1
title: "update"
kind: file
sources: [src/update/mod.rs]
commit: "0e54bc5"
summary: "src/update/mod.rs (rust, 237 LOC): defines update, update_from."
keywords: [update, update_from, mod, src, rollback]
related: []
---

## Purpose

`src/update/mod.rs` is a rust source file (237 LOC). Deterministic facts: 237 lines, 9 extracted symbols, 2 exported. This page is rendered from extraction facts; verify behaviour details in the source ranges named below.

## Public surface

### function

- `pub async fn update(data_dir: &Path, exe: &Path) -> Result<String, String>`
- `pub async fn update_from(data_dir: &Path, exe: &Path, base_url: &str, asset_name: &str, expected_version: &str) -> Result<String, String>`

## How it works

Call/reference edges computed deterministically from symbol occurrences in each function body (order of execution is not asserted):

- `update` references: `update_from`
- `update_from` references: `update`
- `temp_dir` references: `update`
- `update_refuses_while_jobs_are_running` references: `temp_dir`, `update_from`
- `update_rejects_checksum_mismatch_without_touching_the_binary` references: `asset_tar`, `serve_files`, `temp_dir`, `update_from`
- `failed_swap_restores_the_previous_binary` references: `asset_tar`, `serve_files`, `sha256_hex`, `temp_dir`, `update_from`

## Dependencies

- Imports: `std::path::Path`, `super::update_from`, `std::collections::HashMap`, `std::path::PathBuf`.
- Mentioned in other files: `src/cli.rs`, `src/connection/mod.rs`, `src/connection/session.rs`, `src/lib.rs`, `src/lifecycle/mod.rs`, `src/lifecycle/state.rs`, `src/update/install.rs`.

## Change recipes

- To change `update` behaviour: edit `src/update/mod.rs` at the `update` definition (see Public surface) and check the files listed under Dependencies.
- To change `update_from` behaviour: edit `src/update/mod.rs` at the `update_from` definition (see Public surface) and check the files listed under Dependencies.
