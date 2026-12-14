---
format: 1
title: "Build, test, and deploy"
kind: crosscut
sources: [Cargo.toml, Cargo.lock, .github/workflows/release.yml, scripts/release-notes.sh, CHANGELOG.md]
commit: "0e54bc5"
summary: "How openbutler-executor is built, tested, gated, and released, from Cargo.toml and the release workflow."
keywords: [cargo, Cargo.toml, cargo test, cargo clippy, cargo fmt, release.yml, verify, SHA256SUMS, release-notes, openbutler-executor]
related: [crosscut/external-services.md, crosscut/config-env.md, base/scripts/INDEX.md]
---
## Purpose

Build, test, and release facts declared in the tree: `Cargo.toml`, `Cargo.lock`, `.github/workflows/release.yml`, and `scripts/release-notes.sh`.

## Build

- Package: `openbutler-executor` 0.1.1, edition 2024, Apache-2.0 (`Cargo.toml`); single binary `[[bin]] openbutler-executor` at `src/main.rs`, also the `default-run` target.
- Release profile: thin LTO, one codegen unit, stripped (`[profile.release]` in `Cargo.toml`).
- Lints deny `unsafe_code` and (clippy) `unwrap_used` / `expect_used` (`[lints]` in `Cargo.toml`).
- Build command: `cargo build --release` (the release workflow builds per-target with `cargo build --release --target <target>`).

## Test

- Test command: `cargo test` (runs the `tests/` suites and in-module `#[cfg(test)]` tests).
- The CI `verify` job runs the full gate before any release build: `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, on `ubuntu-latest` and `windows-latest`.

## Dependencies

- Declared in `Cargo.toml` and locked in `Cargo.lock`.
- `openbutler-protocol` is pinned by git rev `0f3e85f65adb03a561b69785dab0547c8bfcccf0` at version `0.1.0` in `Cargo.toml`.
- Windows-only dependencies (`mxc-sdk`, `winreg`) are target-gated in `Cargo.toml`; `rcgen` is a dev-dependency.

## Release

- `.github/workflows/release.yml` runs on `v*` tags and `workflow_dispatch`: `verify` (above) gates `build`, which produces `openbutler-executor-{version}-<asset>.tar.gz` for linux-amd64, linux-arm64, windows-amd64, and darwin-arm64, then a `release` job publishes them with a `SHA256SUMS` file.
- The workflow fails when the git tag does not carry the package version from `Cargo.toml`.
- Release notes come from `CHANGELOG.md` via `scripts/release-notes.sh` (invoked as `sh scripts/release-notes.sh "{version}" CHANGELOG.md notes.md`).

## Not present

- No `Dockerfile`, `Makefile`, or `package.json` in the tree; Cargo plus the GitHub Actions release workflow are the whole build/release surface.
