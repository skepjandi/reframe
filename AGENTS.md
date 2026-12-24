# reframe — Agent Rules

> Rules for AI coding agents working in this repository.

reframe is a local-first video editor for **iOS, Android, macOS, Windows and Linux**: a Rust core under a Qt 6 Quick (QML) shell, one UI codebase for all five platforms. Everything runs on the device. **No server of ours is needed to use the app; there is no account, no analytics and no watermark.** The repository is **public** and open source under the **Mozilla Public License 2.0** ([LICENSE](LICENSE)). Everything you commit is world-readable and permanent.

## Read the Wiki First

**Before touching any code, read the relevant wiki page(s).** The wiki (`docs/wiki/`) is the canonical reference for architecture, the project format, the media engine, the Qt shell and the security model.

- Starting anything? → read `docs/wiki/architecture.md` and `docs/wiki/roadmap.md` (which phase are we in? what are the risks?)
- Adding or changing a feature? → find its row in `docs/wiki/feature-checklist.md`; the row links to the phase, the approach and (when built) the code
- Touching the project model, operations, history, autosave? → `docs/wiki/project-format.md`
- Touching time, decode, the compositor, text, audio, export, FFmpeg? → `docs/wiki/media-engine.md`
- Touching windows, panels, QML, the Qt/Rust bridge, mobile builds, Qt licensing? → `docs/wiki/qt-shell.md`
- Touching colors, type, icons, motion, layout classes, accessibility? → `DESIGN.md` and `docs/wiki/design-system.md`
- Touching speech, cutout, denoise, tracking, models? → `docs/wiki/ai-features.md`
- Touching anything a file, a model or the network can reach? → `docs/wiki/security.md`
- Adding a package? → `docs/wiki/dependencies.md`
- Wondering why a decision was made? → `docs/wiki/roadmap.md` (decision log)
- Checking the macOS app by hand (bundle, panels, exports, crash recovery) without using your own desktop? → `docs/wiki/vm-testing.md` (Tart VM; agents also have the `tart-vm-testing` skill)

If the wiki is wrong or missing, fix it first, then make your code change. See the wiki accuracy rule below.

## Worktrees (ALWAYS)

**All agent work — fixes, features, refactors, even small edits — happens inside a git worktree. Never edit files in the main worktree's working tree directly.** (The initial repository bootstrap is the one exception.)

Multiple agent sessions may run concurrently on different branches. The main worktree is shared; editing it directly causes races where one agent's uncommitted changes block or corrupt another's work.

```bash
# From the repo root (the main worktree):
git fetch origin
git worktree add -b <type>/<scope>-<slug> .worktrees/<scope>-<slug> origin/main
# e.g.  git worktree add -b feat/core-ops .worktrees/core-ops origin/main

# Always under .worktrees/ at the repo root (gitignored) — never /tmp or ~.
```

