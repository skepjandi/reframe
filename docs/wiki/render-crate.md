# Render crate (`reframe-render`)

> **Status: implemented and tested** (`crates/render`, package `reframe-render`; the `reframe render` and `reframe export` commands in `crates/cli`). It is the integration crate: it joins `reframe-core` (the project), `reframe-media` (decode, encode), `reframe-engine` (compositing), `reframe-fx` (grading, effects, text) and `reframe-audio` (mixing) so that **one function turns a project and a time into a picture and one export path writes those pictures** ([invariant 6](../../AGENTS.md): preview and export share one render path). Run on macOS arm64 only; like `reframe-media` it links the vendored FFmpeg, so it is a workspace member but not a default member (build it with `cargo xtask ffmpeg` first, see [Media Crate](./media-crate.md)).

## Public API

```rust
let renderer = Renderer::new(project_root, RenderOptions { preview_scale, use_proxies, hardware })?;
renderer.render_frame(&project, t: Ticks) -> Result<Frame>           // the one frame graph
renderer.frame_for_clock(&project, clock: Ticks) -> Result<RenderedFrame { index, time, frame }>
renderer.render_frame_with(&project, t, Quality { scale, use_proxies }) / decode_ahead(&project, t, quality)
renderer.canvas_size(&project) / cache_stats() / clear_caches() / counters() / release_memory()

renderer.audio_plan(&project, MixOptions { sample_rate, channels }) -> AudioPlan   // .mix(range) -> Audio
renderer.audio_mix(&project, range) -> Result<Audio>                 // 48 kHz stereo
renderer.live_audio(&project, &sound_cache) -> Result<Mixer>          // for playback, see Audio

renderer.clip_thumbnails(&project, clip, count, height) -> Result<Vec<Frame>>      // cached in cache/thumbs
renderer.track_waveforms(&project, track, buckets) -> Result<Vec<ClipWaveform>>    // cached in cache/waveforms

export(project_root, &project, &ExportRequest, &mut progress, &CancelToken) -> Result<ExportSummary>
ExportRequest::from_preset(Preset, output)      // mp4-h264 mov-h264 mp4-hevc webm-vp9 webm-av1 mkv-ffv1 mp3 wav flac m4a ogg gif
```

`RenderOptions::default()` is full scale, original media, hardware decode where available; `RenderOptions::exact()` forces software decode, which is what makes frames reproducible across machines (and what the tests use). `preview_scale` (0.05 to 1) renders a smaller canvas of the same composition: position, text size, stroke, shadow, mask feather, and the built-in pixel radii for Gaussian/box blur, sharpen, tilt shift, bloom and glow (plus motion-blur length) scale with it. `use_proxies` decodes `cache/proxies/<asset id>.mp4` when that file exists (`proxy_path`). The proxy of an HDR or wide-colour video holds converted pictures and is called `<asset id>-sdr.mp4`, so one made by an older version, which was overexposed, is not used. `hdr_to_sdr` set to `Off` reads the original of such a video instead of its proxy.

Every failure is a `RenderError`: a missing file is `MissingMedia { asset, path }`, a decode failure `Media { asset, path, source }`, a path that resolves outside the project folder (a symlink, or a hostile `project.json`) `PathEscape`; unknown effect, filter, transition, animation, voice and text-animation ids are typed; engine, fx and audio errors pass through. Nothing panics on input; `tests/props.rs` throws NaN, infinities, `i64` extremes and random shapes at it.

## The frame graph (`render_frame`)

