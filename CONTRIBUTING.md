# Contributing to reframe

Read [AGENTS.md](AGENTS.md) first. It applies to humans and AI agents alike.

1. Read the relevant [wiki](docs/wiki/index.md) page before changing code. Features have a row in the [feature checklist](docs/wiki/feature-checklist.md).
2. Branch from `origin/main` (ideally in a git worktree under `.worktrees/`). Never commit to `main`.
3. Use conventional-commit prefixes (`feat(core):`, `fix(engine):`, `docs(wiki):`).
4. Run `scripts/install-hooks.sh` once: the pre-commit hook runs fmt and clippy on each commit. Before opening a PR, run the checks below. GitHub CI runs the same checks plus the tests, `cargo deny`, the Windows and macOS builds and tests, the Linux FFmpeg media, render and CLI tests, and the Linux Qt shell tests on every pull request; a docs-only PR skips the heavy jobs. The PR's CI run must be green:

```bash
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check
# the Qt editor (needs Qt 6; see the development guide)
QMAKE="$(brew --prefix qt)/bin/qmake" cargo clippy -p reframe-app --all-targets -- -D warnings
QMAKE="$(brew --prefix qt)/bin/qmake" cargo test -p reframe-app
```

5. Add a `CHANGELOG.md` entry; update the wiki (and the checklist row) if behavior or architecture changes.
6. Adding a dependency? Only popular, well-maintained, license-compatible packages; put the evidence in the PR ([policy](AGENTS.md#dependencies)). Adding a Qt module? It must be LGPLv3 and on the allowlist ([licensing](docs/wiki/qt-shell.md#licensing)).
7. Adding an asset (font, effect, sound, LUT, model)? It must be redistributable and recorded with source and licence. Never copy anything from another product.
8. Never commit secrets, and use only media you may redistribute in fixtures.

## Getting it to run

`cargo xtask setup` says what is missing on your computer and gives the command for each thing. Pick how far you want to go:

| Level | What you can work on | What you need |
|---|---|---|
| `cargo xtask setup --level core` | Project format, effects, filters, sound, text, the agent | Rust, a C compiler and cmake. Then `cargo test` |
| `cargo xtask setup --level video` | Reading, drawing and writing video, the command line | Also `cargo xtask ffmpeg`: our FFmpeg, downloaded where a build is ready, else compiled in about half an hour |
| `cargo xtask setup` | The app | Also Qt, the version in `.qt-version`. Then `cargo xtask run` |

A filter or an effect is a good start: it is one function and one entry in a table (`crates/fx`), and needs only the first level.

Platform notes are in the [development guide](docs/wiki/development-guide.md).

## License

> **Code from others cannot be merged yet.** The [Contributor Licence Agreement](CLA.md) is a draft no lawyer has reviewed, so nobody can accept it, and code merged without a valid agreement might have to be removed again. Please do not write a large change yet. **Issues, ideas, translations sent as suggestions, and test reports are welcome now.** This note goes away when the agreement is settled ([#149](https://github.com/skepjandi/reframe/issues/149)).

Reframe is licensed under the [Mozilla Public License 2.0](LICENSE) ([LICENSING.md](LICENSING.md)). What the draft agreement asks for, in plain words, is at the top of [CLA.md](CLA.md#in-plain-words). Do not submit code you cannot license this way (GPL-only code, copied code or assets).

The **Contributor agreement** check fails while anyone who wrote a commit in a pull request is not listed in `.github/agreements.txt`. The list holds account names only.
