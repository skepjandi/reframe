# Development Guide

> **Status: Implemented for what exists.** The editor was run on macOS arm64 (Apple Silicon) with Rust 1.98 and Qt 6.12.0 from Homebrew. Windows and Linux desktop builds are produced by `.github/workflows/release.yml`; Android and iOS build through `scripts/android-build.sh` and `scripts/ios-build.sh` ([Mobile Build](./mobile-build.md)). Only macOS has had interactive editing sessions. There is no CMake project and no hand-written C++: Cargo builds the whole app and `cxx-qt-build` generates and compiles the Qt glue.


## Start here

`cargo xtask setup` lists what this computer needs, with a command for everything that is missing; `--level core` and `--level video` ask for less. `cargo xtask run` builds and starts the app (`--release`, and `-- <project folder>` for the app itself). The Qt version for every script, workflow and platform is in `.qt-version`; a test fails when it is written anywhere else.

`cargo xtask ffmpeg` downloads a ready-made build when `vendor/ffmpeg-prebuilt.toml` lists one for this platform that was made from the present `vendor/ffmpeg.toml`. It checks the SHA-256 from that list and rewrites the folder names inside. Otherwise, and with `--build`, it compiles. Releases of the app always compile. When `vendor/ffmpeg` is a link to another checkout, the command never replaces that build unless `--force` says so. `vendor/ffmpeg/host` is a link to the build for this computer, which `.cargo/config.toml` uses; after an update from an older checkout run `cargo xtask ffmpeg` once, it only makes the link.

## Prerequisites

