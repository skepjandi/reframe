# fx crate: colour, effects and text

> **Status: implemented and tested** (`crates/fx`, package `reframe-fx`). Effects and grading work on every kind of picture (`Raster<S>`, see [Engine crate](./engine-crate.md)); text is drawn on `Frame` (RGBA8, straight alpha, sRGB). The tables below are generated from the registries by `crates/fx/tests/wiki_tables.rs` and cannot drift: the test fails when they differ from the code, and `REFRAME_UPDATE_DOCS=1 cargo test -p reframe-fx --test wiki_tables` rewrites them.

## Guarantees

- **Pure and deterministic.** Every operation is a function of `(frame, parameters, time, seed)`; nothing reads a clock, a global or the network.
- **Thread-count independent.** Row-parallel on rayon, each output pixel computed from the input only, so results are bit-identical on 1 or N threads (tested for grading, effects and text).
- **Alpha is preserved** by grading and filters; effects that move pixels move alpha with them and blend in premultiplied space.
- **Hostile input is a typed error** (`FxError`): NaN, infinities, out-of-range, wrong kind, unknown ids, oversized text/canvases, malformed `.cube` files. No `unwrap`/`panic` outside tests.
- The compositor (`reframe-engine`) owns blend, transform, mask and transition code; this crate has none.

## Modules

| Module | Contents |
|---|---|
| `adjust` | `Adjustments` sliders, `ADJUSTMENT_PARAMS` (range and neutral value for each) |
| `hsl`, `curves`, `grade` | 8-band HSL qualifiers, monotone cubic curves (256-entry LUTs), levels, lift/gamma/gain; `Look` combines all of them (+ an optional LUT layer) and `Look::apply` runs them in a fixed order |
| `lut` | `.cube` 1D/3D parser, generators, trilinear and tetrahedral sampling |
| `filters` | `Filter` presets (a `Look` each), `filters::all/get`, `apply_with_strength` |
| `effects` | `EffectDef` registry with typed `ParamSpec` schemas; `effects::get(id)`, `apply(id, frame, &Params, &Context)` |
| `text` | `TextEngine`, `TextStyle`, `render_text`, `measure_text`, animation helpers, `presets` |
| `pixels`, `color` | shared sampling, blur kernels, colour maths |

### Grading order

`Look::apply` validates every parameter, returns a clone for the neutral look (bit-exact identity), and otherwise runs per pixel in this order: levels, exposure (linear light), white balance (temperature, tint; linear light), colour balance, highlights/shadows/whites/blacks, brightness, contrast, HSL bands, hue rotation, saturation, vibrance, curves, LUT layer, fade, vignette, grain; then unsharp-mask sharpening over the result. Stages that are only defined up to white (levels, colour balance, tone, HSL, vibrance, curves, LUT) scale brighter colours into their range and back, so highlights take the look of white instead of being cut off. Saturation -1 is exact Rec. 709 luma, exposure +1 stop doubles linear light; both are tested.

### LUTs

`Lut::parse_cube` accepts `.cube` with `LUT_1D_SIZE` (2..=16384) or `LUT_3D_SIZE` (2..=65), `TITLE`, `DOMAIN_MIN/MAX`, comments. Rejected with a typed `LutError`: files over 32 MiB, invalid UTF-8, unknown keywords, NaN/inf/non-numeric data, wrong row counts, duplicate or missing size, sizes out of range, inverted domains. Sampling is tetrahedral (default) or trilinear; an identity LUT reproduces its input within one 8-bit step.

A `LutLayer` can state its colours (`LutColors`: what the table expects and what it gives, each `Normal`, `Hlg` or `Pq`). The picture is converted for the lookup and back. Tables for normal video, camera log included, need no conversion in normal projects; in HDR projects they get the same values as in a normal one. `None` is for tables made for the values of the picture itself, as in the built-in filters.

### Effects

