# Contributing to reframe

Read [AGENTS.md](AGENTS.md) first. It applies to humans and AI agents alike.

1. Read the relevant [wiki](docs/wiki/index.md) page before changing code. Features have a row in the [feature checklist](docs/wiki/feature-checklist.md).
2. Branch from `origin/main` (ideally in a git worktree under `.worktrees/`). Never commit to `main`.
3. Use conventional-commit prefixes (`feat(core):`, `fix(engine):`, `docs(wiki):`).
4. Run `scripts/install-hooks.sh` once: the pre-commit hook runs the heavy checks locally, GitHub CI only runs formatting and `cargo deny`. All checks must pass before opening a PR:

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

Prerequisites and platform notes are in the [development guide](docs/wiki/development-guide.md).

## License

Reframe is licensed under the [Mozilla Public License 2.0](LICENSE) ([LICENSING.md](LICENSING.md)). Before your first pull request is merged you must agree to the [Contributor Licence Agreement](CLA.md) by commenting on the pull request. You keep your copyright; the CLA lets the Owner ship your contribution under other terms too, which is how Reframe can be distributed through the app stores. Do not submit code you cannot license this way (GPL-only code, copied code or assets).
