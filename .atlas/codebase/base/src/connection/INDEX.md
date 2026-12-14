---
format: 1
title: "src/connection directory"
kind: dir
sources: [src/connection]
commit: "0e54bc5"
summary: "src/connection directory: door dial and protocol constants grouped here; session and transport have their own pages."
keywords: [src/connection, directory, connection, index, door]
related: []
---

## Contents


Grouped files (no own page):

- `src/connection/connect.rs` - defines `dial_door`.
- `src/connection/mod.rs` - defines `PROTOCOL_MIN`, `PROTOCOL_MAX`, `dial_and_subscribe`.

<!-- atlas:index:start -->
base/src/connection/session.md | DialFailure | src/connection/session.rs | kw: DialFailure, retry_sleep, JobRegistry, dial_once, session, src, connection | src/connection/session.rs (rust, 319 LOC): defines DialFailure, retry_sleep, JobRegistry.
base/src/connection/transport.md | Door | src/connection/transport.rs | kw: Door, DoorWriter, DoorReader, recv_frame, split_door, send_frame, transport, src, connection | src/connection/transport.rs (rust, 181 LOC): defines Door, DoorWriter, DoorReader.
<!-- atlas:index:end -->

## How the parts fit

Membership is computed from the plan page assignment; see Contents and the generated catalog block below.
