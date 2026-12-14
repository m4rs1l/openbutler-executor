---
format: 1
title: "run_mcp_verb"
kind: file
sources: [src/hosted/verbs.rs]
commit: "0e54bc5"
summary: "src/hosted/verbs.rs (rust, 338 LOC): defines run_mcp_verb."
keywords: [run_mcp_verb, verbs, src, hosted, mcp]
related: [base/src/hosted/definitions.md, base/src/hosted/mod.md, base/src/hosted/process.md]
---

## Purpose

`src/hosted/verbs.rs` is a rust source file (338 LOC). Deterministic facts: 338 lines, 13 extracted symbols, 1 exported. This page is rendered from extraction facts; verify behaviour details in the source ranges named below.

## Public surface

### function

- `pub(crate) fn run_mcp_verb(args: &[String], data_dir: &Path) -> i32`

## How it works

Call/reference edges computed deterministically from symbol occurrences in each function body (order of execution is not asserted):

- `print_write_error` references: `list`, `print_error`
- `list` references: `add`, `definition`
- `add` references: `definition`, `print_error`, `print_write_error`, `remove`
- `remove` references: `print_error`, `print_write_error`
- `run_mcp_verb` references: `add`, `list`, `print_error`, `remove`
- `add_then_load_round_trips_and_duplicates_refuse` references: `add`, `definition`, `dir`
- `remove_unknown_refuses_and_cap_refuses` references: `add`, `definition`, `dir`, `remove`
- `removing_one_entry_preserves_the_rest` references: `add`, `definition`, `dir`, `remove`
- `a_bad_scheme_refuses_and_https_add_round_trips` references: `add`, `dir`
- `verb_output_is_structured_json` references: `definition`, `dir`

## Dependencies

- Imports: `std::collections::BTreeMap`, `std::path::Path`, `serde_json::json`, `super::*`, `serde_json::Value`.
- Mentioned in other files: `src/cli.rs`.

## Change recipes

- To change `run_mcp_verb` behaviour: edit `src/hosted/verbs.rs` at the `run_mcp_verb` definition (see Public surface) and check the files listed under Dependencies.
