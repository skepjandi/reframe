<p align="center"><img src="crates/app/assets/brand/icon-256.png" width="128" alt="Reframe"></p>

<h1 align="center">Reframe</h1>

<p align="center">
  A local-first video editor with CapCut's feature set, for iOS, Android, macOS, Windows and Linux.<br>
  No account, no cloud, no analytics, no watermark. Your project is a plain folder you own.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/core-Rust-orange.svg" alt="Rust">
  <img src="https://img.shields.io/badge/UI-Qt%206%20Quick-41cd52.svg" alt="Qt 6 Quick">
  <img src="https://img.shields.io/badge/platform-iOS%20%7C%20Android%20%7C%20macOS%20%7C%20Windows%20%7C%20Linux-lightgrey.svg" alt="Platforms">
  <img src="https://img.shields.io/badge/license-proprietary-red.svg" alt="Proprietary">
</p>

---

## Why

- **Local-first.** Everything runs on your device. No server, no telemetry.
- **Frame-exact.** Time is integer ticks, so 23.976 to 120 fps and 44.1/48 kHz are exact.
- **Open files.** A project is `project.json` plus `media/`. Exports are standard containers.
- **One core, one UI.** Rust for the logic, Qt Quick on all five platforms.

> **Status: early.** The core, CLI and editor session are built; see the [roadmap](docs/wiki/roadmap.md) and the [feature checklist](docs/wiki/capcut-parity.md).

## Build

Rust 1.90+; the app also needs Qt 6 (see the [development guide](docs/wiki/development-guide.md)).

```bash
cargo test                                      # core and CLI, no Qt
export QMAKE="$(brew --prefix qt)/bin/qmake"    # macOS with Homebrew
cargo run -p reframe-app                        # the editor
```

Store builds (`.pkg`, `.ipa`, `.aab`): [Store Release](docs/wiki/store-release.md). They ship only through the stores, never as GitHub Release files.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md), [AGENTS.md](AGENTS.md) and the [wiki](docs/wiki/index.md). Security: [SECURITY.md](SECURITY.md). Bugs and ideas: open an issue.

## License

Proprietary, all rights reserved until open sourced ([LICENSE](LICENSE)). Qt is linked dynamically under the LGPLv3; the iOS App Store question is in the [Qt shell](docs/wiki/qt-shell.md#the-ios-problem) page. Not affiliated with ByteDance or CapCut.