An effect is one generic function `fn(picture, resolved params, context) -> picture`, registered for all three kinds of picture with `runs!`. Its `light` says what it is made for: averaging pixels (blurs, tiles, distortions) is closest to nature in linear light, while looks and sliders expect encoded values. `Context::in_light(Light::Linear)` turns linear light on; `EffectDef::apply` then converts around the effects that want it. Bytes are always calculated encoded, because they have too few dark levels. `tests/deep.rs` runs the whole registry on every kind. `ParamSpec` carries name, kind (`float`, `int`, `bool`, `angle`, `seed`), min, max and default so the UI can build controls and core can validate keyframed values. Output dimensions always equal input dimensions. Unknown parameter names, non-finite and out-of-range values, and non-integral values for integer kinds are rejected. `Context::at(seconds)` supplies time; a seed parameter makes random patterns repeatable.

### Text

- `TextEngine::new()` holds only the bundled fonts (hermetic). `with_system_fonts()` adds installed fonts; `load_font_data` / `load_font_file` add a user font and return the family name to use in `FontSource::Family`. `font_families()` lists the bundled and installed families; installed fonts are looked up once, when a text first names one or the list is asked for. A family that is not there falls back to Noto Sans. Unknown families fall back to a bundled font.
- Shaping, bidi and complex scripts come from cosmic-text (harfrust). RTL paragraphs are detected automatically (`TextMetrics::rtl`); `TextAlign::Start` follows the paragraph direction.
- `TextStyle`: font, size (1..=1024 px), weight (100..=900; a font with a `wght` axis has every weight), synthetic italic (12 degree shear), colour or gradient `fill`, `Stroke`, more `outlines` around it, `Shadow` (offset, gaussian blur, colour), `Background` (padding, corner radius), alignment (start/left/center/right/justify), line height, letter spacing (em), underline, `max_width` wrapping, `max_lines` with an ellipsis, `balance` for lines of similar length, and `path`, a line that the letters stand on.
- `spans` give a range of characters its own font, scale, weight, italic, underline, colour, letter spacing or highlight box. Letters that a script joins stay one piece, whatever the spans and animations do.
- Compositing order: background, highlights, shadow (from stroke + fill), outlines from the widest to the narrowest, stroke, fill. Outlines are exact Euclidean distance outlines. Colour emoji keep their own colours.
- Limits: text up to 20,000 bytes; canvases up to 8192 x 8192 pixels (typed error beyond).
- Animation: `render_text_animated(style, text, &TextAnimation { unit, effect, stagger, seed }, progress)` or the pure `element_state(anim, index, count, progress)`. Every effect is neutral at progress 1; the canvas is padded so its size is identical for every progress value.
- A letter that no loaded font has is looked up among the installed fonts. `use_font_file` makes the font of a project known, before an installed one of the same name; `reframe_core::font::embedding` reads from the file whether its licence allows a copy, and the store refuses the import if not.
- Known limitations: italic is synthetic, not a real italic face; only the weight of a variable font can be chosen, because `cosmic-text` 0.19 sets no other axis (so width and optical size stay at their defaults); the bundled fonts cover Latin, Greek, Cyrillic and Arabic scripts, others need a font of the project or the system.

### Fonts

`assets/fonts` (4.3 MB): Noto Sans Regular and Bold, Noto Sans Arabic Regular, and Anton, Bangers, Bebas Neue, Caveat, DM Serif Display, Fredoka, Inter, JetBrains Mono, Oswald, Pacifico, Playfair Display and Space Grotesk. All are SIL OFL 1.1 (`OFL*.txt`), with source URLs and SHA-256 sums in `assets/fonts/README.md`. They are embedded with `include_bytes!`.

## Dependencies added

| Crate | Version | License | Recent downloads (90 days) | Last release |
|---|---|---|---|---|
| `cosmic-text` | 0.19.0 | MIT OR Apache-2.0 | 5.8 M | 2026-04-22 |
| `unicode-segmentation` | 1.12 | MIT OR Apache-2.0 | see [Dependencies](./dependencies.md) | |
| `rayon` | 1.12.0 | MIT OR Apache-2.0 | 183.7 M | 2026-04-14 |
| `proptest` (dev) | 1.12.0 | MIT OR Apache-2.0 | 86.3 M | 2026-10-10 |

