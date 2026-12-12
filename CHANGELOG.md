# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-12

### Added

- First release of the standalone origin executor, written from
  scratch as a tool-independent runner bridge: the daemon sends
  one command, the executor runs it under the platform's OS-native
  sandbox and streams the output back. No tool names, catalog or
  agent concepts exist in this binary; tool translation and result
  shaping are the daemon's side of the wire.
