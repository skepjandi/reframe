# Changelog

All notable changes to Reframe are documented here.

> **Format**: loosely based on [Keep a Changelog](https://keepachangelog.com/), grouped by date descending. Each entry references the originating PR (when available) and names the area from the conventional-commit prefix.
>
> **Wiki**: the [GitHub Wiki](https://github.com/skepjandi/reframe/wiki) is the public-facing main wiki — architecture, project format, media engine, security model, roadmap, CapCut parity. Source-controlled editing surface is `docs/wiki/` in this repo; CI (`.github/workflows/sync-wiki.yml`) mirrors it to the GitHub Wiki on every merge to `main`. New single-PR changes belong here, not as new wiki pages.

## Unreleased

## 2026-11-28

### chore(repo): project setup

**Area:** `chore(repo)`, `feat(core)`, `feat(cli)`, `feat(app)`, `docs(wiki)`

- **Repository.** Agent rules (`AGENTS.md`, 12 architecture invariants), contributing and security policies, code of conduct, PR and issue templates, Dependabot, `cargo-deny` allowlist (permissive licenses and MPL-2.0 only), CI (Rust on macOS, Windows and Linux; Qt shell per OS; `cargo deny`) and the wiki sync workflow. Templates and conventions follow the sibling project OpenDesigner. **Licence:** proprietary, all rights reserved, until the owner open sources it; the release licence is not chosen (`LICENSE`, `license-file` in `Cargo.toml`).
- **`reframe-core`.** `Ticks` at 705,600,000 per second (`i64`) and `FrameRate` that only exists when its frame is a whole number of ticks, so 23.976 to 120 fps frames and 44.1 and 48 kHz samples are exact. `Project`, `Timeline {main, overlay[], audio[]}`, `Track`, `Clip`, `Asset` with validation (ids, overlaps, asset kinds, canvas and name limits, asset paths confined to `media/`, 16 MiB file cap) and a byte-identical JSON round trip. 17 tests.
- **`reframe-cli`.** `reframe new <folder> [--name --size --fps]` and `reframe info <folder>`; atomic write of `project.json`. 3 integration tests.
- **`reframe-app`.** Qt Quick shell on `cxx-qt` 0.10.0 (pinned): theme tokens (`Theme.qml`), `Panel`, window frame (top bar, media, player, details, timeline), the `Editor` QObject and Qt-free `EditorState`. An offscreen test loads the window and fails on any QML warning. 2 unit tests, 1 integration test.
- **Wiki.** Twelve pages: roadmap with phases, Phase 0 spikes, performance budgets, ten risks and the decision log; the CapCut parity matrix; architecture; Qt shell (including the iOS licensing problem); media engine; project format; AI features; design system (with root `DESIGN.md`); security; dependencies with evidence; prior art (OpenCut and others); development guide.

**Not verified:** Windows, Linux, Android and iOS builds; the CI workflows (written, not yet run); every **M** row in the parity matrix (from memory, to be checked by the Phase 0 parity audit); all AI model licences (from memory).
