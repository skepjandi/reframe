//! Conversions from the project model's units to the units of the engine and fx crates.
//!
//! Core stores user-facing values (percentages, `-100..100` sliders, clip-normalized masks);
//! `reframe-engine` and `reframe-fx` take pixels and unit ranges. Every mapping is here so the
//! documented behaviour of the renderer has one source.

use std::sync::Arc;

use reframe_core::analysis::StabilizeSample;
use reframe_core::clip::Clip;
use reframe_core::effects::ParamValue;
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::Motion;
use reframe_core::project::{LutColors, TableColors};
use reframe_core::property::{MaskParam, PropertyPath};
use reframe_core::time::Ticks;
use reframe_core::visual::{
    AdjustmentParam, Adjustments, BlendMode as CoreBlend, ChromaKey as CoreChroma, Mask,
    MaskShape as CoreShape, Transform as CoreTransform,
};
use reframe_engine::{
    BlendMode, ChromaKey, Crop, CubicSegment, Ease, FillRule, FitMode, MaskShape, MaskSpec,
    Sampling, Transform, TransitionKind,
};
use reframe_fx::effects::{EffectDef, ParamKind, Params};
use reframe_fx::grade;
use reframe_fx::lut::Lut;
use reframe_fx::{Curve, Curves, Hsl, Look, LutLayer};

pub fn blend_mode(mode: CoreBlend) -> BlendMode {
    match mode {
        CoreBlend::Normal => BlendMode::Normal,
        CoreBlend::Multiply => BlendMode::Multiply,
        CoreBlend::Screen => BlendMode::Screen,
        CoreBlend::Overlay => BlendMode::Overlay,
        CoreBlend::Darken => BlendMode::Darken,
        CoreBlend::Lighten => BlendMode::Lighten,
        CoreBlend::ColorDodge => BlendMode::ColorDodge,
        CoreBlend::ColorBurn => BlendMode::ColorBurn,
        CoreBlend::HardLight => BlendMode::HardLight,
        CoreBlend::SoftLight => BlendMode::SoftLight,
        CoreBlend::Difference => BlendMode::Difference,
        CoreBlend::Exclusion => BlendMode::Exclusion,
        CoreBlend::Add => BlendMode::Add,
        CoreBlend::Hue => BlendMode::Hue,
        CoreBlend::Saturation => BlendMode::Saturation,
        CoreBlend::Color => BlendMode::Color,
        CoreBlend::Luminosity => BlendMode::Luminosity,
    }
}

/// A clip's properties at one instant: keyframes sampled, animation presets applied.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub transform: CoreTransform,
    pub opacity: f64,
    pub adjustments: Adjustments,
    pub mask: Option<Mask>,
    /// What the animations of the whole clip do; `transform` and `opacity` hold their part of it.
    pub motion: Motion,
}

/// Samples every keyframeable property of `clip` at clip-relative time `rel`.
pub fn resolve(clip: &Clip, rel: Ticks) -> Resolved {
    let at = |path: PropertyPath, base: f64| clip.value_at(&path, rel).unwrap_or(base);
    let mut transform = clip.transform;
    transform.position_x = at(PropertyPath::PositionX, transform.position_x);
    transform.position_y = at(PropertyPath::PositionY, transform.position_y);
    transform.scale_x = at(PropertyPath::ScaleX, transform.scale_x);
    transform.scale_y = at(PropertyPath::ScaleY, transform.scale_y);
    transform.rotation = at(PropertyPath::Rotation, transform.rotation);
    transform.crop.left = at(PropertyPath::CropLeft, transform.crop.left);
    transform.crop.top = at(PropertyPath::CropTop, transform.crop.top);
    transform.crop.right = at(PropertyPath::CropRight, transform.crop.right);
    transform.crop.bottom = at(PropertyPath::CropBottom, transform.crop.bottom);
    let on = |path: PropertyPath, base: bool| {
        clip.key_value_at(&path, rel)
            .and_then(|value| value.switch())
            .unwrap_or(base)
    };
    transform.flip_h = on(PropertyPath::FlipH, transform.flip_h);
    transform.flip_v = on(PropertyPath::FlipV, transform.flip_v);
    let mut adjustments = clip.adjustments.clone();
    for param in AdjustmentParam::ALL {
        let value = at(PropertyPath::Adjustment(param), adjustments.get(param));
        adjustments.set(param, value);
    }
    let mask = clip.mask.clone().map(|mut mask| {
        let m = |param: MaskParam, base: f64| at(PropertyPath::Mask(param), base);
        mask.center_x = m(MaskParam::CenterX, mask.center_x);
        mask.center_y = m(MaskParam::CenterY, mask.center_y);
        mask.width = m(MaskParam::Width, mask.width);
        mask.height = m(MaskParam::Height, mask.height);
        mask.rotation = m(MaskParam::Rotation, mask.rotation);
        mask.feather = m(MaskParam::Feather, mask.feather);
        mask.expansion = m(MaskParam::Expansion, mask.expansion);
        mask
    });
    Resolved {
        opacity: at(PropertyPath::Opacity, clip.opacity).clamp(0.0, 1.0),
        transform,
        adjustments,
        mask,
        motion: Motion::REST,
    }
}

