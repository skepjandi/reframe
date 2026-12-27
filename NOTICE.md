# Notices

Reframe's own source code is licensed under the Mozilla Public License 2.0 ([LICENSE](LICENSE)).
Copyright (c) 2026 the Reframe contributors.

Third-party software keeps its own licences:

- **Qt** is used under the GNU Lesser General Public License v3 (LGPLv3) and is linked dynamically on
  desktop and Android. The LGPLv3 applies to Qt, not to Reframe's own code. Only LGPL modules are used
  (`docs/wiki/qt-shell.md#licensing`).
- **FFmpeg** is built from a pinned source tarball as an LGPL-only shared library (`vendor/ffmpeg.toml`),
  never with GPL or non-free options.
- **Rust crates** are used under their permissive or MPL-2.0 licences, enforced by `cargo deny` (`deny.toml`).
- **Models that make pictures and speech** are downloaded by the user, not bundled. The code that runs them
  (`crates/generate`) follows the published code of FLUX.2 (Black Forest Labs), Kokoro (hexgrad) and Hugging
  Face's transformers, all Apache-2.0, and through Kokoro that of StyleTTS 2 (Yinghao Aaron Li, MIT). The
  pronunciations are from the CMU Pronouncing Dictionary (Carnegie Mellon University, BSD-2-Clause).
- **Fonts, icons, effects, sounds, LUTs and models** bundled with the app carry their own licences, recorded
  with their source (for example `crates/app/assets/icons/LICENSE`).
- **Skills by others** for the agent are under the MIT licence; each has its author's licence beside it
  (`crates/skills/community/`).

Every package carries the full texts in its `licenses/` folder, and the app shows them under **More actions,
Licences**. `cargo xtask licenses` writes that folder from `Cargo.lock`, `vendor/ffmpeg.toml` and the bundled
folders; nothing in it is kept by hand. Its `README.txt` says which Qt and FFmpeg are inside, where their
sources are and how to replace the libraries.
