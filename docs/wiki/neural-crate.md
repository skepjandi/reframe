# Neural crate

> **Status: Implemented (transcription, voice activity, matting, optional denoise, model store).** Crate `reframe-neural` (`reframe_neural`). Everything here runs on the device with no network access: models are files on disk that the user (or `scripts/fetch-models.sh` at development time) puts there. Model choices follow [Model Research](./model-research.md); anything marked legally gated there is **not** implemented.

## Public API

| Module | Entry points |
|---|---|
| `models` | `Manifest` (parsed from `crates/neural/models.toml`), `ModelEntry`, `Notice`, `ModelStore::{open, open_with, status, verify, path, install_from_file, remove, list, attributions}`, `ModelStatus::{Missing, Installed, Corrupt}`. |
| `resample` | `downmix_mono`, `resample` (Hann-windowed sinc, any rate pair), `to_mono_16k`. |
| `vad` | `VoiceActivity` trait, `spans_from_probabilities` (hysteresis, min speech/silence, padding, merge), `VadConfig`, `SpeechSpan` (`Ticks`). |
| `transcribe` | `Transcriber` trait, `Segment`/`Word` (`Ticks`), `transcribe_audio` (VAD gating, window planning, timestamp offsetting), `words_from_tokens`, `to_captions(segments, language, keywords)` (segments to validated cues; optional case-insensitive keywords populate `CaptionStyle.highlight_words`). |
| `whisper` (feature `whisper`, default) | `WhisperTranscriber` (whisper.cpp via `whisper-rs`), `SileroVad` (Silero v6.2 through whisper.cpp's built-in VAD). |
| `matte` | `Matte` trait, `U2NetpMatte` (tract), `preprocess`, `postprocess`, `Alpha`, `apply_alpha`, `refine`, `TemporalSmoother`. |
| `faces` | `Faces::{load, find}` on MediaPipe's Face Landmarker, `Face { x, y, width, height, sure, open }`, `OPEN`. The largest five faces of a picture and how open their eyes are. It tells nobody who somebody is. Its model is offered like the others, for the suggestions of still images ([#121](https://github.com/skepjandi/reframe/issues/121); [measurement and licence](./model-research.md#6-face-hand-and-body-landmarks-and-detection)). |
| `denoise` | `Denoise` trait, `RnnoiseDenoise` (nnnoiseless). Off by default: nothing constructs it unless the caller opts in. |

All fallible functions return `NeuralError`; nothing panics on hostile input (empty, NaN/inf, truncated, huge).

### Model store

`models.toml` is plain data (id, feature, file, size, SHA-256, SPDX licence, licence URL, source URL, attribution, runtime, plus `[[notice]]` entries for components compiled into the binary). Manifest rules are checked on every parse: ids `[a-z0-9_-]{1,64}`, file names `[A-Za-z0-9._-]` with no leading dot and no `.part` suffix (so no path separators or traversal), size 1 B to 8 GiB, 64-char lower-case SHA-256, https URLs, unique ids and files.

`install_from_file(id, path)`: the source must be a regular file (symlinks refused), its size must equal the manifest size, and bytes are streamed into a private `<file>.<pid>.part` while hashed (reading at most size + 1 bytes, so a growing file is caught). Only a matching SHA-256 is `fsync`ed and renamed atomically over the final name; every failure removes the part file and leaves an existing installation untouched. `status` is cheap (existence and size; a symlink or directory at the destination is `Corrupt`); `verify` re-hashes. `attributions()` returns the About-screen text for installed models plus the notices.

The crate never downloads. The session collects a download at `part_path` and hands it over with `install_part`, which applies the same verification ([AI Features](./ai-features.md#model-manager)).

### Manifest contents

| id | Feature | File | Size | Licence | Runtime |
|---|---|---|---|---|---|
| `whisper-tiny-q5_1` | transcribe | `ggml-tiny-q5_1.bin` | 32,152,673 | MIT | whisper.cpp |
| `whisper-base-q5_1` | transcribe | `ggml-base-q5_1.bin` | 59,707,625 | MIT | whisper.cpp |
| `silero-vad-ggml` | voice-activity | `ggml-silero-v6.2.0.bin` | 885,098 | MIT | whisper.cpp |
| `u2netp` | matte | `u2netp.onnx` | 4,574,861 | Apache-2.0 | tract-onnx |
| `face-landmarker` | faces | `face_landmarker.task` | 3,758,596 | Apache-2.0 | tract-tflite |
| `kokoro-82m`, `kokoro-<voice>` (7) | speak | `kokoro-v1_0.pth`, `kokoro-*.bin` | 327,212,226 and 7 x 522,240 | Apache-2.0 | candle ([Generate Crate](./generate-crate.md)) |
| `flux-2-klein-4b-q4` | paint | `flux-2-klein-4b-Q4_0.gguf` | 2,460,378,560 | Apache-2.0 | candle |
| `qwen3-4b-q4` | paint | `Qwen3-4B-Q4_K_M.gguf` | 2,497,281,312 | Apache-2.0 | candle |
| `flux-2-small-decoder` | paint | `flux-2-small-decoder.safetensors` | 249,519,092 | Apache-2.0 | candle |
| `sam2-1-tiny-picture` | choose | `vision_encoder_fp16.onnx_data` | 67,005,504 | Apache-2.0 | tract-onnx |
| `sam2-1-tiny-picture-graph` | choose | `vision_encoder_fp16.onnx` | 314,925 | Apache-2.0 | tract-onnx |
| `sam2-1-tiny-choice` | choose | `prompt_encoder_mask_decoder_fp16.onnx_data` | 10,454,016 | Apache-2.0 | tract-onnx |
| `sam2-1-tiny-choice-graph` | choose | `prompt_encoder_mask_decoder_fp16.onnx` | 229,799 | Apache-2.0 | tract-onnx |
| `ppocr6-small-lines` | read | `ppocrv6-small-det.onnx` | 9,880,512 | Apache-2.0 | tract-onnx |
| `ppocr6-small-words` | read | `ppocrv6-small-rec.onnx` | 21,159,378 | Apache-2.0 | tract-onnx |
| `ppocr6-small-letters` | read | `ppocrv6-small-rec.yml` | 150,579 | Apache-2.0 | (the letters of the one above) |
| notice: RNNoise weights | denoise | compiled in | - | BSD-3-Clause | nnnoiseless |

The models for `speak` and `paint` are two `[[set]]` entries, `kokoro` and `flux-2-klein`: files that only work together, with the memory they need (`ModelSet::fits`).

SHA-256 values are in `models.toml`; those for whisper tiny/base and the Silero ggml file come from the research page, and the whisper-tiny, Silero and U2-Net-P files were re-hashed after download on 2026-11-28 (`scripts/fetch-models.sh` fails on any mismatch). U2-Net-P training data (DUTS) licence is UNVERIFIED in the research page; Whisper training data provenance is undisclosed.

### Features

- **Transcription.** `transcribe_audio(&dyn Transcriber, Option<&dyn VoiceActivity>, &Audio, ...)` mixes to mono, resamples to 16 kHz, optionally runs the VAD, pads and merges speech spans into windows (`GateConfig`: 200 ms pad, 600 ms merge gap), transcribes only those windows, shifts times back onto the clip timeline, and drops non-speech markers (`[BLANK_AUDIO]`, `(music)`). Silence therefore never reaches Whisper, which is where it hallucinates. `WhisperTranscriber` uses greedy decoding, no cross-window context, auto language detection when none is given, segments with no-speech probability above 0.6 are discarded, and word timings are built from token timestamps (centiseconds, mapped exactly to `Ticks` at 7,056,000 ticks per centisecond). Whisper word timestamps are approximate (research page).
- **Voice activity.** `SileroVad` returns one probability per 512-sample (32 ms) chunk; `spans_from_probabilities` follows Silero's reference hysteresis (threshold 0.5, negative threshold 0.35, 250 ms minimum speech, 100 ms minimum silence, 30 ms padding). For model-free detection see the energy detector in [`reframe-ai`](./ai-crate.md).
- **Matting.** `U2NetpMatte` follows rembg's recipe: RGB bilinearly resized to 320x320, divided by the image maximum, mean/std normalised, first network output min-max normalised and resized back to an 8-bit mask. `apply_alpha` multiplies a frame's straight alpha, `refine` is a contrast ramp for edge halos, and `TemporalSmoother` is an exponential filter for video that restarts at size changes or `reset()`.
- **Choosing** (`choose.rs`). `Chooser` is SAM 2.1 (tiny) in two halves: `look` reads a picture once in a square of 1024, `choose` answers for points and a frame with a square of 256 cells, above zero for the thing. The four files are one download; each graph finds its numbers beside it, so their names must stay. What becomes of an answer is in `crates/session/src/pick/` ([Stills](./stills.md#choosing-a-thing)).
- **Reading** (`read.rs`). `TextReader` is PP-OCRv6 (small): one network marks the lines in a copy with 1280 pixels, and each line, turned upright, is read by the other at a height of 48 pixels. 50 languages in Latin, Chinese and Japanese letters. The numbers are those of onnxruntime within 3e-5 (2026-12-27).
- **Denoise.** RNNoise through `nnnoiseless` at 48 kHz (resampled in and out), mono output, same duration. **Weights-provenance caveat:** upstream `xiph/rnnoise` issue #284 reports that the weight licence and training-data provenance are undocumented; distributions treat the weights as BSD-3 or CC0 but this is not confirmed. Hence it is opt-in only and shown as a notice on the About screen. The classical denoiser in `reframe-ai` is the default. Measured on a synthetic fixture: fan-like low-pass noise is reduced about 30x in RMS, while stationary full-band white noise is barely reduced (0.115 to 0.103 RMS), so it is a speech-in-ambient-noise tool, not a general one.

## Runtime decision (by evidence)

| Candidate | Result |
|---|---|
| `tract-onnx` 0.23.11 | Chosen for U2-Net-P: loads `u2netp.onnx` and runs it (test `u2netp_mattes_a_disc`); also runs a generic small ONNX model (`mnist-8.onnx`). Runs SAM 2.1 tiny in half precision with `with_ignore_output_shapes` and `with_ignore_value_info`, because the export names its batch; compared with onnxruntime in full precision, the picture differs by 1e-5 and the mask by 1.4e-4 at most (2026-12-27). **Fails on Silero VAD**: both `silero_vad.onnx` (v6.2) and `silero_vad_16k_op15.onnx` fail, with `Failed analyse for node #5 "If_0" If` (shape analysis of the `If` branches, even with `sr` pinned as a constant) and `Condition failed: then_body.output_fact == else_body.output_fact (1,128,F32 vs 1,128,1,F32)` respectively. |
| `whisper-rs` 0.16.0 | Chosen for Whisper **and** Silero: whisper.cpp already contains a ggml Silero implementation (`WhisperVadContext`), so no second runtime is needed. Builds offline here (vendored whisper.cpp via cmake; needs `cmake` and a C++ toolchain). Real transcription of a synthesised sentence and silence gating pass in `tests/real_models.rs`. |
| `ort` 2.0.0-rc | **Not added.** No model failed on tract that whisper.cpp could not cover, so the release-candidate dependency, the `cdn.pyke.io` binary download at build time and the missing Intel-Mac artifact (all in [Model Research](./model-research.md#11-rust-runtimes)) are avoided. Revisit when a needed model (BiRefNet, SAM 2, Depth Anything, Kokoro) exceeds tract's operator coverage (SAM 2.1 does not); the offline route is `ORT_LIB_PATH` with a vendored static library, and it needs the same kind of decision-log entry. |

Offline build story: all crates come from crates.io (vendorable with `cargo vendor`); whisper.cpp source ships inside `whisper-rs-sys`; no build script downloads anything. The only build requirements beyond Rust are `cmake` and a C++ compiler. Targets without them build with `--no-default-features` (the `whisper` feature off): `Transcriber`, `VoiceActivity`, matting, denoise and all glue still compile. iOS/Android cross-builds of `whisper-rs-sys` are untested here (the research page found no evidence either).

## Dependencies

Read on crates.io on 2026-11-28.

| Crate | Version | Licence | Total / recent downloads | Last release | Use |
|---|---|---|---|---|---|
| `tract-onnx` | 0.23.11 | MIT OR Apache-2.0 | 4.52M / 1.81M | 2026-11-27 | ONNX inference (matte) |
| `tract-tflite` | 0.23.12 | MIT OR Apache-2.0 | 95k / 37k | 2026-12-18 | the two networks for faces. Few users of its own, but part of the `tract` repository with the same authors and releases |
| `zip` (no default features) | 9 | MIT | see `reframe-update` | 2026-12 | the `.task` bundle is a ZIP file |
| `whisper-rs` (+ `whisper-rs-sys` 0.15.0, vendors whisper.cpp/ggml, MIT) | 0.16.0 | **Unlicense** (exception) | 2.31M / 1.26M | 2026-03-12 | Whisper, Silero VAD |
| `nnnoiseless` (default features off) | 0.5.2 | BSD-3-Clause | 1.24M / 427k | 2025-12-18 | RNNoise denoise |
| `sha2` | 0.11.2 | MIT OR Apache-2.0 | 1.32B / 430M | 2026-11-25 | model SHA-256 |
| `toml` | 1.2.3 | MIT OR Apache-2.0 | 1.21B / 347M | 2026-11-25 | manifest |

`sha2` 0.11 duplicates the 0.10 that `xtask` already uses (`cargo deny` warns about duplicate versions only); 0.10.9 dates from 2025, outside the 12-month release rule. `nnnoiseless` 0.5.2 was released 2025-12-18, inside the window. whisper-rs's repository moved to Codeberg (research page).

## Decision-log entry (for the lead to merge into the roadmap)

> **2026-11-28: add `whisper-rs` (Unlicense) and use whisper.cpp for speech-to-text and VAD.** `deny.toml` gains crate-scoped `[[licenses.exceptions]]` for `whisper-rs` and `whisper-rs-sys` only; the Unlicense is a public-domain dedication, permissive and compatible with closed-source distribution and the later open-source release, and the vendored whisper.cpp/ggml is MIT (its notice goes on the About screen with the model attributions). Exit plan: the `Transcriber` and `VoiceActivity` traits isolate the engine; a different Whisper runtime (candle, `ort`) replaces `whisper-rs` without touching callers. `ort` was **not** adopted (see Runtime decision above). `tract-onnx` is adopted for small ONNX models.

## Models for development

`scripts/fetch-models.sh [dir]` downloads the pinned files into `vendor/models/` (git-ignored) with `curl` over https, verifies each SHA-256 and deletes a download that does not match. It is a developer tool and never runs in the app. Its list: `ggml-tiny-q5_1.bin`, `ggml-silero-v6.2.0.bin`, `u2netp.onnx`, `face_landmarker.task` and `mnist-8.onnx` (a 26 KB ONNX test model from `onnx/models`, Apache-2.0, for the generic tract smoke test).

## Tests

- **Always run (hermetic):** manifest parsing and every validation rule, store behaviour (wrong hash, truncated, oversized, symlink, directory, corrupt, traversal manifests, atomic replacement, leftover `.part` files), resampling against analytic sines and aliasing rejection, VAD span post-processing against hand-computed sample positions, window planning, timestamp mapping, token-to-word grouping, `to_captions` validity, matting pre/post-processing, alpha compositing, temporal smoothing numbers, and `U2NetpMatte` end to end on a tiny ONNX graph written by the test itself (`src/testutil.rs`), plus `proptest` properties (never panic, bounded, sorted, valid cues).
- **Model-in-the-loop (`tests/real_models.rs`, `src/whisper.rs`):** run when files are in `vendor/models`, otherwise print `SKIPPED: ...` and pass. They cover Silero on a `say`-synthesised sentence between silences (and on silence and low noise), Whisper tiny transcribing a synthesised sentence with VAD gating and correct clip-timeline timestamps, no hallucination on 5 s of silence, language detection, U2-Net-P on a synthetic disc, tract on `mnist-8.onnx`, and the store accepting the real files. The `say` command is macOS only; the clip is generated into a temp directory at test time and never checked in.

Measured on 2026-11-28 with the models present (`cargo llvm-cov -p reframe-neural --summary-only`): 98.2% of lines (2,268 lines, 40 missed), 96.4% of regions, 94.8% of functions; 92 unit/property tests plus 6 model-in-the-loop tests (88 + 3 with `--no-default-features`). The lowest file is `whisper.rs` at 95.9% of lines (FFI glue, exercised only when the model files exist).

## Known limitations

- No mel front-end exists in this crate: whisper.cpp computes its own log-mel features internally, so a second implementation would be dead code.
- Whisper uses greedy decoding without beam search or cross-window text context; long speech is transcribed per VAD window.
- `whisper-rs` logs model loading to stderr (no logging backend feature is enabled).
- GPU backends (Metal, Core ML, Vulkan) are not enabled; CPU only. Mobile cross-compilation of whisper.cpp is untested.
- Per-frame video matting runs the model each frame (CPU tract); real-time is not claimed. Use `TemporalSmoother` on the masks.
- Legally gated items from the research page (Piper, stem separation, espeak-ng, RIFE/FILM weights, the MediaPipe `.task` files for hands and poses, Supertonic) are not implemented. BiRefNet, SAM 2, Depth Anything, Kokoro, DeepFilterNet and Bergamot are later slices.