Data from the crates.io API on 2026-11-28. `cargo deny` ignores RUSTSEC-2026-0192 (`ttf-parser` is unmaintained, no vulnerability): it is a hard dependency of `fontdb`, which cosmic-text 0.19 requires. Exit plan: drop the ignore when fontdb/cosmic-text move to skrifa. Reason recorded in `deny.toml`.

## Adjustments

<!-- BEGIN GENERATED:adjustments -->
| Parameter | Range | Neutral | Meaning |
|---|---|---|---|
| `exposure` | -5 to 5 | 0 | Stops of exposure applied in linear light (+1 doubles light) |
| `temperature` | -1 to 1 | 0 | Cool (-) to warm (+) white balance in linear light |
| `tint` | -1 to 1 | 0 | Green (-) to magenta (+) white balance in linear light |
| `highlights` | -1 to 1 | 0 | Darken (-) or brighten (+) the bright tones |
| `shadows` | -1 to 1 | 0 | Deepen (-) or lift (+) the dark tones |
| `whites` | -1 to 1 | 0 | Pull in (-) or push out (+) the white point |
| `blacks` | -1 to 1 | 0 | Crush (-) or lift (+) the black point |
| `brightness` | -1 to 1 | 0 | Offset added to every channel (sRGB encoded) |
| `contrast` | -1 to 1 | 0 | Scale around mid grey; -1 is flat grey |
| `hue` | -180 to 180 | 0 | Hue rotation in degrees |
| `saturation` | -1 to 1 | 0 | -1 is Rec. 709 luma grey, +1 doubles chroma |
| `vibrance` | -1 to 1 | 0 | Saturation that favours muted colours |
| `fade` | 0 to 1 | 0 | Lift the blacks towards grey for a faded print |
| `sharpen` | 0 to 1 | 0 | Unsharp mask strength (radius 1 px) |
| `vignette` | -1 to 1 | 0 | Darken (+) or lighten (-) the corners |
| `grain` | 0 to 1 | 0 | Seeded luminance grain |

HSL qualifier bands: `red`, `orange`, `yellow`, `green`, `aqua`, `blue`, `purple`, `magenta`.
<!-- END GENERATED:adjustments -->

## Filter presets

All looks are original parameter sets (several use a generated 3D LUT); none is copied from another product.

<!-- BEGIN GENERATED:filters -->
35 filters.