- **Claim an issue before you start it.** Several sessions take issues from the same list. If it has the label `in progress`, take another one. Otherwise add the label and comment with your session's name and branch, and name the files you will change a lot. If you stop, remove the label and say what is left. The epics (#83, #106, #128) say what is free and what waits for something else.
- **Main must stay clean.** No uncommitted changes, no staged files. Remove the worktree as soon as its branch is merged (`git worktree remove <path>`), then confirm `git status` in main is empty.
- **One worktree per branch.** Always branch from `origin/main`, never from another worktree's branch.
- **Build output is per-worktree and large.** Rust `target/` directories live in the worktree (the Qt shell's first build compiles `cxx-qt` and takes minutes); set `CARGO_TARGET_DIR` to a shared directory outside the repo if disk is tight. Never commit it.
- **Coordinate before touching shared files** (`Cargo.toml` workspace manifest, `crates/core` project and operation types, `DESIGN.md`). Check `git worktree list` and the other worktrees' `git status` first.

## Testing

**Fast checks run in the pre-commit hook; the full test suite runs in GitHub CI on every pull request.** Run `scripts/install-hooks.sh` once per clone: `.githooks/pre-commit` runs `cargo fmt --check` and clippy on every commit that touches Rust or manifests, and clippy for the Qt shell when `crates/app` changed and `QMAKE` is set. `.github/workflows/ci.yml` runs clippy and the tests on Linux and Windows (macOS after the merge), the Linux FFmpeg media, render and CLI tests, the Linux Qt shell tests, and `cargo deny`. `scripts/ci-scope.sh` skips jobs a change cannot affect; `CI passed` is the check `main` requires. Pin every action to a full commit SHA. A passing hook is not proof the tests pass. Tests that need hardware or a sound device are `#[ignore]`d and run by the owner (`docs/wiki/development-guide.md`). `.github/workflows/nightly.yml` covers the Qt shell on Windows and macOS, Android, and the long property tests.

All checks must pass before pushing:

```bash
# Everything that needs no Qt (core, cli, and later media, engine, audio, ai): the default workspace members
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check

# The editor session (no Qt; needs the vendored FFmpeg)
cargo clippy -p reframe-session --all-targets -- -D warnings
cargo test -p reframe-session

# What an agent can do in it
cargo clippy -p reframe-tools -p reframe-mcp -p reframe-assistant --all-targets -- -D warnings
cargo test -p reframe-tools -p reframe-mcp -p reframe-assistant

# The Qt shell (`app` crate). Needs Qt 6 and QMAKE, e.g. QMAKE=$(brew --prefix qt)/bin/qmake
cargo clippy -p reframe-app --all-targets -- -D warnings
cargo test -p reframe-app   # unit tests, plus the offscreen load of the real window
```

- **Never push failing checks.** The commands above are the contract. The pre-commit hook runs fmt and clippy; GitHub CI runs the tests, `cargo deny`, and the Qt shell checks on every pull request.
- New module → tests beside the code (`#[cfg(test)]` in Rust); integration tests in each crate's `tests/`. The editor's logic lives in `crates/session` (no Qt) and is tested there; `crates/app/tests/selftest.rs` loads the real window offscreen. QML holds presentation only.
- **The compositor is tested against golden images** compared programmatically (per-pixel tolerance), the project format against round-trip and hostile-file fixtures, and time against exact-tick tables. Preview and export frames for the same time must be equal.
- Mock the network. Never put a real key, token or personal media in a fixture; fixtures are generated or redistributable.
- Do not use screenshots or LLM visual inspection as test evidence. Verify behavior programmatically. Manual on-device checks (each OS, each phone) are the owner's; state clearly in the PR what remains unverified.

## Self-Documenting Code

- Clear names; no comments explaining obvious behavior.
- Rust: no `unwrap()`/`expect()` outside tests; propagate typed errors (`thiserror`). `clippy -D warnings` is zero-tolerance.
- No `unsafe` without a `// SAFETY:` comment naming the invariant. The `app` crate may contain `unsafe` (the `cxx-qt` macros expand to FFI code); `media` and `platform/*` may when FFmpeg and OS APIs require it, each with a decision-log entry when the crate lands. Every other crate forbids it.
- QML is declarative presentation: bindings, layout, animation, input forwarding. No project logic, no business rules, no time arithmetic, no parsing beyond reading the JSON the editor object publishes; if you need it, the Rust core is missing an operation. Name properties and invokables so they cannot collide with Qt's own (`onFoo` is a signal handler; `setX` collides with the setter of a property `x`).
- **UI icons are vector icons from the vendored set, never emoji or Unicode symbols** ([DESIGN.md](DESIGN.md#never)). Icon-only buttons carry a tooltip and an accessible name.
- **Design comes from `DESIGN.md`.** Tokens live in `Theme.qml`; no literal colors, sizes or font names in other QML files. Change `DESIGN.md` first, then the theme.
- Keep functions short and focused. Use the existing patterns in `crates/` as reference.
- **Never keep deprecated code.** When Qt, a crate or an API deprecates something, migrate in the same change. `cxx-qt` is pre-1.0 and Qt deprecates across minors: pin versions exactly and bump them deliberately, in their own PR.
- **Zero tolerance for lint-blocking issues.** Unused imports/vars/functions, empty blocks, needless clones: fix them on every change. Prefix intentionally unused parameters with `_`.

## Dependencies

**Use only popular, well-maintained packages and libraries.** Prefer the standard library, Qt and what the repository already depends on over a new dependency. A new crate, C++ library, QML module or build tool must meet all of these, and the PR states the evidence (template in `docs/wiki/dependencies.md`):

- **Popular.** Widely used in its ecosystem (high download count, many dependents, an established upstream such as the Rust project, Qt, KDAB, Mozilla, Microsoft, or a foundation). A package nobody else uses is a package nobody else audits.
- **Actively maintained.** A release or substantive commit within the last 12 months, issues and security reports answered, more than one maintainer or an organization behind it. Archived, abandoned, or single-maintainer-and-quiet projects are out.
- **License-compatible.** Permissive (MIT, Apache-2.0, BSD, ISC, Zlib), MPL-2.0, or LGPL linked dynamically; each must also be compatible with distributing reframe under MPL-2.0 and through the app stores. No GPL/AGPL-only code, and no non-commercial or research-only licence on code or on a model. `cargo deny` enforces the allowlist.
- **Worth its weight.** Small purpose-built crates for a few lines of code, and transitive trees that dwarf the feature, are written in-house instead.
- **Pinned and audited.** Lockfiles committed; exact versions for pre-1.0 and FFI-heavy dependencies; `cargo deny` (advisories, licenses, sources) and Dependabot on.

An exception (a pre-1.0 or niche dependency with no better option, such as the Rust–Qt bridge, or a license outside the allowlist such as WTFPL or the Unlicense) needs a decision-log entry in `docs/wiki/roadmap.md` naming the alternatives considered, the maintenance evidence, and the exit plan if it is abandoned. Never add a dependency to work around a missing core operation or a bug you could fix here.

## Architecture Invariants

Violating any of these is a bug regardless of whether tests pass. Details in `docs/wiki/security.md` and `docs/wiki/architecture.md`.

1. **Local-first; no backend; no account; no telemetry.** No analytics, crash reporting, advertising SDKs, or identifiers that leave the device, on any platform. The only network destinations are those listed in `docs/wiki/security.md#network` (a user-confirmed model download, an update channel if the user enabled it, sources the user chose). Adding any other needs a `security.md` update and explicit justification in the PR.
2. **The core is UI-agnostic.** All project logic (time, model, operations, history, validation, rendering to pixels, export) lives in Rust crates with no Qt dependency. The Qt app (the `app` crate and its QML) and the headless CLI are front ends over the same operations. `app` and QML hold presentation and input only; project logic in either is a bug. If a feature works only through the GUI, the core is missing an operation.
3. **Files, models and automation are untrusted input.** Project files, imported media, subtitle files, LUTs, fonts, effect packs, model files, downloads and any future agent or script reach a project only through typed operations that `core` validates (schema, ids, bounds, size limits, paths confined to the project folder). Projects are data: no embedded scripts, no code execution from a project, template or pack. A feature that needs code is a separate, sandboxed, user-approved design with its own wiki page.
4. **Every change is a validated, undoable operation; source media is never modified.** The GUI has no private write path. Operations return their inverse and a change set; history, autosave and the engine's cache invalidation rely on that. Saves are atomic (`.part` then rename); a crash never destroys the previous file.
5. **Time is integer ticks.** Timeline positions and durations are `Ticks` (1/705,600,000 s, `i64`); frame rates are exact (`FrameRate` rejects any rate that is not a whole number of ticks per frame). Floating-point seconds never enter the model, only display and non-critical math.
6. **Preview and export share one render path.** The same frame graph code produces the player's frame and the exported frame; the preview differs only in scale and proxy sources. If they disagree, export is right and the preview is a bug.
7. **Media tooling is pinned, single-sourced and LGPL.** Anything FFmpeg that the app links or ships is one build from a pinned manifest with checksums, LGPL, shared-linked, with no network protocols. Never link or ship a GPL build, `libx264`/`libx265`, or any `--enable-gpl`/`--enable-nonfree` option. Decoders and encoders sit behind the `media` traits so a platform-native backend can replace FFmpeg on a platform.
8. **Performance is a feature with a budget.** The budgets in `docs/wiki/roadmap.md` (scrub latency, playback, cold start, timeline frame rate, export speed) are checked by benchmarks once they exist. A change that blows a budget needs a decision-log entry, not a quiet regression.
9. **Projects are open files.** Plain, diffable, documented formats in a folder; every export is a standard container and codec. Nothing locks a project into the app.
10. **Assets are ours, with provenance.** Bundled fonts, effects, transitions, stickers, sounds, LUTs and models are redistributable (OFL, CC0, MIT, Apache-2.0 or made here), each recorded with source, licence and date. Other products' names, logos, icons, effects, fonts, music, templates and stock are never copied or re-created from screenshots.
11. **Qt stays LGPL.** Use only Qt modules offered under LGPLv3. The GPL-only modules listed in `docs/wiki/qt-shell.md#licensing` (for example Qt Quick 3D, Qt Quick Timeline, Qt Lottie, Qt Graphs, Qt Canvas Painter) are banned, as is any GPL-only third-party library (for example KDDockWidgets). Qt is linked dynamically and shipped with its license texts and a relinking path. The linked-module list in `crates/app/build.rs` is the allowlist, and packaging scripts fail on a bundle containing a banned module. **The Apple App Store is blocked until the iOS licensing decision is made** (`docs/wiki/roadmap.md#risks`, risk 1); do not ship or advertise an iOS build before it is.
12. **Every feature works on every platform class, and is accessible.** One QML codebase with adaptive layouts (desktop, tablet, phone); touch targets, keyboard operation and screen-reader names are part of a feature, not a follow-up. Platform-specific code lives in thin shims under `platform/` and never in `core` or `engine`. State which platforms you ran.

## Second-Order Thinking Before Every Change

**Never fix something without understanding its ripples.**

- **What does this code talk to?** Find callers and consumers. A project field is consumed by validation, operations, history, the engine, the UI snapshot, the CLI, the file format and the tests.
- **What does this code touch?** The operation layer, the frame graph and the media traits are high-coupling areas. Trace the full call chain first.
- **Symptom or cause?** If the UI needs a workaround, the core is probably missing an operation. Fix the surface.
- **Does it work on every platform?** Qt renders through Metal, Direct3D, Vulkan and OpenGL; text, fonts, file pickers, IME, codecs, memory limits and background rules differ, and phones kill apps that use too much memory. State which platforms you ran.
- **Is it reversible?** File-format changes need a `format_version` bump and a migration; users' saved projects must keep loading.
- **Does it respect the time model?** Any `f32`/`f64` near a timeline position is a smell.

If uncertain about impact — **stop and ask**.

## Git Discipline

- **Never commit or push directly to `main`.** Every change goes through a branch and a pull request.
- Atomic commits, imperative mood, conventional-commit prefixes (`feat(core):`, `fix(engine):`, `docs(wiki):`). Scopes: `core`, `engine`, `media`, `audio`, `ai`, `ui`, `app`, `timeline`, `cli`, `mobile`, `build`, `repo`.
- No `target/`, `.DS_Store`, `.env`, build artifacts, signing material, model files or captured personal media.
- **Never commit executables or packages for macOS, iOS or Android**: no `.app`, `.pkg`, `.dmg`, `.ipa`, `.aab` or `.apk` ([Releases](#releases-github)).
- Branch per feature, rebase before merging.

## Releases (GitHub)

- **NEVER create a GitHub Release for macOS, iOS or Android, and never attach or commit their executables or packages** (`.app`, `.pkg`, `.dmg`, `.ipa`, `.aab`, `.apk`, simulator builds, TestFlight or Play bundles). Those platforms ship only through the Mac App Store, the App Store and Google Play ([Store Release](docs/wiki/store-release.md)). A GitHub Release must not offer a download for them; it may say they are store-only.
- GitHub Releases carry **Windows and Linux builds only** (`Reframe-windows-x86_64-setup.exe`, `Reframe-windows-x86_64.zip`, `Reframe-linux-x86_64.AppImage`), `SHA256SUMS.txt` and notes. `.github/workflows/release.yml` creates them when a `v<version>` tag matching the workspace version is pushed ([Store Release](docs/wiki/store-release.md#desktop-releases-github)); never upload a locally built binary by hand.
- FFmpeg libraries for developers have pre-releases of their own (`ffmpeg-<version>-<n>`, `.github/workflows/ffmpeg.yml`), for macOS too. They are not the app and are never marked as the latest release.
- The landing page (`reframe-landing`) links Windows and Linux to those stable asset names and shows macOS, iOS and Android as store-only. Renaming a release asset breaks the page.

## Wiki documentation

Two documentation surfaces:

- **`CHANGELOG.md`** (repo root) — single-PR fixes and narrow entries, grouped by date descending: title, area (conventional-commit prefix), 2–4 line summary, PR reference. Default location for any new fix or feature note.
- **GitHub Wiki** ([skepjandi/reframe/wiki](https://github.com/skepjandi/reframe/wiki)) — architecture, formats, security model, roadmap, feature checklist. A new page is appropriate when a change crosses architectural boundaries or teaches contributors something about the system.

Editing the wiki: write the page in `docs/wiki/<name>.md` (source-controlled), add it to `docs/wiki/index.md`, open a PR. The sync workflow (`.github/workflows/sync-wiki.yml`) mirrors `docs/wiki/` → GitHub Wiki on every merge to `main`. Manual edits on the GitHub Wiki are overwritten on the next sync.

**Status banners.** While code does not exist, wiki pages describe the *intended* design and carry a `Status: Design` banner. When the code lands, the PR that lands it flips the banner to `Status: Implemented`, replaces intent with fact (real crate names, real signatures), updates the [checklist row](docs/wiki/feature-checklist.md), and records deviations in the roadmap decision log. Claims that were not verified are labelled `[INFERENCE]`.

**Wiki accuracy is a living concern.** If a page is wrong — wrong crate, signature, schema field, or behavior — fix it as part of your current work. This applies to every PR.

Architecture-level changes (new crate, new operation family, new platform path, new network destination, new model) are not done until the wiki is updated.

## Data Safety

- **Never commit secrets:** API keys, `.env`, signing certificates and keystores, notarization and store-console credentials, updater private keys.
- `.env` is gitignored; use `.env.example` for templates.
- Fixtures and sample projects must contain only media the project may redistribute; scrub personal content (faces, names, handles, messages, location metadata) from anything captured.
- Check `git diff` before committing.
- **The repository is public.** Its whole history is world-readable and permanent. Everything committed, every PR body, issue, changelog entry and doc must be safe to publish. Never include passwords, tokens, keys, certificates, store-console credentials, or personal data (emails, home-directory usernames, private company names). Reference secrets by variable name only. Write docs and scripts so a stranger can follow them: no machine-specific paths except documented defaults. Do not paste third-party proprietary code or assets into the repository.
