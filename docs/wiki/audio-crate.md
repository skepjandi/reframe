# Audio crate

> **Status: Implemented.** `crates/audio` (`reframe-audio`) is the offline audio engine: mixer, resampler, waveform peaks, loudness, time-stretch and pitch, DSP effects, voice changer, playback with the audio device as the master clock, and voice-over capture. Everything is pure Rust, `#![forbid(unsafe_code)]`, and runs without sound hardware; the real device sits behind the `device` cargo feature. Design context: [media-engine.md](./media-engine.md#audio).

Pixels and samples follow the workspace convention: audio is `reframe_frame::Audio` (interleaved `f32`), time is `reframe_core::Ticks` (integer), and floats appear only inside sample math. `Ticks::from_samples(rate, n)` / `to_samples_floor(rate)` convert at the boundary, so a clip placed at tick `from_samples(48000, n)` starts on master frame `n` exactly.

## Public API

| Module | What it gives you |
|--------|-------------------|
| `mixer` | `Mixer::new(MixConfig, Vec<AudioSource>)`, `render_block(start_frame, &mut [f32])` (real-time safe), `render_range` (blocks to a sink, for export), `mix(sources, config, range) -> Audio`. `AudioSource`: provider (`Audio` or any `SampleProvider` streaming trait impl), `start`, `trim_start`, `duration`, `gain_db`, `pan` (constant power) plus `pan_keyframes: Vec<(Ticks, f32)>`, `mute`, `fade_in` / `fade_out` (`Fade{duration: Ticks, curve}`), `volume_keyframes: Vec<(Ticks, f32)>` + `Interp`, `speed` (varispeed, Catmull-Rom). Master: `master_gain_db`, `Limit::{Off, Soft{threshold}, Hard, Default}`. Mono, stereo, 5.1. |
| `channels` | `channel_matrix(from, to)`, `convert_channels(audio, n)`: 1/2/6 up- and down-mix (ITU-R BS.775 downmix coefficients). |
| `fade` | `FadeCurve::{Linear, EqualPower, Exponential}`, `Fade`, `Interp` (keyframe interpolation). |
| `resample` | `resample(audio, to_rate, Quality)` offline with exact output length; `StreamResampler` for chunked input; `Quality::{Fast, Medium, High}`. Backed by `rubato`. |
| `peaks` | `PeakPyramid::build(audio, base_block)`, `PeakBuilder` (streaming), `range(start, end, buckets)` draw data, `to_bytes` / `from_bytes` cache format (`RFPK` v1, CRC-32, bucket counts recomputed from the header so a hostile file cannot force a large allocation). Stored `i16` ranges round outward, so a drawn peak is never under-reported. |
| `loudness` | `measure(audio) -> LoudnessReport` and streaming `LoudnessMeter`: BS.1770-4 K-weighting, gated integrated LUFS (absolute -70, relative -10), momentary (400 ms), short-term (3 s), LRA (EBU Tech 3342), true peak (4x/2x oversampled), sample peak. `normalize_to(audio, target_lufs, ceiling_dbtp)` and `gain_for_target`. |
| `stretch` | `time_stretch_along` (one continuous stretch whose rate follows a curve, for speed ramps), `time_stretch(audio, rate)` (WSOLA, 0.25x to 4x, exact output length `round(frames / rate)`, pitch preserved, channels share one alignment), `pitch_shift(audio, semitones, Quality)` (+-24, length unchanged). |
| `voice` | `apply_voice(audio, VoicePreset)`: Chipmunk, Deep, Robot, Echo, Telephone, Megaphone, Cave. |
| `dsp` | `Processor` trait (in-place, allocation-free `process_interleaved`, `reset`, `latency_frames`), `process_audio` (latency-compensated whole-clip run), `Chain`. Blocks: `Biquad` / `BiquadCoeffs` (RBJ cookbook, analytic `response`), `Eq` + `EqPreset`, `Compressor`, `Limiter` (lookahead brickwall), `NoiseGate`, `DeEsser`, `Ducker` / `duck` (sidechain), `duck_ranges` / `AutoDuckParams` (piecewise-linear envelope from VAD ranges), `Reverb` (Schroeder/Moorer, Freeverb topology), `Delay`. |
| `vocals` | `isolate_vocals` and `remove_vocals`: classical stereo mid/side center extraction, not a learned separator; mono isolate passes through and mono remove returns silence; layouts above stereo are rejected. |
| `playback` | `Player`, `Recorder`, `OutputBackend` / `InputBackend`, `NullBackend` / `NullInput`, `video_frame_for_audio_clock`, `DriftMonitor`; with feature `device`: `CpalOutput` (a device without the asked format runs in its own, and `adapt.rs` converts stereo to its rate and channels in the callback without allocating), `CpalInput` (opens the microphone's own format when the asked one is missing; `config()` says which). |
| `fft`, `units` | In-house radix-2 FFT with `dominant_frequency` (used by the tests as a tuner); dB / semitone helpers. |

### Playback model

`Player::new(mixer, backend, PlayerConfig{ring_frames, block_frames})` starts the device with a callback that only copies from a wait-free ring and counts frames. A render side (`Player::pump()`, or `spawn_pump_thread(interval)`) calls `Mixer::render_block` into the ring.

- **Clock.** Position is `origin + frames the device consumed - output latency`, wrapped through the loop range in closed form. It runs on through late sound, pause freezes it, seek resets it. `position() -> Ticks`, `position_frames()`.
- **Seek** bumps an epoch; the device callback drops stale buffered audio on its next call, and `position()` reads the target immediately. Negative clamps to 0, past the end clamps to the end.
- **Loop** `set_loop(Some(a..b))` wraps both audio and clock sample-exactly; `play()` at the end restarts.
- **Late sound.** Before a block is rendered, `Mixer::prepare` announces it and the next four seconds to every `SampleProvider`; a provider answers whether it is ready and never waits. A start or seek waits up to 150 ms for its first sound. After that the clock never stops: what is not ready with 80 ms left in the ring is rendered as it is, and frames the device did not get are left out when they arrive, so sound and picture stay together.
- **Exchange.** `exchange(mixer)` replaces the mix while it plays. The next 60 ms still come from the old one, then the device jumps to the new one in the ring, without a gap and without the clock noticing. The ring holds twice `ring_frames` for this.
- **Reporting.** `stats()`: frames played, underruns, underrun frames, frames rendered, frames buffered. `drift_against(reference)` and `DriftMonitor` (smoothed, thresholded) report lag against a video or wall clock. `video_frame_for_audio_clock(rate, position)` is the frame to show.
- **Capture.** `Recorder::start(backend, RecorderConfig)`, `poll()` (move samples out of the capture ring), `take_peak()` (level meter), `stats()` (overruns, truncation at `max_frames`), `finish() -> Audio`.

```rust
let dev = CpalOutput::open_default(48_000, 2)?;               // feature "device"
let mixer = Mixer::new(MixConfig::new(48_000, 2), sources)?;
let mut player = Player::new(mixer, Box::new(dev), PlayerConfig::default())?;
player.spawn_pump_thread(Duration::from_millis(5))?;
player.play()?;
let frame = video_frame_for_audio_clock(project_rate, player.position());
```

## Real-time safety

The device callback (`Consumer::pull`) and `Mixer::render_block` allocate nothing, take no locks, and do no I/O. The ring is `AtomicU32` storage with `AtomicU64` head and tail (no `unsafe`).

**What the tests prove, and what they do not.** `render_block_never_reallocates` renders blocks of every shape through varispeed, keyframed, faded, multi-rate sources and asserts the scratch buffer's address and capacity never change; the ring and producer scratch are fixed-size by construction. An allocation-*counting* allocator would be the stronger proof, but it needs `unsafe impl GlobalAlloc` (forbidden here) or a helper crate (`allocation-counter` 0.8.1 last released 2023-09, `dhat` 0.3.3 2024-02, `stats_alloc` 2022, `assert_no_alloc` 2021: all fail the 12-month rule), so this is a structural proof, not an instrumented one. `[INFERENCE]`: nothing else on the render path allocates; the code review of `render_source` and `Consumer::pull` supports that but no tool enforces it.

## Algorithms and accuracy

- **Mixer.** Each source contributes `gain * pan * fades * keyframes * sample`, all linear, so before the limiter the mix is exactly linear and order-independent (property-tested). Splitting a render into blocks of any size gives bit-identical output. NaN/inf input samples become silence; absurd parameters return typed errors.
- **Loudness.** Verified against: 997 Hz full-scale sine (-3.01 LUFS mono, 0 LUFS stereo, stereo - mono = 3.0103 dB), EBU 3341-style levels (-23 and -33 LUFS tones read within 0.1 LU), absolute and relative gating (quiet sections around a loud one), LRA of a 10 LU two-level signal (within 0.3), 5.1 channel weights and LFE exclusion, true peak above sample peak for inter-sample peaks. The K-weighting coefficients are derived for any sample rate (not tabulated for 48 kHz only).
- **Time-stretch.** WSOLA with a 42 ms Hann window at 50 % overlap (sums to exactly 1, so rate 1 is the identity and levels are constant), +-half-hop alignment search on a mono guide signal (coarse 4x-decimated pass then a fine pass). Verified for pitch (FFT peak within 4 Hz at 440 Hz for rates 0.25 to 4), length (within 1 frame), energy (within 8 %), finiteness on garbage input, and stereo alignment. Pitch shift is stretch followed by `rubato` resampling. Limitations: it is a time-domain method, so very transient material at extreme rates has audible artifacts, and pitch shift moves formants with the pitch (no formant preservation); a phase-vocoder / formant-corrected variant is a possible later improvement, not claimed here.
- **DSP.** Biquads are checked against the analytic response (`BiquadCoeffs::response`), compressors against the static curve and step behaviour, the limiter against its provable ceiling, the gate, de-esser, ducker and reverb against their defining properties.

## Dependencies added

| Package | Version | License | Recent downloads (90 d) | Last release | Use |
|---------|---------|---------|------------------------:|--------------|-----|
| `rubato` | 5.1.0 (`default-features = false`) | MIT OR Apache-2.0 | 6.6M | 2026-11-12 | Sinc resampling (library of the RustAudio org; active) |
| `cpal` | 0.18.2 (optional, feature `device`) | Apache-2.0 | 12.1M | 2026-08-16 | Real sound-card input and output; needs ALSA headers on Linux, hence off by default |
| `proptest` (dev) | 1.12.0 | MIT OR Apache-2.0 | 86.3M | 2026-10-10 | Property tests |

Read from the crates.io API on 2026-11-28. `cargo deny check` passes (advisories, bans, licenses, sources). Written in-house instead of adding a crate: FFT (used by the tests as a tuner and for the Hann window), loudness, WSOLA, all DSP, the ring buffer, CRC-32.

## Verification

Commands run in the worktree: `cargo fmt --all`, `cargo clippy -p reframe-audio --all-targets -- -D warnings` (with and without `--features device`), `cargo test -p reframe-audio --features device`, `cargo deny check`, `cargo llvm-cov -p reframe-audio --features device --summary-only`.

- Unit tests beside the code, `tests/mixer_props.rs` (7 property tests: sample-exact placement at arbitrary offsets, verbatim copy, commutativity, linearity, bit-identical block splitting, never-panic on arbitrary `f32`/`i64` parameters, bounded master), `tests/pipeline.rs` (playback output equals the offline export; audio clock selects the video frame; record, normalize, draw peaks and round-trip the cache).
- Playback logic is exercised entirely through `NullBackend` / `NullInput`: ordered playback to the end, pause, seek (sample-exact for every tested offset, stale audio dropped), loop wrap of audio and clock, underruns and recovery, latency subtraction, drift, construction errors, device start failure, a background render thread, recorder overruns and truncation.
- The real-device tests (`real_device_smoke`, `real_input_smoke`, feature `device`) open the default devices when present and print `SKIPPED ...` with the reason and return when there is none (CI).
- Tests: 159 unit + 7 property + 3 pipeline = 169 with `--features device` (167 without; the two real-device smoke tests are feature-gated).
- Coverage (`cargo llvm-cov -p reframe-audio --features device`): **98.08 % lines** overall (5,636 lines, 108 missed), 97.75 % regions, 95.77 % functions. Every file is above 95 % except `playback/device.rs` at 66 % (cpal glue: stream building for the sample formats and error branches that need real hardware faults; its logic is the `NullBackend`-tested code above).

## Known limitations

- `CpalOutput` reports `latency_frames: 0` (cpal exposes timestamp-based latency per callback, not a portable constant); `position()` therefore leads the speaker by the device buffer. Feed a measured value through a custom `OutputBackend` if needed.
- The mixer renders channel layouts 1, 2 and 6 only; sources with other counts are rejected with `UnsupportedChannels`.
- Cpal output sample formats supported: `f32`, `i16`, `u16`, `i32`; others return a typed error.
- Beat and onset detection is not here (it belongs to the `ai` crate).
