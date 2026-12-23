<p align="center"><img src="crates/app/assets/brand/icon-256.png" width="128" alt="reframe"></p>

<h1 align="center">reframe</h1>

<p align="center">
  A local-first video editor for iOS, Android, macOS, Windows and Linux.<br>
  No account, no cloud, no analytics, no watermark. Your project is a plain folder you own.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/core-Rust-orange.svg" alt="Rust">
  <img src="https://img.shields.io/badge/UI-Qt%206%20Quick-41cd52.svg" alt="Qt 6 Quick">
  <img src="https://img.shields.io/badge/platform-iOS%20%7C%20Android%20%7C%20macOS%20%7C%20Windows%20%7C%20Linux-lightgrey.svg" alt="Platforms">
  <img src="https://img.shields.io/badge/license-MPL--2.0-brightgreen.svg" alt="MPL-2.0 licence">
</p>

---

## Why

- **Local-first.** Everything runs on your device. No server, no telemetry.
- **Frame-exact.** Time is integer ticks, so 23.976 to 120 fps and 44.1/48 kHz are exact.
- **Open files.** A project is `project.json` plus `media/`. Exports are standard containers.
- **One core, one UI.** Rust for the logic, Qt Quick on all five platforms.

> **Status: early.** The core, CLI and editor session are built; see the [roadmap](docs/wiki/roadmap.md) and the [feature checklist](docs/wiki/feature-checklist.md).

## Download

Windows and Linux builds (x86_64) are on the [latest release](https://github.com/skepjandi/reframe/releases/latest): `Reframe-windows-x86_64-setup.exe` (installer) or `Reframe-windows-x86_64.zip` (portable) and `Reframe-linux-x86_64.AppImage`, with `SHA256SUMS.txt`. The Windows and Linux builds can update themselves from these releases (**More actions > Check for updates**; automatic checks are off until you turn them on). macOS, iOS and Android ship only through the Mac App Store, the App Store and Google Play (coming soon); they are never GitHub downloads.

## Build

Rust 1.90+. The editor also needs Qt 6 and the pinned LGPL FFmpeg, which you build once with `cargo xtask ffmpeg` (see the [development guide](docs/wiki/development-guide.md) for prerequisites and non-macOS setup).

```bash
cargo test                                      # core and CLI, no Qt, no FFmpeg
cargo xtask ffmpeg                              # once per target: builds the pinned LGPL FFmpeg
export QMAKE="$(brew --prefix qt)/bin/qmake"    # macOS with Homebrew
cargo run -p reframe-app                        # the editor
scripts/install-hooks.sh                        # once per clone: the pre-commit checks
```

Store builds (`.pkg`, `.ipa`, `.aab`): [Store Release](docs/wiki/store-release.md). They ship only through the stores, never as GitHub Release files.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md), [AGENTS.md](AGENTS.md) and the [wiki](docs/wiki/index.md). Security: [SECURITY.md](SECURITY.md). Bugs and ideas: open an issue.

## License

Reframe is open source under the [Mozilla Public License 2.0](LICENSE); third-party notices are in [NOTICE.md](NOTICE.md); code from others cannot be merged until the draft [CLA](CLA.md) is settled ([CONTRIBUTING.md](CONTRIBUTING.md#license)); [MAINTAINERS.md](MAINTAINERS.md) says who can release and store distribution is explained in [LICENSING.md](LICENSING.md). Qt is linked dynamically under the LGPLv3; the iOS App Store question is in the [Qt shell](docs/wiki/qt-shell.md#the-ios-problem) page.
