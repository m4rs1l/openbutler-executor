---
format: 1
title: "src/update directory"
kind: dir
sources: [src/update]
commit: "0e54bc5"
summary: "src/update directory: download and install grouped here; update_from has its own page."
keywords: [src/update, directory, update, index, self-update]
related: []
---

## Contents


Grouped files (no own page):

- `src/update/download.rs` - defines `RELEASES_DOWNLOAD`, `platform_asset`, `latest_tag`, `fetch_verified`.
- `src/update/install.rs` - defines `version_probe`, `extract_executor`, `spawn_serve`, `wait_running`, `swap_binary`.

<!-- atlas:index:start -->
base/src/update/mod.md | update | src/update/mod.rs | kw: update, update_from, mod, src, rollback | src/update/mod.rs (rust, 237 LOC): defines update, update_from.
<!-- atlas:index:end -->

## How the parts fit

Membership is computed from the plan page assignment; see Contents and the generated catalog block below.
