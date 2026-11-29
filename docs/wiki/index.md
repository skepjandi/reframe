# Reframe Wiki

> Project knowledge base for contributors and AI agents. All pages are automatically synced to the [GitHub Wiki](https://github.com/skepjandi/reframe/wiki) on every merge to `main`.

**Project status: foundation plus classical AI.** The Cargo workspace, integer-time core (`reframe-core`), headless CLI, Qt shell skeleton, and the model-free classical `reframe-ai` slice exist and are tested. Other features remain design. Pages describe the *intended* design and carry a `Status` banner until the code lands; claims not yet checked are labelled `[INFERENCE]`.

Reframe is a local-first video editor that matches [CapCut](./capcut-parity.md)'s feature set on **iOS, Android, macOS, Windows and Linux**, from one codebase: a Rust core under a Qt 6 Quick (QML) shell. No account, no analytics, no server of ours. **The repository is private and proprietary for now and will be open sourced later** ([LICENSE](../../LICENSE)); the open-source licence is not chosen yet.

## Pages

| Page | Description |
|------|-------------|
| [Roadmap](./roadmap.md) | Goal, principles, phases with exit criteria, Phase 0 spikes, performance budgets, **risks**, open questions, decision log |
| [CapCut Parity](./capcut-parity.md) | The feature matrix we are matching: every feature, its phase, how we build it, what we deliberately do not copy |
| [Architecture](./architecture.md) | Crates, trust zones, threads, data flow, the "core is UI-agnostic" rule, platforms |
| [Qt Shell](./qt-shell.md) | Why Qt, QML / `Editor` object / `EditorState` layers, desktop and touch layouts, **Qt licensing and the iOS problem**, mobile build status |
| [App Session](./app-session.md) | The `crates/app` editor session: `EditorState` and the `Editor` object, every action, the published JSON, workers, and the current QML wiring state |
| [Media Engine](./media-engine.md) | Time, decode, GPU compositing, audio, export, FFmpeg policy, per-platform codecs, performance |
| [Mobile Build](./mobile-build.md) | Android and iOS build and self-test status, packaging scripts, evidence tables |
| [Store Release](./store-release.md) | Bundle IDs, and how to build the `.pkg` (Mac App Store), `.ipa` (iOS) and `.aab` (Google Play); signing, upload, store rules |
| [Project Format](./project-format.md) | The project folder, the timeline model, operations, history and autosave |
| [AI Features](./ai-features.md) | On-device captions, cutout, denoise, stabilization, tracking and the rest: models, licences, platform limits |
| [Media Crate](./media-crate.md) | The vendored LGPL FFmpeg build, bindings decision, probe/decode/encode/GIF API, test evidence |
| [Engine Crate](./engine-crate.md) | CPU reference compositor: transform, 17 blend modes, masks, chroma key, 34 transitions, benchmark |
| [FX Crate](./fx-crate.md) | Colour grading, LUTs, 35 filters, 39 effects, text rendering and animation; generated id tables |
| [Audio Crate](./audio-crate.md) | Mixer, resampling, loudness, time-stretch, DSP, playback clock, recorder |
| [Render Crate](./render-crate.md) | The integration crate: frame graph, smart processing, audio plan, thumbnails, export |
| [Model Research](./model-research.md) | Verified licences, sizes and runtimes for on-device neural models; what is legally gated |
| [Classical AI Crate](./ai-crate.md) | Implemented model-free scene, beat, VAD, tracking, stabilization, flow/interpolation, auto-reframe, audio cleanup, colour, deflicker, upscaling and planners |
| [Neural Crate](./neural-crate.md) | The on-device model runtime: Whisper transcription, Silero VAD, U2-Net-P matte, optional RNNoise, the model store |
| [Design System](./design-system.md) | The visual direction, tokens, type, icons, motion, adaptive layouts, accessibility |
| [Security](./security.md) | Assets, trust boundaries, hostile media and project files, network destinations |
| [Dependencies](./dependencies.md) | The vetted package list with evidence, the exceptions, the banned list |
| [Prior Art](./prior-art.md) | OpenCut, CapCut, Kdenlive, Shotcut, Olive and others: what we take, where we differ |
| [Development Guide](./development-guide.md) | Toolchain, commands, repository layout, conventions |

## AI Agent Note

If you are an AI agent modifying this repository, read [Architecture](./architecture.md), [Security](./security.md) and the current phase in the [Roadmap](./roadmap.md) before making significant changes. See `AGENTS.md` for the wiki-first rule and the architecture invariants.

## Documentation Philosophy

- **For contributors:** `docs/wiki/` is the source of truth; `CHANGELOG.md` records individual changes.
- **For AI agents:** names, paths and schema fields are precise. Intent is labelled as intent; unverified claims are labelled `[INFERENCE]`.
- **Wiki sync:** edit `docs/wiki/*.md` and open a PR. `.github/workflows/sync-wiki.yml` mirrors changes to the GitHub Wiki.

## See Also

- [GitHub Wiki](https://github.com/skepjandi/reframe/wiki)
- [CHANGELOG.md](../../CHANGELOG.md)
- [AGENTS.md](../../AGENTS.md)