| Id | Name | Category | Non-neutral settings |
|---|---|---|---|
| `mono` | Mono | Black & white | saturation -1 |
| `noir` | Noir | Black & white | blacks -0.30000001192092896, contrast 0.3499999940395355, saturation -1, vignette 0.5 |
| `silver` | Silver | Black & white | highlights 0.15000000596046448, contrast -0.10000000149011612, saturation -1, curves |
| `graphite` | Graphite | Black & white | exposure -0.30000001192092896, contrast 0.20000000298023224, saturation -1, grain 0.3499999940395355 |
| `faded_film` | Faded Film | Film | temperature 0.10000000149011612, contrast -0.10000000149011612, saturation -0.20000000298023224, fade 0.550000011920929 |
| `film_400` | Film 400 | Film | contrast 0.15000000596046448, saturation 0.10000000149011612, grain 0.4000000059604645, curves |
| `slide` | Slide | Film | contrast 0.30000001192092896, saturation 0.30000001192092896, vignette 0.20000000298023224 |
| `kodak_dusk` | Dusk Roll | Film | temperature 0.25, shadows 0.20000000298023224, saturation 0.10000000149011612, fade 0.15000000596046448, colour balance |
| `sunlit` | Sunlit | Warm | exposure 0.20000000298023224, temperature 0.4000000059604645, highlights -0.10000000149011612 |
| `golden_hour` | Golden Hour | Warm | temperature 0.550000011920929, tint 0.05000000074505806, saturation 0.20000000298023224, vignette 0.25, colour balance |
| `amber` | Amber | Warm | temperature 0.699999988079071, contrast 0.10000000149011612, fade 0.10000000149011612 |
| `ember` | Ember | Warm | exposure -0.20000000298023224, temperature 0.3499999940395355, contrast 0.20000000298023224, HSL |
| `frost` | Frost | Cool | exposure 0.15000000596046448, temperature -0.5, saturation -0.10000000149011612 |
| `glacier` | Glacier | Cool | temperature -0.4000000059604645, tint -0.10000000149011612, highlights 0.10000000149011612, contrast 0.15000000596046448 |
| `deep_sea` | Deep Sea | Cool | exposure -0.30000001192092896, temperature -0.30000001192092896, saturation 0.10000000149011612, colour balance, HSL |
| `moonlight` | Moonlight | Cool | exposure -0.4000000059604645, temperature -0.3499999940395355, saturation -0.25, vignette 0.30000001192092896 |
| `teal_orange` | Teal & Orange | Cinematic | contrast 0.15000000596046448, saturation 0.10000000149011612, colour balance |
| `blockbuster` | Blockbuster | Cinematic | contrast 0.30000001192092896, saturation -0.05000000074505806, vignette 0.3499999940395355, colour balance |
| `matte` | Matte | Cinematic | blacks 0.20000000298023224, contrast 0.10000000149011612, saturation -0.10000000149011612, fade 0.4000000059604645 |
| `bleach_bypass` | Bleach Bypass | Cinematic | highlights 0.10000000149011612, contrast 0.4000000059604645, saturation -0.5 |
| `neon_night` | Neon Night | Mood | exposure -0.4000000059604645, contrast 0.30000001192092896, saturation 0.4000000059604645, vignette 0.4000000059604645, colour balance |
| `night_vision` | Night Vision | Mood | exposure 0.4000000059604645, contrast 0.20000000298023224, grain 0.5, generated LUT |
| `cyberpunk` | Cyberpunk | Mood | contrast 0.25, saturation 0.3499999940395355, vignette 0.30000001192092896, colour balance, HSL |
| `dream` | Dream | Mood | exposure 0.25, tint 0.15000000596046448, contrast -0.20000000298023224, saturation 0.10000000149011612, fade 0.20000000298023224 |
| `gloom` | Gloom | Mood | exposure -0.5, contrast 0.20000000298023224, saturation -0.3499999940395355, vignette 0.5 |
| `vivid` | Vivid | Vivid | contrast 0.15000000596046448, saturation 0.3499999940395355, vibrance 0.30000001192092896 |
| `pop` | Pop | Vivid | exposure 0.10000000149011612, contrast 0.25, saturation 0.5, sharpen 0.30000001192092896 |
| `food` | Tasty | Vivid | temperature 0.20000000298023224, shadows 0.15000000596046448, contrast 0.15000000596046448, saturation 0.25, HSL |
| `fresh_green` | Fresh Green | Vivid | exposure 0.10000000149011612, vibrance 0.30000001192092896, HSL |
| `vintage` | Vintage | Retro | temperature 0.30000001192092896, saturation -0.25, fade 0.3499999940395355, vignette 0.3499999940395355, grain 0.25 |
| `sepia` | Sepia | Retro | generated LUT |
| `polaroid` | Instant | Retro | temperature 0.15000000596046448, tint 0.10000000149011612, contrast -0.05000000074505806, fade 0.30000001192092896, vignette 0.20000000298023224, colour balance |
| `cross_process` | Cross Process | Retro | saturation 0.10000000149011612, generated LUT |
| `sunset_wash` | Sunset Wash | Retro | temperature 0.4000000059604645, saturation 0.15000000596046448, fade 0.25, colour balance |
| `pastel` | Pastel | Mood | exposure 0.30000001192092896, contrast -0.30000001192092896, saturation -0.15000000596046448, fade 0.25 |
<!-- END GENERATED:filters -->

## Effects

<!-- BEGIN GENERATED:effects -->
49 effects.

