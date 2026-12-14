---
format: 1
title: "Door"
kind: file
sources: [src/connection/transport.rs]
commit: "0e54bc5"
summary: "src/connection/transport.rs (rust, 181 LOC): defines Door, DoorWriter, DoorReader."
keywords: [Door, DoorWriter, DoorReader, recv_frame, split_door, send_frame, transport, src, connection]
related: [base/src/connection/session.md]
---

## Purpose

`src/connection/transport.rs` is a rust source file (181 LOC). Deterministic facts: 181 lines, 8 extracted symbols, 6 exported. This page is rendered from extraction facts; verify behaviour details in the source ranges named below.

## Public surface

### enum

- `pub(super) enum Door`
- `pub(super) enum DoorWriter`

### function

- `pub(super) async fn recv_frame(&mut self) -> Option<Vec<u8>>`
- `pub(super) fn split_door(door: Door) -> (DoorReader, DoorWriter)`

### method

- `pub(super) async fn send_frame(&mut self, frame: &[u8]) -> Result<(), String>`

### struct

- `pub(super) struct DoorReader`

## How it works

Call/reference edges computed deterministically from symbol occurrences in each function body (order of execution is not asserted):

- `fill` references: `DoorReaderInner`
- `recv_frame` references: `fill`
- `split_door` references: `Door`, `DoorReader`, `DoorReaderInner`, `DoorWriter`
- `send_frame` references: `DoorWriter`

## Dependencies

- Imports: `tokio::io::AsyncReadExt`, `futures_util::StreamExt`, `tokio::io::AsyncWriteExt`, `futures_util::SinkExt`.
- Mentioned in other files: `src/connection/connect.rs`, `src/connection/session.rs`, `tests/bridge_e2e.rs`.

## Data and state

- `pub(super) enum Door`
- `enum DoorReaderInner`
- `pub(super) enum DoorWriter`
- `pub(super) struct DoorReader`

## Change recipes

- To change `Door` behaviour: edit `src/connection/transport.rs` at the `Door` definition (see Public surface) and check the files listed under Dependencies.
- To change `DoorWriter` behaviour: edit `src/connection/transport.rs` at the `DoorWriter` definition (see Public surface) and check the files listed under Dependencies.
- To change `DoorReader` behaviour: edit `src/connection/transport.rs` at the `DoorReader` definition (see Public surface) and check the files listed under Dependencies.
