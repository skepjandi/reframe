# Media Crate

> **Status: Implemented** (`crates/media`, package `reframe-media`; build tooling in `crates/xtask`). Everything below was run on **macOS arm64** (Apple Silicon). Windows, Linux, Android and iOS have configure flags in `cargo xtask` and are untested here (`[INFERENCE]` that they build).

`reframe-media` is the only crate that touches FFmpeg. It probes files, decodes video and audio to `reframe_frame::{Frame, Audio}`, makes waveforms, thumbnail strips and proxies, and encodes video, audio-only files and GIFs. The design intent is in [Media Engine](./media-engine.md); this page is the facts.

## The FFmpeg build (`cargo xtask ffmpeg`)

```bash
cargo xtask ffmpeg                    # fetch, verify, build, install into vendor/ffmpeg/<target>/
cargo xtask ffmpeg --verify           # inspect the installed libraries; fail on GPL / non-free
cargo xtask ffmpeg --print-configure  # show the configure switches for the target
cargo xtask ffmpeg --target x86_64-apple-ios --jobs 3 --force   # iOS simulator: shared dylibs, built and run; see mobile-build.md
```

- **Pinned sources.** `vendor/ffmpeg.toml` records the URL and SHA-256 of FFmpeg 9.1 and of each optional codec library. `xtask` downloads over HTTPS, hashes the archive and aborts on a mismatch. Nothing else is fetched at build or run time; the app itself has no network access.
- **LGPL only, shared, uniquely named.** Configure always passes `--disable-gpl --disable-nonfree --disable-programs --disable-network --disable-doc --enable-shared --disable-autodetect --build-suffix=-reframe` (the suffix prevents a Qt `-L` path from selecting a different system FFmpeg). Libraries are named `libavcodec-reframe` etc. FFmpeg emits suffixed pkg-config filenames and dependency names; `xtask` normalizes those package names for `rusty_ffmpeg` while preserving suffixed `Libs`/`Libs.private` linker flags. `rusty_ffmpeg` obtains link flags through pkg-config. `--verify` reads license and configuration strings from `libavutil-reframe` and checks the suffix. `tests/lgpl.rs` checks the linked test binary's `libav*` dependencies carry `-reframe`.
- **Output.** `vendor/ffmpeg/<target>/{include,lib}` (gitignored). `.cargo/config.toml` points `FFMPEG_PKG_CONFIG_PATH` at it, so `cargo build -p reframe-media` links this build and never Homebrew's (Homebrew's FFmpeg here is GPL).
- **Optional codec libraries**, each pinned and checksummed, built static into the shared libavcodec:

