# Engine crate (`reframe-engine`)

> **Status: implemented.** `crates/engine` is the CPU reference compositor: the golden-test reference a future GPU path must match within a per-pixel tolerance ([Media engine](./media-engine.md#gpu-compositor)). It depends only on `reframe-frame`, `rayon` and `thiserror`; it knows nothing about the project model.

## Colour model

Pictures are `reframe_frame::Raster<S>`: four samples per pixel, straight alpha, on the sRGB curve. The sample type says which kind of picture it is, so two kinds cannot be mixed by mistake: it does not compile.

| Type | Sample | Colours | Range | For |
|---|---|---|---|---|
| `Frame` | `u8` | BT.709 | 0 to 255 | Normal projects |
| `DeepFrame` | `Fine`, a half float | BT.709 | 0 to 1, ends at white like bytes | 10-bit video and strong grading in normal projects: the same look, finer |
| `HdrFrame` | `Bright`, a half float | BT.2020 | 0 to 64 (`MAX_SIGNAL`), white of text and graphics at 1.0 | HDR projects |

Every operation here and in [`fx`](./fx-crate.md) is one function, generic over `Sample`. For bytes it calculates exactly what it did before the other kinds existed. The render graph draws in the kind the project asks for ([Render Crate](./render-crate.md#colours-of-a-project)).

- **Blend modes and alpha compositing** follow the W3C Compositing and Blending Level 1 formulas evaluated on the sRGB-encoded values (what browsers and the GPU path do), straight alpha in and out.
- **Transform resampling** interpolates premultiplied sRGB-encoded values, so transparent texels never bleed colour.
- **`resize`** (proxies, previews) filters premultiplied values in linear light (tables in `reframe-frame`).
- Blurs and gradients interpolate premultiplied sRGB-encoded values.
- Every output pixel depends only on its own inputs; rows run on `rayon`, so results are **bit-identical for any thread count** (tested on 1, 2 and 7 threads).

## Public API

| Module | Contents |
|--------|----------|
| `transform` | `Transform { anchor, position, scale, rotation_deg, flip_h/v, crop, fit, sampling }`, `FitMode` (Fit/Fill/Stretch), `Sampling` (Nearest/Bilinear/Bicubic Catmull-Rom), `transform_frame`. Identity, 90/180/270 rotations, whole-pixel shifts and flips are exact pixel permutations. |
| `blend` | `BlendMode` (17 modes, W3C), `blend_rgb`, `composite_pixel`, `composite(dst, src, mode, opacity, mask)`. |
| `mask` | `Mask` (8-bit alpha plane), `MaskSpec { shape, feather, invert, expansion }`, `MaskShape` (Linear, Mirror, Ellipse, Circle, Rectangle with corner radius, Heart, Star, Polygon, cubic-Bezier Path with `FillRule` even-odd/non-zero); supersampled anti-aliasing. |
| `chroma` | `ChromaKey { key, similarity, smoothness, spill, edge_intensity, shadow }`, `chroma_key`, `key_matte` (YCbCr chroma distance, despill). |
| `transition` | `transition(a, b, kind, progress, ease)`, 34 `TransitionKind`s (fade, dips, slides, pushes, wipes, iris, clock, radial, zooms, cross-zoom, blur dissolve, seeded glitch slice, barn doors, splits, flip, checkerboard, blinds, luma), `luma_wipe`, `Ease` incl. CSS cubic-bezier. Progress 0 returns `a` and 1 returns `b` exactly for every kind. |
| `background` | `Background` (solid, gradient, blurred scaled copy, image), `letterbox`, `blur` (box / three-pass Gaussian). |
| `resize` | `resize` with `Area` or `Lanczos3`. |
| `scopes` | `Scopes::of(&Picture)`: waveform, vectorscope and histogram as pictures of 256 pixels square, from about 150,000 pixels; `levels` and `targets` for the lines over them. Percent of the stored values, or nits on the PQ scale for HDR. |
| `generate` | `solid`, `linear_gradient`, `radial_gradient`, `checkerboard`, `noise` (seeded). |
| `color` | premultiply/unpremultiply (frame and pixel). The sRGB curve and its tables are in `reframe-frame`. |
| `layers` | `Layer { frame, transform, opacity, blend, mask, order }`, `render_layers(w, h, background, layers)`; transform and blend run fused per pixel and equal transform-then-composite (asserted). |
| `testing` | `max_abs_diff`, `mean_abs_error`, `psnr`, `assert_frames_close` for goldens. |

All fallible functions return `EngineError`; NaN/inf, out-of-range, zero-size, mismatched-size and over-large inputs are typed errors, never panics.

## Tests

156 unit tests (analytic and property-based with `proptest`) plus 4 integration tests in `crates/engine/tests/pipeline.rs`: every transition endpoint, thread-count determinism, green-screen composite, letterbox and resize round trip. Coverage (`cargo llvm-cov -p reframe-engine --summary-only`): **99.56% lines**, 99.13% regions, 99.75% functions.

## Benchmark

`cargo run --release -p reframe-engine --example bench`: three layers (opaque base, rotated bilinear overlay with Overlay blend at 0.8 opacity, feathered circle-masked picture), Apple Silicon, 10 threads, measured while the machine was shared with other builds (load average about 8-10 on 10 cores, so these are pessimistic):

| Canvas | Median | Min |
|--------|-------:|----:|
| 1920x1080 | 33.3 ms | 29.4 ms |
| 3840x2160 | 118.4 ms | 114.7 ms |

The 25 ms target for 1080p was not met on the loaded machine; it was not re-measured on an idle one. Optimizations applied: whole-pixel-shift fast path in the sampler, a byte-to-float table instead of divisions, no division for opaque premultiplied results.

## Dependencies

| Package | Version | License | Recent downloads | Last release |
|---------|---------|---------|-----------------:|--------------|
| `rayon` | 1.12.0 | MIT/Apache-2.0 | 184M | 2026-04 |
| `thiserror` | workspace | MIT/Apache-2.0 | workspace | workspace |
| `proptest` (dev) | 1.12 | MIT/Apache-2.0 | popular | active |

## Known limitations

- CPU only; the GPU path does not exist yet, and speed is below real-time headroom at 4K.
- Blending uses sRGB-encoded values (W3C default) unless the project blends by light.