1. The canvas starts as the project background: a solid colour, a Gaussian-blurred copy of the main clip's picture (`radius` is a percentage of the canvas width), or an image.
2. Tracks are drawn bottom-up: the main track, then the overlay tracks from the lowest to the topmost. `Timeline::overlay` is stored top to bottom, so **`overlay[0]` is the topmost** and is drawn last. On each track at most one clip is active: `start <= t < start + duration`. Time beyond the end, or in a gap, shows what is below.
3. An active clip becomes a picture, in this fixed order:
   1. **Source** at the clip's source time (`TimeMap`, exact ticks): a video frame, a still or animated image, rendered text, a sticker, or, for a compound clip, the nested timeline rendered recursively over a transparent canvas. Speed 2x shows source frame `2n`; **reverse** looks up the picture 1 ms before the consumed end (one tick is not enough: Matroska stores milliseconds and would round back onto the boundary); a freeze clip holds one source time; a source that ends early holds its last picture.
   Before chroma key, the frame graph applies optional per-frame stabilization corrections, neural cutout alpha (only with the `neural` feature and an injected `CutoutResolver`), then deflicker gain. Slow-motion clips with source speed below 1 use `reframe-ai` flow interpolation when sampling between source frames. Crop keyframes use the same `transform.crop.*` keyframe paths as preview and export.
   2. **Chroma key** (`intensity` is the similarity, `shadow` the shadow retention, both `0..100`).
   3. **Filter** at its intensity.
   4. **Adjustments, HSL, curves and LUT** as one fx `Look`. Core sliders are `-100..100`; fx wants `-1..1`, so each maps as slider / 100, except exposure (slider / 20: 100 is five stops) and HSL hue (slider * 1.8: 100 is 180 degrees).
   5. **Effects** in list order, each with its keyframed parameters sampled at the clip-relative time (clamped to the parameter's range, rounded for whole-number kinds, colours expanded to `<name>_r/_g/_b` when the effect declares them). Effect time is clip-relative, so an effect's own animation restarts with every clip.
   6. **Mask**, in clip-normalized coordinates (0..1 spans the picture; sizes are fractions; feather and expansion are percentages of the shorter side). It multiplies the picture's alpha, so it moves with the clip. Every shape honours rotation, including hearts and rounded rectangles.
   7. **Transform**: anchor, crop, flip, scale, rotation, position (canvas pixels), after animations are added to the keyframed values; media is fitted into the canvas first (letterbox), text and stickers are placed at their pixel size.
   8. **Composite** onto the canvas with the clip's blend mode and keyframed opacity.
4. **Transitions** blend the canvas without the clip into the canvas with it over the first (in) or last (out) `duration` of the clip, eased with core's easing curves. At a cut with a touching neighbour on the same track, the neighbour stands in for the missing side: the previous clip continues past its end during the in-transition (holding its last picture if its source ends), and the next clip is shown from its first picture during the out-transition.
5. An **effect clip** (adjustment layer) applies steps 3-5 to everything drawn so far and mixes the result back by opacity and mask.
6. **Animations** come from `reframe_core::motion` as an offset, scale, turn and opacity, which join the transform, and as wipe, blur and glow (`look.rs`), which are drawn. Nodes of a graphic get theirs in `graphic/`. The time to a neighbour in a transition is drawn without entrance and exit.
   A chart node becomes shapes and texts at the moment it is drawn (`reframe_core::graphic::chart::Chart::nodes`), so labels, scales and positions are worked out in the core and tested without a picture.
7. **Text**: core's `TextContent` becomes an fx `TextStyle` (`sans-serif` is the bundled font, `letter_spacing` is pixels, wrapping at the width of its `area` or 90% of the canvas width). The picture of a text clip has the size of its area or path, so that the clip is placed by that and not by its letters; fonts of the project are loaded before the first frame. A character animation id is an effect name (`typewriter fade bounce slide pop wave glitch`) optionally prefixed `char_`, `word_` or `line_`; it plays over the clip's first second and `stagger` becomes that fraction of the window. Animations of the clip that move letters, words or lines are drawn on top of that by `render_text_in_pieces`, which makes the picture as large as the letters need.


Active project caption cues are drawn above the frame at their timeline times. `CaptionStyle.highlight_words` are rendered in `highlight_color` (default yellow); other words retain the caption's ordinary color. Preview and export both use this same frame path.

**Quality.** `render_frame_with(project, t, Quality { scale, use_proxies })` renders at another size than the renderer was made for; every quality shares the caches and decoders. Below full scale a video picture is converted only as large as it is drawn: 1, 2, 4 or 8 times smaller than its file, from the canvas scale, the clip's scale and its crop. The step is part of the cache key, and a decoder changes it without a seek. At full scale pictures always come whole, so an export never sees a shrunk one. `Source.density` carries how much smaller a picture is, so that effects given in pixels (blur radius) keep their strength in small previews and with proxies.

`decode_ahead(project, t, quality)` reads the pictures of the next frame and the first ones of clips that begin within half a second. Those clips get decoders of their own, so a jump cut inside one recording does not move the decoder that is playing.

### Colours of a project

`canvas.color` ([Project Format](./project-format.md)) decides what everything is calculated in (`kind.rs`, `kind_of`). The graph is written once, generic over the sample.

| Project | Picture | |
|---|---|---|
| `range: normal`, the default | `Frame` | As before the setting existed, byte for byte |
| `precision: high` or `blending: light` | `DeepFrame` | Same look with finer steps; 10-bit video keeps its 1,024 levels |
| `range: hdr` | `HdrFrame` | BT.2020 with highlights; HLG and PQ video is not tone mapped |

- **One way in.** Video is converted by its decoder (`VideoDecoder::picture_at`). Text, graphics, stickers and photos are drawn as `Frame` and pass `source::entered`, where their white becomes the 203 nits of BT.2408. The last ones are kept, up to half of the picture budget, because titles stay on screen for many frames.
- **One way out.** `render_picture` returns the picture as it was calculated. `render_frame` and everything built on it (player, normal exports, thumbnails) gets the normal version; exports with more than 8 bits take `render_picture`: highlights up to 1,000 nits roll off (`HdrFrame::to_normal`).
- **By light.** With `blending: light`, placing, transparency, transitions and the effects made for it average linear light.
- **Measuring** (slow motion, cutout) always looks at normal pictures. HDR projects do not use proxies of HDR video, which have lost the highlights.

Caches: a decoder pool (`crates/render/src/pool.rs`) keeps at most `BUDGET.decoders` open decoders (8 on desktop, 4 on iOS and Android). A read takes the idle decoder of its file that stands closest to the wanted time. A decoder that already served the current frame belongs to another layer and is left alone, so two layers of one file open two decoders, as two files do, and each reads forward. When the pool is full, decoders this frame does not use are closed first, then its own are moved. The lock covers these choices only. Before the layers are drawn, `render_frame` decodes the video layers at the same time on ordinary threads and puts the pictures in the cache; drawing finds them there, so the result does not depend on it. These must not be rayon threads: colour conversion uses rayon, and a rayon worker that waits takes another job, which could then wait for a decoder while its thread holds one. The one picture cache (`BUDGET.picture_bytes`: 256 MiB, 96 MiB on phones) is keyed by file, source tick and HDR conversion and drops the least recently used. Parsed LUTs, decoded images and rendered text are cached too. `release_memory()` drops pictures and idle decoders; `clear_caches()` drops everything and restarts the counters.

## Audio

`audio_plan` turns every sounding clip into a mixer source (video clips contribute their own sound unless muted; `extract_audio` mutes the original). Per clip: decode the source span at the mix rate; optionally mains-frequency notch filters (`hum_removal`), model-free spectral gating (`noise_reduction`) and the voice-enhance chain (`enhance_voice`); vocal mode (`off`, `isolate`, `remove`) by stereo mid/side extraction, not learned separation; reverse; WSOLA stretching at a constant rate or along the clip's `TimeMap` (rates outside 0.25x to 4x play as varispeed); a voice effect; the gain that brings the clip to its loudness target; ducking under the speech of other clips. Gain, pan, fades and keyframes are applied by the mixer.

**Pieces** (`crates/render/src/sound.rs`). A clip's sound is made when it is needed and kept in a `SoundCache` of 96 MB (48 MB on phones), so memory does not grow with the length of a project.

- A clip without effects and at its own speed is read two seconds at a time.
- A clip with effects or another speed is made in one piece up to 30 seconds, exactly as before. A longer one is made in pieces of ten seconds. Each begins two seconds early, so that filters are settled, and fades into the next over 20 ms. The noise profile and the hum frequency are learned from excerpts all over the clip.
- Loudness and speech are measured once per clip by reading its pieces in order.
- A piece is named by the file (path, size, time of change), the range, the speed and the effects. Moving a clip or changing its volume makes nothing again.

**Playback and export use the same sources.** `SoundCache::live()` has two threads: one makes pieces in the order they are due, the other measures. Reading never waits: what is not ready plays without effects, or as silence when the speed is changed, and `has_untreated()` says so. An export makes each piece when it reads it, in order; with a master loudness target it listens to the mix once before.

`AudioDecoder` goes on where the last range ended, so consecutive pieces are the very samples of one long decode. After a jump it seeks and starts its resampler anew.

## Export

Frames pass three stages at the same time (`crates/render/src/in_order.rs`): one thread decodes the pictures of the next frames in order, up to four draw (two on phones, to stay cool; `ExportRequest::workers` overrides it), and the exporting thread takes the drawn frames in order, adds their sound and encodes them. A frame takes a place before it is decoded and gives it back when it is encoded, so at most 256 MB of drawn frames wait (64 MB on phones). Which thread draws a frame does not change it. The error reported is that of the earliest frame, and nothing is left on disk.

**What is not drawn.** A plain, opaque video that has the shape of the canvas hides everything under it: those layers are neither decoded nor drawn, in the preview too. A frame on which nothing moves (stills, titles and freeze frames without animation) is the one before it, encoded again. A picture that lies on the canvas as it is skips the transform. Opaque layers with one opacity are blended through a table with the 65,536 possible results.

Slow motion keeps the movement between two pictures for all the pictures it puts between them.

`ExportRequest::upscale` scales the canvas by 1.0–4.0 and sends enlargements through `reframe_ai::upscale::upscale_to` (Lanczos-3 plus edge-aware sharpening, no learned model); `resolution` remains an explicit output-size override. Optional cover frames render at `cover_time` or the exported range's first tick and become attached-picture metadata in MP4; other containers return an error. Video rate control uses `media::RateControl` (CRF or target bitrate), surfaced by the CLI and both export sheets.

## Timeline media

`clip_thumbnails` returns `count` pictures of a clip, picture `i` taken at the middle of the clip's `i`-th equal slice through its speed map, `height` pixels tall and never enlarged. `track_waveforms` returns `buckets` min/max pairs per sounding clip over its source span (reversed for reversed clips) from a 22.05 kHz mono decode. Both cache under the project's `cache/` folder (`RFTH1` and `RFWF1` files whose keys cover the file's size and modification time, the clip's trim and speed, and the request). A cache file that is missing, truncated, inconsistent or hostile is a miss and is rewritten; failing to write the cache is ignored because the data is recomputed.

## CLI

| Command | Does |
|---------|------|
| `reframe render <folder> --time <secs\|Nf> --out frame.png [--scale 0.5]` | one frame as PNG (`1.5` and `1.5s` are seconds, `42f` is frame 42) |
| `reframe export <folder> --out file.mp4 [--preset p] [--colors normal|deep|hlg|pq] [--size WxH] [--fps N] [--start t] [--end t] [--loudness LUFS] [--crf 0..51 | --bitrate BPS] [--upscale 1..4] [--cover [--cover-at t]] [--software] [--progress]` | export; extension picks the preset unless `--preset` is given; classical upscale, rate control and MP4 cover metadata are optional |
| `reframe smart <folder> <analysis> …` | offline audio/video analysis and validated, undoable project edits; see [AI crate](./ai-crate.md) |

`render`, `export` and `smart` read `project.json` or apply validated edits and are compiled only with `--features render` (`cargo build -p reframe-cli --features render`) because they need vendored FFmpeg. CLI undo/redo is not available: `ProjectStore` history is session-local and the autosave journal is discarded after a successful save.

## Graphics (`src/graphic/`)

A graphic clip becomes one picture at the size it is shown at, on the CPU, with `tiny-skia` (paths, gradients, strokes with joins, caps and dashes, clipping, blend modes). It then goes through the same steps as every other clip.

- **Where things are** comes from `reframe_core::graphic::layout`. The renderer only gives it the size of text, so the player, an export and the tools agree.
- **Text** is drawn by the same `reframe-fx` engine as text clips, at the resolution it is shown at, up to letters of 1,024 pixels. **Pictures** are project assets, reduced with an area filter in linear light.
- **Layers.** A node with an effect, a blend mode, a clip shape, a matte or children under a common opacity is drawn into a picture of its own first. Wide blurs are worked out on a reduced layer. Layers of one picture may together hold 64 times its area; what is beyond is drawn without blur, shadow and matte, so a hostile file cannot stall the app.
- **What stands still is kept.** Neighbouring nodes that do not change between two times are drawn once and used again, up to a fixed size, least recently used out first. A chart of 500 nodes with one moving line costs one line per frame.
- **By hand** (`hand.rs`). Lines are sampled and moved by smooth noise along their length; hatching is cut to the shape by its fill rule; chalk and pencil take grain out of the finished layer, held in the units of the node, so that it moves with it. Letters have no outline here, so their picture is bent by less than a twentieth of their size.
- **Far outlines** are cut to the picture first (`far.rs`): `tiny-skia` calculates edges in fixed point and stops at coordinates of about 32,000.
- **A camera** (`Graphic::layout`) moves the topmost nodes by their depth before anything is drawn, so letters and lines stay sharp however close it gets.
- **A zoom** on the clip draws the graphic larger, in steps of the square root of 2, up to 8K. A title that grows stays sharp and is not redrawn for every frame.

### 3D devices

`src/device/` draws a phone, tablet, laptop or monitor on the processor: a triangle mesh generated in millimetres, a small rasterizer with a depth buffer, studio lights, reflections and a soft shadow. It was ported from OpenDesigner (MPL-2.0, the same owner), needs no 3D engine, and gives the same picture whatever the number of threads. The five pictures in `src/device/golden/` were drawn by OpenDesigner's own code (commit `ecfac94`); the port must match them within 2 of 255.

- **The screen** (`src/graphic/device.rs`) is made at the size it is seen at and read as a texture. Without reflection it has the colours of the picture, within 1 of 255, from every side; OpenDesigner's renderer kept a little reflection even then. A video is read by the same reader as media clips and in the same picture cache, is decoded ahead, and is exact to the frame.
- **Only what is seen is drawn.** On the way into its screen a device is many times larger than the frame; its shadow then comes from a small outline of the whole device.
- **While scrubbing and playing** in a preview there is one sample to a pixel, at rest and in exports four or more. A device that does not move, with a still picture, is drawn once and kept like any other still node.

**Following a sound** (`hearing.rs`): the file of the clip that is listened to is heard in pieces of 20 seconds, each on its own, so any frame can be drawn first. Loudness and bass (below 150 Hz) are levels from -45 dB to -8 dB, with the keyframed volume of that clip; beats are 1 when they strike and fall in 0.15 s.

**Motion blur** (`Clip.motion_blur`, the part of a frame the shutter is open) works for every clip with a picture: the clip is placed at 16 moments of the open shutter and the results are averaged. At 0, or where the clip does not move, the clip is drawn once and is exactly what it was before.

## Pages (`src/page.rs`)

A page clip is drawn by `reframe-page` at the size it is shown at and then goes through the same steps as every other clip ([HTML Pages](./html-pages.md#how-it-is-drawn)). Stages wait in the shared state between frames; the one that is just before the wanted time is taken, so several threads can draw one page. A page that asks for too much ends the frame with `RenderError::Page`, and an export with it.

## Tests

Hermetic: every media file is generated at test time with the media crate's own encoder (lossless FFV1 in Matroska with a palette colour per frame, WAV and FLAC sine tones, PNG stills made with the `png` crate); no network, no machine paths, no real media.

| Suite | What it proves |
|-------|----------------|
| `src/**` (72 unit tests) | unit conversions (sliders, masks of every shape, effect parameters, chroma), text style mapping, cache eviction, cache-file round trips and corruption, preset names, error messages; outlines, trims and far edges of graphics |
| `tests/graphic.rs` (24) | shapes, strokes, gradients, groups, clips, mattes, blend modes, shadows, blur, pictures and text of a graphic against pictures that the test samples itself from the formula of the shape; text matches a text clip; the same picture after a seek and in a half-scale preview; motion blur is the average of the moments and leaves a clip that stands still alone; hostile numbers fail or draw within a time limit |
| `tests/page.rs` | HTML pages: over a picture, trim and speed, any order, several threads, small previews, thumbnails, exports with soft edges, and what is said when something is missing or too much |
| `tests/motion.rs` (13) | animated nodes and clips against the same scene with the offset put in by hand; outlines drawn by length, shapes that turn into others, glow, children and letters one after another, text that does not jump when it comes to rest, sound, any frame first, wild numbers |
| `tests/graph.rs` (67) | identity clip equals the decoded source exactly; empty timeline, gaps and time past the end; letterbox; position, flip, 180 degrees, scale, crop at analytic coordinates; opacity and blend maths; keyframed opacity, position, mask and adjustment at start, middle and end; speed 2x/0.5x, reverse, freeze, trim, source past its end; masks (circle, rectangle, invert, feather); chroma key; adjustments, filters, LUTs, effects with keyframed parameters; text, text animation, stickers; overlay order; transitions (in, out, at a cut, all 34 kinds); animations; effect layers; compound clips; blur and image backgrounds; preview scale; proxies; `frame_for_clock`; caches; 1/2/7-thread equality |
| `tests/export.rs` (31) | **a lossless export decodes to exactly the preview frames** (max difference 0) at every frame; H.264, VP9 and AV1 within PSNR thresholds; range, frame rate and resolution; classical upscaling reaches its target dimensions and exactly matches `reframe_ai::upscale::upscale_to`; CRF/bitrate move encoded size in the expected direction; attached-picture probe and clear unsupported-container errors; determinism; cancel before, during (video, audio, GIF) leaves no `.part` and keeps an existing file; failure mid-export; typed errors; audio streams and durations; WAV and FLAC equal the mix; MP3, M4A, Ogg durations; loudness target; GIF frame count, size and rate cap |
| `tests/audio.rs` (20) | untouched clips are bit-faithful, gain in dB, constant-power pan, fades, keyframed volume in dB, trim and placement, sample-exact ranges, additive mixing, 2x and 0.5x speed keep pitch (FFT) and set the length, varispeed, reverse, video sound, mute, mix formats (44.1 kHz, mono, 5.1), voice presets, loudness normalize, compound audio, error cases |
| `tests/timeline.rs` (12) | thumbnail slices, trim and speed, cache use, corrupt cache rebuilt, stale media misses, every clip kind; waveforms follow the level, trim and reverse |
| `tests/errors.rs` (16) | missing, garbage and empty media, symlink escape, wrong asset kinds, corrupt LUT, unknown ids, out-of-range numbers in unvalidated projects, nesting limits |
| `tests/props.rs` (4) | `proptest`: hostile clip numbers, masks, times and export requests never panic and never leave files |
| `crates/cli/tests/render.rs` (10) | `render` and `export` end to end on a project built through the CLI; upscale/cover flags and bitrate direction |
| `tests/pool.rs` (7) | scattered reads of one file reuse one decoder; fifty files never hold more decoders than `BUDGET.decoders`; two layers of one file give the same frames on any thread count; `release_memory()` frees decoders and pictures and keeps the counters |
| `tests/counting.rs` (4) | seek and decoder counts for one file, two clips of one file, two files and twenty files within the budget; a half-scale preview converts only the scaled frame |

Coverage (`cargo llvm-cov -p reframe-render --summary-only`): **99.07% of lines** (3,014 lines, 28 missed), 96.64% of regions, 97.44% of functions. The missed lines are defensive error conversions that cannot be reached with valid inputs (`Audio::from_interleaved` length errors, `Renderer::new` failing after validation, a non-`OutOfRange` decoder error on a file the demuxer accepted) and the mutex-poisoning recovery.

## Dependencies

No new third-party crate in `reframe-render`: it uses the workspace crates plus `thiserror`. Dev only: `proptest` (workspace), `tempfile` (workspace), `rayon` (workspace, for the thread-count test) and `png` 0.18 (MIT/Apache-2.0, already in the tree through `image`; 130M recent downloads, release 2026-02, see [Media Crate](./media-crate.md#dependencies)). `reframe-cli` gets `png` as an optional dependency of its `render` feature to write frames. `cargo deny check` passes.

## Known limitations

- Decoding and compositing are CPU-only and sequential per frame; export speed is bounded by the CPU compositor ([Engine crate](./engine-crate.md#benchmark)). Only macOS arm64 has been run.
- Effect parameters are pixel-scaled for the built-in effects listed above; colour values expand only when the effect declares matching RGB parameters, and text parameters are ignored.
- A transition at a cut extends the neighbour past its trim by playing its source on (or holding its last picture), the way a handle would; trims are not shortened to make room.
- Hardware decode (`HwPolicy::Auto`) can differ from software decode by rounding, so exact preview/export equality is only guaranteed with the same policy on both sides.
