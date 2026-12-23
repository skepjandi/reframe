# Roadmap

> **Status: Phases 1 and 2 largely met on macOS (2026-11-29); the mobile spikes pass the window-load self-test on the Android emulator and the iOS simulator.** See **Progress** under Phase 1 and Phase 2 and the audited matrix in [Feature Checklist](./feature-checklist.md). This page is also the decision log: every deviation from the plan is recorded here by the PR that causes it.

## Goal

A native editor for **macOS, Windows, Linux, Android and iOS**, a Rust core under a Qt 6 Quick shell, with the feature set in the [feature checklist](./feature-checklist.md), everything running on the device, no account and no watermark. Projects are open folders. Installing the app is the whole setup.

## Principles

1. **Prove the risky parts first.** Qt on iOS and Android through `cxx-qt`, the GPU preview surface, FFmpeg decode on phones, and iOS licensing can each invalidate the plan. They are Phase 0, before any breadth.
2. **Vertical slice early.** "Import a clip on a phone and on a laptop, trim it, add text, export 1080p" before the long tail of effects.
3. **The core stands alone.** Everything works headless before it works in a window.
4. **Operations are the product.** The UI, the CLI and any later automation are ways to author the same validated operations.
5. **Desktop and mobile move together.** After Phase 0, every phase builds on desktop and Android in CI; adaptive layout is part of Phase 2, not a port at the end.
6. **Feature coverage is measured.** A feature is done when its [checklist row](./feature-checklist.md) links to code and a test.

## Overview

```mermaid
flowchart LR
  P0["0 Spikes + feature audit"] --> P1["1 Foundation"]
  P1 --> P2["2 Core editor"]
  P2 --> P3["3 Creative toolkit"]
  P2 --> P4["4 On-device AI"]
  P3 --> P5["5 Mobile completeness"]
  P4 --> P5
  P3 --> P6["6 Ecosystem"]
  P5 --> P7["7 Harden + release"]
  P6 --> P7
```

Phases 3 and 4 are independent after Phase 2 and can run in parallel.

## Phase 0: spikes and the feature audit

Throwaway code; results are written into the wiki with numbers. Exit when each question has an answer.