| Id | Name | Category | Light | Parameters: kind min..max (default) |
|---|---|---|---|---|
| `gaussian_blur` | Gaussian blur | Blur | Linear | `radius` float 0..64 (4) |
| `box_blur` | Box blur | Blur | Linear | `radius` int 0..64 (3) |
| `motion_blur` | Motion blur | Blur | Linear | `length` float 0..200 (20)<br>`angle` angle 0..360 (0) |
| `radial_blur` | Spin blur | Blur | Linear | `amount` float 0..90 (10)<br>`center_x` float 0..1 (0.5)<br>`center_y` float 0..1 (0.5) |
| `zoom_blur` | Zoom blur | Blur | Linear | `amount` float 0..1 (0.2)<br>`center_x` float 0..1 (0.5)<br>`center_y` float 0..1 (0.5) |
| `sharpen` | Sharpen | Blur | Encoded | `amount` float 0..4 (1)<br>`radius` float 0.5..10 (1) |
| `tilt_shift` | Tilt shift | Blur | Linear | `radius` float 0..32 (6)<br>`focus` float 0..1 (0.5)<br>`band` float 0..1 (0.15)<br>`softness` float 0.01..1 (0.25) |
| `blur_vignette` | Blur vignette | Blur | Linear | `radius` float 0..32 (6)<br>`inner` float 0..1 (0.4)<br>`softness` float 0.01..1 (0.4) |
| `pixelate` | Pixelate | Distort | Linear | `size` int 1..256 (8) |
| `mosaic` | Mosaic tiles | Distort | Linear | `size` int 2..256 (16)<br>`gap` int 0..16 (1) |
| `mirror` | Mirror | Distort | Encoded | `mode` int 0..3 (0) |
| `kaleidoscope` | Kaleidoscope | Distort | Linear | `segments` int 2..32 (6)<br>`angle` angle 0..360 (0)<br>`zoom` float 0.25..4 (1)<br>`center_x` float 0..1 (0.5)<br>`center_y` float 0..1 (0.5) |
| `wave` | Wave | Distort | Linear | `amplitude` float 0..100 (10)<br>`wavelength` float 2..1000 (80)<br>`speed` float 0..10 (1)<br>`vertical` bool 0..1 (0) |
| `ripple` | Ripple | Distort | Linear | `amplitude` float 0..50 (8)<br>`wavelength` float 4..500 (60)<br>`speed` float 0..10 (1)<br>`center_x` float 0..1 (0.5)<br>`center_y` float 0..1 (0.5) |
| `swirl` | Swirl | Distort | Linear | `angle` float -720..720 (90)<br>`radius` float 0..1 (0.5)<br>`center_x` float 0..1 (0.5)<br>`center_y` float 0..1 (0.5) |
| `bulge` | Bulge | Distort | Linear | `strength` float -1..1 (0.5)<br>`radius` float 0..1 (0.5)<br>`center_x` float 0..1 (0.5)<br>`center_y` float 0..1 (0.5) |
| `pinch` | Pinch | Distort | Linear | `strength` float 0..1 (0.5)<br>`radius` float 0..1 (0.5)<br>`center_x` float 0..1 (0.5)<br>`center_y` float 0..1 (0.5) |
| `fisheye` | Fisheye lens | Distort | Linear | `strength` float 0..1 (0.5) |
| `shake` | Camera shake | Distort | Linear | `amplitude` float 0..100 (8)<br>`frequency` float 0..60 (12)<br>`rotation` float 0..10 (1)<br>`seed` seed 0..1000000 (1) |
| `pulse` | Zoom pulse | Distort | Linear | `amount` float 0..0.5 (0.1)<br>`speed` float 0..10 (2) |
| `vignette` | Vignette | Stylize | Encoded | `amount` float 0..1 (0.6)<br>`radius` float 0..1 (0.35)<br>`softness` float 0.01..1 (0.65) |
| `duotone` | Duotone | Colour | Encoded | `shadow_r` int 0..255 (24)<br>`shadow_g` int 0..255 (16)<br>`shadow_b` int 0..255 (72)<br>`highlight_r` int 0..255 (255)<br>`highlight_g` int 0..255 (196)<br>`highlight_b` int 0..255 (140)<br>`amount` float 0..1 (1) |
| `tritone` | Tritone | Colour | Encoded | `shadow_r` int 0..255 (10)<br>`shadow_g` int 0..255 (20)<br>`shadow_b` int 0..255 (60)<br>`mid_r` int 0..255 (200)<br>`mid_g` int 0..255 (60)<br>`mid_b` int 0..255 (90)<br>`highlight_r` int 0..255 (255)<br>`highlight_g` int 0..255 (240)<br>`highlight_b` int 0..255 (170)<br>`amount` float 0..1 (1) |
| `posterize` | Posterize | Colour | Encoded | `levels` int 2..32 (4) |
| `solarize` | Solarize | Colour | Encoded | `threshold` float 0..1 (0.5) |
| `invert` | Invert | Colour | Encoded | `amount` float 0..1 (1) |
| `threshold` | Black and white threshold | Colour | Encoded | `level` float 0..1 (0.5) |
| `color_wash` | Colour wash | Colour | Encoded | `color_r` int 0..255 (255)<br>`color_g` int 0..255 (140)<br>`color_b` int 0..255 (60)<br>`amount` float 0..1 (0.3) |
| `edge_detect` | Edge detect | Stylize | Encoded | `strength` float 0..4 (1)<br>`mix` float 0..1 (1) |
| `sketch` | Pencil sketch | Stylize | Encoded | `strength` float 0..4 (1.5)<br>`color` float 0..1 (0) |
| `emboss` | Emboss | Stylize | Encoded | `strength` float 0..4 (1)<br>`angle` angle 0..360 (135) |
| `halftone` | Halftone | Stylize | Encoded | `size` int 2..64 (8)<br>`angle` angle 0..360 (45) |
| `scanlines` | Scanlines | Stylize | Encoded | `strength` float 0..1 (0.4)<br>`spacing` int 2..16 (3) |
| `film_grain` | Film grain | Stylize | Encoded | `amount` float 0..1 (0.3)<br>`size` int 1..8 (1)<br>`animated` bool 0..1 (1)<br>`seed` seed 0..1000000 (1) |
| `paper` | Paper | Stylize | Encoded | `amount` float 0..1 (0.5)<br>`size` float 0.5..8 (1)<br>`warmth` float 0..1 (0.4)<br>`seed` seed 0..1000000 (1) |
| `print` | Print | Stylize | Encoded | `amount` float 0..1 (0.5)<br>`shift` float 0..16 (2)<br>`seed` seed 0..1000000 (1) |
| `glitch` | Digital glitch | Glitch | Encoded | `amount` float 0..1 (0.5)<br>`slices` int 1..32 (8)<br>`rgb_split` int 0..64 (6)<br>`scanlines` float 0..1 (0.3)<br>`rate` int 1..60 (12)<br>`seed` seed 0..1000000 (1) |
| `rgb_shift` | RGB shift | Glitch | Encoded | `dx` int -128..128 (6)<br>`dy` int -128..128 (0) |
| `chromatic_aberration` | Chromatic aberration | Glitch | Linear | `strength` float 0..1 (0.3)<br>`center_x` float 0..1 (0.5)<br>`center_y` float 0..1 (0.5) |
| `vhs` | VHS tape | Glitch | Encoded | `bleed` int 0..32 (4)<br>`noise` float 0..1 (0.3)<br>`jitter` int 0..32 (2)<br>`seed` seed 0..1000000 (1) |
| `line_jitter` | Line jitter | Glitch | Encoded | `amount` float 0..32 (4)<br>`rate` int 1..60 (24)<br>`seed` seed 0..1000000 (1) |
| `bloom` | Bloom | Light | Encoded | `threshold` float 0..1 (0.7)<br>`radius` float 0..64 (12)<br>`intensity` float 0..2 (0.8) |
| `glow` | Soft glow | Light | Encoded | `radius` float 0..64 (8)<br>`intensity` float 0..2 (0.6) |
| `flash` | Flash | Light | Encoded | `start` float 0..3600 (0)<br>`duration` float 0.01..60 (0.5)<br>`intensity` float 0..1 (0.8)<br>`color_r` int 0..255 (255)<br>`color_g` int 0..255 (255)<br>`color_b` int 0..255 (255) |
| `strobe` | Strobe | Light | Encoded | `rate` float 0.1..30 (4)<br>`duty` float 0.05..0.95 (0.5)<br>`intensity` float 0..1 (0.6) |
| `light_leak` | Light leak | Light | Encoded | `intensity` float 0..1 (0.6)<br>`hue` float 0..360 (25)<br>`speed` float 0..2 (0.2)<br>`seed` seed 0..1000000 (1) |
| `snow` | Snow | Particles | Encoded | `density` float 0..1 (0.3)<br>`size` float 1..12 (3)<br>`speed` float 0..600 (60)<br>`wind` float -300..300 (20)<br>`seed` seed 0..1000000 (1) |
| `rain` | Rain | Particles | Encoded | `density` float 0..1 (0.3)<br>`length` float 2..100 (18)<br>`speed` float 100..3000 (900)<br>`lean` float -45..45 (10)<br>`opacity` float 0..1 (0.5)<br>`seed` seed 0..1000000 (1) |
| `sparks` | Sparks | Particles | Encoded | `density` float 0..1 (0.2)<br>`size` float 1..10 (2.5)<br>`speed` float 0..500 (80)<br>`seed` seed 0..1000000 (1) |
<!-- END GENERATED:effects -->

