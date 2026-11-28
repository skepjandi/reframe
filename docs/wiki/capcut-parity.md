# CapCut Parity

> **Status: Research, first pass (2026-11-28); code audit 2026-11-29.** The goal is a one-to-one match on CapCut's *features*. This page is the checklist. **Src** says how each row is known: **R** = read on 2026-11-28 from CapCut's own pages ([PC editor](https://www.capcut.com/resource/pc-professional-video-editor), [How to use CapCut](https://www.capcut.com/resource/how-to-use-capcut)) or the maintained [availability matrix](https://capcutguide.com/capcut-video-editor-features-guide) (updated 2026-11-24); **M** = from memory of the product, **to be verified** by the Phase 0 parity audit (walk the desktop and mobile apps control by control and turn each into a row). Nothing here was verified by running CapCut.
>
> **Status column (added 2026-11-29, audited against the code on `main` at `e97cc17`):** every claim below was checked by reading the crates and their tests, not by trusting the other wiki pages. The statuses mean:
>
> - **Implemented** — complete in the crates, tested, and reachable *today through the CLI*, which is the only working front end. No row on this page claims UI: the Qt shell binds exactly one action, `Editor::newProject` (`crates/app/src/editor.rs`); `main.qml` reads only the project name, aspect, fps and duration from the snapshot. Everything else in `crates/app/qml` is unwired chrome exercised by the UI self-test.
> - **Backend-only** — complete and tested in the crates, but no front end reaches it, not even the CLI; you must call the crate API.
> - **Partial** — only part of the row exists; the cell says what is missing.
> - **Blocked** — needs something outside the code: a permissive model that does not exist yet, a legal/licence decision, or a platform shim not built.
> - **Not started** — no code.

## Audit summary (2026-11-29)

| Status | Rows |
|--------|------|
| Implemented | 39 |
| Backend-only | 16 |
| Partial | 8 |
| Blocked | 6 |
| Not started | 11 |
| **Total audited** | **80** |

**Verified on:** macOS arm64 (Apple silicon) only — that is where every check recorded in this wiki and the commit history was run. Android emulator and iOS simulator runs are the `--selftest` window-load check only (`scripts/android-run-selftest.sh`, `scripts/ios-run-selftest.sh`: `main.qml` loads, then quits, with no QML errors). No Windows or Linux build has been run; the CI workflow is written but unproven ([Roadmap](./roadmap.md)). Hardware video encode is VideoToolbox (macOS); other platforms get the software path. The CPU compositor is the only render path; no GPU preview path exists yet.

**What remains for one-to-one parity:**

1. **A working editor front end.** The single biggest gap. `crates/app` is a component library, shell chrome and a scripted UI self-test; the only bound action is project creation. Every row marked Implemented or Backend-only — timeline editing, playback, panels, filters, export — needs QML wiring before a user can touch it.
2. **Features with no code at all:** teleprompter; customizable keyboard shortcuts; screen recorder and camera capture; bilingual captions (on-device translation); auto lyrics; text-to-speech; vocal isolation; body effects; music/SFX asset library; script to video; the OS share-sheet replacement for quick share; background export.
3. **Blocked on external decisions:** relight, retouch, voice cloning, AI-generated stickers, avatars/AI video/AI images (each needs a permissive on-device model or a user-configured provider design, and consent UX for cloning); copyright check needs a rights database (deliberate non-goal).
4. **Backend integration gaps:** the `noise_reduction`, `enhance_voice` and `vocal_isolation` clip flags are not applied by the render path (`crates/render/src/audio.rs` says so explicitly); optical-flow interpolation is not wired into slow motion; deflicker, stabilization, tracking, colour match, auto reframe, the AutoCut/shorts planners, the upscaler and the matte have no caller; RNNoise is off by default over weights-licence provenance (`crates/neural/models.toml`).
5. **Assets:** only fonts and icons are vendored. No sticker set, no bundled music/SFX, no template pack, no LUT pack.
6. **Models are not shipped:** Whisper, Silero VAD and U2-Net-P must be installed by hand (`scripts/fetch-models.sh`, SHA-256 pinned in `crates/neural/models.toml`); the shipping decision is open.
7. **Platforms:** Windows and Linux unverified; hardware encoders beyond macOS not wired; mobile runs are window-load checks, not editing sessions.

## What "one to one" means

- **Parity of capability, not of assets.** CapCut's fonts, effects, transitions packs, stickers, music, templates and stock footage are proprietary or licensed to ByteDance. We do not copy them, re-create their exact look from screenshots, or use CapCut or TikTok branding. We ship our own, redistributable assets (OFL fonts, CC0/own-made effects and sounds), each with a provenance record ([AGENTS.md](../../AGENTS.md#dependencies)). The *kinds* of asset exist (effects, transitions, filters, stickers, text presets) so the editor is not empty.
- **Parity per platform.** CapCut's Mobile, Desktop and Web are three different editors with different feature sets ([matrix](https://capcutguide.com/capcut-video-editor-features-guide)). We build the **union**, reachable on every platform, with layouts adapted to the device.
- **No gating.** No plans, credits, watermark or region locks. Features that CapCut gates behind Pro (vocal isolation, camera tracking, auto reframe, AI movement, bilingual captions) are ordinary features here, running on the device.

## Phases used below

| Phase | Name | See |
|-------|------|-----|
| 2 | Core editor | [Roadmap](./roadmap.md#phase-2-core-editor) |
| 3 | Creative toolkit | [Roadmap](./roadmap.md#phase-3-creative-toolkit) |
| 4 | On-device AI | [Roadmap](./roadmap.md#phase-4-on-device-ai) |
| 5 | Mobile completeness | [Roadmap](./roadmap.md#phase-5-mobile-completeness) |
| 6 | Ecosystem | [Roadmap](./roadmap.md#phase-6-ecosystem) |

## Editing basics

| Feature | Src | Phase | How we build it | Status |
|---------|-----|-------|-----------------|--------|
| Multi-track timeline: main track plus overlay tracks and audio tracks | R | 2 | `Timeline {main, overlay[], audio[]}` is implemented in `core` ([Project Format](./project-format.md)) | **Implemented** — `core` `Timeline`, ops `add_track`/`remove_track`/`reorder_track` (`crates/core/src/op.rs`); `crates/core/tests/ops_structure.rs` |
| Import by drag and drop, file picker, project media pool | R | 2 | `media` probe; assets stored by relative path under `media/` | **Partial** — probe, `ImportAsset` op, `ProjectStore::import_media` and CLI `import` work and are tested (`crates/media/tests/probe.rs`, `hostile.rs`); drag-and-drop, file picker and a media-pool panel are UI and nothing UI is wired |
| Split at playhead (CapCut: `Ctrl/Cmd+B`) | R | 2 | `SplitClip` operation | **Implemented** — op `split_clip`; `crates/core/tests/ops_structure.rs` |
| Delete left / delete right of the playhead, delete | R | 2 | Operations composed from split and remove | **Implemented** — `Batch` of `split_clip` + `delete_clip` (`MAX_BATCH` guards size); `crates/core/tests/ops_structure.rs` |
| Trim by edge drag; ripple delete; gap close | M | 2 | `TrimClip`, `RemoveClip{ripple}` | **Implemented** — ops `trim_clip {edge, delta, ripple}` and `delete_clip {ripple}`; magnetic main track closes gaps; `crates/core/tests/ops_structure.rs` |
| Markers on the timeline | R | 2 | Marker list in the project, snapping targets | **Implemented** — ops `add_marker`/`move_marker`/`remove_marker`; snap targets in `crates/core/src/snap.rs`; `crates/core/tests/snap.rs`, `ops_structure.rs` |
| Freeze frame | R | 2 | A still clip generated from the source frame at `t` (cached image asset) | **Implemented** — op `freeze` splits and holds one source time; `crates/render/tests/graph.rs` (`speed_reverse_and_freeze_pick_the_right_source_frames`) |
| Reverse clip | R | 3 | Decode backward by GOP and cache; flag on `Clip` | **Implemented** — op `reverse`; video plays backwards through seek-and-decode random access (`media` `VideoDecoder::frame_at`, not a GOP-backward decoder), audio reversed in `crates/render/src/audio.rs`; `crates/render/tests/graph.rs`, `audio.rs` |
| Mirror (flip), rotate, crop, resize | R | 2 | Per-clip transform in the frame graph | **Implemented** — `SetTransform`/`SetCrop` on `Transform`/`CropRect` (`crates/core/src/visual.rs`), `engine` transform/resize; `crates/render/tests/graph.rs` (`position_flip_and_half_turn_move_the_marker_exactly`, `crop_trims_and_refits`) |
| Position, scale, rotation, opacity ("Transform") | R | 2 | Per-clip transform and opacity; keyframeable in Phase 3 | **Implemented** — ops `set_transform`/`set_opacity`, keyframeable (see keyframes row); `crates/render/tests/graph.rs` |
| Canvas ratio presets (9:16, 16:9, 1:1, 4:5 and more) and canvas background (colour, blur, image) | M | 2 | `Canvas` in `core`; blurred-copy background in the compositor | **Implemented** — `core` `AspectPreset` (8 named: 9:16, 16:9, 1:1, 4:5, 4:3, 3:4, 21:9, 2.35:1) and `Background` solid/blur-main/image (`crates/core/src/canvas.rs`), `engine` `background.rs`; tests in `canvas.rs`, `crates/engine/tests/pipeline.rs`, `crates/render/tests/graph.rs` |
| Space to play, arrows to step frames, scrubbing | R | 2 | Audio-clock playback; `FrameRate::frame_index` stepping | **Backend-only** — `audio` `Player`/clock (`crates/audio/src/playback/`, real `cpal` behind the `device` feature) with `crates/audio/tests/pipeline.rs` and `render` `frame_for_clock`; no app player and no CLI playback exist |
| Track magnet (main track closes gaps) and auto snapping | R | 2 | Main-track ripple rule; snap targets: clip edges, playhead, markers | **Implemented** — op `set_magnet`; `crates/core/src/snap.rs` snaps to clip edges, markers and the playhead; `crates/core/tests/snap.rs`, `ops_structure.rs` |
| Undo and redo | M | 2 | Operation history in `core` | **Backend-only** — `core` history and `ProjectStore::undo/redo` are complete and tested (`crates/core/src/history.rs`, `store.rs`, `crates/core/tests/history.rs`, `store.rs`); the CLI applies ops as one step and replays the journal (`recover`) but has no undo command |
| Customizable keyboard shortcuts | R | 2 | Shortcut map in settings | **Not started** — `ShortcutSheet.qml` displays a fixed list; there is no settings store, no rebinding, and no actions to bind |
| Picture-in-picture, overlays | M | 2 | Overlay tracks | **Implemented** — overlay tracks plus transform; `crates/render/tests/graph.rs` (`overlay_tracks_stack_top_down_in_vector_order`) |
| Compound clip / grouping | M | 3 | Nested timeline clip kind; flatten on export | **Implemented** — ops `create_compound`/`ungroup`; the renderer recurses into the nested timeline; `crates/core/tests/ops_compose.rs`, `crates/render/tests/graph.rs` |
| Proxy mode and lower preview resolution | R | 2 | Proxy generation job in `media`; preview scale in `engine` | **Backend-only** — proxy generation in `crates/media/src/proxy.rs` (`crates/media/tests/proxy.rs`) and `RenderOptions {use_proxies, preview_scale}`; CLI `frame --scale` covers preview scale, but no front end or command generates proxies |
| Hardware-acceleration toggle | R | 2 | Setting that selects hardware or software codec paths | **Implemented** — `media` `HwPolicy` (Auto/Off/Required): `h264_videotoolbox`/`hevc_videotoolbox` on macOS, `libopenh264` software otherwise (`crates/media/src/encode.rs`); CLI `export --software`; `crates/media/tests/export.rs`. Hardware verified on macOS only |
| Projects list, rename, duplicate, delete, autosave and recovery | M | 2 | Project folders; autosave journal ([Project Format](./project-format.md#history-and-autosave)) | **Partial** — autosave journal, `reframe recover` and the `rename_project` op exist (`crates/core/src/journal.rs`, `store.rs`; `crates/core/tests/store.rs`); project list, duplicate and delete are not built anywhere |
| Screen recorder, voice-over recorder, camera capture | M | 5 | Platform shims (ScreenCaptureKit, Media Projection, ReplayKit, etc.) `[INFERENCE]` | **Partial** — voice-over `Recorder` exists with `cpal` input behind the `device` feature and is tested against a fake backend (`crates/audio/src/playback/recorder.rs`, `crates/audio/tests/pipeline.rs`); screen and camera capture shims are not started |
| Teleprompter | M | 6 | Scrolling text panel over the camera preview | **Not started** |

## Speed, time and motion

| Feature | Src | Phase | How | Status |
|---------|-----|-------|-----|--------|
| Constant speed (slow motion, time-lapse), keep pitch | R | 3 | Per-clip rate; decoder skips or repeats; audio time-stretch ([Media Engine](./media-engine.md#audio)) | **Implemented** — op `set_speed`; pitch-preserving WSOLA stretch for 0.25–4×, varispeed outside that range (`crates/audio/src/stretch.rs`, `crates/render/src/audio.rs`); `crates/render/tests/audio.rs` (`double_speed_keeps_pitch_and_halves_the_length`) |
| **Speed curve** with presets (bullet, montage, jump cut, hero time, flash in, flash out) and custom curves | R | 3 | Piecewise Bézier over source time, integrated to a time map; presets are our own data | **Implemented** — op `set_speed_curve`; `SpeedCurve` with Hermite handles and an exact integer integral, plus 6 own presets `montage`/`hero`/`bullet`/`jump_cut`/`flash_in`/`flash_out` (`crates/core/src/speed.rs`); tests in `speed.rs`, `crates/render/tests/graph.rs` |
| Smooth slow motion by **optical flow** | R | 4 | Frame interpolation model on device ([AI Features](./ai-features.md)) | **Backend-only** — `ai` Horn–Schunck pyramid flow (`crates/ai/src/flow.rs`) and occlusion-aware interpolation (`interp.rs`), tested inline; not wired into the speed path |
| **Keyframes** for position, scale, rotation, opacity, plus audio volume and effect parameters | R | 3 | `KeyframeTrack` per property with eases; sampled in the frame graph | **Implemented** — ops `set_keyframe`/`remove_keyframe`; paths cover transform, opacity, `audio.volume`, `adjust.*`, `effect.<uid>.<param>` and `mask.feather` (`crates/core/src/property.rs`, `keyframe.rs`, both with inline tests); `crates/render/tests/graph.rs` (`keyframed_opacity_at_start_middle_and_end`, `keyframed_effect_parameters_are_sampled`) |
| Camera-style motion ("AI movement": pan, zoom, shake) | R | 3 | Procedural keyframe presets (no AI needed) | **Partial** — no preset catalog produces camera-move keyframe tracks; the nearest built pieces are the fx effects `shake` and `pulse` (per-frame distortions, `crates/fx/src/effects/distort.rs`), which are not keyframe tracks |
| Remove video flicker | R | 4 | Temporal deflicker filter | **Backend-only** — `crates/ai/src/deflicker.rs`, tested inline; not an fx effect and not applied by the render path |
| Stabilization | R | 4 | Motion estimation plus smoothing and warp ([AI Features](./ai-features.md#stabilization)) | **Backend-only** — `crates/ai/src/stabilize.rs` + `motion.rs` (global motion, Gaussian/L1 path smoothing, compensating transforms), tested inline; no consumer applies the result |
| Motion / camera **tracking** (face, body, hand; text or stickers follow a subject) | R | 4 | Tracker model gives a transform keyframe track for the attached clip | **Backend-only** — `crates/ai/src/track.rs` (pyramidal LK + RANSAC similarity + NCC drift check) and `lk.rs`, tested inline; no op or front end attaches a track to a clip. Face/body/hand-specific trackers are not built |

## Visual: filters, colour, masks, keying

| Feature | Src | Phase | How | Status |
|---------|-----|-------|-----|--------|
| Filters (CapCut groups: mono, retro, style, food, night scene …) | R | 3 | LUT-based and shader looks; our own set; `.cube` LUT import | **Implemented** — 35 own filters in 8 own categories (`crates/fx/src/filters.rs`), op `set_filter`; `.cube` parsing in `crates/fx/src/lut.rs`; registry↔wiki lock in `crates/fx/tests/wiki_tables.rs`; applied in `crates/render/tests/graph.rs` |
| Adjustment: brightness, contrast, saturation, exposure, temperature, tint, highlights, shadows, sharpen, vignette, grain | R | 3 | Shader passes; parameters keyframeable | **Implemented** — 16 parameters (`ADJUSTMENT_PARAMS`, `crates/fx/src/adjust.rs`), op `set_adjustment`, keyframeable; `crates/render/tests/graph.rs` (`adjustments_follow_the_slider_scale`, `keyframed_adjustment_interpolates`) |
| **HSL** and **curves** | R | 3 | Per-channel and luma curves in a shader; HSL qualifiers | **Implemented** — `crates/fx/src/hsl.rs` (8 bands) and `curves.rs`; per-clip `Adjustments {hsl, curves}` (`crates/core/src/visual.rs`) applied as one fx `Look` in the renderer; `crates/render/tests/graph.rs` |
| Colour match / auto-adjust | M | 4 | Statistical transfer between clips | **Backend-only** — `crates/ai/src/colormatch.rs` (Reinhard Lab transfer + per-channel histogram matching), tested inline; no front end |
| **Masks** (linear, mirror, circle, rectangle, heart, star, custom path), feather, invert, keyframes | R | 3 | Signed-distance masks in WGSL; path masks rasterized | **Implemented** — `MaskShape` linear/mirror/circle/rectangle/heart/star/path with feather, invert, expansion (`crates/core/src/visual.rs`); `engine` `mask.rs` (CPU signed-distance, not WGSL — there is no GPU path yet); keyframable `mask.feather`; `crates/render/tests/graph.rs` (`masks_hide_and_reveal`, `keyframed_mask_feather_changes_over_time`) |
| **Blend modes** | R | 3 | Compositor blend equations | **Implemented** — 17 modes (`crates/core/src/visual.rs`), `engine` `blend.rs`; `crates/render/tests/graph.rs` (`opacity_and_blend_modes_composite_over_the_backdrop`) |
| **Chroma key** (green screen) with intensity and shadow | R | 3 | Keying shader (distance in YCbCr/chroma, spill suppression) | **Implemented** — `ChromaKey {color, intensity, shadow}` op `set_chroma_key`; `engine` `chroma.rs`; `crates/engine/tests/pipeline.rs` (`green_screen_composite…`), `crates/render/tests/graph.rs` |
| **Auto cutout / background removal** for people and objects, one click | R | 4 | Segmentation model on device ([AI Features](./ai-features.md#cutout)) | **Backend-only** — `neural` U2-Net-P matte through tract-onnx (`crates/neural/src/matte.rs`, permissive Apache-2.0 model, user-installed); model-in-loop test `crates/neural/tests/real_models.rs` runs only with `vendor/models` present; no render/export wiring and no front end |
| Video effects (trending, nature, spark, love, lens, retro, distortion …) | R | 3 | Our own effect set as data plus WGSL shader; no scripts in projects | **Implemented** — 47 own effects (`crates/fx/src/effects/`: blur, distort, colour, stylize, glitch, light, particles), ops `add_effect`/`update_effect`/`remove_effect`/`reorder_effect`; `crates/fx/tests/properties.rs`, `crates/render/tests/graph.rs` (`effects_run_in_order_with_their_parameters`) |
| Body effects (axis rotation, lighting, love-struck …) | R | 4 | Need pose/segmentation; subset by feasibility | **Not started** — needs pose/segmentation; nothing built |
| Relight | R | 4 | Normal/shading estimation model; only if a permissive model exists | **Blocked** — no permissive on-device relight model has been found; nothing built |
| Retouch (face smoothing and more) | M | 4 | Landmarks plus filters; face-model licence check | **Blocked** — needs a vetted permissive face-landmark model and a licence decision; nothing built |
| Transitions (CapCut categories: MG, blur, split, slide, mask …) | R | 3 | Two-input shaders with duration and ease; our own set | **Implemented** — 33 kinds incl. fades, dips, slides, pushes, wipes, iris, clock, zoom, blur dissolve, glitch slice, barn doors, checkerboard, luma (`crates/engine/src/transition.rs`), op `set_transition`; `crates/engine/tests/pipeline.rs`, `crates/render/tests/graph.rs` (`every_engine_transition_resolves_by_name`) |
| Animations in, out and loop for clips and text | R | 3 | Preset keyframe tracks | **Implemented** — 8 in/out + 6 loop clip presets (`crates/render/src/anim.rs`), op `set_animation`; text has its own effects (`crates/fx/src/text/anim.rs`); `crates/render/tests/graph.rs` (`in_and_out_animations_move_and_fade`, `loop_animation_repeats`) |

## Text, captions, stickers

| Feature | Src | Phase | How | Status |
|---------|-----|-------|-----|--------|
| Text clips, fonts, colour, stroke, shadow, background, alignment, spacing | R | 2 | `cosmic-text` shaping drawn by `engine` ([Media Engine](./media-engine.md#text)) | **Implemented** — `core` `TextContent` with ops `add_text`/`update_text`, cosmic-text shaping and raster in `crates/fx/src/text/` (drawn by `render`, not `engine`); `crates/fx/tests/text.rs`, `crates/render/tests/graph.rs` (`text_clips_draw_centred_text`) |
| Text presets, text effects, **text templates** | R | 3 | Our own presets as data | **Implemented** — 20+ presets and text effects (`crates/fx/src/text/presets.rs`, `anim.rs`); registry↔wiki lock in `crates/fx/tests/wiki_tables.rs` |
| Stickers (static and animated) | R | 3 | Image/APNG/Lottie-like data assets; own set | **Implemented** — op `add_sticker`; PNG/JPEG stills and APNG/GIF/WebP animation (`crates/media/src/picture.rs`); `crates/media/tests/image.rs`, `crates/render/tests/graph.rs`. No Lottie (vector) support; no bundled sticker set yet |
| **AI-generated stickers** | R | 6 | Needs a generative model; optional user-configured provider only ([AI Features](./ai-features.md#generative)) | **Blocked** — no permissive on-device generative model; the user-configured provider design is not built |
| **Auto captions**, 16+ languages, keyword highlight | R | 4 | Whisper-class model on device | **Partial** — the pipeline is real: Silero VAD + whisper.cpp with word timing, converted to cues (`crates/neural/src/whisper.rs`, `transcribe.rs`; language count depends on the installed Whisper model); the model-in-loop test `crates/neural/tests/real_whisper.rs` runs only with `vendor/models` present. Missing: keyword highlight, any front end, and a shipping decision for the model |
| Bilingual captions | R | 4 | Transcribe plus on-device translation model | **Not started** — the cue model permits overlapping tracks (`crates/core/src/caption.rs`), but no translation code exists |
| Import captions: SRT, and LRC/ASS (CapCut Help text and pictures disagree on formats) | R | 4 | Parsers in `core`; export SRT too | **Implemented** — SRT, WebVTT, LRC and ASS parse and write (`crates/core/src/caption_io.rs`); CLI `captions import/export` (`crates/cli/src/main.rs`); inline tests in `caption_io.rs` plus `crates/cli/tests/cli.rs` |
| **Auto lyrics** | R | 4 | Transcription with word timing over music (vocal isolation first) | **Not started** — word-timed transcription exists; vocal isolation (the prerequisite) does not |
| Text-to-speech (CapCut: 1,000+ voices) | R | 4 | Local TTS models; voice count is not a goal | **Not started** |
| Voice cloning | R | 6 | Consent and licence heavy; only with a permissive model and explicit consent UX | **Blocked** — licence/consent-heavy and no permissive model vetted; nothing built |

## Audio

| Feature | Src | Phase | How | Status |
|---------|-----|-------|-----|--------|
| Volume, fade in and out, per-clip gain, mute, extract audio from video | R | 2 | Mixer | **Implemented** — `AudioProps` (gain, pan, mute, fades), ops `set_audio_props`/`extract_audio`; `crates/render/tests/audio.rs` |
| Volume keyframes | R | 3 | Keyframe track | **Implemented** — `audio.volume` property path (`crates/core/src/property.rs`); `crates/render/tests/audio.rs` (`keyframed_volume_follows_the_curve_in_decibels`) |
| Waveforms on the timeline | M | 2 | Peaks computed once, cached | **Backend-only** — peak pyramid (`crates/audio/src/peaks.rs`) and cached `track_waveforms` under `cache/waveforms/` (`crates/render/src/timeline_media.rs`); `crates/render/tests/timeline.rs`; no UI draws them |
| Voice-over recording | M | 5 | Platform capture via `cpal` where supported | **Backend-only** — `Recorder` with `cpal` input behind the `device` feature (`crates/audio/src/playback/recorder.rs`, `device.rs`); `crates/audio/tests/pipeline.rs` (`record_normalize_and_draw_a_voice_over`); no UI or CLI |
| **Loudness normalization** | R | 3 | EBU R128 measurement and gain | **Implemented** — BS.1770-4/R128 in-house measurement (`crates/audio/src/loudness.rs`); per-clip flag plus CLI `export --normalize` (`crates/render/src/audio.rs`); `crates/render/tests/audio.rs` (`loudness_normalize_targets_minus_14_lufs`) |
| **Noise reduction** and **Enhance voice** (hum, echo, pops, mouth clicks) | R | 4 | RNN-based denoiser; dereverb model if one is permissive | **Partial** — model-free chains exist and are tested (noise, hum removal, de-click, de-reverb, voice enhance: `crates/ai/src/audio.rs`); the RNNoise path is optional and off by default over weights-licence provenance (`crates/neural/src/denoise.rs`, notice in `crates/neural/models.toml`); the `noise_reduction`/`enhance_voice` clip flags are not applied by the render path |
| **Vocal isolation** (keep or remove vocals) | R | 4 | Source-separation model; heavy on mobile | **Not started** — the `AudioProps.vocal_isolation` flag exists, but `crates/render/src/audio.rs` explicitly does not apply it; no separation model or code |
| Voice changer / voice effects | M | 4 | Pitch and formant shift DSP plus presets | **Implemented** — 7 presets (chipmunk, deep, robot, echo, telephone, megaphone, cave) in `crates/audio/src/voice.rs`, applied from `AudioProps.voice_effect` on export; `crates/render/tests/audio.rs` (`voice_effects_change_the_sound_and_unknown_ones_fail`) |
| Beat detection and beat sync (markers on beats, auto cut to music) | M | 4 | Onset/tempo detection; marker generation | **Backend-only** — onset/tempo/beat detection with refined beat times (`crates/ai/src/beat.rs`, tested inline); markers can be placed by ops, but no front end runs detection |
| Music and sound-effect libraries | R | 6 | Our own bundled CC0/own set plus user folders; no CapCut library | **Not started** — no bundled audio assets exist (fonts and icons only); `import` accepts user audio files but there is no library panel or pack |
| Copyright check on export | R | — | **Not copied** (needs a rights database) | **Blocked** — needs a rights database; deliberately not copied (non-goals below) |

## Automation

| Feature | Src | Phase | How | Status |
|---------|-----|-------|-----|--------|
| **Auto reframe** (follow the subject into a new aspect ratio) | R | 4 | Saliency/subject tracking producing crop keyframes | **Backend-only** — `crates/ai/src/reframe.rs` + `saliency.rs` (smoothed, clamped crop path), tested inline; no consumer turns it into keyframes or ops |
| **AutoCut** (beat-aware automatic edit; rolled out unevenly in CapCut) | R | 4 | Beat map plus scene and speech cues | **Backend-only** — planners `autocut_to_beats` and `remove_silences` produce operation data (`crates/ai/src/planner.rs`, tested inline); no front end |
| Long video to shorts | R | 4 | Transcript and scene segmentation to candidate clips | **Backend-only** — `shorts_candidates` (`crates/ai/src/planner.rs`) over shot-cut detection (`crates/ai/src/scene.rs`), tested inline; no front end |
| Script to video / AI video maker | R | 6 | Needs generative or stock sources; optional user-configured provider | **Not started** — needs generative or stock sources; nothing built |
| AI upscaler | R | 4 | Super-resolution model on device | **Backend-only** — `crates/ai/src/upscale.rs` is Lanczos-3 + edge-aware sharpening (classical, not a learned model), tested inline; not wired into export |
| Avatars, AI video generation, AI images | R | 6 | Optional user-configured provider only | **Blocked** — no permissive local generative video/image model exists; the user-configured provider design is not built |
| Templates: local use, create, share as files | R | 6 | Template = project plus replaceable slots, a plain file | **Implemented** — `core` `Template` with slot fills, op `apply_template` (`crates/core/src/template.rs`); `crates/core/tests/ops_compose.rs`; a template is a plain operation file, so the CLI applies and shares it |

## Export and share

| Feature | Src | Phase | How | Status |
|---------|-----|-------|-----|--------|
| Resolution up to 4K (2K/4K "conditional" on device, source, plan) | R | 2 | Hardware encode where present; no plan gate | **Implemented** — no resolution cap; CLI `export --size` (`crates/render/src/export.rs`); `crates/render/tests/export.rs` (`another_resolution_resizes_the_full_scale_frame`) |
| Frame rate up to 60 fps | R | 2 | Exact `FrameRate` | **Implemented** — exact `FrameRate`, CLI `export --fps`; `crates/render/tests/export.rs` (`another_frame_rate_samples_the_timeline_at_that_rate`) |
| MP4 and MOV; codec and bitrate choice (H.264, HEVC) | R | 2 | `media` mux/encode; codec licensing note in [Media Engine](./media-engine.md#codecs-and-patents) | **Partial** — 11 CLI presets cover MP4 (H.264/HEVC), WebM (VP9/AV1), MKV (FFV1) (`crates/render/src/export.rs`); MOV muxes and encodes at the `media` layer (`crates/media/tests/export.rs`) but has no preset or CLI path; bitrate/CRF choice exists as `media::RateControl` but not as a CLI flag; HEVC is hardware-only (software HEVC encoders are GPL — roadmap decision log) |
| Export audio only: MP3, WAV, FLAC | R | 2 | FFmpeg encoders (LGPL set) | **Implemented** — MP3, WAV, FLAC plus M4A and Ogg presets (`crates/render/src/export.rs`); `crates/media/tests/audio.rs`, `crates/cli/tests/render.rs` |
| Cover frame and title before export | R | 2 | Metadata and a cover-frame picker | **Partial** — `title` metadata is written by the encoder (`crates/media/src/encode.rs`); cover-frame picking is not built |
| Export GIF | M | 3 | Palette-quantized encoder | **Implemented** — palette-quantized, dithered GIF encoder (`crates/media/src/gif.rs`), CLI preset `gif`; `crates/media/tests/gif.rs`, `crates/render/tests/export.rs` |
| Quick share to TikTok and YouTube | R | — | **Not copied.** Replaced by the OS share sheet (iOS, Android, macOS) and "reveal in folder" (desktop); no accounts ([Security](./security.md#network)) | **Not started** — deliberate non-goal; the OS share-sheet replacement itself is not implemented either |
| Background export that survives app switching | M | 5 | iOS background tasks and Android foreground service `[INFERENCE]` | **Not started** — no platform background-task shims |

## Deliberate non-goals

| CapCut feature | Why not |
|----------------|---------|
| CapCut account, Pro subscription, AI credits | We have no server and no billing ([AGENTS.md](../../AGENTS.md#architecture-invariants)) |
| Cloud Space and cross-device cloud projects | Projects are folders; sync with iCloud Drive, Syncthing, a NAS, git. Revisit as an optional, user-hosted backend |
| Community templates and the TikTok template-link flow | Needs a platform and a catalog. Local, file-based templates instead |
| CapCut's stock library, GIPHY integration, trending-effect catalog | Licensed to others. We ship our own set and read from the user's folders; optional user-chosen open sources (Freesound, Openverse) are a Phase 6 question |
| Copyright check | Needs a rights database |
| Quick-share into TikTok or YouTube accounts | Needs accounts and OAuth apps; the OS share sheet covers it |

## How this page stays true

The Phase 0 **parity audit** (roadmap) replaces every **M** with **R**, adds the controls we missed, and records the CapCut app version and platform each row was read from. The **Status** column was added on 2026-11-29 by walking every row against the code on `main` (`e97cc17`): each Implemented and Backend-only claim names the crate, the operation or registry id, and a test; UI is claimed nowhere because `crates/app` binds only `Editor::newProject` (`crates/app/src/editor.rs`) and `main.qml` reads only the snapshot's name, aspect, fps and duration. The PR that lands a feature updates its row, and the PR that lands one updates this page.
