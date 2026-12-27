# Project Format

> **Status: Implemented** in `crates/core` (`reframe-core`): the v8 model (v1–v7 files migrate), the operation layer, history, the project store with atomic saves and the autosave journal, caption parsers and writers, templates and snapping. The CLI (`crates/cli`) drives all of it headlessly. Statements below were checked against the code and its tests; anything not yet built is under [Not built yet](#not-built-yet).

## Folder

A project is a folder:

```
my-video.reframe/
├── project.json        # the model below (format_version 8)
├── media/              # imported sources; the only place assets may live
├── analysis/           # what was measured in the videos (disposable; see Analysis)
├── conversations/      # what was said to the agent, and what it did (not copied by Duplicate)
│   └── <id>.helpers/   # the same for the helpers of one conversation
├── exports/            # videos the agent exported
├── cache/              # thumbnails, waveforms, proxies, project-poster.jpg for the start page, and what is known about the media in index/ (disposable)
├── autosave/
│   ├── journal.log     # append-only operation log with checksums (see Autosave)
│   ├── checkpoints/    # the project before each of the agent's turns (see Autosave)
│   └── drafts/         # copies that helpers work in, until they are applied (see Autosave)
└── .reframe.lock       # advisory lock so two processes cannot edit one project
```

Everything is plain files: no database, no archive, so the project diffs in git, syncs through any file-sync tool and opens without the app. Sources are **never modified**: every edit is data in `project.json`, imports are *clones or copies* into `media/` (copy-on-write where the file system allows it), and a file whose bytes already match an asset of the same kind reuses that asset.

CLI: `reframe new`, `info`, `import`, `ops apply`, `captions import|export`, `smart`, `recover` (see [CLI](#cli)).

## Time

All positions and durations are `Ticks` (`i64`, 1/705,600,000 s). Frame rates are exact (`{num, den}`, rejected unless a whole number of ticks per frame). Floats appear only inside pixel and audio math and for values that are not times (opacity, scale, dB). Speed rates are exact `Rational {num, den}` (reduced, 1/100 to 100, denominator at most 10,000, numerator at most 1,000,000). JSON floats round-trip exactly (`serde_json` `float_roundtrip`), so a saved project reloads bit-identical.

## Model (format version 8)

```
Project   { format_version: 8, min_version?, name, kind?, canvas, assets[], timeline, markers[], pins?[], captions, teleprompter, brief?,
            extensions?, next_id }
Canvas    { width, height, frame_rate: {num, den}, background, color? { range: normal|hdr, precision: standard|high, blending: classic|light } }
            background: {solid: Rgba} | {blur_main: {radius}} | {image: {asset}}
            sides even, 16..8192; AspectPreset: 9:16, 16:9, 1:1, 4:5, 4:3, 3:4, 21:9, 2.35:1, custom
Asset     { id, kind: video|audio|image|lut, path: "media/…", facts?: Facts, credit?: { title, author, licence, source }, lut_colors?: { input, output }, extensions? }
Facts     { width?, height?, duration?, frame_rate?, rotation, has_audio, bytes }   // what the file said at import
Timeline  { overlay: Track[] (top to bottom), main: Track, audio: Track[], magnet: bool (default true) }
Track     { id, clips: Clip[], locked, muted, hidden, solo } // switches default false
Marker    { id, time, label, color: Rgba }          // sorted by (time, id)
Pin       { id, text, from, to, area?: {x, y, width, height}, clips?: id[], answer? }   // a note on the picture (v7); area in fractions of it
Still     { id, name, width, height, purpose?, slices?, set?, background: Rgba, languages?: {language, words: {node, text}[]}[], guides?: {x: number[], y: number[]}, clip: Clip }   // project.stills (v7): a graphic that is not in the video ([Stills](./stills.md))
Captions  { cues: Cue[], sets: CaptionSet[] }   // cues: fixed to the timeline, sorted by (start, id)
CaptionSet { id, cues: Cue[] }              // of the clips that name it; times in their SOURCE
Group      { id, name?, parent? }           // project.groups; the clips name theirs. A parent has no parent
Cue       { id, start, end, text, language?, style?, lane? } // lane 0 primary; lanes stack upwards
Teleprompter { script, speed: u32 hundredths of lines/s, font_size: px, mirror, countdown: Ticks }
```

### Clip
```
Clip {
  id, kind, start, duration, trim_in,                    // Ticks
  speed        { rate: Rational, reverse, curve: SpeedCurve?, curve_offset }
  transform    { position_x, position_y, scale_x, scale_y, rotation, anchor_x, anchor_y,
                 flip_h, flip_v, crop: {left, top, right, bottom} }
  opacity      0..1
  blend        normal | multiply | screen | overlay | darken | lighten | color_dodge | color_burn |
               hard_light | soft_light | difference | exclusion | add | hue | saturation | color | luminosity
  keyframes    { <property path>: KeyframeTrack }       // key times relative to the clip's start
  effects      EffectInstance[]  { uid, id, version (default 1), params: {name: float|int|bool|color|text}, enabled }
  mask         { shape, center_x, center_y, width, height, rotation, feather, invert, expansion }?
                 shape: linear | mirror | circle | rectangle{corner_radius} | heart | star{points, inner_ratio} | path{points[]}
  chroma_key   { color, intensity 0..100, shadow 0..100 }?
  adjustments  { brightness, contrast, saturation, exposure, temperature, tint, highlights, shadows,
                 sharpen, vignette, grain, hue, hsl[] (<= 8 qualifiers), curves {master, red, green, blue} }
  filter       { id, intensity 0..1 }?
  lut          asset id (kind lut)?
  transition_in / transition_out   { kind, duration, ease }?
  animations   Animation[]                              // see Animations
  animation_cut { head, tail }?                         // what a split cut off the animated length
  audio        { gain_db -60..24, pan -1..1, mute, fade_in, fade_out, noise_reduction, hum_removal,
                 enhance_voice, vocal_isolation: off|isolate|remove, loudness_normalize,
                 voice_effect?, duck?: {amount_db 1..60, attack, release}, extracted_from? }
  stabilization { strength 0..1, analysis? }?   // analysis: the name of a file in analysis/
  deflicker     { analysis? }?
  slowmo        bool (optical-flow interpolation only when source speed < 1)
  cutout        bool (requires renderer built with `neural` and a caller-injected resolver)
  captions      caption set id?  (media clips)
  link          { id, sync: Ticks }?     // clips with one link id play in sync
  group         group id?
  follow        bool                     // hold on to the main-track clip under it
  source_color  "automatic" | "off"      // off: ignore the colour labels of the video, which can be wrong
  motion_blur   number 0..1               // part of a frame the shutter is open; 0 (left out): sharp
  extensions    { <vendor.feature>: any JSON }?
}

`stabilization`, `deflicker`, `slowmo` and `cutout` are v3 fields with defaults; `audio.duck` is an optional v4 field with defaults (12 dB, 20 ms attack, 400 ms release). `audio.vocal_isolation` is a v4 mode string: `off`, `isolate` (keep mid/center) or `remove` (keep side); both are classical mid/side operations, not learned source separation. Track switches `locked`, `muted`, `hidden` and `solo` are optional v5 fields defaulting to false. Cue `lane` and project `teleprompter` settings are optional v6 fields with defaults.
```

Defaults are omitted from the file (`skip_serializing_if`), so a plain clip is `{id, kind, start, duration, trim_in}`.

**Clip kinds** (`kind.type`): `media {asset}` (video, image or audio asset), `text {…TextContent}`, `sticker {asset}`, `effect` (adjustment layer: its effects, filter and adjustments apply to everything below), `compound {timeline}` (a nested timeline, nesting depth at most 4), `freeze {asset, source_time}`, `graphic {…Graphic}` (a vector scene, see [Graphic clips](#graphic-clips)), `page {html, fit?, source?}` (a scene in HTML and CSS, see [Pages](#pages)).

**Track placement:** main and overlay tracks take video/image media, freeze, compound, graphic and page clips; overlay additionally takes text, sticker and effect clips; audio tracks take audio assets and video clips carrying `audio.extracted_from`.

**TextContent:** `text, font_family, size, color, fill?, weight, stroke{color,width}?, outlines[], shadow{color,dx,dy,blur}?, background{color,padding,corner_radius}?, align, letter_spacing, line_spacing, italic, underline, spans[], area?, max_lines?, balance, path?, preset?, char_animation{id,stagger}?`.

- `weight` is 100 to 900 and replaces `bold` (files with `bold` are migrated). It takes keyframes as `text.weight`.
- `fill` is a `Paint` as in graphics, over the whole text; `outlines` lie around `stroke`, each outside of the one before.
- `spans` are `{from, to, font_family?, scale?, weight?, italic?, underline?, color?, letter_spacing?, highlight?}`, in characters. When the text changes, they stay on the words they were on.
- `area` is `{width, height?, vertical, fit}` in canvas pixels: the box of a text clip. `fit: shrink` makes the letters smaller until they fit. A text in a graphic has the box of its node instead.
- `path` is `{data, offset}`: the text stands on the first line of this SVG path.
- The animation preset `count` counts the numbers in a text up to what is written, in the same form.

**Brand kit:** `brand` on the project is `{name, colors{background,surface,text,muted,accent}, heading{family,weight}, body{family,weight}, corner_radius, stroke_width, motion, captions?, logos[]}`. A colour may name its role after its value, as in `#FFCC00FF accent`; a text or caption style may have a `role` of `heading` or `body`. After every operation what has a role is brought in line with the kit, so the file always says the real colour and font, drawing needs no kit, and one undo of `set_brand` restores all. Transparency stays that of the colour itself. Without a kit everything stays as it looks. A kit is also a file of its own (`assets/kits`), at most 64 KB and without logos, read as untrusted data.

**Fonts** are assets of the kind `font` (`.ttf`, `.otf`, `.ttc`), copied into the project like other media unless the file says that its licence forbids it. A family that is neither in the project, bundled nor installed is reported when the project opens and drawn with Noto Sans.

**Speed.** `rate` is a constant; `curve` is a list of control points `{time, speed, handle_in?, handle_out?}` (1 to 64 points, cubic Hermite segments whose optional `handle_in`/`handle_out` are exact rational tangents). `TimeMap::new(&speed, trim_in, duration)` integrates it: `source_time(t)`, `consumed(t)`, `source_span()`, `timeline_duration(source_span)`. Linear segments and constant rates integrate in exact integer/rational arithmetic (`i128`, floor); eased segments use an `f64` polynomial within a segment whose total is exact. `reverse` plays the same source range backwards; head trims of a curved clip move `curve_offset` rather than the points. Presets (`SpeedPreset`: montage, hero, bullet, jump_cut, flash_in, flash_out) generate curves over a duration.

**Keyframes.** `KeyframeTrack<T>` holds up to 4096 keys `{time, value, interpolation}` with strictly increasing times; `sample(t)` holds the first value before the first key and the last after the last, returns a key's value exactly at the key, and between keys applies the *earlier* key's interpolation ([Eases](#animations)). A `value` (`KeyValue`) is a number, `true`/`false`, `{"color": "#RRGGBBAA"}` or `{"point": [x, y]}`; every key must hold the kind its property takes (`PropertyPath::kind`). Colours blend in OKLab with premultiplied alpha, points by component, and a switch holds its value until the next key. The only points are the positions of nodes in [graphic clips](#graphic-clips). Animatable paths (`PropertyPath`, serialized as text): `opacity`, `transform.position_x|position_y|scale_x|scale_y|rotation|crop.left|crop.top|crop.right|crop.bottom`, `audio.volume`, `audio.pan`, `adjust.<param>`, `effect.<uid>.<param>`, `mask.<param>`, the switches `transform.flip_h|flip_v`, and the colour `text.color` (text clips only). `slice` and `shifted` re-base tracks for splits and trims.

**Effects.** Effect ids are plain strings (`valid_identifier`); the engine and effect crates define them. Core checks syntax and finiteness always, and ranges/known ids when an `EffectRegistry` is supplied (`apply_with`, `Project::validate_with`; `StaticRegistry` is provided). At most 32 effects per clip, 64 params per effect.

### Pages

A `page` clip (v8) is a scene in HTML with CSS animations: `{html, fit?: canvas | own, source? {file, credit?}}`. **The text is the only truth.** Its size, its length and everything that can be changed by name are found in the text by the checker (`reframe-html`) and are in no field of their own. The text has at most 256 KB.

- **Pictures** are `media:<id>` of the project's media and must be images of the project. What a page shows cannot be removed from the project.
- **What can be changed by name** are the texts with `data-control="Name"`, the CSS variables on `:root` (`--title-color` is shown as "Title color") and the pictures, named by the `id` of the nearest element. `set_control` writes the new value into the text, at that place only. A value that would bring in anything else, such as a second declaration, is refused.
- **Brand kit.** `--brand-background`, `--brand-surface`, `--brand-text`, `--brand-muted`, `--brand-accent`, `--font-heading` and `--font-body` on `:root` follow the brand kit of the project, like colours with a role.
- **Time.** A page has a time of its own, like a compound clip: `trim_in` and `speed` say which moment is shown, so a split goes on where it stopped. After the last animation it stands still; its length counts an endless animation once. Seconds in CSS become ticks in one place (`page::ticks`).
- **Refused pages.** No operation brings one in. A project that has one all the same, from a newer version or changed by hand, opens and keeps it: the clip stays empty and `controls` and the message on opening say why, with the line. Media that its text mentions stays in the project.

### Graphic clips

`crates/core/src/graphic/`. One clip on the timeline that holds a small vector scene. It is moved, trimmed, faded, masked and graded like any other clip, and every shape in it stays editable.

```
Graphic { width, height, fit: canvas | own, camera {x, y, zoom, rotation}?, nodes: Node[] }     // nodes from the bottom to the top
Node {
  id, name?, hidden?, locked?, kind,
  x, y, width?, height?                  // where it lies at the design size; the size is optional for text and groups
  pin { x, y: start | center | end | stretch | scale }?        // default center
  safe?                                  // kept inside the safe area; not inside groups
  depth?                                 // 0 stays, 1 (the default) moves with the camera, up to 4 is in front; not inside groups
  rotation?, scale_x?, scale_y?, pivot_x?, pivot_y?, opacity?, blend?, blur?, shadow?
  matte { node, by: alpha | brightness, invert }?   // cut to the shape of a node beside it, which is not drawn itself
  fill: Paint?, stroke { paint, width, cap, join, dash[], dash_offset, trim_start, trim_end, trim_offset, align: center | inside | outside }?   // shapes only
  fills? [{ look: Paint, opacity?, blend?, hidden? }], strokes? [{ look: stroke, opacity?, blend?, hidden? }]   // over fill and stroke, each at most 8 together with it (v8)
  corners [4 numbers]?                   // rectangles and pictures: upper left, upper right, lower right, lower left, in place of corner_radius (v8)
  photo { crop {left, top, right, bottom}, turns, flip_h, flip_v, straighten, focus [x, y], cutout, adjustments, filter, lut, local [{mask, brush, adjustments, hidden}], cutout_strokes [stroke], repairs [{stroke, from [x, y], heal}] }?   // pictures: the types of a clip (v8)
  brush { full, strokes [{points, size, softness, strength, erase, color}] }?   // which parts are seen (v8)
  grow { x, y }?                         // in a row or column: takes the room that is left (v8)
  hand { tool: pen | marker | pencil | chalk, rough, shading: solid | hachure | cross | scribble, seed, boil }?   // not for groups
  scroll [x, y]?                         // groups with a size: units a second
}
kind    group { stack {direction, gap, align, padding[4]?, wrap?}?, clip, combine?, children[] } | rectangle { corner_radius } | ellipse
        | polygon { points, inner_ratio? } | path { data, view?, rule } | text { content: TextContent, fit: grow | shrink, vertical }
        | image { asset, fit: contain | cover | stretch, corner_radius }
        | mark { on, shape: underline | circle | box | cross_out | highlight | arrow, words?, gap }
        | particles { look: snow | rain | dust | confetti | sparks | bubbles, count, speed, size, wind, colors[]?, seed }
        | device { model: phone | phone_punch_hole | tablet | laptop | monitor, flat?, screen?, touches[], finish?,
                   turn?, tilt?, roll?, zoom?, lens?, light?, shadow?, glare?, scroll? }
Screen  media { asset, from?, speed?, fit? } | node { node }           // a node beside the device, which is not drawn itself
Touch   { at, x, y, to?, duration? }                                  // times of the clip, places as fractions of the screen
Paint   solid { color } | linear { from, to, stops[] } | radial { center, radius, stops[] } | angular { center, angle, stops[] }   // points are fractions of the node's box
```

**Other shapes of canvas.** Nodes are placed for the design size. On another canvas a graphic with `fit: canvas` covers it: the shorter sides match, and the pins say what each node does with the longer one. It keeps its distance to an edge or to the middle, grows with the canvas (`stretch`), or moves and grows in proportion (`scale`). Groups pass this on to their children. `safe` moves a node inside the safe area, 5% from every edge, and breaks text into more lines or makes the node smaller if it must. With `fit: own` a graphic keeps its shape, one unit to a canvas pixel, like a sticker. Without a width or height a node is as big as its content, and `x` or `y` then says where its pin holds: an edge or the middle. A box turned by `rotation` counts as if it were upright.

**Charts:** a node of the type `chart` keeps its data in `chart`: `{kind, labels[], series[]{name, color?, values[], x?}, states[]{name, values[][]}, first_state?, state, horizontal, stacked, number{decimals?, prefix, suffix, compact, decimal_comma}, range?, highlight?, title?, source?, values, style}`. The kinds are `bar`, `line`, `area`, `donut`, `progress`, `number`, `table`, `scatter` and `race`. `null` is a missing value: a line breaks there. `states` are other numbers for the same labels; keyframes of `node.<id>.chart.state` move from one to the next. The animation preset `draw` makes a chart grow. `style` is a `TextContent` for everything written in it. Bars and areas begin at zero unless `range` says otherwise, and then the axis gets a mark. At most 200 labels, 20 series, 200 states and 20,000 numbers.

**Fills and lines** are drawn from the bottom to the top: `fill`, `fills`, `stroke`, `strokes`. Keyframes are for `fill` and `stroke` only. `blend` of one of the others is with what the shape has below it, not with what is under the shape. A line `inside` or `outside` needs a closed shape; an open line and one drawn by hand lie in the middle. `corners` that do not fit get smaller together, as in CSS. An `angular` paint runs clockwise around `center` from `angle` (0 points right) and is stretched with the box, as a `radial` one is.

**A picture** (`graphic/photo.rs`, #311). `photo` has the same types as a clip, and the same functions draw it: a picture as a clip and in a graphic look the same with the same values (`crates/render/tests/photo.rs`). The order is that of a clip, too: cutout, filter, adjustments with curves and LUT, then up to 8 local changes, each through a mask, and the crop last. The crop is last so that a vignette is that of the whole picture, and moving a crop does not mean working out the colours again. `crop` counts from the edges of the picture once it is mirrored, turned by `turns` quarters and straightened; `straighten` enlarges it as much as it must so that no corner is empty. Masks of `local` lie on the picture of the file. The file in `media/` is never written. Keyframes: `photo.exposure` and the other adjustments, `photo.crop_left` and so on, `photo.straighten`, `photo.focus_x`, `photo.focus_y`.

**What is painted** (`graphic/brush.rs`, #312) is kept as strokes, never as pixels: small, sharp at every size, plain to read in Git, and one step back is one stroke. A stroke is used in five places: `brush` of a layer (which parts are seen; `full` says that everything is before the first stroke), `brush` of a changed part of a picture (in place of its mask's shape), `cutout_strokes` (show or hide what the model got wrong), a node of the type `painting` (strokes with colours), and `repairs`, which cover a place of a picture with another one, `from` away. With `heal` the copy is matched to the light and colour around it.

- `points` is text: `"0.1 0.2,0.15 0.22 0.5"`, across and down as parts of the box (or of the picture of the file), then how hard the pen pressed where that is not 1. `size` is a part of the shorter side. With `area` everything its way goes around is covered, too: that is how the outline of a chosen thing is kept, with a stroke that erases for each hole (#321). A stroke does not add up where it crosses itself; two strokes do.
- Limits: 2,000 strokes and 60,000 points for one mask or painting, 4,000 points for one stroke, 500 repairs. Measured (M-series laptop, optimised, a photo of 24 megapixels in a window of 1500 × 1000 pixels, broad strokes): the next point of a stroke takes 16 ms to draw and 8 ms in the editor after 500 strokes, however many there are, because everything but the last stroke is kept in memory. The first picture, and each change of the zoom, draws all of them: 0.25 s for 50 strokes, 0.5 s for 500, 1.4 s for 2,000. Nothing of it is in `cache/`.
- Healing works without a model: the difference between the copy and the surroundings of its place is spread smoothly over the place. Without a place to copy from, the editor looks for one nearby with alike surroundings and writes it down, so that the picture stays the same.

**Rows and columns.** With a size and `wrap`, what does not fit goes on in another row; `gap` is between the rows, too. Children with `grow` share what the others leave along the row, and are as high as the row across it; without a size of the group there is nothing to share, and they keep their own.

**Drawn by hand** (`graphic/hand.rs`, #123). `hand` makes the lines of a shape stray, puts its fill on in lines, and shakes the edges of letters and pictures. The same `seed` gives the same drawing; `boil` shows one of five drawings after the other, each for that time. A `mark` has no place of its own: it lies on the node beside it that it names, or on some words of it, moves and turns with it, and is deleted with it. `draw` and the trims draw it on. It cannot lie on another mark.

**Many small things.** `particles` is one node with a few settings. Where each one is follows from the seed and the time alone (`Particles::at`), so any frame can be drawn without those before it. A group with `scroll` runs by without an end: what leaves on one side comes in on the other. Draw it as wide as its box, or it repeats with gaps.

**The camera** looks at the middle of the graphic plus `x` and `y`, enlarges by `zoom` and turns the picture by `rotation`. Each of the topmost nodes follows by its `depth` *d*: it is moved by *d* times the way, turned by *d* times the angle and enlarged by zoom to the power of *d*. So 0 is exactly still and 1 exactly with the camera, and what covers the canvas at 1 also covers it at anything between. Keyframes are on the clip under `camera.x`, `camera.y`, `camera.zoom` and `camera.rotation`; ready moves are animations in the slot `whole` (below).

**A device** is a phone, tablet, laptop or monitor in 3D, fitted into the box of its node however it is turned (`crates/core/src/graphic/device.rs`). No model copies a manufacturer's design. On its screen is a picture or a video of the project, or a node beside it, so a whole group can be animated on a screen. `from` is the moment of a video that is shown when the clip begins; it follows when the clip is trimmed or split, and so do the touches. A picture higher than the screen moves with `scroll`. `flat` draws a plain outline from the front. All numbers can have keyframes under `node.<id>.device.<name>`.

**Text** breaks at the node's width, or at 90% of its parent's without one. `grow` makes the box as high as the text; `shrink` makes the letters smaller until they fit. Only the font knows how big text is, so `Graphic::layout(canvas, moment, measure)` takes that as a function. All other arithmetic is in the core, the same for player, export and editor.

**Time** in a graphic is relative to its clip. Nodes are animated by keyframes of the clip under `node.<id>.<property>`, so trimming, splitting and undo need nothing extra. Properties: `position` (a point), `width`, `height`, `rotation`, `scale_x`, `scale_y`, `opacity`, `blur`, `corner_radius`, `fill.color`, `stroke.color`, `stroke.width`, `stroke.dash_offset`, `stroke.trim_start`, `stroke.trim_end`, `stroke.trim_offset`, `text.color`, `text.size`, those of a picture (above), and `device.turn`, `.tilt`, `.roll`, `.zoom`, `.lens`, `.light`, `.shadow`, `.glare`, `.scroll`, `.finish`.

**Limits:** 2,000 nodes, 1,000 particles in a node, groups 16 deep, 64 KB and 4,000 segments per path and 1 MB of path data together, 16 gradient stops, 16 dashes, sides up to 32,768. A matte names a node beside it that has none itself, so mattes cannot form a circle. An operation on a graphic of 500 paths takes 0.4 ms (median, M-series laptop, 2026-12-24).

### Animations

`crates/core/src/motion/`. `animations` on a clip says what moves and when. What that comes to at a moment (`Motion`) is computed from the time alone and is an **offset from where the thing rests**, so moving, resizing, trimming and retiming never break it. There are no baked keyframes.

```
Animation {
  id, preset, slot: in | out | loop | once | whole,
  node?                          // of the graphic; absent: the whole clip
  delay?, duration,              // of one part, or of one round of a loop
  ease?, strength?, seed?, hold? // hold: each pose stays this long, as in drawings made for every second frame
  spread { over: children | letters | words | lines, time, from: first | last | center | edges | random }?
  after { animation, at: start | end }?
  path?, turn?                   // for path and morph: SVG path data
  listen { clip, to: loudness | bass | beats }?
  aim { from?, to? }?            // for travel: nodes of the graphic; a missing one is the whole picture
}
```

- **Anchors.** `in` and `once` are counted from the start of the clip, `out` back from its end, `loop` goes on until the end. Stretch the clip and the entrance and exit keep their speed; what is between them holds.
- **Camera moves** (`whole`) go from the start of the clip to its end, however long that is, so they need no attention when it is trimmed or stretched; `duration` means nothing for them. They belong to the whole clip. In a graphic with `fit: canvas` they move its camera, everywhere else the picture. Every ready move is larger than it is shifted, at both ends and so in between, and never shows the edge of a picture that covers the canvas. `travel` brings a node to the middle, up to three times as large, and stops where the picture ends. Projects from before hold camera moves as keyframes of the transform; those stay as they are.
- **Too short.** When a clip is shorter than its entrance and exit together, both get shorter in proportion while it is that short. The stored values stay.
- **By relation.** `after` counts from the start or end of an animation before it in the list, with a delay that may be negative. Retiming one moves the others. Exits only go by exits.
- **Spread.** `time` is from the start of the first part to the start of the last one, however many there are. A word can be added to a text without changing how long it takes.
- **Split.** `animation_cut {head, tail}` says how much of the animated length was cut away, so both halves show the frames they showed before. A trim of an edge that no split made moves the entrance or exit with the edge.
- **Several** on one thing add up: a float on top of an entrance.

| Slot | Presets |
|---|---|
| `in`, `out` | `fade`, `slide_left` `_right` `_up` `_down`, `zoom`, `grow`, `spin`, `rise`, `fall`, `pop`, `blur`, `wipe_left` `_right` `_up` `_down`, `type`, `draw`, `path`, `morph` |
| `once` | `pulse`, `shake`, `highlight`, `spin`, `path`, `morph` |
| `loop` | `pulse`, `sway`, `float`, `spin`, `shake`, `blink`, `drift`, `wiggle` (steady noise), `sound_size`, `sound_glow`, `sound_move`, `sound_opacity`, `path`, `morph` |
| `whole` | `push_in`, `pull_out`, `pan_left` `_right` `_up` `_down`, `drift`, `ken_burns`, `shake`, `travel` |

Only for devices: `reveal` (turns into view) and `dive` (the picture moves into the screen until that fills the frame, or back out of it) for `in` and `out`, `turntable` and `hover` for `loop`.

An unknown preset is kept and does nothing. At most 2,000 animations per clip.

**Eases** (`Interpolation`, the same for keyframes and transitions): `linear`, `hold`, `ease_in`, `ease_out`, `ease_in_out`, `anticipate`, `cubic {x1,y1,x2,y2}`, `power {exponent}`, `sine`, `expo`, `circ`, `back {overshoot}`, `elastic {amplitude, period}`, `bounce` (each with `end: in | out | in_out`), `steps {count}` and `spring {duration, bounce}`. A spring has a length of its own; what is left of it at the end of a shorter stretch is spread over it, so it always ends exactly on its key.

**To keyframes.** `animations_to_keyframes` replaces animations by the fewest keyframes that stay within a quarter of a pixel, for full control by hand; one undo step. Letters, wipes, morphs, glows and what follows a sound cannot be said with keyframes and stay animations. Keyframes of a position move with the clip or node when it is moved.

### Captions

`Cue { id, start, end, text, words[]{start,end,text}, style?, speaker?, language? }`, `CaptionStyle { font_family, size, color, outline_color?, highlight_color?, highlight_words[], bold, italic, underline, align }`. `highlight_words` is an optional list of cue word strings emphasized by the renderer; both new style fields default for existing files. At most 100,000 cues of 2,000 characters.

**Captions that follow clips.** A cue in `captions.cues` is fixed to the timeline. A cue in a **caption set** is timed in the *source* of the media clips that name the set, like their trim. Where it shows is computed (`core/src/placed.rs`), so no edit has to move a caption:

- Trimming hides words and extending brings them back. Both halves of a split name the same set, and each shows the words it plays: a word, or a cue without word times, belongs to the clip that plays its middle.
- Speed, curves, moves, other tracks and compounds need no caption code: they are already in the clip's time map. Played backwards, a caption shows whole and without word times.
- A caption cut by its clip shows the part of its text that is heard.
- Editing a cue edits the set, so every clip that plays those words shows the correction.
- Separating the sound moves the captions to the sound. A set that no clip names is dropped in the same undo step.

`Project::placed_cues()` returns the timeline's own cues and the computed ones together, sorted, each with its clip; `captions_at(t)` does it for one moment. Rendering, subtitle export and the interface use only these. A property test checks, after random edits, that every word shows exactly from the first to the last tick at which its clip plays it.

`caption_io::{parse, write}` for **SRT, WebVTT, LRC and an ASS subset** (documented at the top of `caption_io.rs`): millisecond (SRT/VTT) and centisecond (LRC/ASS) precision, `<v Speaker>` voices in VTT, multi-stamp LRC lines with `[offset:]`, ASS `Dialogue` lines through the `Format:` header with `\N` and `\k` karaoke tags becoming word timings. ASS `\b1`/`\b0` spans round-trip as `highlight_words`; SRT, VTT and LRC cannot represent emphasis and deterministically drop highlight metadata. Input is capped at 32 MiB and every failure is a typed `CaptionIoError` with a line number.

### Links, groups and followers

`core/src/links.rs`. No operation moves a related clip itself. Before each operation the positions of related clips are noted, and after it, once the main track has closed its gaps, one pass restores the relations. Whatever moved a clip, the others go with it.

- **Link**: clips that play in sync, such as a picture and its separated sound (`extract_audio` links them). Trimming moves the edges that lie together; split, freeze, speed, reverse, delete and duplicate are done to all; each half of a split gets a link of its own. Only media and compound clips of one speed that overlap can be linked, at most one of them on the main track.
- `sync` says how much further on this clip's source is than the reference clip's at the same moment: 0 for one recording. From it `Project::out_of_sync(clip)` computes how much later the clip plays than it should. Less than 1 ms counts as in sync.
- **Group**: moves together, and is otherwise edited clip by clip. A group can be inside one other.
- **Follow**: a clip or marker keeps its place on what the main-track clip *under its start* shows. Which clip that is, is looked up before each operation and not stored, so a split, a compound or a deleted clip leaves no broken reference.
- A related clip that no longer fits on its track moves to a free one of the same kind, or to a new one. One that would begin before zero is cut there.
- `alone { ops }` edits only the named clips: a J or L cut is a trim done alone, which leaves the clips in sync. Moving or retiming alone puts them out of sync, and later edits keep that distance until `sync_link`.
- The magnet holds a clip on the main track in place, so moving a clip linked to it is refused with the reason. The same goes for a linked or grouped clip on a locked track. A follower on a locked track stays where it is.
- A link or group with one member left is dropped.

A property test checks after random edits that linked clips play the same source moment wherever they overlap.

### Templates

A template is a graphic with **controls** in a file of its own: `{template_version, name, description?, duration, graphic, animations[]?, keyframes?}` (`reframe_core::template`). `add_template {track, start, duration?, template, values?}` puts it into a project as an ordinary graphic clip with new ids; from then on the project does not need the file.

A control is `{name, kind, targets[]{node, field}, fact?}` and lives in `graphic.controls`. `field` is a JSON pointer into the node, such as `/kind/content/text`. A control **holds no value**: `set_control {clip, name, value}` writes the fields it points at and nothing else, and what it shows is read from them. So changes by hand and by control never overwrite each other. `set_controls {clip, controls}` replaces them; without any it is a plain graphic ("Detach").

| Kind | Value |
|------|-------|
| `text` | text; styled words keep their style where they stay |
| `list` | texts, one per line |
| `number {min, max}` | number, held inside of the range |
| `color` | `#RRGGBBAA`, with a role of the brand kit or without |
| `image` | an asset, or `null` for none |
| `toggle` | on or off |
| `choice {options[]{name, set[]{node, field, value}}}` | the name of an option, which writes all of its fields |
| `table` | the numbers of a chart as CSV |

`fact` marks what somebody has to know, such as a price or a name: agents ask instead of making it up. Controls follow their nodes when a clip is copied, and go when their node is deleted. A picture node with asset `0` is one that is still to be chosen: it draws nothing, and in a row it takes no room.

A template names no assets and is untrusted data: at most 4 MB, no unknown fields, ids and pointers checked, and it is put into an empty project before it is accepted. 15 templates come with reframe (`assets/templates`).

**Batch.** `reframe_session::batch` makes one video per row of a CSV table. Columns are names of controls (`Name #12` for the one in clip 12), `file` names the video. The project does not change. A row with an empty fact, a wrong number or an unknown picture makes no video and is reported with its line. `.reframe-batch.json` in the output folder keeps a hash of what each video was made from, so running it again only writes what is missing or different.

### Validation (`Project::validate`)

| Rule | Error |
|------|-------|
| `min_version` (or `format_version` when absent) not newer than this build, and not above `format_version` | `UnsupportedVersion`, `Malformed` |
| Name 1 to 200 characters | `BadName` |
| Canvas sides even, 16 to 8192 | `BadCanvas` |
| At most 64 tracks | `TooManyTracks` |
| Every id unique and below `next_id` (assets, tracks, clips, effect uids, markers, cues, nested ids) | `DuplicateId`, `IdBeyondCounter` |
| Asset paths are `media/` + relative, forward slashes, no empty or `.`/`..` parts, no NUL or control characters | `BadAssetPath` |
| Every referenced asset exists and has an allowed kind (clips, stickers, freeze, LUTs, image background) | `MissingAsset`, `WrongAssetKind`, `WrongTrackKind` |
| Clip duration positive; start and `trim_in` not negative; times do not overflow | `EmptyClip`, `NegativeTime`, `Time` |
| Clips on a track sorted and non-overlapping (touching is fine) | `Overlap` |
| Speed valid (rate range, curve points and range); speed only on media/sticker/compound | `Speed`, `InvalidField` |
| Transition and fade lengths fit the clip; every value finite and in range | `InvalidField` |
| Keyframe paths exist on the clip; keys sorted, non-negative, in range | `BadKeyframePath`, `Keyframes` |
| At most 32 effects per clip; compound nesting at most 4 deep | `TooManyEffects`, `NestingTooDeep` |
| Markers sorted and at most 10,000; cues sorted | `InvalidField` |
| At most 500 notes with text of 1 to 1,000 characters; the area is inside of the picture | `InvalidField` |
| Extensions: 64 per object, namespaced names, 16 levels deep, 1 MiB for the project | `InvalidField` |
| File no larger than 16 MiB | `TooLarge` |

A project file is **untrusted input**: `Project::from_json` bounds the size, upgrades older versions and validates before returning ([Security](./security.md#project-and-media-files)). `deny_unknown_fields` is on everywhere.

### Newer files, and files that are missing

**`min_version`.** `format_version` says who wrote a file, `min_version` the oldest reader that understands it. A build opens a file whose `min_version` is not above its own version and keeps the higher `format_version` when it saves. Otherwise it refuses with both numbers. A field this build does not know is still refused, so a later version that adds one must raise `min_version` or use `extensions`.

<a id="project-kind"></a>**`kind` (v8, optional).** `video` (left out), `photo` or `design`: what is shown first when the project is opened. It limits nothing. A project that is a video and uses nothing else of v8 is written with `min_version: 7`, so the builds before it still open it.

<a id="the-brief"></a>**Brief (v7, optional).** What the video is for: `purpose`, `audience`, `platform` and `tone` (500 letters each), `length` (ticks), `aspect`, `must_include`, `must_avoid` and `notes` (20 texts each) and `reference`, all optional. `reference` is the id of a video of the project that the user wants this one to be like: `check_edit` compares the numbers with it. When the file is gone, it counts as none. Nothing is rendered from it; people and agents read it. `by_user` names the parts the user set: `Brief::change` refuses an agent that wants to replace one, and `notes` are the user's alone. It is left out of the file while it is empty.

**Extensions.** A map from a namespaced name (`vendor.feature`) to any JSON value, on the project, an asset or a clip. Nothing reads it here; it is written back unchanged, copied with a clip that is split or duplicated, and part of undo.

**Parts this build does not have.** An effect, filter, transition, animation or voice effect with an unknown id, or an effect with a newer `version`, is kept and skipped when drawing (`reframe_render::unavailable`). The app names them when the project opens and marks the effect as not available.

**Facts.** The app records them at import and when it finds a file without them (`ProjectStore::record_facts`; not an edit, so nothing to undo). A project whose media is missing is laid out from them. They are a claim by the file and are never used to size memory.

**The older file.** Before the first save of a file written in an older format, the store copies it to `project.v<n>.json`, once, and never overwrites that copy.

### Analysis

Stabilization and flicker removal need values measured in the video, one per picture. The project stores the setting and the name of a measurement; the values are in `analysis/<name>.bin` (`crates/core/src/analysis.rs`). An hour of stabilized video adds under 1 KB to `project.json`.

- **Name:** `method-version-content-from-to-step`, for example `stabilize-1-9f2c41d07be35a68-0-84672000000-23520000`. `content` identifies the video by its size and sixteen samples of 64 KB. `from`, `to` and `step` are ticks of source time.
- **File:** `RFAN`, the values as little-endian doubles, and their CRC-32. Stabilization: the zoom, then right, down (source pixels), rotation (radians) and scale per picture. Flicker: one gain per picture.
- **Lookup is by source time:** a frame uses the last value at or before the source time it shows. Splitting, trimming, speed, reverse and freeze need no change, and clips cut from one recording share a file. Two seconds more than a clip shows are measured on either side.
- **Missing** means: no name yet, no file, or the clip shows more than was measured. The app then shows the clip without it, says so in Smart tools, and measures in the background; this is not an edit and has no undo step. An export waits: it is refused with the reason until the measurement is there. `reframe export` measures first.
- **Nothing here must be kept.** Deleting the folder costs only the time to measure again. A damaged file counts as missing. A folder that is a link is refused.

Tracking and auto reframe write ordinary keyframes, which the user edits: those are part of the project.

## Schema

[`docs/schema/project-v8.schema.json`](../schema/project-v8.schema.json) describes the current format for other tools. `cargo xtask schema` writes it from the Rust types (`reframe-core` with the `schema` feature, which no app turns on). Tests fail when it is out of date, when it refuses an upgraded example from `crates/core/tests/fixtures/`, or when it accepts a shape the reader refuses. It covers the shape only: limits, references and overlaps are checked by `Project::validate`.

### Migration

`migrate::upgrade` rewrites the JSON value before the strict model is read. **v1 → v2:** a clip's `asset` becomes `kind: {"type": "media", "asset": …}`; everything new in v2 has a default. **v2 → v3:** version stamp only; v3 adds the clip fields `stabilization`, `deflicker`, `slowmo`, `cutout` and the caption style fields `highlight_color`, `highlight_words`, all optional with defaults. **v3 → v4:** the previous boolean `audio.vocal_isolation` becomes `"isolate"` when true and `"off"` when false; optional `audio.duck` has defaults. **v4 → v5:** version stamp only; v5 adds optional track switches with false defaults. **v5 → v6:** version stamp only; v6 adds optional cue `lane` and project `teleprompter` settings with defaults. The bump exists because the model rejects unknown fields: older builds refuse newer files instead of misreading them. Checked-in v1–v5 fixtures (`crates/core/tests/fixtures/`) are loaded, kept clip for clip, re-saved as v7 and checked for idempotence; files newer than this build are refused, never guessed.

**v6 → v7:** `stabilization` and `deflicker` held one measured value per clip frame, which a split, trim or re-time made wrong. Only the setting is kept (`{}`), also inside compound clips. The app measures the videos again in the background, and the command line does before an export ([Analysis](#analysis)). `animation_in`, `animation_out` and `animation_loop` become the list `animations`; files of version 7 written between two releases are changed the same way.

**v7 → v8:** version stamp only; v8 adds `kind`, `by_agent` of a node (an agent made it; only written for layers of a still), and `guides` of a still (lines to put things along, at most 100 each way, never drawn), and `combine` of a group node (`unite`, `subtract`, `intersect`, `exclude`): the shapes, texts and groups in it are drawn as one shape with the group's own `fill` and `stroke`. Also in v8, all optional: more fills and lines of a node (`fills`, `strokes`), a line inside or outside of the edge (`align`), `corners`, the `angular` paint, and in rows and columns `padding` (top, right, bottom, left), `wrap` and `grow`, `photo` of a picture, `brush`, nodes of the type `painting`, and `how` in `made` of an asset (`task`, `width`, `height`, `seed`, the assets it was made `from`, the filled `area`, the pixels it was `grown` by, and the `group` of answers to one wish). A project without any of these still opens in the builds before.

## Operations

Every change is an `Operation` (serde: `{"op": "snake_case_name", …fields}`), applied by `reframe_core::apply(&mut Project, Operation) -> Result<Applied, OpError>` (or `apply_with(…, &dyn EffectRegistry)`).

**Atomicity.** The operation runs on a scratch copy, the *whole* project is validated, and only then replaces the real one: a failed operation leaves the project byte-identical (tested over random sequences and hostile numbers). **Inverse and change set are derived from a diff** of the before and after states, so they are correct by construction: `Applied { inverse: Operation::Restore{patch}, changes: ChangeSet{tracks, clips, time_range, kinds}, created: Vec<Id> }`. `Restore` records the previous value of every part that changed, tracks at clip-list granularity, and the id counter, so undo is byte-identical. `ChangeKind` is one of `assets`, `track_structure`, `track_switches`, `clips`, `canvas`, `markers`, `pins`, `stills`, `captions`, `meta`, `magnet`; `time_range` is the hull of old and new spans of everything that changed.

**Ids** are allocated sequentially from `Project::next_id()`; `created` lists them. Inside a `Batch` the n-th allocation receives `next_id + n`, so later steps can name earlier steps' results.

**Main-track magnet** (`Timeline.magnet`, on by default): an operation that touches the main track closes its gaps afterwards (clips packed from zero), and inserting a clip ripples later clips right; an insertion point inside a clip is `Overlap`. With the magnet off the main track behaves like any other track. Other tracks never ripple unless asked (`ripple: true`), and overlaps are errors.

| Operation | Fields | Notes |
|-----------|--------|-------|
| `import_asset` | `kind`, `path` | registers a file already under `media/`; duplicate path is an error |
| `set_credit` | `asset`, `credit?` `{title?, author?, licence?, source?}` | whose work a file is; at most 300 letters each |
| `remove_asset` | `asset` | fails while anything still uses it |
| `add_track` | `kind` (overlay/audio), `index?` | overlays default to the top, audio to the end |
| `remove_track` | `track` | not the main track |
| `reorder_track` | `track`, `index` | within its group |
| `set_magnet` | `on` | |
| `add_clip` | `track`, `kind`, `start`, `duration`, `trim_in?` | any clip kind |
| `move_clip` | `clip`, `track`, `start` | across tracks; magnet rules apply |
| `trim_clip` | `clip`, `edge` (head/tail), `delta`, `ripple?` | keeps source alignment through the time map (rate, reverse, curve offset), re-bases keyframes, clamps fades and transitions to the new length |
| `split_clip` | `clip`, `at` | `at` strictly inside; right half gets fresh ids (effects too); edge decorations stay on their side |
| `delete_clip` | `clip`, `ripple?` | |
| `duplicate_clip` | `clip`, `track?`, `start?` | fresh ids; default: right after the original |
| `set_transform` / `set_opacity` / `set_blend` / `set_crop` | `clip`, value | |
| `set_mask` / `set_chroma_key` / `set_adjustment` / `set_filter` / `set_lut` | `clip`, value or `null` | removing a mask drops its keyframes |
| `set_transition` | `clip`, `edge`, `transition?` | head = in, tail = out |
| `set_animation` | `clip`, `slot` (in, out, loop, once), `animation {id, duration}?` | one preset for the whole clip, in place of what it has in this slot |
| `add_animations` | `clip`, `animations[]` | adds to what is there; ids in the list only tell its members apart, for `after` |
| `update_animation` | `clip`, `animation`, `changes` | a merge patch, like `update_node` |
| `remove_animation` | `clip`, `animation` | what came after it keeps its time |
| `animations_to_keyframes` | `clip`, `animation?` | one, or all that can be |
| `set_speed` | `clip`, `rate` | keeps the source range; timeline length follows |
| `set_speed_curve` | `clip`, `curve?` | `null` returns to constant 1x over the same source range |
| `reverse` | `clip`, `reverse` | |
| `freeze` | `clip`, `at`, `duration` | splits the clip and inserts a `freeze` clip of the source frame at `at`, rippling later clips |
| `add_effect` | `clip`, `id`, `params?`, `index?` | allocates the effect `uid` |
| `remove_effect` / `update_effect` / `reorder_effect` | `clip`, `uid`, … | keyframes of removed effects/params are dropped |
| `set_keyframe` | `clip`, `path`, `time`, `value`, `interpolation?` | replaces a key at the same time |
| `remove_keyframe` | `clip`, `path`, `time` | removing the last key removes the track |
| `set_brand` | `brand?` | gives the project a kit, or takes it away |
| `add_text` / `update_text` | `track`, `content`, `start`, `duration` / `clip`, `content` | |
| `add_sticker` | `track`, `asset`, `start`, `duration` | |
| `add_node` | `clip`, `parent?`, `index?`, `node` | into a group or the graphic, on top or at `index` from the bottom. A graphic clip itself comes from `add_clip`. Ids in new nodes only tell them apart (for mattes) and may be left out; the project gives fresh ones, each node before its children |
| `update_node` | `clip`, `node`, `changes` | a JSON merge patch (RFC 7396) of the node as it is in the file: other fields stay, `null` is the default, an object of another `type` replaces the old one. Not for `id` and `children` |
| `move_node` | `clip`, `node`, `parent?`, `index?` | another order or another group |
| `move_nodes` | `clip`, `nodes`, `parent?`, `index?` | several at once, so that marks and masks among them stay |
| `delete_node` | `clip`, `node` | with its children, their keyframes, and mattes that name them |
| `set_graphic_size` | `clip`, `width`, `height`, `fit?` | the design size; nodes keep their places |
| `set_graphic_camera` | `clip`, `camera` | where the camera looks when no animation moves it |
| `put_on_device` | `clip`, `device?` | a video, photo, sticker, text or graphic goes on the screen of a device; the clip becomes a graphic. Refused for a clip that plays backwards or along a speed curve, has captions of its own, or is stabilized, deflickered, slowed down smoothly or cut out. Clips linked to it can no longer be linked: they follow it from the main track, and form a group with it elsewhere |
| `convert_to_graphic` | `clip` | a text clip, picture sticker or photo becomes a graphic of one node that looks the same. Refused for photos with a crop, for text with a crop, a mask or a moved anchor, and for pictures of unknown size |
| `add_marker` / `move_marker` / `remove_marker` | `time`, `label`, `color?` / `marker`, `time` / `marker` | |
| `set_source_color` | `clip`, `source_color` | `automatic` converts HDR and wide-colour video, `off` shows its values as they are |
| `set_motion_blur` | `clip`, `shutter` | 0 is sharp, 0.5 looks like a film camera, 1 is the longest blur |
| `set_canvas` / `set_background` / `rename_project` | | |
| `set_lut_colors` | What the table of a `lut` asset expects and gives: `normal` (also for camera log), `hlg` or `pq` | Fails for other assets |
| `set_color` | How the colours of the whole project are calculated (`canvas.color`). No clip changes | |
| `set_audio_props` | `clip`, `audio` | undoable per-clip audio settings, including auto-ducking (`duck: {amount_db, attack, release}`) and vocal mode (`off`, `isolate`, `remove`); CLI: `reframe ops apply` |
| `attach_track` | `clip`, `keys[]` (`time`, position, scale, rotation) | Replaces transform keyframe tracks for a text/sticker overlay; validated and undoable |
| `set_smart_processing` | `clip`, `stabilization?`, `deflicker?`, `slowmo`, `cutout` | validated, undoable per-clip smart render data |
| `extract_audio` | `clip`, `track?` | audio clip with `extracted_from`; the original is muted; reuses a free audio track or adds one |
| `link_clips` / `unlink_clips` | `clips[]` | see Links, groups and followers |
| `sync_link` | `clip` | moves the clips linked to it back in sync |
| `group_clips` / `release_group` | `clips[]`, `name?` / `group` | a group whose clips are all named goes inside the new one |
| `set_follow` | `item` (clip or marker), `on` | not for clips on the main track |
| `alone` | `ops[]` | like `batch`, without the clips linked to or grouped with the named ones |
| `create_compound` / `ungroup` | `clips[]` / `clip` | compound keeps gaps and offsets in a nested timeline; ungroup requires default speed and drops the compound's own styling |
| `import_captions` | `cues`, `replace?` | timeline cues; `replace` removes all captions first, those of clips too |
| `add_cue` / `update_cue` / `remove_cue` / `split_cue` / `merge_cues` / `style_cues` | | split/merge keep word timings consistent. A cue of a set keeps its times in the source |
| `caption_clips` | `clips[]`, `cues[]` (source time) | the clips play one asset; replaces what they had in the same lanes, so a translation joins the original |
| `attach_cues` | `clip`, `cues[]` | moves timeline cues into the clip, where they are heard now |
| `release_captions` | `clip` | the clip's captions become timeline cues |
| `set_project_kind` | `kind` | `video`, `photo` or `design` (v8) |
| `set_brief` | `brief` | what the video is for (v7); [`Brief::change`](#the-brief) builds it |
| `set_teleprompter` | `script?`, `speed?`, `font_size?`, `mirror?`, `countdown?` | project-level display settings; validated and undoable |
| `add_template` | `track`, `start`, `duration?`, `template`, `values?` | see Templates |
| `set_control` | `clip`, `name`, `value` | writes what the control points at |
| `set_controls` | `clip`, `controls` | none makes it a plain graphic |
| `set_page` | `clip`, `html`, `fit?` | another page in place of this one (v8) |
| `set_page_element` | `clip`, `element`, `html` | HTML in the place of the element with this `id`; nothing takes it away |
| `set_page_picture` | `clip`, `old`, `new` | another picture wherever the page shows `old` |
| `page_to_graphic` | `clip`, `graphic` | a graphic in the place of the page; the nodes get new ids, trim and speed begin anew |
| `batch` | `ops[]` | all or nothing, one undo step; at most 10,000 operations, 4 levels deep |
| `restore` | `patch` | the inverse of everything else; also valid input |

Compound clips' inner clips are edited by ungrouping first.

## History

`History::apply(project, op, gesture)` applies and records; `undo`/`redo` walk the stacks and return the `Step` applied (so callers can log it and read its `ChangeSet`). Entries pair an operation with the `Restore` that reverses it; undoing yields the redo patch, so redo is exact too. A **gesture id** (chosen by the caller, not a clock) merges consecutive operations into one step (`seal()` ends it), including relative ones such as trims. Merging combines the inverses with `Patch::absorb`: every part of the project the gesture touched keeps its value from before the gesture, whichever operation touched it first. Operations that change nothing are not recorded; a new operation clears redo; the history is bounded by entry count (default 500) and total patch weight.

**Authors.** A step records who made it (`Origin`: the user, or the agent with the id of its turn) and an optional label for the undo menu. `History::apply` takes a gesture or an origin. Steps of different authors never merge. `turn_steps(turn)` says whether a turn's steps are the last ones and can be undone together.

## Autosave, saving and recovery (`ProjectStore`)

- `ProjectStore::create / open` take the advisory lock (`std::fs::File::try_lock`), validate, and report missing media as a typed list (`OpenReport.missing_media`; clips are never dropped), a migration (`migrated_from`) and any recoverable journal (`recoverable_ops`).
- `save()` writes `project.json.part`, fsyncs, renames over `project.json`, fsyncs the folder and starts a fresh journal: a crash leaves the old or the new file, never a mix.
- `apply/undo/redo` append every applied operation (undo and redo as their `Restore`) to `autosave/journal.log`: one record per line, `<crc32 hex> <json>`, fsynced. The first record carries the CRC-32 of the `project.json` the log builds on, so a journal that outlived a successful save is recognised as stale and ignored.
- A record of the agent also names its turn. Records of the user look as they always did, so older journals replay unchanged.
- `checkpoint(turn, label)` writes the project to `autosave/checkpoints/<id>.json`: a line that describes the version, then the project. `Project::change_into(earlier)` makes the operation that goes back to it, which is an edit like any other. The newest 30 are kept, 64 MB at most, and never any media. Deleting the folder loses only the way back.
- `draft::save` writes a copy of the project that somebody else works in to `autosave/drafts/<number>.json`: a line that says whose it is, the project it began with, and the draft, one line each. `merge(base, current, draft)` brings it back. Things are matched by id: what only one side changed is taken over, and what both changed is a conflict that stops everything. The main track counts as one thing, because every cut on it moves what follows. A draft numbers its new things in a range of its own (`Project::set_apart`). There are 8 at most.
- After a crash `open` reports `recoverable_ops`; editing or saving is refused (`RecoveryPending`) until `recover()` replays the journal (a truncated or corrupt final record is dropped; replay stops at the first operation that no longer applies) or `discard_recovery()` deletes it.
- Paths: asset paths are validated syntactically and by canonicalization; anything that resolves outside the project's `media/`, including through symlinks, is `PathEscape` (an escaping asset in `project.json` refuses to open).
- `import_media(path)` brings a regular file into `media/` under a sanitized, collision-safe name (`name.ext`, `name-1.ext`, …; the name is reserved with `create_new`, so races cannot overwrite). It is split so the copy can run without the store: `plan_import(source, kind)` checks the file, the size limit (default 64 GiB, `StoreLimits`), the kind and the `media/` containment and returns a `Send` `ImportPlan`; `ImportPlan::run(progress)` clones the file where the platform allows it (`clonefile` on macOS, `FICLONE` on Linux) and otherwise copies it after a free-space check (unix), reports progress and can be cancelled; `finish_import` applies `import_asset`. Nothing is published until the final check passes, and a leftover `.import-*.part` is removed on open. The source is never modified and undo never deletes user media.
- `ProjectStore::list_projects(directory)` returns immediate valid project folders; `duplicate_project(source, target)` validates and copies present media through a sibling staging folder before atomic rename; `delete_project(folder)` validates and acquires the project lock before removal.

## CLI

| Command | Does |
|---------|------|
| `reframe new <folder> [--name --kind video\|photo\|design --photo FILE --size WxH --fps N[/D]]` | create a project; a photo gives its own size |
| `reframe info <folder>` | validate and summarize (format, canvas, duration, tracks, clips, assets, markers, captions, magnet, migration, missing media, recoverable edits) |
| `reframe import <folder> <file>` | clone or copy media in and register it |
| `reframe ops apply <folder> <ops.json> [--dry-run]` | apply an operation (or an array, or `{"ops": […]}`) as one undo step; written only if all succeed |
| `reframe captions import <folder> <file> [--format srt\|vtt\|lrc\|ass] [--replace]` | add cues |
| `reframe captions export <folder> <file> [--format …]` | write cues (atomic) |
| `reframe page add <folder> <file.html> [--at t] [--own] [--set NAME=VALUE]` | put a page on the timeline, for as long as it moves |
| `reframe page set <folder> --clip <id> [--html file] [--element ID=file] [--set NAME=VALUE]` / `reframe page show <folder> --clip <id>` | change a page or an element of it, or list what can be changed by name; print its HTML |
| `reframe page layers <folder> --clip <id>` | make a graphic of a page, every box and text a layer |
| `reframe smart <folder> beats <clip>` / `silence <clip> [--min-seconds n]` / `scenes <clip>` | mark the beats, the edges of silent stretches or the scene changes a clip plays, where they are on the timeline |
| `reframe smart <folder> remove-silences <clip>` | cut the silent stretches out of a clip |
| `reframe smart <folder> stabilize|deflicker|reframe|slowmo <clip>` / `colormatch <clip> <reference-asset>` | the same actions as the app's Smart panel (`reframe-session`): analyze a clip and apply validated smart-processing, crop-keyframe or adjustment operations |
| `reframe smart <folder> track <clip> --overlay <id> --region x,y,w,h [--start seconds]` | Track the selected canvas rectangle through the target clip's shown frames and attach position/scale/rotation keys to a text or sticker overlay |
| `reframe projects list <directory>` | list direct child project folders |
| `reframe projects duplicate <source> <target>` | copy a validated project and its present media |
| `reframe projects delete <folder>` | delete a validated project folder after acquiring its lock |
| `reframe agent run "<request>" --project <folder> --service <id> --model <id>` | let the built-in agent edit it, with your key ([Agent Crate](./agent-crate.md#the-loop-engine-agent-conversation)); needs `--features agent` |
| `reframe agent eval --service <id> --model <id>` | grade a model on 20 editing tasks, with your key ([agent evaluation](./agent-evaluation.md)); `agent eval-check` tests the graders without a model |
| `reframe mcp --project <folder> [--read-only] [--models <folder>]` | let an agent edit the project ([Connect an Agent](./connect-an-agent.md)); needs `--features mcp` |
| `reframe recover <folder> [--discard]` | replay or discard a crashed session's journal |

Errors exit with code 2 and a message on stderr.

## Snapping

`snap::snap(timeline, t, tolerance, extra_targets, exclude)` returns the nearest clip edge (or extra target such as a marker or the playhead) within `tolerance` (ties go earlier; negative tolerance snaps nothing); `edge_targets` lists the edges; `snap_span` snaps either end of a dragged clip.

## Format version 7, still to come (design)

> **Status: Design.** One update for every planned change to the file (#140), so projects break compatibility once. Each part below lands with the issue named beside it; until a release ships v7, all of them join the same version. What is built is described above.

**Measured data is not project data.** The project stores settings and a key. Measurements live beside it and can be rebuilt.

### New and changed parts

```
Project   + color

Color       { mode: standard | standard_linear | hdr }                  // absent = standard, today's look
```

**Colour (#130, #143).** `standard` is exactly today's picture, and what every older project gets. `standard_linear` blends and blurs in linear light and is the default for new projects once #143 lands. `hdr` works in BT.2020.

Brand colours (#113) and the values a graphic exposes (#114) also join this version.

## Not built yet

- Source-length checks: core does not probe media, so `trim_in + span` beyond the real file length is not rejected here (the engine clamps at decode time).
- Relink UI.
- Editing the inner clips of a compound without ungrouping.
- Auto-captions from speech (the AI crate will emit `import_captions`).
- A binary snapshot for very large projects (JSON only; benchmark later).
