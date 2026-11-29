# Media Engine

> **Status: Time, `media` (decode, probe, waveforms, proxies, encode, GIF), the CPU compositor (`engine`, `fx`), audio and the frame graph that joins them (`render`: preview frames and export) are implemented; the GPU path and the preview surface are design.** `crates/core/src/time.rs` implements the tick time base and exact frame rates; `crates/media` implements everything under [Decode](#decode) and [Export](#export) on a vendored LGPL FFmpeg ([Media Crate](./media-crate.md), run on macOS arm64 only); `crates/engine` and `crates/fx` the pixel pipeline; `crates/audio` the audio engine; `crates/render` the [frame graph](#frame-graph) and the export path ([Render Crate](./render-crate.md)). Facts marked *read* come from pages fetched on 2026-11-28; the rest is `[INFERENCE]`.

## Time

All positions and durations are `Ticks`, an `i64` count of 1/705,600,000 s ([`reframe_core::time`](../../crates/core/src/time.rs)). A `FrameRate` is an exact `num/den` whose frame is a whole number of ticks; constructing or deserializing one that is not exact fails, so every frame boundary and every audio sample (48 kHz = 14,700 ticks, 44.1 kHz = 16,000 ticks) is an integer. This is what OpenCut classic does in spirit (it uses 120,000 ticks per second, an `i64` in a `MediaTime` type with rational frame rates; *read* in a 2026-10 analysis), with a base that is also sample-exact for 44.1 kHz.

Source time for a clip at timeline time `t`: `source = trim_in + (t - start) × rate`, with `rate` the clip's speed (constant, or integrated from a speed curve). A clip outside `[start, start + duration)` is skipped. The frame shown at `t` is `frame_index(t)` of the project's `FrameRate`.

## Frame graph

**Implemented** in `crates/render` ([Render Crate](./render-crate.md)): `Renderer::render_frame(&Project, Ticks) -> Frame` builds, for a time `t`, the background and then each track from the main track upward. Each active clip becomes a picture (a decoded source, text, a sticker or a nested timeline, taken at the source time of its speed map), goes through chroma key, filter, adjustments, LUT, effects and mask, is placed by its keyframed transform and composited with its blend mode and opacity; transitions blend neighbours and animation presets nudge the transform. OpenCut classic does the same (a scene builder turning the scene into render nodes, then resolving each with the arithmetic above; *read*). **Preview and export call the same function:** `export` calls `render_frame` for every frame at full scale, and a test decodes a lossless export and compares every frame with the preview. A preview is the same graph at `RenderOptions::preview_scale` and possibly with proxy sources. Golden-image tests compare frames programmatically ([Development Guide](./development-guide.md#testing)).

## Decode

`media` owns demuxing and decoding. **Implemented** (`reframe_media`, see [Media Crate](./media-crate.md)): `probe(path)`, `VideoDecoder::open(path, DecodeOptions).frame_at(Ticks)` and `.frames(range)`, `thumbnail_strip`, `ImageSource`, `AudioDecoder::decode(range, rate, channels)`, `waveform_peaks`, `generate_proxy`. The rules, and whether each holds today:

- **Seek-accurate.** Done: seek to the preceding keyframe, decode forward to the target, cache decoded pictures by presentation interval (128 MiB). Verified at every frame boundary for H.264, VP9, AV1 and FFV1, NTSC rates and variable frame rate.
- **Stale work is dropped.** Not in `media`: a `VideoDecoder` is a synchronous, single-owner object. The generation counter belongs to the engine's decode thread that owns it (the pattern OpenCut classic uses so a stale decode cannot overwrite a newer one; *read*).
- **Hardware first.** Done for macOS (VideoToolbox decode and encode, `HwPolicy::{Auto, Off, Required}` with automatic software fallback; a test proves both paths decode correctly). Media Foundation / D3D11VA, VAAPI and MediaCodec have configure flags and device selection but are untested. Hardware frames are currently downloaded and converted on the CPU; keeping them on the GPU is the engine slice's decision.
- **Proxies.** Done: `generate_proxy` writes an all-intra, low-resolution H.264 MP4 with progress and cancel; the graph's choice between source and proxy is the engine's job.
- **A platform-native backend is allowed.** The `media` API is the contract, not FFmpeg; an AVFoundation or MediaCodec backend can implement the same functions.

### FFmpeg policy

Same policy as OpenCut's `crates/media` (a pinned `ffmpeg.json` with source hashes and prebuilt *LGPL shared* builds, built with programs and network disabled; *read* in a 2026-10 analysis) and as the sibling project:

Distinct library names: common configure flags use `--build-suffix=-reframe`, so a competing `-L` path cannot substitute a system FFmpeg (`libavcodec-reframe`, etc.).

1. **One FFmpeg build, LGPL, shared-linked, from a pinned manifest with checksums.** `cargo xtask ffmpeg` fetches, verifies and builds it from `vendor/ffmpeg.toml`; `--verify` and a test fail on any GPL or non-free flag. Never a GPL build, never `--enable-gpl`/`--enable-nonfree`, so no `libx264`/`libx265` ([Dependencies](./dependencies.md#banned)).
2. **No network protocols, no programs** compiled in.
3. **Mobile exception under review:** LGPL shared linking on iOS carries the same re-linking question as Qt ([Qt Shell](./qt-shell.md#the-ios-problem)); decided by the Phase 0 spike and licensing decision.
4. Bindings: `rusty_ffmpeg` (MIT) with a safe wrapper; the `media` crate is the only place that touches them and every `unsafe` block lives in `crates/media/src/ffi` ([Media Crate](./media-crate.md#bindings-decision)).

## Preview surface

The frame must get from `engine` into a Qt Quick item at 1080p60 (4K30 on desktop) without a CPU round trip where avoidable. Candidates, to be measured:

| Option | How | Risk |
|--------|-----|------|
| A. `wgpu` texture handed to Qt | `engine` renders with `wgpu` on its own device; the native texture (Metal, D3D11/12 shared handle, Vulkan image, GL texture) is wrapped by Qt Quick (`QQuickWindow::createTextureFromNativeObject`) `[INFERENCE]` | Per-platform glue; both libraries must agree on the device or share memory; synchronization |
| B. Draw with Qt's RHI | Compositor written against `QRhi` instead of `wgpu`, rendering into the scene graph's own context | The RHI is semi-public with weaker compatibility promises `[INFERENCE]`; two shader languages to maintain; export then needs its own device |
| C. CPU frames to `QVideoSink` / an image provider | Read back RGBA, hand to Qt (the sibling project does this for stills) | A 4K60 readback is large; fine as a fallback and for tests |

The decision considers the export path too: export must not require a window, which favours a standalone `wgpu` device (A or C) with B only for the live view.

## GPU compositor

`wgpu` (30.0.2, MIT/Apache-2.0, `gfx-rs`; 22M downloads in the last 90 days; *read* on crates.io) targets Metal, Direct3D 12, Vulkan and OpenGL ES, so one WGSL shader set covers all five platforms `[INFERENCE: Android and iOS support from wgpu's documentation, not tested here]`. OpenCut classic's compositor is also `wgpu` (WebGPU with a WebGL2 fallback), with blend modes, a two-pass Gaussian blur, and mask feathering through a jump-flood distance field (*read*), which validates the approach and gives us algorithms to re-derive (not code to copy; the classic repository is MIT and archived, and we write our own).

Passes planned: layer composite with blend modes; transform and crop; colour (adjust, HSL, curves, LUT); blur and sharpen; masks (signed distance); chroma key; transitions (two inputs); text; effects as WGSL shaders described by data. **Effects are data plus shader**, never code from a project file ([Security](./security.md)).

A CPU path exists (`crates/engine`, see [Engine crate](./engine-crate.md): transforms, 17 blend modes, masks, chroma key, 34 transitions, backgrounds, layer composition) and is the golden reference; the GPU path itself is not started. The CPU path serves golden tests and for machines with no usable GPU; it must produce frames within a per-pixel tolerance of the GPU path.

## Text

One shaping engine for preview and export: `cosmic-text` (0.19.0, MIT/Apache-2.0, System76; 5.7M recent downloads; *read*) shapes and lays out text (kerning, fallback, bidi), glyphs are rasterized into an atlas and drawn by the compositor. Qt's own text stack is used for UI chrome only, so a caption cannot look different in the player and in the file. Fonts bundled with the app are OFL or similarly redistributable and listed with provenance; the user's installed fonts are available too.

## Audio

> **Status: Implemented** in `crates/audio` (`reframe-audio`); the page [audio-crate.md](./audio-crate.md) has the API, the dependency evidence and the verification record. The decoder side (FFmpeg to `Audio`) stays in `media`.

- **Decode:** through `media` (FFmpeg), to interleaved `f32` (`reframe_frame::Audio`) at the project's sample rate (48 kHz default).
- **Output:** `cpal` (0.18.2, Apache-2.0, RustAudio; 12M recent downloads) behind the `device` cargo feature. The device is the **master clock**: `Player` derives the timeline position from the frames the device consumed, and `video_frame_for_audio_clock` picks the video frame, dropping or repeating a frame rather than stretching audio. A deterministic `NullBackend` stands in for hardware in every test.
- **Mix:** `Mixer` sums sources with per-clip gain, pan, mute, fades (linear, equal-power, exponential), keyframed volume, varispeed, sample-exact placement and a soft limiter; mono, stereo and 5.1 with up/down-mix. Offline render for export and a real-time block API for playback.
- **Loudness:** in-house ITU-R BS.1770-4 / EBU R128 (K-weighting, gated integrated, momentary, short-term, LRA, true peak) and `normalize_to`.
- **Resample:** `rubato` (5.1.0, MIT/Apache-2.0; 6.6M recent downloads), offline and streaming.
- **Time-stretch with pitch kept** (speed changes): decided in favour of an in-house WSOLA (0.25x to 4x) plus pitch shift and voice-changer presets; no `signalsmith-stretch` dependency.
- **Waveforms:** a multi-resolution min/max pyramid (`PeakPyramid`) with a checksummed cache format, drawn by the timeline.
- **Real-time rule:** the audio callback never allocates, locks, or does I/O: it copies out of a wait-free ring and counts frames. See [audio-crate.md](./audio-crate.md#real-time-safety) for what is and is not proven.

## Export

The export thread walks frame indices `0..N` (`N = ceil(duration / ticks_per_frame)`), evaluates the graph, converts to the encoder's pixel format, and feeds a hardware encoder where one exists. Audio is mixed offline in blocks and muxed. Output is written to `<name>.part` and renamed on success; cancel removes the `.part`. **Implemented** in `media::Encoder` (`push_video(frame, index)`, `push_audio`, `finish`), `export_audio` and `GifEncoder`; the export loop that walks the graph is the engine's.

| Platform | Preferred H.264/HEVC encode | Fallback |
|----------|-----------------------------|----------|
| macOS, iOS | VideoToolbox | openh264 (H.264 only), AV1/VP9 software |
| Windows | Media Foundation; NVENC, QSV, AMF where present | same |
| Linux | VAAPI; NVENC | same |
| Android | MediaCodec | same |

(Verified on macOS: VideoToolbox H.264 and HEVC, OpenH264, libaom AV1, libvpx VP9, all behind `HwPolicy`. HEVC has **no** software fallback, every software HEVC encoder being GPL. Other rows are `[INFERENCE]` from FFmpeg's and each OS's codec APIs, to be verified per platform.)

Settings mirror CapCut's export panel (*read*): resolution up to 4K, frame rate up to 60 fps, MP4 or MOV, codec, bitrate, cover frame and title, and audio-only export as MP3, WAV or FLAC. Export is exact: it uses the project's `FrameRate`, not a floating rate.

### Codecs and patents

H.264, HEVC and AAC are patent-encumbered. Using the operating system's hardware codecs is the common way applications ship them; whether an app that also links a shared FFmpeg has obligations of its own (closed or open source) has **not been researched** and needs a lawyer's note (Phase 0). Patent-light options exist for the default path: AV1 and VP9 video, Opus audio, and openh264's licence structure for H.264 `[INFERENCE]`. Never ship a GPL encoder.

## Performance

Budgets are in the [Roadmap](./roadmap.md#phase-0-spikes-and-the-parity-audit) and are targets. OpenCut classic's own measured export of a 7 s 720p project in a browser with software GL took about 0.87 s per frame, 26x slower than real time, with the whole file held in memory until the end (a third-party measurement, *read*); this is why Reframe encodes in a native process with hardware codecs and streams to disk.
