<p align="center"><img src="crates/app/assets/brand/icon-256.png" width="128" alt="Reframe"></p>

# Reframe

A local-first video editor with CapCut's feature set, for **iOS, Android, macOS, Windows and Linux**. One Rust core under one Qt 6 Quick (QML) interface. Everything runs on your device: no account, no cloud, no analytics, no watermark. **Private and proprietary for now; it will be open sourced later** (licence not yet chosen).

> **Status: foundation.** The Rust core (exact integer time, the project model and its validation), a headless CLI and a Qt shell skeleton exist and are tested on macOS. The editor itself is not built yet. The plan, the feature checklist and the risks are in the [wiki](docs/wiki/index.md).

## Why

CapCut is the default short-form editor and it is closed: accounts, cloud projects, credit-metered AI, regional feature locks. [OpenCut](https://github.com/OpenCut-app/OpenCut) set out to be the open alternative and is mid-rewrite with no editor yet. The GPL desktop editors (Kdenlive, Shotcut, Olive) have no phone versions. Reframe aims at the gap: breadth like CapCut, on all five platforms, with a project that is just a folder you own.

## Principles

- **Local-first.** No server of ours, no telemetry, no account.
- **One core, one UI.** Rust for everything that matters; Qt Quick for presentation on all five platforms.
- **Frame-exact.** Time is integer ticks (1/705,600,000 s): 23.976 to 120 fps frames and 44.1/48 kHz samples are all exact.
- **Open files.** A project is `project.json` plus `media/`. Exports are standard containers.
- **Capability parity, not asset parity.** We match what CapCut does, with our own fonts, effects and sounds.

## What exists

| Part | State |
|------|-------|
| `reframe-core`: `Ticks`, `FrameRate`, `Project`, validation, JSON | Built, 17 tests |
| `reframe-cli`: `reframe new`, `reframe info` | Built, 3 tests |
| `reframe-app`: Qt Quick shell skeleton | Builds and loads on macOS arm64; Windows, Linux, Android, iOS unverified |
| Media (FFmpeg), GPU compositor, audio, on-device AI | Design ([wiki](docs/wiki/index.md)) |

## Build

Needs Rust ≥ 1.90. The shell also needs Qt 6 and its `qmake`; see the [development guide](docs/wiki/development-guide.md).

```bash
cargo test                                  # core and CLI, no Qt needed
cargo run -p reframe-cli -- new demo.reframe --size 1920x1080 --fps 30000/1001
cargo run -p reframe-cli -- info demo.reframe

export QMAKE="$(brew --prefix qt)/bin/qmake"   # macOS with Homebrew
cargo run -p reframe-app                    # the editor window
```

## Documentation

| | |
|-|-|
| [Roadmap](docs/wiki/roadmap.md) | Phases, spikes, budgets, risks, decision log |
| [CapCut parity](docs/wiki/capcut-parity.md) | The feature checklist |
| [Architecture](docs/wiki/architecture.md) | Crates, threads, data flow |
| [Qt shell](docs/wiki/qt-shell.md) | UI stack, mobile status, licensing |
| [Design](DESIGN.md) | Visual system |

Contributing: [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md) (for humans and AI agents alike). Security: [SECURITY.md](SECURITY.md).

## Licensing notes

Reframe's own code is **proprietary, all rights reserved** until the owner open sources it under a licence that is not yet chosen ([LICENSE](LICENSE)). Qt is linked dynamically under the LGPLv3 on desktop and Android, which a closed-source app may do if the LGPL's notice, source-offer and relinking duties are met. **The Apple App Store has an unresolved licensing question with the LGPL** ([details](docs/wiki/qt-shell.md#the-ios-problem)); no iOS build is distributed until it is decided. Reframe is not affiliated with ByteDance or CapCut; CapCut and TikTok are trademarks of their owners.
