## Summary

## Checks
- [ ] `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo deny check`
- [ ] Qt shell touched: `cargo clippy -p reframe-app --all-targets -- -D warnings` and `cargo test -p reframe-app`
- [ ] CHANGELOG.md updated; wiki and the feature checklist row updated if behavior or architecture changed
- [ ] New dependency? Popular, well-maintained, license-compatible; evidence below (or decision-log exception)
- [ ] New Qt module? LGPLv3 only, added to the allowlist
- [ ] New asset or model? Redistributable, source and licence recorded; nothing copied from another product
- [ ] No secrets, tokens or unscrubbed media
- [ ] First contribution? Code from others [cannot be merged yet](CONTRIBUTING.md#license); please open an issue instead
- [ ] Architecture invariants in AGENTS.md respected

## Dependency evidence
<!-- Name, version, license, downloads/dependents, last release, maintainers. Delete if none. -->

## Not verified (manual testing)
<!-- Which OS and phones were not run: macOS, Windows, Linux, Android, iOS. -->