## Text presets

<!-- BEGIN GENERATED:text-presets -->
26 presets.

| Id | Name | Category | Size/weight | Decorations | Animation |
|---|---|---|---|---|---|
| `plain` | Plain | Basic | 48px / 400 | - | - |
| `bold` | Bold | Basic | 48px / 700 | - | - |
| `italic` | Italic | Basic | 48px / 400 | italic | - |
| `headline` | Headline | Basic | 72px / 700 | - | - |
| `spaced_caps` | Spaced | Basic | 48px / 700 | - | - |
| `underlined` | Underlined | Basic | 48px / 400 | underline | - |
| `subtitle` | Subtitle | Outline | 48px / 700 | stroke 3 | - |
| `comic` | Comic Pop | Outline | 48px / 700 | stroke 6, shadow 4,4 blur 0 | - |
| `outline_red` | Red Outline | Outline | 48px / 700 | stroke 4 | - |
| `hard_shadow` | Hard Shadow | Outline | 48px / 700 | shadow 5,5 blur 0 | - |
| `soft_shadow` | Soft Shadow | Outline | 48px / 400 | shadow 0,4 blur 8 | - |
| `neon_blue` | Neon Blue | Glow | 48px / 700 | shadow 0,0 blur 10 | - |
| `neon_pink` | Neon Pink | Glow | 48px / 700 | shadow 0,0 blur 10 | - |
| `neon_green` | Neon Green | Glow | 48px / 700 | shadow 0,0 blur 10 | - |
| `label_dark` | Dark Label | Label | 48px / 400 | box pad 14 radius 10 | - |
| `label_light` | Light Label | Label | 48px / 700 | box pad 14 radius 10 | - |
| `label_pill` | Pill | Label | 48px / 700 | box pad 18 radius 512 | - |
| `label_stamp` | Stamp | Label | 48px / 700 | stroke 2, box pad 12 radius 4 | - |
| `typewriter` | Typewriter | Animated | 48px / 400 | - | Typewriter by Character, stagger 0 |
| `fade_chars` | Fade In | Animated | 48px / 400 | - | Fade by Character, stagger 0.699999988079071 |
| `bounce_chars` | Bounce | Animated | 48px / 700 | - | Bounce by Character, stagger 0.699999988079071 |
| `slide_words` | Slide Words | Animated | 48px / 400 | - | Slide by Word, stagger 0.6000000238418579 |
| `pop_words` | Pop Words | Animated | 48px / 700 | - | Pop by Word, stagger 0.6000000238418579 |
| `wave_chars` | Wave | Animated | 48px / 700 | - | Wave by Character, stagger 0 |
| `glitch_chars` | Glitch | Animated | 48px / 700 | shadow 3,0 blur 0 | Glitch by Character, stagger 0.30000001192092896 |
| `rise_lines` | Rise Lines | Animated | 48px / 400 | - | Slide by Line, stagger 0.5 |

Animation effects: `Typewriter`, `Fade`, `Bounce`, `Slide`, `Pop`, `Wave`, `Glitch`.
<!-- END GENERATED:text-presets -->