| Library | Version | License | Why |
|---------|---------|---------|-----|
| libopus | 1.6.1 | BSD-3-Clause | Opus encode (FFmpeg only decodes it natively) |
| libmp3lame | 3.100 | LGPL-2.0-or-later | MP3 export (FFmpeg has no MP3 encoder) |
| libvpx | 1.16.0 | BSD-3-Clause | VP9 encode (WebM) |
| libaom | 3.13.1 | BSD-2-Clause | AV1 encode and decode (FFmpeg's native AV1 decoder is hardware-only) |
| openh264 | 2.7.0 | BSD-2-Clause | Software H.264 encode when no hardware encoder exists |

  **Skipped on purpose:** dav1d (BSD-2, needs Meson; libaom already decodes AV1), SVT-AV1 (libaom already encodes AV1; SVT is faster and can be added later), libx264 and libx265 (GPL), fdk-aac (non-free). AAC uses FFmpeg's native encoder.
- **Hardware flags per target** (`crates/xtask/src/platform.rs`, covered by unit tests): macOS `videotoolbox` + `audiotoolbox`; iOS the same with cross-compile switches; Windows `d3d11va`, `dxva2`, `mediafoundation`; Linux `vaapi` (the NVIDIA `ffnvcodec`/`nvdec`/`nvenc` switches are off: FFmpeg 9.1 needs newer `nv-codec-headers` than Ubuntu 22.04 ships); Android `mediacodec` + `jni`. Only the macOS build has been run.
- **Licensing notes.** libmp3lame is LGPL and is statically linked into the shared libavcodec; shipping the build means shipping the LGPL texts and the relinking path (the shared FFmpeg already requires that). openh264 built from source carries no Cisco patent grant (Cisco's grant covers its own binaries); H.264/HEVC/AAC patent exposure is the unresolved Phase 0 question in [Media Engine](./media-engine.md#codecs-and-patents), and on Apple platforms the OS hardware encoders are the default path.

## Bindings decision

| Option | Licence | Verdict |
|--------|---------|---------|
| `ffmpeg-next` + `ffmpeg-sys-next` (9.1.0 / 9.1.1, 2.7M recent downloads) | **WTFPL** | Rejected: WTFPL is outside the `deny.toml` allowlist, so it needs an exception and a decision-log entry, and it would still leave us writing hardware, seek and error handling on top of a wrapper whose shape we do not control. |
| `rusty_ffmpeg` 0.17.0+ffmpeg.8.1 (MIT, 189k recent downloads, CCExtractor, updated 2026-04) | MIT | **Chosen**, pinned `=0.17.0`. Raw bindgen bindings generated against the headers it finds through `pkg-config` (our vendored 9.1). It built against FFmpeg 9.1 and every API we call links and runs. We write the safe layer. |
| `rsmpeg` | MIT | Rejected: last release 2025-08 fails the 12-month rule. |
| Own `bindgen` | BSD-3-Clause | The exit plan. |

**Exit plan.** If `rusty_ffmpeg` is abandoned or lags FFmpeg, replace `pub(crate) use rusty_ffmpeg::ffi as sys` in `src/ffi/mod.rs` with a `bindgen` build script over the same headers (`bindgen` 0.73 is already in its dependency tree). Nothing outside `src/ffi` names a binding, so the change is one module.

**Decision-log text for `roadmap.md`** (the lead adds it; this branch does not touch shared pages): *"FFmpeg bindings: `rusty_ffmpeg` (MIT) with a safe wrapper in `reframe-media`, not `ffmpeg-next` (WTFPL, outside the allowlist). Alternatives considered: `ffmpeg-next`, `ffmpeg-the-third`, `rsmpeg` (stale), own bindgen. Maintenance: CCExtractor project, release 2026-04, 189k recent downloads. Exit plan: own `bindgen` over the vendored headers, a one-module change."*

## `unsafe` policy

The crate sets `unsafe_code = "deny"` and `src/ffi/mod.rs` alone carries `#![allow(unsafe_code)]`. Every wrapper in `src/ffi/` owns one FFmpeg object (`Input`, `Output`, `Decoder`, `EncoderContext`, `Packet`, `RawFrame`, `Scaler`, `Resampler`, `Dict`), frees it in `Drop`, and exposes safe methods; each `unsafe` block carries a `// SAFETY:` comment naming the invariant. Nothing outside `ffi` is `unsafe`, and no raw pointer leaves the module.

## Public API

```rust
// probing
probe(path) -> Probe { container, duration: Ticks, video: Option<VideoInfo>, audio: Option<AudioInfo>, streams }
VideoInfo { width, height /* rotation applied */, coded_width, coded_height, frame_rate: Option<FrameRate>,
            codec, rotation: Rotation, pixel_format, has_alpha, bit_depth, duration }
AudioInfo { sample_rate, channels, codec, duration }

// video
VideoDecoder::open(path, DecodeOptions { max_dimension: Option<u32>, hardware: HwPolicy })
  .frame_at(t: Ticks) -> Frame            // the picture on screen at t
  .frames(range) -> iterator of TimedFrame // decoded once, in order
  .info() .duration() .output_size() .counters() .position() .continues_to(t)
thumbnail_strip(path, count, height) -> Vec<Frame>
rotate_frame(&Frame, Rotation) -> Frame
ImageSource::open(path) / from_bytes(..)  // PNG, APNG, JPEG (EXIF orientation), GIF, WebP, BMP, TIFF
  .frames() .frame_at(t) .duration() .is_animated()

// audio
AudioDecoder::open(path).decode(range, sample_rate, channels) -> Audio   // also decode_audio(path, ..)
waveform_peaks(path, buckets) -> Vec<Peak { min, max }>                  // and _cancellable

// export
Encoder::create(path, &ExportSettings) / create_audio(path, &AudioFileSettings)
  .with_cancel(token) .with_progress(total, callback)
  .push_video(&Frame, index) .push_audio(&Audio) .finish() -> ExportSummary   // cancel() / drop remove the .part
export_audio(path, &Audio, &AudioFileSettings)
GifEncoder::create(path, GifSettings) .push_frame(&Frame, index) .finish()
generate_proxy(path, out, scale, &CancelToken, progress) -> ExportSummary

// build facts
build_info() assert_lgpl_build() check_lgpl(&BuildInfo) codec_available(name, encoder)
```

`HwPolicy` is `Auto` (hardware, then software), `Off` (software only) or `Required` (hardware or `MediaError::HardwareUnavailable`). Errors are the typed `MediaError`; nothing panics on input.

## Semantics worth knowing

- **Time.** `TimeBase` converts stream timestamps to `Ticks` and back with `i128` intermediates (round-half-away to the nearest tick; `floor_pts` and `round_pts` for the other direction). Frame lookups use the **nearest** stream timestamp so that frame boundaries survive coarse time bases (Matroska's 1 ms: frame 29 of 30 fps starts at 966.67 ms and is stored at 967 ms). Frame boundaries, NTSC rates (30000/1001, 24000/1001, 60000/1001) and all-frames random access are tested exactly.
- **`frame_at`.** Returns the last picture whose presentation time is at or before `t`. It continues decoding forward when `t` is within 2 s ahead of the decoder, otherwise seeks to the preceding key frame and decodes to the target, converting only the answer. Each decoder holds the picture it last produced, so reading that picture again decodes nothing. `continues_to(t)` reports whether a read needs no seek. `t < 0` or more than a frame past the end is `OutOfRange`; `t == duration` gives the last picture.
- **Rotation.** `VideoInfo.width/height` are the displayed size; decoded pixels are rotated to upright (counter-clockwise quarter turns from the display matrix), so `Frame`s are always what the user sees. Export can tag a rotation without rotating pixels.
- **Frame rate.** `frame_rate` is the container's average rate when it equals the base rate. When they disagree, or only the guess exists (Matroska), `probe` scans up to 1024 packet timestamps and reports a rate only when they sit on a constant grid (within one time-base unit); otherwise `None` (variable frame rate). Decoding is timestamp-driven, so VFR files are exact.
- **Colour.** Untagged YUV is treated as BT.709 at 720p/1280 px and wider, BT.601 below; the encoder tags BT.709 limited range. Hardware frames are downloaded to software before conversion.
- **HDR and wide colour become normal pictures.** `probe` reads primaries, transfer, matrix, range, brightness data and the Dolby Vision profile (`VideoInfo::colour`). A stream with an HLG or PQ transfer, or with BT.2020 or Display P3 primaries, is decoded to 16 bits per channel and converted to sRGB in `colour.rs` before it is reduced to 8 bits. HLG uses the BT.2100 system gamma for a 100-nit screen (about 0.846), which is what Apple's converter does. PQ rolls highlights off with the BT.2390 curve from the file's own peak (MaxCLL, else the mastering peak, else 1000 nits). `sws_scale_frame` only undoes the YUV matrix: the target frame carries the source's primaries and transfer, otherwise the scaler converts them too. Every decode goes through this, so preview, export, thumbnails, proxies, tracking and smart tools agree. `DecodeOptions::hdr_to_sdr` set to `Off` keeps the plain 8-bit path for files with wrong labels.
- **Pictures for high precision and HDR.** `VideoDecoder::picture_at::<S>` decodes to `Frame`, `DeepFrame` or `HdrFrame`. For HDR, HLG gets the look of a 1,000-nit screen and PQ its absolute brightness, both relative to a white of 203 nits, and nothing is rolled off. `libswscale` writes white in 16 bits a little below 65,535, by an amount that depends on range and depth (`white_code`); without correcting that, HLG white came out at 975 instead of 1,000 nits.
- **Photos.** HEIC files (`heif.rs`) hold a photo as up to dozens of HEVC tiles. FFmpeg's tile grid says where each lies; they are decoded in software, put together, cut to size and turned by the display matrix. The gain map that makes such a photo HDR is left out: the main picture is the normal one. Pictures with an ICC profile made of a matrix and curves, such as Display P3 from phones and Adobe RGB from cameras, are converted to sRGB (`icc.rs`). An sRGB profile changes nothing, and other kinds of profile are ignored.
- **Dolby Vision** is shown through its compatible base picture (iPhone: profile 8.4 on HLG). Files without one (profile 5, or compatibility id 0) are refused with a sentence that says why.
- **Audio.** `decode` returns exactly `floor(end·rate) − floor(start·rate)` sample frames; parts of the range outside the file are silence. It seeks 1 s ahead of the start and trims, so seeking into AAC, MP3, Opus and FLAC matches a full decode (bit-exact for FLAC). Sample rates must divide 705,600,000 ticks/s (44.1 kHz, 48 kHz, 22.05 kHz, ... ; 44,101 Hz is a `Time` error). Stereo to mono averages (no clipping), mono to stereo copies at full level, other layouts use FFmpeg's default matrix with `rematrix_maxval = 1`. Opus always decodes at 48 kHz whatever it was encoded at; ask for the rate you want.
- **Encoder.** Video frames carry an index at the export frame rate and must increase; gaps hold the previous picture (this is how VFR files are written). H.264 uses VideoToolbox (`allow_sw=0`) when the OS has it and OpenH264 otherwise; HEVC is **hardware only** (every software HEVC encoder is GPL), so `HwPolicy::Off` for HEVC is `CodecUnavailable`; AV1 is libaom, VP9 is libvpx, **FFV1** is the lossless option (RGBA kept bit-exact; MKV or MOV). `RateControl::Crf(0..=51)` maps to each encoder's native quality control, or to a bitrate computed from size and frame rate where there is none (OpenH264). Containers: MP4 (H.264, HEVC, AV1, VP9), MOV (H.264, HEVC, FFV1), WebM (VP9, AV1 + Opus), MKV (anything). MP4 and MOV get `+faststart`, an `hvc1` tag for HEVC; MP4 can carry a PNG attached-picture cover stream and a `title` tag.
- **More than 8 bits.** `ExportSettings::colors` is `Normal`, `Deep` (BT.709), `Hlg` or `Pq`. HEVC in hardware (`P010`), VP9, AV1 and FFV1 (12-bit RGB) store them; H.264 does not, because little plays it. `Encoder::push_picture` takes any `Picture` and turns it into the signal of the file (`signal.rs`). An encoder without the format is refused instead of getting 8 bits, and `check_encoder` finds that out before a file exists. Files are labelled in the stream and the container. For PQ in MP4 and MOV the brightest pixel and the brightest average are measured while encoding and written at the end; WebM and Matroska have written their header by then, and the data is optional.
- **Atomic output.** Every writer (`Encoder`, `GifEncoder`, `generate_proxy`) writes `<file>.part` and renames on `finish`. Cancelling, dropping, or failing removes the `.part` and leaves an existing destination untouched.
- **GIF.** Per-frame median-cut palette (exact when a frame has 256 colours or fewer), optional Floyd–Steinberg dithering, a transparent index for pixels under 50% alpha, delays rounded on the running clock so 30 fps averages out. Viewers play delays under 20 ms at 100 ms; that is a GIF limitation, not ours.
- **Proxy.** All-intra H.264 MP4 (every packet a key packet, checked with `ffprobe` when present), video only, upright, each side `round(side·scale/2)·2`, with the scale raised where a side would fall under 16 pixels (OpenH264 encodes nothing smaller). Progress is reported in ticks of the source duration.

## Hardening

Files are untrusted ([Security](./security.md)):

- **Demuxer allowlist** (`ALLOWED_DEMUXERS` in `src/ffi/format.rs`) plus `protocol_whitelist=file`: concat scripts, HLS playlists, SDP and every network protocol are refused (`playlists_and_script_demuxers_are_refused`). Paths are always opened as `file:<path>`, so a file named `concat:a|b` or `http://...` is just a missing file.
- **Size caps.** Video: each side at most 16,384 px and at most 64 megapixels before any buffer is allocated. Images: 16,384 px per side, a decoder allocation limit, and 1 GiB of decoded pixels across an animation. Audio: one `decode` call may allocate at most 2 GiB. Thumbnail count is capped at 1024, waveform buckets at 2^20.
- **No panics.** Truncated (every file type, 18 cut points each), bit-flipped, zero-byte, random and header-plus-random inputs are run through every API (`tests/hostile.rs`, with proptest).
- **Read errors end the stream** like a truncated file does: a decoder returns the pictures it could read.

## Tests

`cargo test -p reframe-media` is hermetic: every fixture is generated at test time by the crate's own encoder (frame number burned into the pixels as 12 black/white cells, sine tones, gradients), across H.264, VP9, AV1 and FFV1; MP4, MOV, WebM and MKV; AAC, Opus, MP3, FLAC and PCM; odd sizes (97x65); NTSC rates; rotations; and variable frame rate. Homebrew's `ffprobe`, when installed, is a test-only oracle (duration, size, codec names, title tag, all-key-frame check); the tests print `SKIP:` and pass without it.

| Suite | What it proves |
|-------|----------------|
| `src/**` unit tests | time math (proptest: pts to ticks round trips, monotonic conversion, floor never exceeds), FFI wrappers, GIF quantizer and delays, image memory budget |
| `tests/lgpl.rs` | the linked build is LGPL-only; GPL flags make the check fail; GPL encoders are absent |
| `tests/probe.rs` | stream facts, NTSC, rotation, odd sizes, alpha, VFR, audio-only files, covers, agreement with `ffprobe` |
| `tests/video.rs` | exact seek at every frame boundary across 5 codec/container pairs, random access across key frames, NTSC boundaries, repeat reads of the held picture, ranges, scaling, rotation, thumbnails, VFR, lossless equality, PSNR, hardware vs software |
| `tests/hdr.rs` | HLG, PQ, Display P3 and mislabelled clips from `tests/fixtures/hdr` (generated by `generate.py`); eight iPhone-style patches against the values of Apple's `avconvert`, software and hardware; SDR unchanged |
| `tests/audio.rs` | sample-exact lengths and content, resampling phase, channel conversion, seeking, waveform |
| `tests/export.rs` | round trips (PSNR above 32 dB lossy; exact FFV1, FLAC, WAV), bitrate and CRF, every settings error, push errors, atomic `.part`, cancel, progress, hardware policies |
| `tests/gif.rs`, `tests/proxy.rs`, `tests/image.rs`, `tests/hostile.rs` | GIF round trip, transparency and repeat; proxy size, key frames, cancel; image formats and hostile images; garbage, truncation and corruption never panic |

**Counts and coverage** (macOS arm64, `cargo test -p reframe-media -p reframe-xtask`, `cargo llvm-cov`): 43 unit tests and 91 integration tests in `reframe-media`, 36 in `reframe-xtask`, all passing. `reframe-media` line coverage is **96.3%** (3,623 lines, 134 missed), regions 92.9%. The missed lines are: FFmpeg allocation-failure branches (`AVERROR(ENOMEM)` after `*_alloc`), the Windows, Linux and Android hardware-device selection in `ffi/codec.rs` that cannot run on macOS, `io::Error` and `gif::EncodingError::Io` mappings that need a failing disk, the "encoder uses an unsupported sample format" and "frame rate too large" guards (no FFmpeg encoder here triggers them), and defensive branches for streams with no timestamps. `reframe-xtask` is **83.6%**: `manifest`, `platform`, `verify` and `fetch` are 93 to 100%, but `build.rs` (60%) spawns `configure` and `make`, which are covered by actually running `cargo xtask ffmpeg` (done on macOS arm64) rather than by unit tests.

## Known limitations

- Only macOS arm64 was built and run. Other targets' hardware flags are untested; the iOS LGPL relinking question is open ([Media Engine](./media-engine.md#ffmpeg-policy)).
- No decoded-frame GPU path yet: hardware frames are downloaded and converted on the CPU. The engine slice decides whether to keep them on the GPU.
- Timestamp gaps inside an audio file are not reproduced (samples are laid out contiguously from the first frame).
- Stills and animated images are decoded whole into memory (bounded by the caps above).
- `Encoder` writes one video and one audio stream; multiple audio tracks are mixed before they reach it.
- Subtitle streams are listed by `probe` but not decoded.

## Dependencies

| Package | Version | License | Recent downloads | Updated | Role |
|---------|---------|---------|-----------------:|---------|------|
| `rusty_ffmpeg` | =0.17.0 (+ffmpeg.8.1 bindings, built against 9.1 headers) | MIT | 189k | 2026-04 | Raw FFmpeg bindings; see the decision above |
| `image` | 0.25.10 (`png`, `jpeg`, `gif`, `webp`, `bmp`, `tiff` only) | MIT/Apache-2.0 | 91M | 2026-03 | Still and animated image decode, PNG cover encode |
| `gif` | 0.14.2 | MIT/Apache-2.0 | 65M | 2026-04 | GIF writing (our quantizer and dither feed it) |
| `png` (dev) | 0.18.1 | MIT/Apache-2.0 | 130M | 2026-02 | Builds APNG fixtures |
| `proptest` (dev) | 1.12.0 | MIT/Apache-2.0 | 86M | 2026-10 | Property tests |
| `clap`, `toml`, `sha2`, `thiserror`, `tempfile` | see `Cargo.lock` | MIT/Apache-2.0 | | | `xtask` |

`gif` and `png` are already in the tree through `image`; no new transitive license appears. Recent-download numbers are crates.io's `recent_downloads` on 2026-11-28.