| Spike | Question | Exit criterion |
|-------|----------|----------------|
| Qt + `cxx-qt` on Android | Does the `app` crate build and run on a real Android device and an emulator with Qt 6 for Android? | A signed debug APK that opens the shell and calls into `reframe-core`; the exact Qt, NDK and `cxx-qt` versions and every build workaround written down |
| Qt + `cxx-qt` on iOS | Same on a real iPhone. [`cxx-qt` issue #1250](https://github.com/KDAB/cxx-qt/issues/1250) reports a successful iPad build only after patching `cxx-qt` and the SDK paths, Qt 6.9.3 working and 6.10.1 showing UI errors (read 2026-11-28) | Same, without a local patch to `cxx-qt`, or a list of upstream fixes needed |
| iOS licensing | Qt's LGPL page says app stores whose rules conflict with the LGPL cannot use the LGPL option ([Qt Shell](./qt-shell.md#licensing)) | A written decision: commercial Qt licence for iOS, a different iOS distribution path, or a native iOS shell over the same core |
| Preview surface | How do engine frames reach Qt Quick at 1080p60 and 4K30 on each platform: `wgpu` texture handed to Qt through native handles, drawing with Qt's RHI directly, or `QVideoSink` ([Media Engine](./media-engine.md#preview-surface)) | Frame time, copy count and CPU use for each option on macOS, Windows, one Android phone; pick one |
| FFmpeg | Seek-accurate decode and hardware decode of H.264, HEVC and AV1 at 1080p60 and 4K30 on macOS, Windows, Android and iOS; binding choice among `ffmpeg-next`, `rusty_ffmpeg` plus our own wrapper, and an in-house binding ([Dependencies](./dependencies.md#planned-media)); static-link size on mobile | Numbers per device; binding picked and logged; `cargo deny` exception written if `ffmpeg-next` (WTFPL) is chosen |
| Encode | Hardware H.264/HEVC encode on each OS; export of a 60 s 1080p30 timeline | Wall time and file size per OS; software fallback named |
| Audio clock | `cpal` output latency and A/V drift over 10 minutes on Android and iOS | Drift under one frame; buffer size per platform |
| Timeline widget | A QML/scene-graph timeline with 500 clips, waveforms and thumbnails, scrolled and zoomed on desktop and a mid-range phone | 60 fps or a documented limit; custom `QQuickItem` versus delegates decided ([Qt Shell](./qt-shell.md#timeline-rendering)) |
| Touch | A prototype of trim, split, drag and pinch-zoom on a phone | Usable with one thumb; gesture conflicts listed |
| Licensing guard | A CI check that fails on any GPL-only Qt module, GPL FFmpeg build or GPL-only dependency | Check fails on a seeded violation |
| Codec patents | What H.264, HEVC and AAC encode and decode obligations apply to a commercial or open-source app that uses OS codecs and a shared LGPL FFmpeg | A note for the [Media Engine](./media-engine.md#codecs-and-patents) from a lawyer, not from this page |
| **Feature audit** | Walk the desktop and mobile editors control by control | Every `M` row in [Feature Checklist](./feature-checklist.md) becomes `R` or is dropped; platform recorded per row |

**Progress (2026-11-29):** the Android and iOS build spikes have run as far as the window-load check: the emulator (`Medium_Phone` AVD, arm64) and an iOS 18 simulator each build, install and pass `--selftest` (`scripts/android-run-selftest.sh`, `scripts/ios-run-selftest.sh`; evidence in [Mobile Build](./mobile-build.md)). No real device has been used; the preview-surface, FFmpeg-on-phones, audio-clock, touch and iOS-licensing spikes remain open.

**Performance budgets.** These are **targets, not measurements**; Phase 0 names the reference devices and Phase 1 adds benchmarks. Changing one needs a decision-log entry.

| Budget | Target |
|--------|--------|
| Scrub latency to first correct frame (proxy available) | ≤ 100 ms |
| Playback of 1080p30, three video layers and one text layer | no dropped frames on the reference laptop; ≥ 30 fps on the reference mid-range phone for one layer and text |
| Cold start to interactive | ≤ 1.5 s desktop, ≤ 2.5 s phone |
| Timeline: 500 clips, scroll and zoom | 60 fps desktop, 30 fps reference phone |
| Operation apply plus history entry at 2,000 clips | ≤ 5 ms |
| Export 1080p30, hardware encode | ≥ 2x real time on the reference laptop |
| Export 4K60, hardware encode | ≥ 1x real time on the reference laptop |
| Memory while editing a 4K timeline | below the OS kill threshold on the reference phone (number set in Phase 0) |

## Phase 1: foundation

Cargo workspace; pinned `cxx-qt`; CI (`fmt`, `clippy -D warnings`, `test`, `cargo deny`; the Qt shell on macOS, Linux and Windows); `core` with time, model, **operations and history**, project I/O with round-trip tests; the design system and shell layout; `cargo xtask` for pinned FFmpeg and model fetches; thumbnails, waveforms and probe. **Exit:** a project round-trips byte-identically; the CLI creates and inspects one; the app opens it on all three desktop OSes; an Android build runs the same shell.

**Progress (2026-11-29):** the workspace now covers far more than the first pass: `reframe-core` (ticks and exact `FrameRate`, model **v3** with migrations from v1/v2, the full operation vocabulary with history and the autosave journal, captions and their file formats including highlighted words, templates, speed curves, keyframes), `reframe-frame`, `reframe-engine` (CPU reference compositor), `reframe-fx` (filters, effects, LUTs, text), `reframe-audio` (mixer, loudness, stretch, DSP, playback clock, recorder), `reframe-media` (pinned LGPL FFmpeg built by `cargo xtask` with a `-reframe` library suffix, decode/encode/proxy/GIF), `reframe-render` (frame graph, smart processing, audio plan, export, thumbnails and waveforms), `reframe-ai` and `reframe-neural` (model store, Whisper, VAD, matte), and the CLI (`new`, `info`, `import`, `ops`, `captions`, `frame`, `export`, `projects`, `recover`, `smart`). **Phase 1's exit is largely met on macOS** — a project round-trips byte-identically, the CLI creates and inspects one, and the app opens and edits it (the offscreen `--selftest-e2e` session) — plus the Android emulator and the iOS simulator pass the shell self-test. Not met: Windows and Linux runs (builds written, never executed), GitHub CI (blocked by account billing), any real-device run, and the gaps listed in the [feature checklist audit](./feature-checklist.md#audit-summary-2026-11-29).

## Phase 2: core editor

Import; media pool; timeline with main, overlay and audio tracks; trim, split, delete, ripple, snapping, track magnet, markers; undo and redo; playback with the audio clock; transform, crop, canvas ratios and background; text clips; proxies; export to H.264 and HEVC MP4/MOV up to 4K60 and audio-only export. **Exit:** produce a 60 s vertical video from phone clips with titles and music on macOS, Windows, Linux and Android, from a fresh install, with exported frames equal to preview frames in golden tests.

**Progress (2026-11-29):** the Phase 2 feature set is built and largely met on macOS: import and media pool, main/overlay/audio tracks, trim, split, delete, ripple, snapping, magnet, markers, undo/redo, playback on the audio clock, transform and crop (both keyframeable), canvas ratios and background, text clips, and export to H.264/HEVC MP4/MOV up to 4K plus audio-only. `--selftest-e2e` drives the loop offscreen — import a generated clip, split by keyboard, trim by drag, apply a filter, add text and a keyframe, undo/redo, export — and asserts the saved project and the decoded output (`crates/app/tests/selftest.rs`). Not met: Windows, Linux and Android editing sessions (only macOS was run); the QML wiring is partial (drag-and-drop to the timeline, waveform drawing, overlays and several pickers are unwired — [App session](./app-session.md#current-qml-wiring)); proxy generation has no front end.

## Phase 3: creative toolkit

Keyframes; speed and speed curves, reverse, freeze; transitions; filters, adjustment, HSL, curves, LUTs; blend modes; masks; chroma key; effects; stickers; text styles, animations and presets; audio fades, keyframes, loudness; compound clips; GIF export; local templates. **Exit:** reproduce a named edit (speed-ramped, keyframed, masked, graded) from a checked-in recipe, golden-tested.

## Phase 4: on-device AI

`ai` crate behind one trait; model manager (user-initiated download, checksum, licence shown); auto captions and subtitle import/export; auto cutout; noise reduction and voice enhancement; vocal isolation; stabilization; tracking; auto reframe; beat sync and AutoCut; smooth slow motion; upscaler; TTS. **Exit:** each feature runs offline on the reference laptop and, where marked feasible in [AI Features](./ai-features.md), on the reference phone, with its model licence recorded.

## Phase 5: mobile completeness

Touch-first panels and gestures polished; background export; share sheet and photo-library import; thermal and memory handling; store packaging for Google Play; **iOS release when the licensing decision allows**. **Exit:** the Phase 2 and 3 exits pass on a phone and a tablet.

## Phase 6: ecosystem

Bundled and user asset packs (open licences only); local template files with replaceable slots; screen recorder, voice-over, camera capture; teleprompter; the automation API and MCP server over the same operations ([AGENTS.md](../../AGENTS.md#architecture-invariants) invariant 3 applies); an effect and plugin system with a sandbox, if the operation API has been stable for a release; optional user-configured generative providers.

## Phase 7: harden and release

Accessibility and IME pass; crash-safe autosave and recovery; Qt deployment per OS with LGPL compliance; signing and notarization (macOS), MSIX/installer (Windows), Flatpak and AppImage (Linux), Play and App Store packaging; update channel decision; codec review; security review against [Security](./security.md); `cargo deny`; sample projects.

## Risks

| # | Risk | Evidence | Mitigation |
|---|------|----------|-----------|
| 1 | **Qt's LGPL option does not fit the iOS App Store.** Qt's own obligations page says online stores whose rules conflict with the LGPL cannot be used with the LGPL option, and that LGPLv3 forbids closed ("tivoized") devices; Qt on iOS is normally static ([Qt Shell](./qt-shell.md#licensing)) | Qt Company page (read 2026-11-28); a 2026-09 Stack Overflow question on shipping shared Qt frameworks on iOS has no answers | Decide in Phase 0: buy a commercial Qt licence for iOS, distribute iOS outside the App Store, or write a native iOS shell over the same core. Android and desktop are not blocked |
| 2 | **`cxx-qt` on mobile is untested upstream.** Its CI covers Linux, Windows, macOS and WebAssembly | `cxx-qt` README (read 2026-11-28); issue #1250 | Phase 0 spikes; pin versions; contribute fixes; exit plan: a plain C ABI (`cbindgen`) bridge, which `core` already permits because it never imports Qt |
| 3 | **Preview performance through Qt.** Handing GPU frames from `wgpu` to Qt Quick needs per-platform native-handle glue | Design reasoning `[INFERENCE]` | Phase 0 preview spike with three options |
| 4 | **FFmpeg on phones.** Binary size, LGPL static linking on iOS, hardware-decoder quirks, memory kill limits | A pinned LGPL shared FFmpeg is proven for desktop only; mobile is unproven `[INFERENCE]` | Phase 0 FFmpeg spike; a `media` trait so a platform-native backend (AVFoundation, MediaCodec) can replace it per OS |
| 5 | **Codec and patent obligations** for H.264, HEVC and AAC | Not researched | Legal review (Phase 0); OS codecs first; openh264 as the software H.264 fallback; AV1 and VP9 as patent-clean options |
| 6 | **On-device AI on phones.** Model size, speed, heat; many strong models have non-commercial licences | Licence list in [AI Features](./ai-features.md) is `[INFERENCE]` until each is read at adoption | Per-feature feasibility flag; permissive models only; features may be desktop-first |
| 7 | **Scope.** A full-featured editor is a large team's product | — | Phases, a measured feature checklist, the 20 features most users touch first (Phase 2 and 3) |
| 8 | **Look-alike and trademark.** Matching capabilities is fine; copying other products' assets, names or trade dress is not | — | Own assets with provenance; no third-party marks; the name "reframe" needs a trademark search (open question) |
| 9 | **Pre-1.0 or rc dependencies.** `cxx-qt` 0.10, `ort` 2.0.0-rc | crates.io (read 2026-11-28) | Exact pins, decision-log exceptions with exit plans, behind traits |
| 10 | **Qt minor-version regressions.** One iOS report: Qt 6.9.3 worked, 6.10.1 showed UI errors | issue #1250 | Pin the Qt minor per platform and bump deliberately |

## Open questions

- **iOS distribution** (risk 1). Owner decision needed before Phase 5; it may change the licence of the repository's iOS build.
- **Open-source release.** Decided 2026-11-30: MPL-2.0 ([LICENSE](../../LICENSE)). Contributions need a CLA ([CLA.md](../../CLA.md), a draft that a lawyer must review before the first outside contribution) so the Owner can distribute contributed code through the app stores ([LICENSING.md](../../LICENSING.md)). Still open: a legal review of MPL-2.0, the CLA and Apple's App Store terms, and LGPL Qt (risk 1); whether to add MPL per-file headers or SPDX identifiers. Until it is settled a check on every pull request (`.github/workflows/contributor-agreement.yml`) refuses authors missing from `.github/agreements.txt`; the options are compared in [LICENSING.md](../../LICENSING.md#open-decision-what-contributors-agree-to). Bundle `LICENSE` and `NOTICE.md` with GitHub Release binaries.
- **Brand.** "reframe" is a working name; trademark and store-name search not done.
- **FFmpeg binding** (Phase 0).
- **Timeline rendering** in QML (Phase 0).
- **Sync.** Folder-based; whether an optional user-hosted sync backend ever exists is open.
- **Plugins and scripting.** Deferred until the operation API is stable.
- **Pricing and distribution.** Undecided. Whatever is chosen must keep the invariants: open files, no telemetry, no gating of features by plan.

## Decision log

| Date | Decision | Why |
|------|----------|-----|
| 2026-11-28 | Rust core, Qt 6 Quick shell through `cxx-qt` 0.10.0 pinned exactly; one QML codebase for all five platforms | The requirement. The sibling project OpenDesigner already ships this stack on desktop. — Alternatives: GPUI (desktop only), Flutter, Tauri/webview, per-platform native shells. — `cxx-qt` is pre-1.0 and not CI-tested on mobile (risk 2); the exit plan is a C ABI bridge |
| 2026-11-28 | Time is `i64` ticks at **705,600,000 per second** | 705,600,000 makes 23.976, 24, 25, 29.97, 30, 59.94, 60 and 120 fps frames *and* 44.1 kHz and 48 kHz audio samples exact whole ticks (tests in `crates/core/src/time.rs`); a base of 120,000 makes 44.1 kHz samples fractional. — Rational timestamps (slower, still need a common base); floats (drift) |
| 2026-11-28 | Timeline model is `main + overlay[] + audio[]` | Spine-and-overlays editing with typed track sets; makes "exactly one main track" unrepresentable to break |
| 2026-11-28 | A project is a folder with `project.json` and `media/`; `serde_json`, pretty-printed | Open, diffable, no lock-in; untrusted input with bounds ([Project Format](./project-format.md)) |
| 2026-11-28 | Asset paths are `media/…` relative, forward slashes, no `..` | A project file must not be able to name files outside its folder ([Security](./security.md)) |
| 2026-11-28 | Repository is **proprietary, all rights reserved**, until it is open sourced; the release licence is not chosen (supersedes this day's earlier MPL-2.0 entry) | The owner will open source later. Declaring MPL-2.0 now would grant rights the owner has not decided to grant. — Alternatives: MPL-2.0 now (matches sibling projects); a dual arrangement. — Dependencies must permit closed distribution now and the release later; `Cargo.toml` uses `license-file = "LICENSE"`; Qt stays dynamic LGPL; sibling projects' MPL-2.0 is only a candidate |
| 2026-11-30 | The repository is **public** on GitHub (it was private); all rights stay reserved and the licence is still not chosen | The owner published the source ahead of choosing a licence; the owner decides the licence. Windows and Linux builds are published on GitHub Releases by `.github/workflows/release.yml`; macOS, iOS and Android are store-only and never GitHub Releases ([Store Release](./store-release.md#desktop-releases-github)). — Alternative: keep the repository private until the licence is chosen |
| 2026-11-30 | reframe's own code is licensed under **MPL-2.0** (supersedes the all-rights-reserved entries) | The owner asked for an open licence that keeps the whole Qt Quick and Controls stack usable. MPL-2.0 is file-level copyleft, allows linking LGPLv3 Qt dynamically and store distribution, and keeps the GPL-only Qt modules banned. `Cargo.toml` uses `license = "MPL-2.0"`. — Alternatives: Apache-2.0 or MIT (permissive); GPL-3.0 (unlocks GPL-only Qt modules but conflicts with App Store distribution). Legal review of the App Store question is still open |
| 2026-11-30 | Keep MPL-2.0 publicly, require a CLA for contributions, and document store distribution in `LICENSING.md`; GPL stays rejected | GPLv3 conflicts with the App Store terms (the GPL relicense PR was closed). A CLA keeps contributors' copyright but lets the Owner sublicense their code under store terms; without it, inbound = outbound would block that. The GPL-only dependency and Qt-module bans stay. `CLA.md` is a draft pending legal review |
| 2026-11-28 | The feature checklist is capability coverage, never asset or brand copying | Legal and ethical; see [Feature Checklist](./feature-checklist.md#what-the-checklist-covers) |
| 2026-11-28 | MSRV 1.90 | `is_multiple_of` and let-chains used in `core`; `cosmic-text` 0.19 needs 1.89 |
| 2026-11-28 | FFmpeg bindings: `rusty_ffmpeg` (MIT) with a safe wrapper in `reframe-media`, not `ffmpeg-next` (WTFPL, outside the allowlist) | Alternatives: `ffmpeg-next`, `ffmpeg-the-third`, `rsmpeg` (last release 2025-08), own bindgen. Maintenance: CCExtractor project, release 2026-04, 189k recent downloads. Exit plan: own `bindgen` over the vendored headers, a one-module change. `unsafe` is confined to `crates/media/src/ffi` with `// SAFETY:` comments |
| 2026-11-28 | FFmpeg is built from a checksum-pinned source tarball by `cargo xtask ffmpeg` as an LGPL-only shared library; Homebrew's GPL ffmpeg is never linked | Invariant 7. `cargo xtask ffmpeg --verify` and a test fail if GPL or nonfree flags appear. HEVC encode is hardware-only (every software HEVC encoder is GPL) |
| 2026-11-28 | The CPU compositor (`engine`, `fx`) is the golden reference; a GPU path comes later and must match it within a per-pixel tolerance | Determinism and testability first; blending runs on sRGB-encoded values per the W3C default |
| 2026-11-28 | `deny.toml` ignores RUSTSEC-2026-0192 (`ttf-parser` unmaintained, no vulnerability) | Reached only through `fontdb` in `cosmic-text`; fonts come from the app bundle, the user's machine or the user's own files. Exit plan: a text shaper that drops `ttf-parser` |
| 2026-11-28 | Neural models are never fetched by app code; they are files the user or a dev script installs after a SHA-256 check ([Model Research](./model-research.md)) | Invariant 1 (no network beyond the documented list) and the offline requirement |
| 2026-11-29 | Project format bumped to **v3**; v1/v2 projects migrate on load | v3 adds only optional fields with defaults (smart processing, caption highlight styles, `hum_removal`, pan keyframes), so the migration is a version stamp and saved projects keep loading; verified by `v2_fixture_loads_unchanged_and_resaves_as_v3` (`crates/core/src/migrate.rs`) |
| 2026-11-29 | Smart analysis (`stabilize`, `deflicker`, `reframe`, `slowmo`, `colormatch`) decodes exactly the frames a clip **shows**, not the whole asset from time zero | Bug fix: the compositor indexes stabilization samples, deflicker gains and reframe keyframes by clip-relative timeline frame, so analysing the raw asset applied the wrong sample under any trim, speed change or frame-rate mismatch. `smart_cmd` now follows the renderer's `query_time` mapping; trim/speed/frame-rate/reverse regression tests fail on the old indexing (`2d0fbea`) |
| 2026-11-29 | The vendored FFmpeg is built with `--build-suffix=-reframe` | A Qt/Homebrew linker search path could substitute GPL system `libav*` for the pinned LGPL build; a distinct suffix makes the substitution impossible. The media tests verify the installed and linked library names on macOS and Linux |
| 2026-11-30 | The update channel is **GitHub Releases**, opt-in, Windows and Linux only; integrity is TLS plus the release's `SHA256SUMS.txt`, with no detached signature yet | Invariant 1 allows "an update channel if the user enabled it". The packages already live on GitHub Releases ([Store Release](./store-release.md#desktop-releases-github)) and the stores update macOS, iOS and Android, so a second server would add cost and a new network destination. Checksums from the same release stop corruption and a hostile mirror but not a compromised publisher; an ed25519 signature over `SHA256SUMS.txt` needs the owner's key as a CI secret and is the next step. — Alternatives: self-hosted update feed (a server to run), Sparkle/WinSparkle (not Qt/Rust, macOS is store-only), AppImageUpdate/zsync (Linux only, needs `.zsync` files) |
| 2026-11-30 | The self-update HTTPS client is `ureq` 3 with `rustls` (ring) and `rustls-platform-verifier`, linked only into Windows and Linux builds; `deny.toml` allows CDLA-Permissive-2.0 for `webpki-root-certs` only | `ureq` is blocking (no async runtime in the workspace), two listed authors (Cargo.toml), 97M recent downloads, stable 3.x API; alternatives: `reqwest` (pulls tokio and hyper), Qt Network (needs OpenSSL libraries beside the AppImage), shelling out to `curl` (absent on some Linux installs). `ureq`'s default `rustls` feature bundles `webpki-roots`, so the crate is configured with `rustls-no-provider` and `platform-verifier`, and the `ring` provider is handed over explicitly (`ureq` marks that feature unstable: re-check on every `ureq` bump). `webpki-root-certs` is a fallback root list inside `rustls-platform-verifier`; CDLA-Permissive-2.0 is a permissive data licence with no copyleft. Exit plan: drop the HTTPS feature and ship updates only through a package manager |
| 2026-11-30 | The Android arm64 FFmpeg is cross-built by `cargo xtask ffmpeg --target aarch64-linux-android` with all five external codec libraries (opus, lame, libvpx, libaom, openh264), so every export preset exists on Android (invariant 12) | NDK recipes: `llvm-ar`/`nm`/`ranlib`/`strip` through `CrossSpec.extra_env` and FFmpeg's `--ar` etc., libvpx `--target=arm64-android-gcc`, libaom through the NDK CMake toolchain file, openh264 `OS=android`, and `--extra-libs=-lm` for FFmpeg's link tests (Bionic keeps libm separate and the static C++ openh264 needs it). FFmpeg keeps the `-reframe` suffix and unversioned SONAMEs, which Android requires. Verified: `libavcodec-reframe.so` contains `libopus`, `libmp3lame`, `libaom-av1`, `libvpx-vp9`, `libopenh264`, and the editor session exported MP4/H.264, WebM/VP9, WebM/AV1, MP3 and Ogg/Opus on the emulator |
| 2026-11-30 | On iOS the shared LGPL FFmpeg is packaged as seven frameworks (`libav*-reframe.framework`, flat bundles with an `Info.plist`, install names `@rpath/<name>.framework/<name>`), not as bare `.dylib` files | Apple's bundle-structure documentation: iOS supports third-party frameworks but not standalone third-party dynamic libraries (only Swift system libraries are exempt). Build 51's loose dylibs are the leading explanation for Transporter's 90426 `[INFERENCE]`. Invariant 7 is unchanged: still one pinned build, shared-linked, LGPL, `-reframe`-suffixed, embedded in the app. `cargo xtask ffmpeg` produces the frameworks and `scripts/check-ffmpeg-bundle.sh` rejects any loose `.dylib` in an iOS bundle. macOS keeps `.dylib`s, which it supports |
| 2026-12-23 | Pull requests run the full checks on GitHub (`.github/workflows/ci.yml`): clippy and the tests on Linux, Windows and macOS, the FFmpeg media, render and CLI tests and the Qt shell tests on Linux, and `cargo deny`. The pre-commit hook keeps fmt and clippy only. The release tag calls `ci.yml` first, so a tag cannot ship unless the same checks pass on that commit | Issue #132. The hook was the only test gate, and `git commit --no-verify` skips it, so a green GitHub run proved nothing about the build or the tests. `scripts/ci-scope.sh` skips jobs a change cannot affect. `CI passed` is the one check branch protection requires. Actions are pinned to commits |
| 2026-12-23 | Tests that need a VideoToolbox path or a sound device are `#[ignore]`d and run by the owner by hand; their software-only counterparts stay in CI | The old tests passed silently when the hardware was absent, so a CI run proved nothing about the hardware path. The owner's commands are listed in [Development Guide](./development-guide.md#testing) |
| 2026-12-23 | Slow and platform-heavy checks run nightly (`.github/workflows/nightly.yml`): the Qt shell and media tests on Windows and macOS, the Android build, and the property tests with 50 times their usual cases | Keeps the pull-request run within the 20-minute budget while still covering platforms and depths a pull request does not. Not yet run on GitHub runners |
| 2026-12-24 | The contributor-agreement check runs on `pull_request`, no longer on `pull_request_target` | GitHub does not start `pull_request_target` on public repositories unless the owner sets an Actions policy, so the required check never ran and blocked every merge. The list and the script still come from `main`. The gap: an outside pull request can change the workflow file itself, so read any such change before merging |
| 2026-12-23 | Model providers are spoken to by four in-house adapters on `ureq` and `rustls`, blocking, on a worker thread (`reframe-agent`) | The updater already ships and vets this stack, and `ureq` 3.5.2 can cancel a blocked read. — Alternatives: `rig-core` 0.47 and `genai` 0.7 (both pre-1.0) put an abstraction between us and the opaque reasoning items that must return byte for byte, and bring an async runtime. — Gemini goes through `generateContent`, not Interactions, which stores conversations on the server by default ([#91](https://github.com/skepjandi/reframe/issues/91)) |
| 2026-12-23 | Stabilization samples and deflicker gains are keyed by source time (`at`, `Ticks` on the source asset's timeline), not by clip-relative frame index. Lookup takes the last time at or before the source frame shown, and the first one before all of them. Format v7 re-keys v6 samples to source time per kind; a kind it cannot convert is dropped and flagged in `analyse_again: {stabilize, deflicker}` | The 2026-11-29 fix measured the right source frames but still stored them by clip index, so a later split, trim or re-time read the wrong value. Nearest-time lookup failed reversed clips, where the shown frame starts before the query time; the last-at-or-before rule matches the decoder's frame-covering rule. Keyed by source time, trim, split, move, speed, reverse and freeze need no extra code. Not done here: the analysis still lives in `project.json`; the 1 KB per-minute size target and rebuild-from-data-folder depend on the data file in #140. Replaces the design of the 2026-11-29 row, which stays as history
| 2026-12-23 | The v6 to v7 migration converts a kind only when its sample count equals the clip's frame count and the converted data validates. Each kind is flagged on its own, and a write clears only the kind it saves | A stabilization mismatch must not force a deflicker re-analysis, and each kind has its own samples. v6 stored no analysis trim-in, so a trim-in change that keeps duration and frame count cannot be detected; those samples convert as if the trim were unchanged. This is the one known gap, and `project-format.md` states it |
| 2026-12-23 | HDR video is converted to SDR in our own code on the CPU (`crates/media/src/colour.rs`), with the BT.2100 system gamma for HLG | Measured against Apple's converter on eight patches: at most 6 levels apart, greys at most 2. — Alternatives: `libplacebo` or FFmpeg's `zscale` filter (new native libraries on five platforms for one formula); the scaler's own conversion (clips everything above 75% HLG). — Costs about 120 ms of one core per 4K frame (M-series, HLG), spread over all cores; decoding the preview at its shown size ([#135](https://github.com/skepjandi/reframe/issues/135)) lowers that ([#130](https://github.com/skepjandi/reframe/issues/130)) |
| 2026-12-23 | Updates need an Ed25519 signature over the version and `SHA256SUMS.txt`, made on the owner's computer with a key that never reaches GitHub; two public keys are compiled in ([Update Crate](./update-crate.md#trust)) | Issue #148. Checksums from the same release did not protect against someone who can publish to the repository. Signing the version stops an old signed release from being offered as new. `ring` 0.17 verifies and signs; it was already in the build through `rustls` and is now also compiled, without TLS, into the store builds, which never call it. — Alternatives: a CI secret (whoever controls a workflow could sign); a protected environment with approval (still on GitHub); `minisign` or `cosign` (a new dependency or service for one signature). — Existing installs up to 1.1.2 take the first signed release as before |