| Tool | Needed for |
|------|------------|
| `rustup`; it installs the Rust version, `rustfmt` and `clippy` that `rust-toolchain.toml` names | Everything |
| `cargo-deny` | Licenses, advisories, sources |
| Qt 6 with Qt Quick Controls 2 and its `qmake` (`brew install qt`) | The `app` crate only |
| A C++17 compiler: Xcode command line tools, MSVC, or GCC/Clang | `cxx-qt` compiles generated C++ |
| Android: Android Studio or SDK + NDK, Qt for Android; iOS: Xcode, Qt for iOS | Mobile spikes only ([Qt Shell](./qt-shell.md#mobile)) |

The `app` crate is a workspace member but **not** a default member, so `cargo build`, `cargo test` and `cargo clippy` on a machine without Qt skip it. Build the shell with `-p reframe-app` and point the build at Qt:

```bash
export QMAKE="$(brew --prefix qt)/bin/qmake"     # macOS with Homebrew; any Qt 6 qmake elsewhere
```

`reframe-app` also links `reframe-media`, which needs the pinned LGPL FFmpeg in `vendor/ffmpeg/<target>/`. It is not downloaded prebuilt: build it once per target (it compiles FFmpeg and five codec libraries, so allow a while) before the first `cargo run -p reframe-app`:

```bash
cargo xtask ffmpeg          # host target; --target <triple> for another
cargo xtask ffmpeg --verify # check the libraries are LGPL and `-reframe` suffixed
```
Regenerate the original, deterministic starter packs with `cargo xtask starter-assets`; the command writes `assets/packs/`. The generator and byte-identical/format/budget checks live in `crates/xtask/src/starter/` and `crates/xtask/tests/starter_assets.rs`.

`cargo xtask skills` loads newer versions of the [skills by others](./agent-skills.md#adding-or-updating-one).

The build needs a C toolchain, `make`, `cmake`, `pkg-config`, `nasm`, `curl`, `tar` and libclang; the Linux job in `.github/workflows/release.yml` lists the exact Ubuntu packages. `.cargo/config.toml` points `FFMPEG_PKG_CONFIG_PATH` at the Apple Silicon macOS build (`vendor/ffmpeg/aarch64-apple-darwin/lib/pkgconfig`). On any other host or target, export it yourself first; Cargo does not override an existing value, and the packaging scripts set it for their own target:

```bash
export FFMPEG_PKG_CONFIG_PATH="$PWD/vendor/ffmpeg/x86_64-unknown-linux-gnu/lib/pkgconfig"   # Linux x86_64 example
export LD_LIBRARY_PATH="$PWD/vendor/ffmpeg/x86_64-unknown-linux-gnu/lib"   # Linux only: its binaries do not record where the libraries are
```

## Commands

```bash
# no Qt needed: core, cli
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check

# the editor (needs QMAKE; the first build compiles cxx-qt and takes a couple of minutes)
cargo run -p reframe-app
cargo clippy -p reframe-app --all-targets -- -D warnings
cargo test -p reframe-app          # unit tests + the offscreen load of the real window

# the headless CLI
cargo run -p reframe-cli -- new demo.reframe --size 1920x1080 --fps 30000/1001
cargo run -p reframe-cli -- info demo.reframe
```

Observed on macOS: linking `reframe-app` prints `ld: duplicate -rpath '/opt/homebrew/lib' ignored` as a warning. It is harmless and comes from the Qt/Homebrew link line, not from our code.

Run the editor offscreen the way the test does: `QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software target/debug/reframe-app --selftest` loads `main.qml` and quits (exit 0, no `qml:` lines in the log).

## Testing

- Rust: unit tests beside the code (`#[cfg(test)]`); integration tests in each crate's `tests/`. Time and model tests encode the format's rules (exact ticks per frame, hostile project files).
- **The editor:** logic in `crates/session/src/state.rs` is unit-tested without Qt; `crates/app/tests/selftest.rs` runs the real binary offscreen and fails on a non-zero exit, any QML warning or any error line.
- **The compositor (when it exists)** is tested against **golden images** compared programmatically with a per-pixel tolerance; the CPU and GPU paths must agree within it. Preview and export frames for the same time must be equal.
- **Media** tests use small generated clips checked in under a redistributable licence; no personal footage ([Security](./security.md)).
- **Performance** budgets from the [Roadmap](./roadmap.md#phase-0-spikes-and-the-feature-audit) become benchmarks (`cargo bench` or an `examples/bench`) with results recorded there.
- Mock the network. Screenshots and LLM visual inspection are not test evidence.
- Manual on-device checks (each OS, each phone) are the owner's; say in the PR which were not run.
- **Continuous integration** (`.github/workflows/ci.yml`) runs on every pull request and on pushes to `main`: `cargo fmt --check` and `cargo deny`; `scripts/ci-scope.sh` picks the heavy jobs a change needs; clippy with `-D warnings` and the tests on the default members (Linux and Windows; macOS after the merge and before a release, because GitHub often has no macOS machine free); the FFmpeg media, render, session and CLI tests (Linux, against the pinned FFmpeg build); and the `reframe-app` clippy and tests (Linux, Qt 6.9.3, offscreen). A change to documentation or packaging scripts runs no heavy job, a change inside `crates/app` only the Qt job. `CI passed` sums them up and is the one required check. `release.yml` calls `ci.yml` first, so a tag cannot ship unless the same checks pass on that commit.
- **Nightly** (`.github/workflows/nightly.yml`, daily and on demand): the Qt shell and media tests on Windows and macOS, the Android build, and the long property tests (`PROPTEST_FACTOR=50` multiplies every suite's own case count).
- **Retry lost jobs** (`.github/workflows/retry-lost-jobs.yml`): GitHub sometimes has no macOS machine free, and a job ends without a step. It is started again up to three times. Jobs that ran and failed are never repeated: a test that fails by chance is fixed.
- **Owner-only tests** are `#[ignore]`d because CI runners have no VideoToolbox hardware path and no sound device. Run them by hand on the machine they describe: `cargo test -p reframe-media --test export -- --ignored` and `cargo test -p reframe-media --test video -- --ignored` (VideoToolbox, macOS); `cargo test -p reframe-audio --features device -- --ignored` (real output and input device smoke tests).

## Repository layout

```
reframe/
├── AGENTS.md  CHANGELOG.md  README.md  CONTRIBUTING.md  SECURITY.md  DESIGN.md  LICENSE
├── Cargo.toml  Cargo.lock  deny.toml  clippy.toml  rustfmt.toml  rust-toolchain.toml
├── crates/
│   ├── core/        # Ticks, FrameRate, Project model, operations, history, validation (library name reframe_core)
│   ├── frame/       # shared pixel and audio buffer types
│   ├── engine/      # CPU reference compositor
│   ├── fx/          # colour grading, filters, effects, text
│   ├── audio/       # mixer, loudness, DSP, playback and capture
│   ├── media/       # decode, encode, probe, proxies on the vendored LGPL FFmpeg
│   ├── render/      # project + time -> frame, and export: one path for preview and export
│   ├── ai/          # classical smart features and edit planners
│   ├── neural/      # on-device inference: model store, VAD, Whisper, matting, denoise
│   ├── update/      # self-update from GitHub Releases (Windows, Linux): check, verified download, install
│   ├── cli/         # the `reframe` command
│   ├── app/         # the Qt Quick editor: src/{editor,state}.rs, qml/, tests/
│   ├── mobile/      # Android and iOS entry points
│   └── xtask/       # pinned FFmpeg build and deterministic starter-asset generator
├── android/  ios/   # mobile packaging
├── assets/  vendor/ # generated starter packs and fonts; FFmpeg manifest/build output
├── scripts/         # packaging, Qt and model setup, store release
├── .githooks/       # pre-commit (install with scripts/install-hooks.sh)
├── docs/wiki/       # this wiki
└── .github/         # CI, wiki sync, templates, Dependabot
```

Crate-level detail lives in the per-crate wiki pages listed in the [index](./index.md).

## Conventions

- Work in a worktree under `.worktrees/` ([AGENTS.md](../../AGENTS.md#worktrees-always)). Set `CARGO_TARGET_DIR` to a shared directory if disk is tight; the Qt shell's build output is large.
- Conventional-commit prefixes `feat`, `fix`, `docs`, `refactor`, `test`, `chore`, `perf`; scopes `core`, `engine`, `media`, `audio`, `ai`, `ui`, `app`, `timeline`, `cli`, `mobile`, `build`, `repo`.
- `cxx-qt` and Qt versions are pinned; bumping either is its own PR with a changelog entry. New dependencies follow the [dependency policy](./dependencies.md#adding-a-dependency); exceptions are logged in the [decision log](./roadmap.md#decision-log).
- An operation, an effect or a project-format field changes together with: the validation, the tests, the wiki page and the [checklist row](./feature-checklist.md) it implements.
- Wiki and changelog rules: [AGENTS.md](../../AGENTS.md#wiki-documentation).
