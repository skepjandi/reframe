# CapCut Parity

> **Status: Research, first pass (2026-11-28).** The goal is a one-to-one match on CapCut's *features*. This page is the checklist. **Src** says how each row is known: **R** = read on 2026-11-28 from CapCut's own pages ([PC editor](https://www.capcut.com/resource/pc-professional-video-editor), [How to use CapCut](https://www.capcut.com/resource/how-to-use-capcut)) or the maintained [availability matrix](https://capcutguide.com/capcut-video-editor-features-guide) (updated 2026-11-24); **M** = from memory of the product, **to be verified** by the Phase 0 parity audit (walk the desktop and mobile apps control by control and turn each into a row). Nothing here was verified by running CapCut.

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

| Feature | Src | Phase | How we build it |
|---------|-----|-------|-----------------|
| Multi-track timeline: main track plus overlay tracks and audio tracks | R | 2 | `Timeline {main, overlay[], audio[]}` is implemented in `core` ([Project Format](./project-format.md)) |
| Import by drag and drop, file picker, project media pool | R | 2 | `media` probe; assets stored by relative path under `media/` |
| Split at playhead (CapCut: `Ctrl/Cmd+B`) | R | 2 | `SplitClip` operation |
| Delete left / delete right of the playhead, delete | R | 2 | Operations composed from split and remove |
| Trim by edge drag; ripple delete; gap close | M | 2 | `TrimClip`, `RemoveClip{ripple}` |
| Markers on the timeline | R | 2 | Marker list in the project, snapping targets |
| Freeze frame | R | 2 | A still clip generated from the source frame at `t` (cached image asset) |
| Reverse clip | R | 3 | Decode backward by GOP and cache; flag on `Clip` |
| Mirror (flip), rotate, crop, resize | R | 2 | Per-clip transform in the frame graph |
| Position, scale, rotation, opacity ("Transform") | R | 2 | Per-clip transform and opacity; keyframeable in Phase 3 |
| Canvas ratio presets (9:16, 16:9, 1:1, 4:5 and more) and canvas background (colour, blur, image) | M | 2 | `Canvas` in `core`; blurred-copy background in the compositor |
| Space to play, arrows to step frames, scrubbing | R | 2 | Audio-clock playback; `FrameRate::frame_index` stepping |
| Track magnet (main track closes gaps) and auto snapping | R | 2 | Main-track ripple rule; snap targets: clip edges, playhead, markers |
| Undo and redo | M | 2 | Operation history in `core` |
| Customizable keyboard shortcuts | R | 2 | Shortcut map in settings |
| Picture-in-picture, overlays | M | 2 | Overlay tracks |
| Compound clip / grouping | M | 3 | Nested timeline clip kind; flatten on export |
| Proxy mode and lower preview resolution | R | 2 | Proxy generation job in `media`; preview scale in `engine` |
| Hardware-acceleration toggle | R | 2 | Setting that selects hardware or software codec paths |
| Projects list, rename, duplicate, delete, autosave and recovery | M | 2 | Project folders; autosave journal ([Project Format](./project-format.md#history-and-autosave)) |
| Screen recorder, voice-over recorder, camera capture | M | 5 | Platform shims (ScreenCaptureKit, Media Projection, ReplayKit, etc.) `[INFERENCE]` |
| Teleprompter | M | 6 | Scrolling text panel over the camera preview |

## Speed, time and motion

| Feature | Src | Phase | How |
|---------|-----|-------|-----|
| Constant speed (slow motion, time-lapse), keep pitch | R | 3 | Per-clip rate; decoder skips or repeats; audio time-stretch ([Media Engine](./media-engine.md#audio)) |
| **Speed curve** with presets (bullet, montage, jump cut, hero time, flash in, flash out) and custom curves | R | 3 | Piecewise Bézier over source time, integrated to a time map; presets are our own data |
| Smooth slow motion by **optical flow** | R | 4 | Frame interpolation model on device ([AI Features](./ai-features.md)) |
| **Keyframes** for position, scale, rotation, opacity, plus audio volume and effect parameters | R | 3 | `KeyframeTrack` per property with eases; sampled in the frame graph |
| Camera-style motion ("AI movement": pan, zoom, shake) | R | 3 | Procedural keyframe presets (no AI needed) |
| Remove video flicker | R | 4 | Temporal deflicker filter |
| Stabilization | R | 4 | Motion estimation plus smoothing and warp ([AI Features](./ai-features.md#stabilization)) |
| Motion / camera **tracking** (face, body, hand; text or stickers follow a subject) | R | 4 | Tracker model gives a transform keyframe track for the attached clip |

## Visual: filters, colour, masks, keying

| Feature | Src | Phase | How |
|---------|-----|-------|-----|
| Filters (CapCut groups: mono, retro, style, food, night scene …) | R | 3 | LUT-based and shader looks; our own set; `.cube` LUT import |
| Adjustment: brightness, contrast, saturation, exposure, temperature, tint, highlights, shadows, sharpen, vignette, grain | R | 3 | Shader passes; parameters keyframeable |
| **HSL** and **curves** | R | 3 | Per-channel and luma curves in a shader; HSL qualifiers |
| Colour match / auto-adjust | M | 4 | Statistical transfer between clips |
| **Masks** (linear, mirror, circle, rectangle, heart, star, custom path), feather, invert, keyframes | R | 3 | Signed-distance masks in WGSL; path masks rasterized |
| **Blend modes** | R | 3 | Compositor blend equations |
| **Chroma key** (green screen) with intensity and shadow | R | 3 | Keying shader (distance in YCbCr/chroma, spill suppression) |
| **Auto cutout / background removal** for people and objects, one click | R | 4 | Segmentation model on device ([AI Features](./ai-features.md#cutout)) |
| Video effects (trending, nature, spark, love, lens, retro, distortion …) | R | 3 | Our own effect set as data plus WGSL shader; no scripts in projects |
| Body effects (axis rotation, lighting, love-struck …) | R | 4 | Need pose/segmentation; subset by feasibility |
| Relight | R | 4 | Normal/shading estimation model; only if a permissive model exists |
| Retouch (face smoothing and more) | M | 4 | Landmarks plus filters; face-model licence check |
| Transitions (CapCut categories: MG, blur, split, slide, mask …) | R | 3 | Two-input shaders with duration and ease; our own set |
| Animations in, out and loop for clips and text | R | 3 | Preset keyframe tracks |

## Text, captions, stickers

| Feature | Src | Phase | How |
|---------|-----|-------|-----|
| Text clips, fonts, colour, stroke, shadow, background, alignment, spacing | R | 2 | `cosmic-text` shaping drawn by `engine` ([Media Engine](./media-engine.md#text)) |
| Text presets, text effects, **text templates** | R | 3 | Our own presets as data |
| Stickers (static and animated) | R | 3 | Image/APNG/Lottie-like data assets; own set |
| **AI-generated stickers** | R | 6 | Needs a generative model; optional user-configured provider only ([AI Features](./ai-features.md#generative)) |
| **Auto captions**, 16+ languages, keyword highlight | R | 4 | Whisper-class model on device |
| Bilingual captions | R | 4 | Transcribe plus on-device translation model |
| Import captions: SRT, and LRC/ASS (CapCut Help text and pictures disagree on formats) | R | 4 | Parsers in `core`; export SRT too |
| **Auto lyrics** | R | 4 | Transcription with word timing over music (vocal isolation first) |
| Text-to-speech (CapCut: 1,000+ voices) | R | 4 | Local TTS models; voice count is not a goal |
| Voice cloning | R | 6 | Consent and licence heavy; only with a permissive model and explicit consent UX |

## Audio

| Feature | Src | Phase | How |
|---------|-----|-------|-----|
| Volume, fade in and out, per-clip gain, mute, extract audio from video | R | 2 | Mixer |
| Volume keyframes | R | 3 | Keyframe track |
| Waveforms on the timeline | M | 2 | Peaks computed once, cached |
| Voice-over recording | M | 5 | Platform capture via `cpal` where supported |
| **Loudness normalization** | R | 3 | EBU R128 measurement and gain |
| **Noise reduction** and **Enhance voice** (hum, echo, pops, mouth clicks) | R | 4 | RNN-based denoiser; dereverb model if one is permissive |
| **Vocal isolation** (keep or remove vocals) | R | 4 | Source-separation model; heavy on mobile |
| Voice changer / voice effects | M | 4 | Pitch and formant shift DSP plus presets |
| Beat detection and beat sync (markers on beats, auto cut to music) | M | 4 | Onset/tempo detection; marker generation |
| Music and sound-effect libraries | R | 6 | Our own bundled CC0/own set plus user folders; no CapCut library |
| Copyright check on export | R | — | **Not copied** (needs a rights database) |

## Automation

| Feature | Src | Phase | How |
|---------|-----|-------|-----|
| **Auto reframe** (follow the subject into a new aspect ratio) | R | 4 | Saliency/subject tracking producing crop keyframes |
| **AutoCut** (beat-aware automatic edit; rolled out unevenly in CapCut) | R | 4 | Beat map plus scene and speech cues |
| **Long video to shorts** | R | 4 | Transcript and scene segmentation to candidate clips |
| Script to video / AI video maker | R | 6 | Needs generative or stock sources; optional user-configured provider |
| AI upscaler | R | 4 | Super-resolution model on device |
| Avatars, AI video generation, AI images | R | 6 | Optional user-configured provider only |
| Templates: local use, create, share as files | R | 6 | Template = project plus replaceable slots, a plain file |

## Export and share

| Feature | Src | Phase | How |
|---------|-----|-------|-----|
| Resolution up to 4K (2K/4K "conditional" on device, source, plan) | R | 2 | Hardware encode where present; no plan gate |
| Frame rate up to 60 fps | R | 2 | Exact `FrameRate` |
| MP4 and MOV; codec and bitrate choice (H.264, HEVC) | R | 2 | `media` mux/encode; codec licensing note in [Media Engine](./media-engine.md#codecs-and-patents) |
| Export audio only: MP3, WAV, FLAC | R | 2 | FFmpeg encoders (LGPL set) |
| Cover frame and title before export | R | 2 | Metadata and a cover-frame picker |
| Export GIF | M | 3 | Palette-quantized encoder |
| Quick share to TikTok and YouTube | R | — | **Not copied.** Replaced by the OS share sheet (iOS, Android, macOS) and "reveal in folder" (desktop); no accounts ([Security](./security.md#network)) |
| Background export that survives app switching | M | 5 | iOS background tasks and Android foreground service `[INFERENCE]` |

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

The Phase 0 **parity audit** (roadmap) replaces every **M** with **R**, adds the controls we missed, and records the CapCut app version and platform each row was read from. Rows move to *Implemented* with a link to the crate, operation or shader as they land, and the PR that lands one updates this page.
