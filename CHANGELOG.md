# Changelog

All notable changes to Reframe are documented here.

> **Format**: loosely based on [Keep a Changelog](https://keepachangelog.com/), grouped by date descending. Each entry references the originating PR (when available) and names the area from the conventional-commit prefix.
>
> **Wiki**: the [GitHub Wiki](https://github.com/skepjandi/reframe/wiki) is the public-facing main wiki — architecture, project format, media engine, security model, roadmap, CapCut parity. Source-controlled editing surface is `docs/wiki/` in this repo; CI (`.github/workflows/sync-wiki.yml`) mirrors it to the GitHub Wiki on every merge to `main`. New single-PR changes belong here, not as new wiki pages.

## Unreleased

### feat: media, engine, fx, audio, ai, core v2

**Area:** `feat(core)`, `feat(media)`, `feat(engine)`, `feat(fx)`, `feat(audio)`, `feat(ai)`, `docs(wiki)`

- **`reframe-frame`.** Shared RGBA8 `Frame` and interleaved f32 `Audio` buffers.
- **`reframe-core` v2.** Format version 2 with a v1 migration; per-clip transform, blend, speed curves with an exact `TimeMap`, keyframes, effects, masks, chroma key, adjustments, filters, transitions, text, stickers, compound clips; about 60 validated operations with inverses and change sets; history; atomic store with journal and recovery; SRT, WebVTT, LRC and ASS captions; templates. 97% line coverage.
- **`reframe-media` and `reframe-xtask`.** `cargo xtask ffmpeg` builds a pinned LGPL-only FFmpeg; safe probe, seek-accurate decode, audio decode, proxies, encode (H.264, HEVC, AV1, VP9), audio-only export and GIF. 96% line coverage on `media`.
- **`reframe-engine`.** CPU reference compositor: transforms, 17 blend modes, masks, chroma key, 34 transitions, layer rendering. 99.5% line coverage.
- **`reframe-fx`.** Adjustments, HSL, curves, `.cube` LUTs, 35 filters, 39 effects, text rendering with animation, bundled OFL fonts. 98.9% line coverage.
- **`reframe-audio`.** Mixer, resampling, EBU R128 loudness, WSOLA stretch, voice presets, DSP, `Player` and `Recorder` with a deterministic null backend. 98% line coverage.
- **`reframe-ai`.** Model-free smart features: scene, beat and voice detection, stabilization, tracking, auto reframe, optical flow and frame interpolation, deflicker, colour match, upscaling, audio cleanup, AutoCut planners. 99.2% line coverage.
- **Wiki.** Pages for each crate and a verified model-licence research page.

**Not verified:** anything on Windows, Linux, Android or iOS; GitHub CI (blocked by account billing); every phone-speed claim.

## 2026-11-29

### feat: editor session, smart media processing, offline audio and project gaps

**Area:** `feat(app)`, `feat(render)`, `feat(cli)`, `fix(cli)`, `fix(media)`, `docs(wiki)`

- **Editor session and QML wiring (`reframe-app`).** A Qt-free `EditorState` session behind the `Editor` QObject: every edit is a validated, journaled, undoable operation; JSON snapshots (project, timeline, inspector, assets, history, registries, export status) drive the QML; preview, media and export worker threads; recent projects. `main.qml` wires the media, player, timeline, inspector, tools and project workflows; `--selftest-e2e` drives a full offscreen editing session — import, split by keyboard, trim by drag, filter, text, keyframe, undo/redo, export — asserting the saved project and the decoded output. The `app` suite: 124 tests, 90.4% line coverage.
- **Offline audio and project gaps (`reframe-render`, `reframe-core`, `reframe-cli`).** The `noise_reduction`, `enhance_voice` and `hum_removal` clip flags are applied by the render audio plan; pan is keyframeable (animated pan); pixel-unit effect parameters scale with the preview resolution; masks rotate; the `mov-h264` export preset; `ProjectStore::list/duplicate/delete_project` with CLI `projects list|duplicate|delete`; speed-curve audio follows the clip's `TimeMap` (WSOLA-stretched 250 ms regions at their local rate to the exact timeline length).
- **Smart media processing (`reframe-cli`, `reframe-render`, `reframe-core`).** Validated, undoable smart clip data (`SetSmartProcessing`) for stabilization, deflicker, optical-flow slow motion and optional cutout (resolver-based; the `neural` matte is not yet constructed as a resolver); crop keyframes for auto reframe; `reframe smart beats|silence|autocut|stabilize|reframe|deflicker|colormatch|slowmo`, journaled and undoable — 8 known-answer end-to-end tests, hostile-input and atomicity coverage, and trim/speed/frame-rate/reverse regression tests (19 tests in `crates/cli/tests/smart.rs`). Fix: smart analysis decodes exactly the frames a clip shows, not the whole asset from time zero.
- **Caption keyword highlighting.** `highlight_words`/`highlight_color` cue styles, ASS `\b1`/`\b0` round trip, Whisper transcription marks keywords, and the renderer draws highlighted words only while the cue is active.
- **Project format v3** with v1/v2 migrations (a version stamp; every v3 field is optional with a default, so saved projects keep loading).
- **FFmpeg `-reframe` library suffix.** The pinned LGPL FFmpeg is built with `--build-suffix=-reframe`, preventing a Qt/Homebrew linker search path from substituting GPL system libraries; the media tests check the linked `libav*` names on macOS and Linux.
- Test totals at this date: about 1,593 `#[test]` functions across the ten crates (core 225, media 136, engine 160, fx 204, audio 169, render 203, ai 220, neural 99, cli 53, app 124; `neural`'s model-in-loop tests need `vendor/models`).

**Not verified:** Windows and Linux (builds written, never run); GitHub CI (blocked by account billing); anything on a real phone (the Android emulator and iOS simulator pass the `--selftest` window-load check only); QML wiring beyond the `--selftest-e2e` loop (the not-wired list is in `docs/wiki/app-session.md`); `apply_template` as a session action; bounded-memory audio streaming (whole prepared buffers are retained). Still open features: screen/camera capture, TTS, vocal isolation, teleprompter, shortcut customization, bilingual captions, auto lyrics, body effects, the music/SFX library, script-to-video, quick share and background export, the GPU compositor path, and the iOS App Store decision (see the parity matrix). The 90.4% coverage figure is from the wiring run and was not re-measured for this entry.

## 2026-11-28

### chore(repo): project setup

**Area:** `chore(repo)`, `feat(core)`, `feat(cli)`, `feat(app)`, `docs(wiki)`

- **Repository.** Agent rules (`AGENTS.md`, 12 architecture invariants), contributing and security policies, code of conduct, PR and issue templates, Dependabot, `cargo-deny` allowlist (permissive licenses and MPL-2.0 only), CI (Rust on macOS, Windows and Linux; Qt shell per OS; `cargo deny`) and the wiki sync workflow. Templates and conventions follow the sibling project OpenDesigner. **Licence:** proprietary, all rights reserved, until the owner open sources it; the release licence is not chosen (`LICENSE`, `license-file` in `Cargo.toml`).
- **`reframe-core`.** `Ticks` at 705,600,000 per second (`i64`) and `FrameRate` that only exists when its frame is a whole number of ticks, so 23.976 to 120 fps frames and 44.1 and 48 kHz samples are exact. `Project`, `Timeline {main, overlay[], audio[]}`, `Track`, `Clip`, `Asset` with validation (ids, overlaps, asset kinds, canvas and name limits, asset paths confined to `media/`, 16 MiB file cap) and a byte-identical JSON round trip. 17 tests.
- **`reframe-cli`.** `reframe new <folder> [--name --size --fps]` and `reframe info <folder>`; atomic write of `project.json`. 3 integration tests.
- **`reframe-app`.** Qt Quick shell on `cxx-qt` 0.10.0 (pinned): theme tokens (`Theme.qml`), `Panel`, window frame (top bar, media, player, details, timeline), the `Editor` QObject and Qt-free `EditorState`. An offscreen test loads the window and fails on any QML warning. 2 unit tests, 1 integration test.
- **Wiki.** Twelve pages: roadmap with phases, Phase 0 spikes, performance budgets, ten risks and the decision log; the CapCut parity matrix; architecture; Qt shell (including the iOS licensing problem); media engine; project format; AI features; design system (with root `DESIGN.md`); security; dependencies with evidence; prior art (OpenCut and others); development guide.

**Not verified:** Windows, Linux, Android and iOS builds; the CI workflows (written, not yet run); every **M** row in the parity matrix (from memory, to be checked by the Phase 0 parity audit); all AI model licences (from memory).
