---
format: 1
title: "entry_main"
kind: file
sources: [src/cli.rs]
commit: "0e54bc5"
summary: "src/cli.rs (rust, 171 LOC): defines entry_main."
keywords: [entry_main, cli, src, version, status]
related: []
---

## Purpose

`src/cli.rs` is a rust source file (171 LOC). Deterministic facts: 171 lines, 5 extracted symbols, 1 exported. This page is rendered from extraction facts; verify behaviour details in the source ranges named below.

## Public surface

### function

- `pub fn entry_main(args: Vec<String>) -> i32`

## How it works

Call/reference edges computed deterministically from symbol occurrences in each function body (order of execution is not asserted):

- `entry_main` references: `entry_main_with_dir`
- `entry_main_with_dir` references: `block_on`, `program_name`
- `dispatch_exit_classes_on_a_clean_dir` references: `entry_main_with_dir`

## Dependencies

- Imports: `super::*`.
- Mentioned in other files: `src/main.rs`.

## Change recipes

- To change `entry_main` behaviour: edit `src/cli.rs` at the `entry_main` definition (see Public surface) and check the files listed under Dependencies.
