# Notices

Reframe's own source code is licensed under the GNU General Public License v3.0 only ([LICENSE](LICENSE)).
Copyright (c) 2026 the Reframe contributors.

Third-party software keeps its own licences:

- **Qt** is used under the GNU Lesser General Public License v3 (LGPLv3) and is linked dynamically on desktop and Android. Its licence texts ship with the app. Only LGPL modules are used until the policy in `AGENTS.md` changes (`docs/wiki/qt-shell.md#licensing`).
  desktop and Android. The LGPLv3 applies to Qt, not to Reframe's own code. Only LGPL modules are used
  (`docs/wiki/qt-shell.md#licensing`).
- **FFmpeg** is built from a pinned source tarball as an LGPL-only shared library (`vendor/ffmpeg.toml`),
  never with GPL or non-free options.
- **Rust crates** are used under their permissive, MPL-2.0 or LGPL licences, all compatible with GPL-3.0, and checked by `cargo deny` (`deny.toml`).
- **Fonts, icons, effects, sounds, LUTs and models** bundled with the app carry their own licences, recorded
  with their source (for example `crates/app/assets/icons/LICENSE`).
