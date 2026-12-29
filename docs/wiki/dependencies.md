# Dependencies

> **Status: In use for five crates and the Qt bridge; the rest is the vetted shortlist.** The rule is in [AGENTS.md](../../AGENTS.md#dependencies): popular, actively maintained, license-compatible, worth its weight, pinned and audited. Numbers come from the crates.io API read on **2026-11-28** (`recent` = downloads in the last 90 days; `updated` = latest release). Licenses were read from `cargo info`. Re-check when a package is adopted; this table is a snapshot.

## In use

| Package | Version | License | Recent downloads | Updated | Role |
|---------|---------|---------|-----------------:|---------|------|
| `serde` | 1.0.229 | MIT/Apache-2.0 | 470M | 2026-07 | Project (de)serialization |
| `serde_json` | 1.0.154 | MIT/Apache-2.0 | 473M | 2026-10 | `project.json`, operations and the journal; `float_roundtrip` feature on so saved floats reload bit-identical |
| `thiserror` | 2.0.21 | MIT/Apache-2.0 | 581M | 2026-09 | Typed errors |
| `clap` | 4.6.10 | MIT/Apache-2.0 | 307M | 2026-11 | CLI |
| `tempfile` (dev) | 3.27.0 | MIT/Apache-2.0 | 278M | 2026-03 | Tests |
| `proptest` (dev) | 1.12.0 | MIT/Apache-2.0 | 86M | 2026-10 | Property tests (random operation sequences, hostile input) |
| `schemars` | 1.2.3 | MIT | 326M | 2026-10 | Generates the project's JSON Schema (behind `reframe-core`'s `schema` feature, which only `xtask` turns on) and the schemas of the agent's tools from their Rust types |
| `rmcp` | 3.17.0 | Apache-2.0 | 71M (all time) | 2026-12 | The official SDK of the Model Context Protocol, in `reframe-mcp` only (desktop). Speaks 2026-07-28 and every version before it; its checks of `Host` and `Origin` are on. Without `macros` and `client` |
| `tokio` | 1.55.0 | MIT | 1.4B (all time) | 2026-12 | Needed by `rmcp`. One thread, in `reframe-mcp` only; nothing else in reframe is async |
| `hyper`, `hyper-util`, `http-body-util` | 1.13.1, 0.1.22, 0.1.5 | MIT | 1.3B (all time) | 2026-12 | HTTP/1 server for the running app, in `reframe-mcp` only |
| `agent-client-protocol` | 5.10.0 | Apache-2.0 | 8.2M (all time) | 2026-12 | The official SDK of the Agent Client Protocol, in `reframe-acp` only (desktop). Its feature `process` starts the program without a shell, and ends it with everything it started; on Unix through a process group, on Windows through `windows-sys`. It turns on `preserve_order` of `serde_json` for everything built with it: keys of free-form JSON keep their order instead of being sorted, so nothing may depend on that order |
| `async-io`, `futures` | 2.7.0, 0.3.34 | MIT/Apache-2.0 | 75M, 265M | 2026-12, 2026-11 | Timers and channels around that SDK, which brings both. No second runtime: one thread waits on it |
| `getrandom` | 0.4.3 | MIT/Apache-2.0 | 3.2B (all time) | 2026-12 | The token of the local server and the secret of a sign-in; already in the tree |
| `keyring-core` | 1.1.0 | MIT/Apache-2.0 | 13.7M (all time) | 2026-11 | The common interface of the key stores below, in `reframe-assistant`. All five are by the maintainers of `keyring` |
| `apple-native-keyring-store`, `windows-native-keyring-store`, `zbus-secret-service-keyring-store` | 1.0.3, 1.1.0, 2.0.0 | MIT/Apache-2.0 | 7.2M, 7.4M, 7.9M (all time) | 2026-11, 2026-05, 2026-12 | Keychain, Credential Manager and Secret Service |
| `android-native-keyring-store` | 1.0.0 | MIT/Apache-2.0 | 0.5M (all time) | 2026-11 | Android's Keystore; little used so far, but the only one that needs no Java code of ours. If it is abandoned: a small class in `android/package` behind the same trait |
| `ndk-context` | 0.1.1 | MIT/Apache-2.0 | already in the tree | 2022-04 | How the key store gets Android's context |
| `objc2`, `objc2-foundation` | 0.6.5, 0.3.2 | MIT (`objc2`: MIT; `objc2-foundation`: Zlib/Apache-2.0/MIT) | already in the tree through `cpal` | 2025-10 | `NSFileManager` and `NSURL` for the App Sandbox of macOS, in `reframe-access` only. The maintained bindings to Apple's frameworks, which `winit`, `wgpu` and `cpal` use |
| `jsonschema` (dev) | 0.67.0 | MIT | 64M | 2026-12 | Checks the published schema against the example projects (`crates/xtask/tests/schema.rs`); no default features, so no HTTP |
| `i_overlay` | 9.5.0 | MIT/Apache-2.0 | 7.8M | 2026-12 | What combined shapes come to (`crates/core/src/graphic/combine.rs`): areas of straight lines, worked out in whole numbers, so every platform gives the same. `geo` uses it; 75 crates depend on it. No default features; brings only its own three small crates and `libm`. Has some `unsafe` for unchecked indices. One owner on crates.io, eight contributors: exception and exit plan in the [decision log](./roadmap.md#decision-log). Read on 2026-12-26 |
| `krilla` | 0.8.2 | MIT/Apache-2.0 | 4.0M | 2026-06 (commits 2026-12) | Writes PDF files (`crates/render/src/graphic/pdf.rs`): paths, gradients, blend modes, fonts with only the letters that are used, and the text behind them. Typst writes its PDFs with it. `svg2pdf`, the other candidate, was archived in 2026-07. Only the feature `raster-images`, for JPEG as it is. Pre-1.0 with one main maintainer and more from Typst: exception and exit plan in the [decision log](./roadmap.md#decision-log). Read on 2026-12-27 |
| `half` | 2.7.1 | MIT/Apache-2.0 | 201M | 2025-10 (commits 2026-02) | 16-bit floats for high-precision and HDR pictures (`reframe-frame`). Rust's own `f16` is not stable. Was already in the lock file through `tract`. One main maintainer: exception and exit plan in the [decision log](./roadmap.md#decision-log) |
| `wgpu` | 31.0.1 | MIT/Apache-2.0 | 30.8M | 2026-12 | The graphics card in `reframe-gpu`: Metal, Vulkan and Direct3D 12 behind one interface. By the gfx-rs project; Firefox and Bevy use it. Without the default features, so no OpenGL and no web. Shaders are ours and compiled in |
| `pollster` | 1.0.3 | MIT/Apache-2.0 | 34.5M | 2026-11 | Waits for the two asynchronous calls that open a graphics card |
| `candle-core`, `candle-nn` | 0.11.1 | MIT/Apache-2.0 | 5.8M, 4.7M | 2026-10 | Runs the models that make pictures and speech (`reframe-generate`), on Metal or the processor. By Hugging Face. Pre-1.0: only that crate uses it. Brings `gemm`, which needs `paste` (unmaintained, ignored in `deny.toml`). Why not another: [Generate Crate](./generate-crate.md#why-candle) |
| `tokenizers` | 0.23 | Apache-2.0 | 25M | 2026-12 | Splits the words for the picture model. By Hugging Face, in the tree through candle anyway; with `fancy-regex`, so no C code |
| `cssparser` | 0.38 | MPL-2.0 | 158M | 2026-09 | Splits the styles of HTML pages into tokens (`reframe-html`). By Servo; Firefox and Stylo use it, so the check and the engine read the same tokens |
| `blitz-dom`, `blitz-html`, `blitz-paint`, `blitz-traits` | =0.3.0-beta.8 | MIT/Apache-2.0 | 0.5M | 2026-12 | Lays out and draws HTML pages (`reframe-page`, the only crate that uses them), with Stylo of Firefox. Without fonts of the system, scripts and network. Beta, and one person wrote nearly all of it: exception, evidence and way out in [HTML Trial](./html-trial.md#how-well-blitz-is-looked-after) |
| `anyrender`, `anyrender_vello_cpu` | =0.16.0, =0.20.0 | MIT/Apache-2.0 | 0.6M, 0.4M | 2026-12 | Draws what Blitz lays out, on the processor through `vello_cpu`. With `filters`, never with `multithreading` (filters would be left out without a word) |
| `parley`, `peniko`, `kurbo` | =0.14.0, 0.6, 0.13 | MIT/Apache-2.0 | 10M (`parley`) | 2026-12 | Lines of text, colours and paths of Blitz, needed to hand over fonts and to count what is drawn. By the Linebender project; the versions Blitz uses |
| `stylo` | =0.26.0 | MPL-2.0 | 0.9M | 2026-12 | The styles of an element as Blitz worked them out (`reframe-page`); the version Blitz uses. By Servo, used in Firefox |
| `image` | 0.25 | MIT/Apache-2.0 | 315M | 2026-03 | Hands the pictures of the project to Blitz, as BMP only (`reframe-page`); in the tree already |
| `html5ever` | 0.40 | MIT OR Apache-2.0 | 88M | 2026-09 | Reads HTML files from elsewhere as a browser would, before they are written anew (`reframe-html`, only `clean`). By Servo, several maintainers. The tree it builds is ours (`tree.rs`): `markup5ever_rcdom` is an unofficial release by one person, brings an XML parser along and stops the program on odd input |
| `flate2` | 1 | MIT/Apache-2.0 | 322M | 2026-11 | Unpacks the dictionary for speech; already in the tree |
| `sysinfo` | 0.40 | MIT | 75M | 2026-11 | How much memory the device has, before a large model is offered (`reframe-neural`), and how much is free while one works (`reframe-generate`); `system` and `apple-app-store` only. 0.38 does not compile for iOS (its process code calls `proc_pidinfo`, which `libc` offers on macOS only) |
| `cxx` | 1.0.205 | MIT/Apache-2.0 | 13.5M | 2026-10 | Rust–C++ bridge (via `cxx-qt`) |
| `ureq` | 3.6.0 | MIT/Apache-2.0 | 97M | 2026-11 | HTTPS client for the self-update (`reframe-update`, feature `http`; Windows and Linux builds only) and for model providers (`reframe-agent`, every platform; `Agent::shutdown` cancels a blocked stream). Blocking, no async runtime; `rustls-no-provider` + `platform-verifier` so no bundled root list is used |
| `rustls` | 0.23.49 | Apache-2.0/ISC/MIT | 311M | 2026-12 | TLS for `ureq`, with the `aws-lc-rs` provider (the crypto provider is passed to `ureq` explicitly) |
| `aws-lc-rs`, `aws-lc-sys` | 1.20.0, 0.48.0 | ISC, Apache-2.0, MIT, BSD-3-Clause | 163M | 2026-12 | The cryptography under `rustls`, and the Ed25519 signature of updates (`reframe-update`, `reframe-xtask`), and the check of ChatGPT's signed identity (`reframe-agent`). Maintained by Amazon Web Services. It is C and assembly: every build needs a C compiler and `cmake`, which `whisper-rs` already asked for. Replaced `ring` |
| `rustls-platform-verifier` | 0.7.1 | MIT/Apache-2.0 | 128M | 2026-09 | Certificate checks through the operating system's trust store. Carries `webpki-root-certs` (CDLA-Permissive-2.0): exception in `deny.toml`, [decision log](./roadmap.md#decision-log) |
| `console` | 0.16.8 | MIT | 100M+ (all time) | 2026-11 | Reads a key typed into `reframe agent login` without showing it (`reframe-cli`, feature `agent`). Maintained by the console-rs organization |
| `zip` | 9.9.0 | MIT | 115M | 2026-11 | Unpacks the Windows update package (`reframe-update`) and HTML pages with their pictures (`reframe-session`); pure-Rust deflate (`zlib-rs`), no compression writers |
| `embed-resource` | 3.0.12 | MIT | 26.5M | 2026-10 | Compiles `reframe.ico` and the version block into `reframe-app.exe` (`crates/app/build.rs`, Windows host only; build-dependency). Brings `vswhom`, `vswhom-sys` and `winreg` to find the Windows resource compiler. Alternative: `winresource` (same job; `embed-resource` was chosen for its larger user base) |
| `rustix` (Unix only) | 1.1.6 | Apache-2.0 OR MIT | 481M | 2026-12 (1.1.7) | Raw `statvfs` free-space check in `reframe-core`'s import, and `FICLONE` on Linux; `fs` and `std` feature only, no default features. Numbers read from crates.io after this table's snapshot date |
| `cxx-qt`, `cxx-qt-lib`, `cxx-qt-build` | **=0.10.0** | MIT/Apache-2.0 | 153k | 2026-08-24 | Rust–Qt bridge (KDAB). Pre-1.0, pinned exactly; exception and exit plan in the [decision log](./roadmap.md#decision-log) |

## Planned: media

| Package | Version | License | Recent | Updated | Role and notes |
|---------|---------|---------|-------:|---------|----------------|
| `wgpu` | 30.0.2 | MIT/Apache-2.0 | 22.3M | 2026-11 | GPU compositor (`gfx-rs`) |
| `ffmpeg-next` + `ffmpeg-sys-next` | 9.1.0 / 9.1.1 | **WTFPL** | 2.7M | 2026-11 | Widest-used FFmpeg binding. Not adopted: WTFPL is outside the `deny.toml` allowlist |
| `rusty_ffmpeg` | **=0.17.0**+ffmpeg.8.1 | MIT | 189k | 2026-04 | **Chosen** (see [Media Crate](./media-crate.md#bindings-decision)). Raw bindgen bindings (CCExtractor) over the vendored FFmpeg 9.1 headers; the safe wrapper is `media/src/ffi` |
| `ffmpeg-the-third` | 6.0.0+ffmpeg-9.0 | WTFPL | 67k | 2026-08 | Fork of `ffmpeg-next`; smaller user base |
| `rsmpeg` | 0.18.0+ffmpeg.8.0 | MIT | 177k | **2025-08** | Fails the 12-month freshness rule today |
| `cpal` | 0.18.2 | Apache-2.0 | 12.0M | 2026-08 | Audio output (RustAudio) |
| `usvg`, `resvg` | 0.51.0 | Apache-2.0/MIT | 29M (90 days, `usvg`) | 2026-12 | Reading SVG files (`crates/vector`): style sheets, units, gradients, clips. `resvg` draws the parts that cannot be edited, and is the reference in the tests. No default features: no fonts, no files, no other formats |
| `zip` | 9 | MIT | see `reframe-update` | 2026-12 | `.lottie` files are ZIP archives |
| `rmcp` (client) | 3.17 | Apache-2.0 | see `reframe-mcp` | 2026-12 | The servers a user adds (`crates/outside`): protocol versions and signing in (OAuth with PKCE). Already in the tree as a server |
| `reqwest` | 0.13 | MIT/Apache-2.0 | large | 2026-12 | HTTP for `rmcp`; only in `crates/outside`, no default features, TLS as elsewhere in the app |
| `rubato` | 5.1.0 | MIT/Apache-2.0 | 6.6M | 2026-11 | Resampling |
| `symphonia` | 0.6.1 | MPL-2.0 | 12.3M | 2026-08 | Pure-Rust audio decode; only if a case needs it beside FFmpeg |
| `signalsmith-stretch` | 0.1.3 | MIT | 139k | **2025-09** | Time-stretch candidate; near the freshness limit, single maintainer; compare with FFmpeg `atempo` |
| `cosmic-text` | 0.19.0 | MIT/Apache-2.0 | 5.8M | 2026-04 | Text shaping and layout (System76) |
| `unicode-segmentation` | 1.12 | MIT/Apache-2.0 | 239M | 2026-12 | Which characters are one letter (`unicode-rs`), so that animations and spans never cut one apart. `cosmic-text` already depends on it |
| `tiny-skia` | 0.12.0 | BSD-3-Clause | 49M | 2026-02 | Paths, gradients, strokes and blend modes of graphic clips in `reframe-render`; `std` and `simd` only, so no PNG code. Runs on every platform without a GPU and gives the same picture everywhere, which `vello` (needs a GPU) does not. Numbers read from crates.io after this table's snapshot date |
| `image` | 0.25.10 | MIT/Apache-2.0 | 91M | 2026-03 | Still-image decode and encode (in use by `media`: png, jpeg, gif, webp only) |
| `gif` | 0.14.2 | MIT/Apache-2.0 | 65M | 2026-04 | GIF writing in `media` (already a dependency of `image`) |
| `glam` | 0.34.3 | MIT/Apache-2.0 | 72M | 2026-11 | Vector and matrix math |
| `bytemuck` | 1.25.2 | Zlib/Apache-2.0/MIT | 158M | 2026-07 | GPU buffer casts |
| `palette` | 0.7.7 | MIT/Apache-2.0 | 29M | 2026-08 | Color-space math |
| `rayon` | 1.12.0 | MIT/Apache-2.0 | 184M | 2026-04 | Parallel CPU work |
| `pollster` | 1.0.3 | Apache-2.0/MIT | 25.5M | 2026-11 | Block on `wgpu` futures without an async runtime |
| `lofty` | 0.25.5 | MIT/Apache-2.0 | 834k | 2026-10 | Audio tags and cover art |
| `bindgen` | 0.73.2 | BSD-3-Clause | 114M | 2026-11 | Only if we write our own FFmpeg binding |

## Planned: AI

| Package | Version | License | Recent | Updated | Notes |
|---------|---------|---------|-------:|---------|-------|
| `ort` | 2.0.0-rc.15 | MIT/Apache-2.0 | 11.1M | 2026-10 | **Release candidate**: exception and `tract` exit plan required |
| `tract-onnx` | 0.23.11 | MIT/Apache-2.0 | 1.8M | 2026-11 | Pure-Rust ONNX (Sonos) |
| `tract-tflite` | 0.23.12 | MIT/Apache-2.0 | 95k | 2026-12 | The same project as `tract-onnx`, for TensorFlow Lite files: faces and open eyes (`crates/neural`). Brings `flatbuffers` (Apache-2.0, 147M) |
| `candle-core` | 0.11.1 | MIT/Apache-2.0 | 5.3M | 2026-10 | Hugging Face |
| `whisper-rs` | 0.16.0 | **Unlicense** | 1.2M | 2026-03 | whisper.cpp bindings; Unlicense is not in the allowlist: exception required |
| `opencv` | 0.102.0 | MIT | 1.4M | 2026-11 | Heavy; only if classical vision is not worth writing in-house |

## Excluded (checked, and why)

| Package | Why |
|---------|-----|
| `hound` (last release 2023-09), `dasp` (2020-05), `mp4` (2023-08) | Not maintained within 12 months |
| `rodio`, `kira` | Higher-level audio players; we need the raw callback and clock from `cpal` |
| `uuid` | Not needed: ids are project-local integers ([Project Format](./project-format.md)) |

## Banned

| What | Why |
|------|-----|
| GPL/AGPL code, including `libx264`, `libx265`, `vid.stab`, `aubio`, Ultralytics YOLO, KDDockWidgets, GPL-only Qt modules | Would force the app under the GPL or block distribution ([Qt Shell](./qt-shell.md#licensing)) |
| Non-commercial-licensed models (for example RMBG, NLLB) | Not redistributable in a free app that anyone may use commercially |
| An FFmpeg build with `--enable-gpl` or `--enable-nonfree` | Same |
| Any analytics, crash-reporting or advertising SDK | Invariant 1 |

## Adding a dependency

Put in the PR: name, version, license, recent downloads, last release date, maintainers or organization, why not std/Qt/existing deps, and `cargo deny check` output. Pre-1.0, rc and FFI-heavy packages are pinned with `=`. An exception to any rule gets a decision-log row naming the alternatives, the maintenance evidence and the exit plan.
