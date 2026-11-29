# Classical AI crate

> **Status: Implemented (model-free classical slice).** These CPU-only algorithms need no downloaded model or network access. They are deterministic functions over `reframe_frame::{Frame, Audio}`; times are `reframe_core::Ticks`. Neural inference, captions/transcription, segmentation, generation and learned upscaling remain design work and are not represented by stubs here.

## Public API

Crate: `reframe-ai` (`reframe_ai`). Modules are grouped by feature:

| Module | Entry points and output |
|---|---|
| `scene` | `detect_scenes`: hard cuts and gradual transitions with frame index, tick time, confidence and kind. Histogram, edge and adaptive threshold; gradual transition window. |
| `beat` | `analyze_beats`, `beat_markers`, `local_tempo`: spectral-flux onsets, autocorrelation tempo and beat grid. The crate has its own radix-2 FFT/STFT in `fft`; no rustfft dependency. |
| `vad` | `detect_speech`, `detect_silences`: energy/spectral features and hysteresis return typed tick ranges. |
| `motion`, `lk`, `track` | `estimate_motion`, `estimate_path`, `track_point`, `track_region`: feature-point Lucas–Kanade tracking, robust similarity estimates, NCC re-detection and loss status. |
| `stabilize` | `plan_stabilization`, `apply_plan`: camera path smoothing and compensating transform with bounded crop zoom. |
| `flow`, `interp` | `dense_flow`, `pair_flow`, `interpolate_frame`, `interpolate_with`, `slow_motion`: coarse-to-fine Horn–Schunck flow and consistency-weighted frame interpolation. |
| `saliency`, `reframe` | `saliency_map`, `spectral_residual`, `color_contrast`, `motion_energy`, `plan_reframe`, `simplify_keyframes`, `render_crop`: spectral-residual, Lab and motion cues; tracked or saliency-guided crop planning. |
| `deflicker` | `plan_deflicker`, `apply_deflicker`: temporally smoothed per-frame brightness gain. Slow exposure trends are retained. |
| `colormatch` | `reinhard_params`, `apply_reinhard`, `histogram_match`, `apply_lut`: CIE Lab statistics transfer or monotone RGB-channel CDF maps. |
| `upscale` | `resize_lanczos`, `upscale_to`, `upscale_by`, `sharpen_edges`: premultiplied-alpha Lanczos-3 and edge-aware unsharp mask; output capped at 16,384 per side and 64 Mi pixels. |
| `audio` | `estimate_noise_profile`, `reduce_noise`, `detect_mains`, `remove_hum`, `find_clicks`, `declick`, `reduce_reverb`, `enhance_voice`: STFT spectral gate, mains-notch filters, impulse repair, late-reflection suppression and configurable voice chain. |
| `planner` | `autocut_to_beats`, `remove_silences`, `shorts_candidates`: deterministic beat-aligned cuts, speech keep-ranges and scored non-overlapping short candidates, with optional transcript word boundaries. |

Inputs and parameters are validated; errors are `AiError`. The audio cleanup functions preserve the input sample rate, channels and length. No algorithm modifies its source frame or audio.

`reframe smart` in `reframe-cli --features render` runs beat and silence analysis on audio assets, scene-cut detection, stabilization, deflicker, crop-keyframe planning and Lab colour matching on project media. Results are applied through `ProjectStore` operations; cut/beat/silence results become markers, and per-clip visual data remains part of the core project model. Per-clip analysis decodes exactly the frames the clip shows — through its time map (trim, speed, reverse, source vs project frame rate), the same mapping `reframe-render` uses — so stabilization samples and deflicker gains are indexed by clip-relative timeline frame, matching the compositor, and reframe crop keyframes carry clip-relative timeline times.

## Algorithms and measured test results

Measurements below are from deterministic synthetic fixtures in the crate's unit tests (not claims about arbitrary footage or audio):

- **Optical flow/interpolation:** translated, blurred-noise textures at subpixel-to-9-pixel shifts: interior 95th-percentile endpoint error below 0.8 pixels for the accepted test shifts. Translational ground-truth interpolants exceed 28 dB PSNR and beat simple blends by at least 8 dB in the larger-motion test. Quarter-position and rotation cases also have analytic translated/rotated source ground truth.
- **Deflicker:** >80% standard-deviation reduction on a 60-frame seeded random flicker sequence; >85% on sinusoidal flicker. A slow exposure ramp changes by <2% in the interior frames.
- **Colour matching:** Reinhard reduces the synthetic Lab mean-plus-standard-deviation mismatch by >90% (residual <3); histogram matching has <0.05 maximum per-channel CDF distance on the test image. sRGB/Lab round trips are within one byte for random colours.
- **Audio:** the seeded 16 kHz synthetic voice-in-noise test gains about 10.7 dB SNR by default (assertion floor 6 dB). Notched 50/60 Hz hum harmonics are reduced by at least 30 dB while 1 kHz remains within 0.5 dB; de-click gains at least 15 dB on test impulses. See the tests in `audio.rs` for dereverb and voice-chain measurements.
- **Scene, beat, VAD, tracking and stabilization:** unit tests use generated cuts, click tracks, speech-like audio, and known geometric motion; inspect their module tests for exact tolerances and cases.

`cargo test -p reframe-ai` ran 220 tests (including integration/property tests) successfully. `cargo run --release -p reframe-ai --example perf` on 640x360 synthetic frames measured ~137 ms for global motion, ~4.5 ms for saliency, and ~1.50 s for dense flow in the current local run. This is a performance sanity example, not a benchmark guarantee; dense flow is currently the heaviest path.

## Limits and dependencies

This is classical vision/signal processing, not a neural replacement. Optical flow can fail on textureless regions, large motion beyond its pyramid, occlusion and strong illumination changes. Saliency cannot semantically identify a person or object; auto-reframe's user-selected region tracker is preferable when subject identity matters. Auto noise-profile selection assumes some quiet/noise-only audio frames. Spectral colour matching is global rather than spatially varying.

Dependencies: `reframe-core`, `reframe-frame`, `thiserror`, `rayon`, and `proptest` for tests, all already in the workspace. The FFT/STFT is implemented in-house, so no new dependency was added.