/// Adds one stabilization sample to a clip's transform. The sample moves the source picture about
/// its own centre in source pixels; the transform moves the fitted, cropped picture about the
/// user's anchor in canvas pixels, so the correction is carried through that mapping.
pub fn stabilize(
    t: &mut CoreTransform,
    sample: &StabilizeSample,
    zoom: f64,
    source: (f64, f64),
    canvas: (f64, f64),
) {
    let (w, h) = source;
    let kept_w = w * (1.0 - t.crop.left - t.crop.right);
    let kept_h = h * (1.0 - t.crop.top - t.crop.bottom);
    let fit = (canvas.0 / kept_w.max(1.0)).min(canvas.1 / kept_h.max(1.0));
    // From the picture's centre to the anchor, and where the correction sends that point.
    let ax = w * t.crop.left + kept_w * t.anchor_x - w / 2.0;
    let ay = h * t.crop.top + kept_h * t.anchor_y - h / 2.0;
    let grow = zoom * sample.scale;
    let (sin, cos) = sample.rotation.sin_cos();
    let moved_x = grow * (cos * ax - sin * ay) + zoom * sample.translate_x - ax;
    let moved_y = grow * (sin * ax + cos * ay) + zoom * sample.translate_y - ay;
    let flip = |on: bool| if on { -1.0 } else { 1.0 };
    let dx = moved_x * fit * t.scale_x * flip(t.flip_h);
    let dy = moved_y * fit * t.scale_y * flip(t.flip_v);
    let (sin, cos) = t.rotation.to_radians().sin_cos();
    t.position_x += cos * dx - sin * dy;
    t.position_y += sin * dx + cos * dy;
    t.rotation += sample.rotation.to_degrees() * flip(t.flip_h) * flip(t.flip_v);
    t.scale_x *= grow;
    t.scale_y *= grow;
}

/// The engine transform for a clip layer. `position` is in canvas pixels scaled by
/// `canvas_scale` (the preview scale); `extra_scale` multiplies the user scale (it places
/// natural-size content such as text and stickers at their pixel size).
pub fn engine_transform(
    t: &CoreTransform,
    canvas_scale: f64,
    extra_scale: f64,
    fit: FitMode,
) -> Transform {
    Transform {
        anchor: [t.anchor_x as f32, t.anchor_y as f32],
        position: [
            (t.position_x * canvas_scale) as f32,
            (t.position_y * canvas_scale) as f32,
        ],
        scale: [
            (t.scale_x * extra_scale) as f32,
            (t.scale_y * extra_scale) as f32,
        ],
        rotation_deg: t.rotation as f32,
        flip_h: t.flip_h,
        flip_v: t.flip_v,
        crop: Crop {
            left: t.crop.left as f32,
            top: t.crop.top as f32,
            right: t.crop.right as f32,
            bottom: t.crop.bottom as f32,
        },
        fit,
        sampling: Sampling::Bilinear,
    }
}

/// Maps the core adjustment sliders (`-100..100`, sharpen/vignette/grain `0..100`) to an fx
/// [`Look`]: slider / 100 for everything except exposure (`/ 20`, so 100 is five stops) and HSL
/// hue (`* 1.8`, so 100 is 180 degrees).
pub fn look(adj: &Adjustments, lut: Option<(Arc<Lut>, LutColors)>, grain_seed: u64) -> Look {
    let mut look = Look::default();
    let a = &mut look.adjustments;
    let unit = |v: f64| (v / 100.0) as f32;
    a.brightness = unit(adj.brightness);
    a.contrast = unit(adj.contrast);
    a.saturation = unit(adj.saturation);
    a.exposure = (adj.exposure / 20.0) as f32;
    a.temperature = unit(adj.temperature);
    a.tint = unit(adj.tint);
    a.highlights = unit(adj.highlights);
    a.shadows = unit(adj.shadows);
    a.sharpen = unit(adj.sharpen);
    a.vignette = unit(adj.vignette);
    a.grain = unit(adj.grain);
    a.hue = adj.hue as f32;
    a.grain_seed = grain_seed;
    let mut hsl = Hsl::default();
    for q in &adj.hsl {
        let band = &mut hsl.bands[q.range as usize];
        band.hue = (q.hue * 1.8) as f32;
        band.saturation = unit(q.saturation);
        band.lightness = unit(q.luminance);
    }
    look.hsl = hsl;
    let curve = |points: &[reframe_core::visual::CurvePoint]| -> Curve {
        let pairs: Vec<(f32, f32)> = points.iter().map(|p| (p.x as f32, p.y as f32)).collect();
        Curve::new(&pairs).unwrap_or_default()
    };
    look.curves = Curves {
        master: curve(&adj.curves.master),
        red: curve(&adj.curves.red),
        green: curve(&adj.curves.green),
        blue: curve(&adj.curves.blue),
        luma: Curve::identity(),
    };
    look.lut = lut.map(|(lut, colors)| LutLayer {
        lut,
        intensity: 1.0,
        interpolation: Default::default(),
        colors: Some(grade::LutColors {
            input: table_colors(colors.input),
            output: table_colors(colors.output),
        }),
    });
    look
}

fn table_colors(colors: TableColors) -> grade::TableColors {
    match colors {
        TableColors::Normal => grade::TableColors::Normal,
        TableColors::Hlg => grade::TableColors::Hlg,
        TableColors::Pq => grade::TableColors::Pq,
    }
}

/// `intensity` (0..100) is the similarity: how far from the key colour still counts as
/// background (0..1 in the engine); `shadow` (0..100) is the shadow retention. Smoothness and
/// spill suppression use the engine defaults.
pub fn chroma_key(key: &CoreChroma) -> ChromaKey {
    ChromaKey {
        similarity: (key.intensity / 100.0) as f32,
        shadow: (key.shadow / 100.0) as f32,
        ..ChromaKey::new([key.color.r, key.color.g, key.color.b])
    }
}

/// The engine transition with the given id (`TransitionKind::name`), if this build has it.
pub fn transition_kind(id: &str) -> Option<TransitionKind> {
    TransitionKind::catalog()
        .into_iter()
        .find(|k| k.name() == id)
}

/// Shapes a linear `fraction` of a transition with the project's easing curve. The engine then
/// interpolates linearly: one easing implementation (core's), shared with keyframes.
pub fn eased_progress(ease: Interpolation, fraction: f64) -> f32 {
    ease.progress(fraction) as f32
}

pub fn linear_ease() -> Ease {
    Ease::Linear
}

/// Builds the fx parameter set of an effect: `base` values overridden by `sample(name)` for
/// keyframed parameters, clamped to each parameter's range and rounded for whole-number kinds.
/// Colour values expand to `<name>_r`, `<name>_g`, `<name>_b` (0..255) when the effect declares
/// them; text values are not used by any built-in effect and are ignored.
pub fn effect_params(
    def: &EffectDef,
    values: &std::collections::BTreeMap<String, ParamValue>,
    sample: impl Fn(&str) -> Option<f64>,
) -> Params {
    let mut params = Params::new();
    let mut put = |name: &str, value: f64| {
        if let Some(spec) = def.params.iter().find(|p| p.name == name) {
            let v = value.clamp(spec.min, spec.max);
            let v = match spec.kind {
                ParamKind::Float | ParamKind::Angle => v,
                ParamKind::Int | ParamKind::Seed => v.round(),
                ParamKind::Bool => {
                    if v >= 0.5 {
                        1.0
                    } else {
                        0.0
                    }
                }
            };
            params.set(name, v);
        } else {
            params.set(name, value);
        }
    };
    for (name, value) in values {
        match value {
            ParamValue::Float(v) => put(name, *v),
            ParamValue::Int(v) => put(name, *v as f64),
            ParamValue::Bool(v) => put(name, if *v { 1.0 } else { 0.0 }),
            ParamValue::Color(c) => {
                for (suffix, v) in [("r", c[0]), ("g", c[1]), ("b", c[2])] {
                    let key = format!("{name}_{suffix}");
                    if def.params.iter().any(|p| p.name == key) {
                        put(&key, (v * 255.0).round());
                    }
                }
            }
            ParamValue::Text(_) => {}
        }
    }
    for name in values.keys() {
        if let Some(v) = sample(name) {
            put(name, v);
        }
    }
    params
}

/// Scales the built-in effect parameters expressed in canvas pixels for preview resolution.
pub fn scale_pixel_effect_params(def: &EffectDef, params: &mut Params, scale: f64) {
    let names: &[&str] = match def.id {
        "gaussian_blur" | "box_blur" | "sharpen" | "tilt_shift" | "bloom" | "glow" => &["radius"],
        "motion_blur" => &["length"],

        _ => &[],
    };
    for name in names {
        if let Some(spec) = def.params.iter().find(|p| p.name == *name) {
            let scaled = params.get(name).unwrap_or(spec.default) * scale;
            // A small picture must not ask for half a pixel where only whole ones count.
            let scaled = match spec.kind {
                ParamKind::Int => scaled.round(),
                _ => scaled,
            };
            params.set(name, scaled.max(spec.min));
        }
    }
}

const ELLIPSE_POINTS: usize = 128;

fn rotate_about(p: [f64; 2], c: [f64; 2], deg: f64) -> [f64; 2] {
    let (s, k) = deg.to_radians().sin_cos();
    let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
    [c[0] + dx * k - dy * s, c[1] + dx * s + dy * k]
}
fn rounded_rectangle(hw: f64, hh: f64, radius: f64) -> Vec<[f64; 2]> {
    if radius <= 0.0 {
        return vec![[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]];
    }
    let radius = radius.min(hw).min(hh);
    let corners = [
        ([hw - radius, -hh + radius], -std::f64::consts::FRAC_PI_2),
        ([hw - radius, hh - radius], 0.0),
        ([-hw + radius, hh - radius], std::f64::consts::FRAC_PI_2),
        ([-hw + radius, -hh + radius], std::f64::consts::PI),
    ];
    corners
        .into_iter()
        .flat_map(|(center, start)| {
            (0..=8).map(move |step| {
                let angle = start + step as f64 * std::f64::consts::FRAC_PI_2 / 8.0;
                [
                    center[0] + radius * angle.cos(),
                    center[1] + radius * angle.sin(),
                ]
            })
        })
        .collect()
}

fn heart_points(center: [f64; 2], size: f64, rotation: f64) -> Vec<[f64; 2]> {
    const STEPS: usize = 128;
    let raw: Vec<[f64; 2]> = (0..STEPS)
        .map(|i| {
            let t = i as f64 / STEPS as f64 * std::f64::consts::TAU;
            [
                16.0 * t.sin().powi(3),
                -(13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos()),
            ]
        })
        .collect();
    let (mut min, mut max) = ([f64::MAX; 2], [f64::MIN; 2]);
    for point in &raw {
        for axis in 0..2 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    let extent = (max[0] - min[0]).max(max[1] - min[1]);
    let midpoint = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    let scale = size / extent;
    raw.into_iter()
        .map(|point| {
            rotate_about(
                [
                    center[0] + (point[0] - midpoint[0]) * scale,
                    center[1] + (point[1] - midpoint[1]) * scale,
                ],
                center,
                rotation,
            )
        })
        .collect()
}

/// The engine mask for a core mask over a `w` x `h` picture. Core units are clip-normalized
/// (0..1 spans the picture, sizes are fractions, feather and expansion are percent of the
/// shorter side); the engine wants pixels for the latter two.
///
/// Rotation is honoured by all mask shapes; rounded rectangle corners are retained after rotation.
pub fn mask_spec(mask: &Mask, w: u32, h: u32) -> MaskSpec {
    let (wf, hf) = (f64::from(w), f64::from(h));
    let short = wf.min(hf);
    let c = [mask.center_x, mask.center_y];
    let (hw, hh) = (mask.width * wf / 2.0, mask.height * hf / 2.0);
    let center = [c[0] as f32, c[1] as f32];
    let upright = mask.rotation == 0.0;
    let polygon = |points: Vec<[f64; 2]>| MaskShape::Polygon {
        points: points
            .into_iter()
            .map(|p| [(p[0] / wf) as f32, (p[1] / hf) as f32])
            .collect(),
        fill: FillRule::EvenOdd,
    };
    let centre_px = [c[0] * wf, c[1] * hf];
    let shape = match &mask.shape {
        CoreShape::Linear => MaskShape::Linear {
            point: center,
            angle_deg: mask.rotation as f32,
        },
        CoreShape::Mirror => MaskShape::Mirror {
            center,
            angle_deg: mask.rotation as f32,
            half_width: (hw / short) as f32,
        },
        CoreShape::Circle if upright => MaskShape::Ellipse {
            center,
            radius: [(mask.width / 2.0) as f32, (mask.height / 2.0) as f32],
        },
        CoreShape::Circle => polygon(
            (0..ELLIPSE_POINTS)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / ELLIPSE_POINTS as f64;
                    let p = [centre_px[0] + hw * a.cos(), centre_px[1] + hh * a.sin()];
                    rotate_about(p, centre_px, mask.rotation)
                })
                .collect(),
        ),
        CoreShape::Rectangle { corner_radius } if upright => MaskShape::Rectangle {
            center,
            half_size: [(mask.width / 2.0) as f32, (mask.height / 2.0) as f32],
            corner_radius: (corner_radius * hw.min(hh) / short) as f32,
        },
        CoreShape::Rectangle { corner_radius } => polygon(
            rounded_rectangle(hw, hh, corner_radius * hw.min(hh))
                .into_iter()
                .map(|d| {
                    rotate_about(
                        [centre_px[0] + d[0], centre_px[1] + d[1]],
                        centre_px,
                        mask.rotation,
                    )
                })
                .collect(),
        ),
        CoreShape::Heart if upright => MaskShape::Heart {
            center,
            size: ((mask.width * wf).max(mask.height * hf) / short) as f32,
        },
        CoreShape::Heart => polygon(heart_points(
            centre_px,
            (mask.width * wf).max(mask.height * hf) / 2.0,
            mask.rotation,
        )),
        CoreShape::Star {
            points,
            inner_ratio,
        } => MaskShape::Star {
            center,
            outer_radius: (hw.min(hh) / short) as f32,
            inner_ratio: *inner_ratio as f32,
            points: u32::from(*points),
            rotation_deg: mask.rotation as f32,
        },
        CoreShape::Path { points } => {
            let place = |x: f64, y: f64| -> [f64; 2] {
                let p = [
                    (c[0] + (x - 0.5) * mask.width) * wf,
                    (c[1] + (y - 0.5) * mask.height) * hf,
                ];
                rotate_about(p, centre_px, mask.rotation)
            };
            let norm = |p: [f64; 2]| [(p[0] / wf) as f32, (p[1] / hf) as f32];
            let curved = points
                .iter()
                .any(|p| p.handle_in.is_some() || p.handle_out.is_some());
            if !curved {
                polygon(points.iter().map(|p| place(p.x, p.y)).collect())
            } else {
                let n = points.len();
                let mut segments = Vec::with_capacity(n);
                for i in 0..n {
                    let (a, b) = (&points[i], &points[(i + 1) % n]);
                    let out = a.handle_out.map_or((a.x, a.y), |h| (a.x + h.x, a.y + h.y));
                    let inn = b.handle_in.map_or((b.x, b.y), |h| (b.x + h.x, b.y + h.y));
                    segments.push(CubicSegment {
                        control1: norm(place(out.0, out.1)),
                        control2: norm(place(inn.0, inn.1)),
                        end: norm(place(b.x, b.y)),
                    });
                }
                let first = &points[0];
                MaskShape::Path {
                    start: norm(place(first.x, first.y)),
                    segments,
                    fill: FillRule::EvenOdd,
                }
            }
        }
    };
    MaskSpec {
        shape,
        feather: (mask.feather / 100.0 * short) as f32,
        expansion: (mask.expansion / 100.0 * short) as f32,
        invert: mask.invert,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_core::Rgba;
    use reframe_core::visual::{CurvePoint, HslQualifier, HslRange, PathPoint, Point};
    use reframe_fx::effects;

    #[test]
    fn stabilization_moves_the_picture_by_source_pixels_on_any_canvas() {
        let sample = StabilizeSample {
            translate_x: 10.0,
            translate_y: -4.0,
            rotation: 0.0,
            scale: 1.0,
        };
        for (canvas, factor) in [
            ((1280.0, 720.0), 1.0),
            ((640.0, 360.0), 0.5),
            ((2560.0, 1440.0), 2.0),
        ] {
            let mut t = CoreTransform::default();
            stabilize(&mut t, &sample, 1.0, (1280.0, 720.0), canvas);
            assert!(
                (t.position_x - 10.0 * factor).abs() < 1e-9,
                "{canvas:?}: {t:?}"
            );
            assert!(
                (t.position_y + 4.0 * factor).abs() < 1e-9,
                "{canvas:?}: {t:?}"
            );
        }
        // Turning about the centre leaves the centre, and so a centred anchor, where it was.
        let turn = StabilizeSample {
            translate_x: 0.0,
            translate_y: 0.0,
            rotation: 0.1,
            ..sample
        };
        let mut t = CoreTransform::default();
        stabilize(&mut t, &turn, 1.1, (1280.0, 720.0), (640.0, 360.0));
        assert!(t.position_x.abs() < 1e-9 && t.position_y.abs() < 1e-9);
        assert!((t.scale_x - 1.1).abs() < 1e-9 && (t.rotation - 0.1f64.to_degrees()).abs() < 1e-9);
    }

    #[test]
    fn blend_modes_map_one_to_one() {
        assert_eq!(CoreBlend::ALL.len(), BlendMode::ALL.len());
        for (core, engine) in CoreBlend::ALL.into_iter().zip(BlendMode::ALL) {
            assert_eq!(blend_mode(core), engine);
        }
    }

    #[test]
    fn adjustments_map_to_fx_units() {
        let mut adj = Adjustments {
            brightness: 20.0,
            contrast: -40.0,
            saturation: 50.0,
            exposure: 100.0,
            temperature: -10.0,
            tint: 5.0,
            highlights: -30.0,
            shadows: 60.0,
            sharpen: 80.0,
            vignette: 25.0,
            grain: 10.0,
            hue: -90.0,
            ..Adjustments::default()
        };
        adj.hsl.push(HslQualifier {
            range: HslRange::Green,
            hue: 50.0,
            saturation: -20.0,
            luminance: 10.0,
        });
        adj.curves.master = vec![CurvePoint { x: 0.0, y: 0.1 }, CurvePoint { x: 1.0, y: 0.9 }];
        adj.curves.red = vec![CurvePoint { x: 0.5, y: 0.5 }];
        let look = look(&adj, None, 42);
        let a = &look.adjustments;
        assert_eq!(
            (a.brightness, a.contrast, a.saturation, a.exposure),
            (0.2, -0.4, 0.5, 5.0)
        );
        assert_eq!(
            (a.temperature, a.tint, a.highlights, a.shadows),
            (-0.1, 0.05, -0.3, 0.6)
        );
        assert_eq!(
            (a.sharpen, a.vignette, a.grain, a.hue),
            (0.8, 0.25, 0.1, -90.0)
        );
        assert_eq!(a.grain_seed, 42);
        let green = look.hsl.bands[3];
        assert_eq!(
            (green.hue, green.saturation, green.lightness),
            (90.0, -0.2, 0.1)
        );
        assert!(look.hsl.bands[0] == Default::default());
        assert_eq!(look.curves.master.points(), &[(0.0, 0.1), (1.0, 0.9)]);
        assert!(look.curves.red.is_identity(), "a single point is no curve");
        assert!(look.lut.is_none());
        assert!(!look.is_neutral());
        assert!(super::look(&Adjustments::default(), None, 0).is_neutral());
    }

    #[test]
    fn a_lut_becomes_a_full_strength_layer() {
        let lut = Arc::new(Lut::identity_3d(2).unwrap());
        let look = look(
            &Adjustments::default(),
            Some((lut, LutColors::default())),
            0,
        );
        assert_eq!(look.lut.as_ref().map(|l| l.intensity), Some(1.0));
    }

    #[test]
    fn chroma_key_scales_the_sliders() {
        let key = chroma_key(&CoreChroma {
            color: Rgba::new(1, 2, 3, 255),
            intensity: 40.0,
            shadow: 25.0,
        });
        assert_eq!(key.key, [1, 2, 3]);
        assert_eq!((key.similarity, key.shadow), (0.4, 0.25));
        assert!(key.validate().is_ok());
    }

    #[test]
    fn transitions_resolve_by_engine_name() {
        for kind in TransitionKind::catalog() {
            assert_eq!(transition_kind(kind.name()), Some(kind));
        }
        assert_eq!(transition_kind("spiral"), None);
    }

    #[test]
    fn easing_uses_the_core_curves() {
        assert_eq!(eased_progress(Interpolation::Linear, 0.25), 0.25);
        assert_eq!(eased_progress(Interpolation::Hold, 0.9), 0.0);
        let eased = eased_progress(Interpolation::EaseIn, 0.5);
        assert!(eased > 0.0 && eased < 0.5);
        assert_eq!(eased_progress(Interpolation::EaseInOut, 1.0), 1.0);
        assert_eq!(linear_ease(), Ease::Linear);
    }

    fn mask(shape: CoreShape) -> Mask {
        let mut m = Mask::new(shape);
        m.width = 0.4;
        m.height = 0.5;
        m
    }

    #[test]
    fn straight_and_mirror_masks() {
        let mut m = mask(CoreShape::Linear);
        m.rotation = 30.0;
        let s = mask_spec(&m, 100, 50);
        assert_eq!(
            s.shape,
            MaskShape::Linear {
                point: [0.5, 0.5],
                angle_deg: 30.0
            }
        );
        let s = mask_spec(&mask(CoreShape::Mirror), 100, 50);
        assert_eq!(
            s.shape,
            MaskShape::Mirror {
                center: [0.5, 0.5],
                angle_deg: 0.0,
                half_width: 0.4
            }
        );
    }

    #[test]
    fn feather_expansion_and_invert_are_in_pixels() {
        let mut m = mask(CoreShape::Linear);
        m.feather = 10.0;
        m.expansion = -20.0;
        m.invert = true;
        let s = mask_spec(&m, 100, 50);
        assert_eq!((s.feather, s.expansion, s.invert), (5.0, -10.0, true));
        assert!(s.render(100, 50).is_ok());
    }

    #[test]
    fn circles_are_ellipses_until_rotated() {
        let s = mask_spec(&mask(CoreShape::Circle), 100, 50);
        assert_eq!(
            s.shape,
            MaskShape::Ellipse {
                center: [0.5, 0.5],
                radius: [0.2, 0.25]
            }
        );
        let mut m = mask(CoreShape::Circle);
        m.rotation = 45.0;
        match mask_spec(&m, 100, 50).shape {
            MaskShape::Polygon { points, .. } => assert_eq!(points.len(), ELLIPSE_POINTS),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn rectangles_keep_rounded_corners_only_when_upright() {
        let mut m = mask(CoreShape::Rectangle { corner_radius: 0.5 });
        let s = mask_spec(&m, 100, 50);
        assert_eq!(
            s.shape,
            MaskShape::Rectangle {
                center: [0.5, 0.5],
                half_size: [0.2, 0.25],
                corner_radius: 0.125
            }
        );
        m.rotation = 90.0;
        match mask_spec(&m, 100, 50).shape {
            MaskShape::Polygon { points, .. } => {
                assert!(points.len() > 4);
                let xs: Vec<f32> = points.iter().map(|p| p[0]).collect();
                assert!(xs.iter().all(|x| (0.3..=0.7).contains(x)), "{xs:?}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn hearts_and_stars() {
        let s = mask_spec(&mask(CoreShape::Heart), 100, 50);
        assert_eq!(
            s.shape,
            MaskShape::Heart {
                center: [0.5, 0.5],
                size: 0.8
            }
        );

        let mut rotated_heart = mask(CoreShape::Heart);
        rotated_heart.rotation = 30.0;
        match mask_spec(&rotated_heart, 100, 50).shape {
            MaskShape::Polygon { points, .. } => {
                assert_eq!(points.len(), 128);
                assert_ne!(points[0], points[32]);
            }
            other => panic!("{other:?}"),
        }
        let mut m = mask(CoreShape::Star {
            points: 5,
            inner_ratio: 0.4,
        });
        m.rotation = 10.0;
        let s = mask_spec(&m, 100, 50);
        assert_eq!(
            s.shape,
            MaskShape::Star {
                center: [0.5, 0.5],
                outer_radius: 0.25,
                inner_ratio: 0.4,
                points: 5,
                rotation_deg: 10.0
            }
        );
        assert!(s.render(100, 50).is_ok());
    }

    fn corner(x: f64, y: f64) -> PathPoint {
        PathPoint {
            x,
            y,
            handle_in: None,
            handle_out: None,
        }
    }

    #[test]
    fn paths_without_handles_are_polygons_and_with_handles_are_curves() {
        let mut m = Mask::new(CoreShape::Path {
            points: vec![corner(0.2, 0.2), corner(0.8, 0.2), corner(0.5, 0.8)],
        });
        let s = mask_spec(&m, 100, 100);
        match &s.shape {
            MaskShape::Polygon { points, .. } => {
                assert_eq!(points.len(), 3);
                assert!((points[0][0] - 0.2).abs() < 1e-6 && (points[2][1] - 0.8).abs() < 1e-6);
            }
            other => panic!("{other:?}"),
        }
        m.width = 0.5;
        m.height = 0.5;
        m.center_x = 0.25;
        match &mask_spec(&m, 100, 100).shape {
            MaskShape::Polygon { points, .. } => {
                assert!((points[0][0] - (0.25 + (0.2 - 0.5) * 0.5) as f32).abs() < 1e-6);
            }
            other => panic!("{other:?}"),
        }
        let curved = Mask::new(CoreShape::Path {
            points: vec![
                PathPoint {
                    handle_out: Some(Point { x: 0.1, y: 0.0 }),
                    ..corner(0.2, 0.2)
                },
                PathPoint {
                    handle_in: Some(Point { x: -0.1, y: 0.0 }),
                    ..corner(0.8, 0.2)
                },
                corner(0.5, 0.8),
            ],
        });
        let s = mask_spec(&curved, 100, 100);
        match &s.shape {
            MaskShape::Path {
                segments, start, ..
            } => {
                assert_eq!(
                    segments.len(),
                    3,
                    "the last segment closes back to the start"
                );
                assert!((start[0] - 0.2).abs() < 1e-6);
                assert!((segments[0].control1[0] - 0.3).abs() < 1e-6);
                assert!((segments[0].control2[0] - 0.7).abs() < 1e-6);
                assert_eq!(segments[2].end, *start);
            }
            other => panic!("{other:?}"),
        }
        assert!(s.render(100, 100).is_ok());
    }

    #[test]
    fn rotated_paths_turn_about_the_mask_centre() {
        let mut m = Mask::new(CoreShape::Path {
            points: vec![corner(1.0, 0.5), corner(0.5, 0.0), corner(0.0, 0.5)],
        });
        m.rotation = 90.0;
        match &mask_spec(&m, 100, 100).shape {
            MaskShape::Polygon { points, .. } => {
                assert!((points[0][0] - 0.5).abs() < 1e-5 && (points[0][1] - 1.0).abs() < 1e-5);
            }
            other => panic!("{other:?}"),
        }
    }

    fn params_of(id: &str, values: &[(&str, ParamValue)], sampled: &[(&str, f64)]) -> Params {
        let def = effects::get(id).unwrap();
        let map = values
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect();
        effect_params(def, &map, |name| {
            sampled.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
        })
    }

    #[test]
    fn effect_parameters_are_clamped_and_rounded_by_kind() {
        let p = params_of("gaussian_blur", &[("radius", ParamValue::Float(1e6))], &[]);
        assert_eq!(p.get("radius"), Some(64.0));
        let p = params_of("posterize", &[("levels", ParamValue::Int(5))], &[]);
        assert_eq!(p.get("levels"), Some(5.0));
        let p = params_of(
            "posterize",
            &[("levels", ParamValue::Int(5))],
            &[("levels", 7.4)],
        );
        assert_eq!(
            p.get("levels"),
            Some(7.0),
            "keyframed whole-number params round"
        );
        let p = params_of(
            "film_grain",
            &[("seed", ParamValue::Float(0.0))],
            &[("seed", 3.6)],
        );
        assert_eq!(p.get("seed"), Some(4.0));
        let p = params_of("wave", &[("vertical", ParamValue::Bool(true))], &[]);
        assert_eq!(p.get("vertical"), Some(1.0));
        let p = params_of(
            "wave",
            &[("vertical", ParamValue::Bool(true))],
            &[("vertical", 0.2)],
        );
        assert_eq!(p.get("vertical"), Some(0.0));
        let p = params_of("wave", &[("vertical", ParamValue::Float(0.7))], &[]);
        assert_eq!(p.get("vertical"), Some(1.0));
        let p = params_of("motion_blur", &[("angle", ParamValue::Float(90.0))], &[]);
        assert_eq!(p.get("angle"), Some(90.0), "angles pass through");
    }

    #[test]
    fn colours_expand_to_channels_the_effect_declares() {
        let p = params_of(
            "duotone",
            &[("shadow", ParamValue::Color([0.5, 0.0, 1.0, 1.0]))],
            &[],
        );
        assert_eq!(p.get("shadow_r"), Some(128.0));
        assert_eq!(p.get("shadow_g"), Some(0.0));
        assert_eq!(p.get("shadow_b"), Some(255.0));
        let p = params_of("invert", &[("tone", ParamValue::Color([1.0; 4]))], &[]);
        assert_eq!(p.get("tone_r"), None, "undeclared channels are dropped");
    }

    #[test]
    fn unknown_names_pass_through_for_fx_to_reject_and_text_is_ignored() {
        let p = params_of("invert", &[("bogus", ParamValue::Float(5.0))], &[]);
        assert_eq!(p.get("bogus"), Some(5.0));
        let p = params_of(
            "invert",
            &[("label", ParamValue::Text("x".to_owned()))],
            &[],
        );
        assert_eq!(p.iter().count(), 0);
        let p = params_of("invert", &[], &[("amount", 0.5)]);
        assert_eq!(p.iter().count(), 0, "only declared values are sampled");
    }

    #[test]
    fn transforms_scale_with_the_canvas_and_the_natural_size_factor() {
        let mut t = CoreTransform {
            position_x: 10.0,
            position_y: -4.0,
            scale_x: 2.0,
            flip_h: true,
            anchor_y: 0.0,
            ..CoreTransform::default()
        };
        t.crop.left = 0.25;
        let e = engine_transform(&t, 0.5, 3.0, FitMode::Fill);
        assert_eq!(e.position, [5.0, -2.0]);
        assert_eq!(e.scale, [6.0, 3.0]);
        assert!(e.flip_h && !e.flip_v);
        assert_eq!((e.crop.left, e.anchor), (0.25, [0.5, 0.0]));
        assert_eq!(e.fit, FitMode::Fill);
        assert!(e.validate().is_ok());
    }

    #[test]
    fn pixel_effect_parameters_scale_with_preview_size() {
        let def = effects::get("gaussian_blur").unwrap();
        let mut params = Params::new();
        scale_pixel_effect_params(def, &mut params, 0.5);
        assert_eq!(params.get("radius"), Some(2.0));
        params.set("radius", 12.0);
        scale_pixel_effect_params(def, &mut params, 0.25);
        assert_eq!(params.get("radius"), Some(3.0));
        let def = effects::get("box_blur").unwrap();
        for scale in [0.05, 0.13, 0.7] {
            let mut params = Params::new();
            params.set("radius", 7.0);
            scale_pixel_effect_params(def, &mut params, scale);
            let radius = params.get("radius").unwrap();
            assert_eq!(radius.fract(), 0.0, "{scale}: {radius}");
        }
    }
}
