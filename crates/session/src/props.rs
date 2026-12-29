//! Clip properties by path. The inspector lists them (`sections`), `set_property` changes them,
//! and both come from this one table so they cannot disagree. A path names a value the way the
//! project file does: `opacity`, `transform.scale_x`, `adjust.contrast`, `audio.volume`,
//! `mask.feather`, `effect.<uid>.<param>`, `text.size`...
//!
//! Durations are exchanged in **seconds** (`type: "seconds"`) so QML never converts ticks;
//! colours are `#RRGGBB[AA]` strings.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::str::FromStr;

use reframe_core::audio::{Duck, VocalIsolation};
use reframe_core::brand::TypeRole;
use reframe_core::clip::{Deflicker, SourceColor, Stabilization};
use reframe_core::color::Rgba;
use reframe_core::effects::ParamValue;
use reframe_core::graphic::device::{Device, DeviceModel};
use reframe_core::graphic::{NodeKind, NodeProperty, Place, TextFit};
use reframe_core::keyframe::{KeyValue, ValueKind};
use reframe_core::motion::{
    Animation, AnimationPreset, AnimationSlot, DEVICE_IN_OUT, DEVICE_LOOPS,
};
use reframe_core::op::Edge;
use reframe_core::property::{MaskParam, PropertyPath};
use reframe_core::rational::Rational;
use reframe_core::speed::{SpeedCurve, SpeedPreset};
use reframe_core::text::{BOLD, CharAnimation, REGULAR, TextArea};
use reframe_core::visual::{AdjustmentParam, Filter, Mask, MaskShape, Transition};
use reframe_core::{AssetKind, Clip, ClipKind, Id, Operation, Project, TICKS_PER_SECOND, Ticks};
use reframe_fx::effects::{self, ParamKind};
use serde_json::{Map, Value, json};

use crate::error::{AppError, Result};
use crate::registries::{blend_name, humanize, voice_ids};
use crate::schema::{PropertyJson, SectionJson};
use reframe_core::visual::BlendMode;

const SPEED_STEPS: i64 = 100;

pub fn ticks_to_secs(t: Ticks) -> f64 {
    t.0 as f64 / TICKS_PER_SECOND as f64
}

/// Seconds to ticks, rounded to the nearest tick; negative, NaN and absurd values are refused.
pub fn secs_to_ticks(secs: f64) -> Result<Ticks> {
    if !secs.is_finite() || !(0.0..=1.0e7).contains(&secs) {
        return Err(AppError::invalid(format!(
            "{secs} seconds is not a usable duration"
        )));
    }
    Ok(Ticks((secs * TICKS_PER_SECOND as f64).round() as i64))
}

fn number(path: &str, value: &Value) -> Result<f64> {
    value
        .as_f64()
        .filter(|v| v.is_finite())
        .ok_or_else(|| AppError::invalid(format!("{path} needs a number")))
}

fn boolean(path: &str, value: &Value) -> Result<bool> {
    value
        .as_bool()
        .ok_or_else(|| AppError::invalid(format!("{path} needs true or false")))
}

fn string<'a>(path: &str, value: &'a Value) -> Result<&'a str> {
    value
        .as_str()
        .ok_or_else(|| AppError::invalid(format!("{path} needs text")))
}

fn color(path: &str, value: &Value) -> Result<Rgba> {
    Rgba::from_str(string(path, value)?).map_err(|e| AppError::invalid(e.to_string()))
}

fn unknown(path: &str) -> AppError {
    AppError::missing(format!("{path:?} is not a property of this clip"))
}

/// A property's value as the interface sends it, as a keyframe of the property's kind.
pub fn key_value(path: &PropertyPath, value: &Value) -> Result<KeyValue> {
    let name = path.to_string();
    Ok(match path.kind() {
        ValueKind::Number => number(&name, value)?.into(),
        ValueKind::Switch => boolean(&name, value)?.into(),
        ValueKind::Color => color(&name, value)?.into(),
        // No property is a point yet.
        ValueKind::Point => return Err(unknown(&name)),
    })
}

/// A keyframe's value the way [`get`] reports a property.
pub fn key_json(value: KeyValue) -> Value {
    match value {
        KeyValue::Number(number) => json!(number),
        KeyValue::Switch(on) => json!(on),
        KeyValue::Color { color } => json!(color.to_string()),
        KeyValue::Point { point } => json!(point),
    }
}

/// True when the path can carry keyframes.
pub fn keyframable(path: &str) -> bool {
    PropertyPath::from_str(path).is_ok()
}

/// Which audio the clip's media has: video assets carry sound unless the asset is image-only.
fn is_audio_clip(project: &Project, clip: &Clip) -> bool {
    clip.asset()
        .and_then(|a| project.asset(a))
        .is_some_and(|a| a.kind == AssetKind::Audio)
}

fn is_text(clip: &Clip) -> bool {
    matches!(clip.kind, ClipKind::Text(_))
}

// ------------------------------------------------------------------ reading

const NONE: &str = "none";

/// The preset a clip's speed curve was made from, `"custom"` for any other curve.
fn speed_curve_name(clip: &Clip) -> &'static str {
    let Some(curve) = &clip.speed.curve else {
        return NONE;
    };
    let Ok(span) = clip.time_map().map(|m| m.source_span()) else {
        return "custom";
    };
    // The span is measured through the curve, so its points come out a rounding step apart.
    let alike = |other: &SpeedCurve| {
        curve.points.len() == other.points.len()
            && curve.points.iter().zip(&other.points).all(|(a, b)| {
                a.speed == b.speed && (a.time.0 - b.time.0).abs() <= TICKS_PER_SECOND / 100
            })
    };
    SpeedPreset::ALL
        .into_iter()
        .find(|preset| preset.curve_for_source(span).is_ok_and(|c| alike(&c)))
        .map_or("custom", SpeedPreset::name)
}

/// The current value of `path` on `clip`, sampled from the keyframes at `at` (clip-relative)
/// when the property is animated.
pub fn get(clip: &Clip, path: &str, at: Option<Ticks>) -> Result<Value> {
    let path = &*resolved(clip, path);
    if let Some(at) = at
        && let Ok(parsed) = PropertyPath::from_str(path)
        && let Some(track) = clip.keyframes.get(&parsed)
        && let Some(value) = track.sample(at)
    {
        return Ok(key_json(value));
    }
    let audio = &clip.audio;
    let t = &clip.transform;
    Ok(match path {
        "opacity" => json!(clip.opacity),
        "blend" => json!(blend_name(clip.blend)),
        "transform.position_x" => json!(t.position_x),
        "transform.position_y" => json!(t.position_y),
        "transform.scale_x" => json!(t.scale_x),
        "transform.scale_y" => json!(t.scale_y),
        "transform.rotation" => json!(t.rotation),
        "transform.anchor_x" => json!(t.anchor_x),
        "transform.anchor_y" => json!(t.anchor_y),
        "transform.flip_h" => json!(t.flip_h),
        "transform.flip_v" => json!(t.flip_v),
        "crop.left" => json!(t.crop.left),
        "crop.top" => json!(t.crop.top),
        "crop.right" => json!(t.crop.right),
        "crop.bottom" => json!(t.crop.bottom),
        "speed" => json!(clip.speed.rate.to_f64()),
        "reverse" => json!(clip.speed.reverse),
        "source_color" => json!(clip.source_color == SourceColor::Automatic),
        "motion_blur" => json!(clip.motion_blur),
        "stabilization" => json!(clip.stabilization.map_or(0.0, |s| s.strength * 100.0)),
        "deflicker" => json!(clip.deflicker.is_some()),
        "speed.curve" => json!(speed_curve_name(clip)),
        "audio.volume" => json!(audio.gain_db),
        "audio.pan" => json!(audio.pan),
        "audio.mute" => json!(audio.mute),
        "audio.fade_in" => json!(ticks_to_secs(audio.fade_in)),
        "audio.fade_out" => json!(ticks_to_secs(audio.fade_out)),
        "audio.noise_reduction" => json!(audio.noise_reduction),
        "audio.enhance_voice" => json!(audio.enhance_voice),
        "audio.hum_removal" => json!(audio.hum_removal),
        "audio.vocal_isolation" => json!(audio.vocal_isolation.name()),
        "audio.loudness_normalize" => json!(audio.loudness_normalize),
        "audio.duck" => json!(audio.duck.is_some()),
        "audio.duck.amount_db" => json!(audio.duck.unwrap_or_default().amount_db),
        "audio.duck.attack" => json!(ticks_to_secs(audio.duck.unwrap_or_default().attack)),
        "audio.duck.release" => json!(ticks_to_secs(audio.duck.unwrap_or_default().release)),
        "audio.voice_effect" => json!(audio.voice_effect.as_deref().unwrap_or("none")),
        _ => return get_nested(clip, path),
    })
}

fn get_nested(clip: &Clip, path: &str) -> Result<Value> {
    if let Some(name) = path.strip_prefix("adjust.") {
        let param = AdjustmentParam::from_name(name).ok_or_else(|| unknown(path))?;
        return Ok(json!(clip.adjustments.get(param)));
    }
    if let Some(name) = path.strip_prefix("mask.") {
        let mask = clip.mask.as_ref().ok_or_else(|| unknown(path))?;
        return Ok(match name {
            "center_x" => json!(mask.center_x),
            "center_y" => json!(mask.center_y),
            "width" => json!(mask.width),
            "height" => json!(mask.height),
            "rotation" => json!(mask.rotation),
            "feather" => json!(mask.feather),
            "expansion" => json!(mask.expansion),
            "invert" => json!(mask.invert),
            "shape" => json!(mask_shape_name(&mask.shape)),
            "roundness" => match &mask.shape {
                MaskShape::Rectangle { corner_radius } => json!(corner_radius),
                _ => return Err(unknown(path)),
            },
            _ => return Err(unknown(path)),
        });
    }
    if let Some(name) = path.strip_prefix("chroma.") {
        let key = clip.chroma_key.as_ref().ok_or_else(|| unknown(path))?;
        return Ok(match name {
            "intensity" => json!(key.intensity),
            "shadow" => json!(key.shadow),
            "color" => json!(key.color.to_string()),
            _ => return Err(unknown(path)),
        });
    }
    if path == "filter.intensity" {
        return clip
            .filter
            .as_ref()
            .map(|f| json!(f.intensity))
            .ok_or_else(|| unknown(path));
    }
    if let Some(duration) = timed(clip, path) {
        return Ok(json!(ticks_to_secs(duration)));
    }
    if let Some(rest) = path.strip_prefix("effect.") {
        return get_effect(clip, path, rest);
    }
    if let Some(name) = path.strip_prefix("text.") {
        return get_text(clip, path, name);
    }
    if let Some((node, device, name)) = device_part(clip, path) {
        return get_device(clip, node, device, name).ok_or_else(|| unknown(path));
    }
    Err(unknown(path))
}

// ------------------------------------------------------------------ devices

/// The first device in a graphic clip.
pub fn device_of(clip: &Clip) -> Option<(Id, &Device)> {
    let ClipKind::Graphic(graphic) = &clip.kind else {
        return None;
    };
    let mut found = None;
    graphic.visit(&mut |node| {
        if let NodeKind::Device(device) = &node.kind {
            found.get_or_insert((node.id, &**device));
        }
    });
    found
}

/// `device.turn` is short for `node.<id>.device.turn` of the clip's first device.
pub fn resolved<'p>(clip: &Clip, path: &'p str) -> Cow<'p, str> {
    match device_of(clip) {
        Some((node, _)) if path.starts_with("device.") => format!("node.{}.{path}", node.0).into(),
        _ => path.into(),
    }
}

/// The device that `path` is about, and the name of the property after `device.`.
fn device_part<'c, 'p>(clip: &'c Clip, path: &'p str) -> Option<(Id, &'c Device, &'p str)> {
    let (id, name) = path.strip_prefix("node.")?.split_once(".device.")?;
    let id = Id(id.parse().ok()?);
    let ClipKind::Graphic(graphic) = &clip.kind else {
        return None;
    };
    match &graphic.node(id)?.kind {
        NodeKind::Device(device) => Some((id, device, name)),
        _ => None,
    }
}

/// The slots of a device's own animations, by the names of their properties.
const DEVICE_MOVES: [(&str, AnimationSlot, [&str; 2]); 3] = [
    ("entrance", AnimationSlot::In, DEVICE_IN_OUT),
    ("exit", AnimationSlot::Out, DEVICE_IN_OUT),
    ("movement", AnimationSlot::Loop, DEVICE_LOOPS),
];

fn device_move<'c>(
    clip: &'c Clip,
    node: Id,
    slot: AnimationSlot,
    of: [&str; 2],
) -> Option<&'c Animation> {
    clip.animations.iter().find(|animation| {
        animation.node == Some(node)
            && animation.slot == slot
            && of.contains(&animation.preset.as_str())
    })
}

fn get_device(clip: &Clip, node: Id, device: &Device, name: &str) -> Option<Value> {
    if let Some((_, slot, of)) = DEVICE_MOVES.iter().find(|(known, ..)| *known == name) {
        let preset = device_move(clip, node, *slot, *of).map(|a| a.preset.as_str());
        return Some(json!(preset.unwrap_or(NONE)));
    }
    Some(match name {
        "model" => json!(device.model.name()),
        "flat" => json!(device.flat),
        _ => {
            let property = format!("device.{name}").parse().ok()?;
            key_json(clip.base_key_value(&PropertyPath::Node { node, property })?)
        }
    })
}

fn set_device(clip: &Clip, path: &str, value: &Value) -> Result<Operation> {
    let (node, device, name) = device_part(clip, path).ok_or_else(|| unknown(path))?;
    if let Some((_, slot, of)) = DEVICE_MOVES.iter().find(|(known, ..)| *known == name) {
        let preset = string(path, value)?;
        if preset != NONE && !of.contains(&preset) {
            let what = format!("there is no {name} {preset:?} for a device");
            return Err(AppError::missing(what));
        }
        let mut ops = Vec::new();
        if let Some(old) = device_move(clip, node, *slot, *of) {
            ops.push(Operation::RemoveAnimation {
                clip: clip.id,
                animation: old.id,
            });
        }
        if preset != NONE {
            let length = match slot {
                AnimationSlot::Loop => 6,
                _ => 1,
            };
            let length = Ticks(length * TICKS_PER_SECOND);
            ops.push(Operation::AddAnimations {
                clip: clip.id,
                animations: vec![Animation {
                    node: Some(node),
                    ..Animation::new(preset, *slot, length)
                }],
            });
        }
        return Ok(Operation::Batch { ops });
    }
    let kind = match name {
        "model" => {
            let given = string(path, value)?;
            if !DeviceModel::ALL.iter().any(|model| model.name() == given) {
                return Err(AppError::missing(format!("there is no device {given:?}")));
            }
            json!({ "model": given })
        }
        "flat" => json!({ "flat": boolean(path, value)? }),
        _ if get_device(clip, node, device, name).is_none() => return Err(unknown(path)),
        "finish" => json!({ "finish": color(path, value)?.to_string() }),
        _ => json!({ name: number(path, value)? }),
    };
    Ok(Operation::UpdateNode {
        clip: clip.id,
        node,
        changes: Map::from_iter([("kind".to_owned(), kind)]),
    })
}

fn device_defs(node: Id, device: &Device) -> Vec<Def> {
    let own = Device::default();
    let path = |name: &str| format!("node.{}.device.{name}", node.0);
    let row = |property: NodeProperty, label, step, default, unit| {
        let path = format!("node.{}.{property}", node.0);
        num(&path, label, property.range(), step, default, unit)
    };
    let models = DeviceModel::ALL.map(|model| model.name().to_owned());
    let mut defs = vec![
        choice(&path("model"), "Device", models.into(), own.model.name()),
        flag(&path("flat"), "Flat outline", false),
        def(
            &path("finish"),
            "Finish",
            "color",
            json!(own.finish.to_string()),
        ),
    ];
    for (name, _, presets) in DEVICE_MOVES {
        let mut options = vec![NONE.to_owned()];
        options.extend(presets.map(str::to_owned));
        defs.push(choice(&path(name), &humanize(name), options, NONE));
    }
    use NodeProperty as P;
    let degrees = Some("°");
    if !device.flat {
        defs.push(row(P::DeviceTurn, "Turn", 1.0, own.turn, degrees));
        defs.push(row(P::DeviceTilt, "Tilt", 1.0, own.tilt, degrees));
    }
    defs.push(row(P::DeviceRoll, "Roll", 1.0, own.roll, degrees));
    defs.push(row(P::DeviceZoom, "Zoom", 0.01, own.zoom, Some("x")));
    if !device.flat {
        defs.push(row(P::DeviceLens, "Lens", 1.0, own.lens, degrees));
        defs.push(row(P::DeviceLight, "Light", 1.0, own.light, degrees));
        defs.push(row(P::DeviceShadow, "Shadow", 0.01, own.shadow, None));
        defs.push(row(P::DeviceGlare, "Reflection", 0.01, own.glare, None));
    }
    defs.push(row(P::DeviceScroll, "Scroll", 0.01, own.scroll, None));
    defs
}

/// The length of the transition or animation a `*.duration` path names.
fn timed(clip: &Clip, path: &str) -> Option<Ticks> {
    match path {
        "transition_in.duration" => clip.transition_in.as_ref().map(|t| t.duration),
        "transition_out.duration" => clip.transition_out.as_ref().map(|t| t.duration),
        _ => clip.animation(animation_slot(path)?).map(|a| a.duration),
    }
}

pub fn mask_shape_name(shape: &MaskShape) -> &'static str {
    match shape {
        MaskShape::Linear => "linear",
        MaskShape::Mirror => "mirror",
        MaskShape::Circle => "circle",
        MaskShape::Rectangle { .. } => "rectangle",
        MaskShape::Heart => "heart",
        MaskShape::Star { .. } => "star",
        MaskShape::Path { .. } => "path",
    }
}

/// A fresh mask shape by name, with the shape's own defaults.
pub fn mask_shape_from_name(name: &str) -> Result<MaskShape> {
    Ok(match name {
        "linear" => MaskShape::Linear,
        "mirror" => MaskShape::Mirror,
        "circle" => MaskShape::Circle,
        "rectangle" => MaskShape::Rectangle { corner_radius: 0.0 },
        "heart" => MaskShape::Heart,
        "star" => MaskShape::Star {
            points: 5,
            inner_ratio: 0.5,
        },
        other => {
            return Err(AppError::missing(format!(
                "there is no mask shape {other:?}"
            )));
        }
    })
}

fn effect_param_value(clip: &Clip, uid: u64, param: &str) -> Option<ParamValue> {
    let instance = clip.effects.iter().find(|e| e.uid.0 == uid)?;
    if let Some(v) = instance.params.get(param) {
        return Some(v.clone());
    }
    let spec = effects::get(&instance.id)?
        .params
        .iter()
        .find(|p| p.name == param)?;
    Some(default_param(spec.kind, spec.default))
}

fn default_param(kind: ParamKind, default: f64) -> ParamValue {
    match kind {
        ParamKind::Int | ParamKind::Seed => ParamValue::Int(default as i64),
        ParamKind::Bool => ParamValue::Bool(default != 0.0),
        ParamKind::Float | ParamKind::Angle => ParamValue::Float(default),
    }
}

fn param_json(value: &ParamValue) -> Value {
    match value {
        ParamValue::Float(v) => json!(v),
        ParamValue::Int(v) => json!(v),
        ParamValue::Bool(v) => json!(v),
        ParamValue::Color(c) => json!(c),
        ParamValue::Text(t) => json!(t),
    }
}

fn split_effect(rest: &str) -> Option<(u64, &str)> {
    let (uid, param) = rest.split_once('.')?;
    Some((uid.parse().ok()?, param))
}

fn get_effect(clip: &Clip, path: &str, rest: &str) -> Result<Value> {
    let (uid, param) = split_effect(rest).ok_or_else(|| unknown(path))?;
    let instance = clip
        .effects
        .iter()
        .find(|e| e.uid.0 == uid)
        .ok_or_else(|| unknown(path))?;
    if param == "enabled" {
        return Ok(json!(instance.enabled));
    }
    effect_param_value(clip, uid, param)
        .map(|v| param_json(&v))
        .ok_or_else(|| unknown(path))
}

fn get_text(clip: &Clip, path: &str, name: &str) -> Result<Value> {
    let ClipKind::Text(text) = &clip.kind else {
        return Err(unknown(path));
    };
    Ok(match name {
        "text" => json!(text.text),
        "role" => json!(match text.role {
            None => NONE,
            Some(TypeRole::Heading) => "heading",
            Some(TypeRole::Body) => "body",
        }),
        "font_family" => json!(text.font_family),
        "animation" => json!(text.char_animation.as_ref().map_or(NONE, |a| a.id.as_str())),
        "size" => json!(text.size),
        "color" => json!(text.color.to_string()),
        "bold" => json!(text.is_bold()),
        "weight" => json!(text.weight),
        "max_lines" => json!(text.max_lines.unwrap_or(0)),
        "balance" => json!(text.balance),
        "box_width" => json!(text.area.map_or(0.0, |area| area.width)),
        "box_height" => json!(text.area.and_then(|area| area.height).unwrap_or(0.0)),
        "box_shrink" => json!(text.area.is_some_and(|area| area.fit == TextFit::Shrink)),
        "italic" => json!(text.italic),
        "underline" => json!(text.underline),
        "align" => json!(match text.align {
            reframe_core::text::Align::Left => "left",
            reframe_core::text::Align::Center => "center",
            reframe_core::text::Align::Right => "right",
        }),
        "letter_spacing" => json!(text.letter_spacing),
        "line_spacing" => json!(text.line_spacing),
        "stroke_width" => json!(text.stroke.map_or(0.0, |s| s.width)),
        "stroke_color" => json!(text.stroke.map_or(Rgba::BLACK, |s| s.color).to_string()),
        "shadow_blur" => json!(text.shadow.map_or(0.0, |s| s.blur)),
        "shadow_dx" => json!(text.shadow.map_or(0.0, |s| s.dx)),
        "shadow_dy" => json!(text.shadow.map_or(0.0, |s| s.dy)),
        "shadow_color" => json!(text.shadow.map_or(Rgba::BLACK, |s| s.color).to_string()),
        "background_color" => json!(
            text.background
                .map_or(Rgba::new(0, 0, 0, 160), |b| b.color)
                .to_string()
        ),
        "background_padding" => json!(text.background.map_or(0.0, |b| b.padding)),
        "background_radius" => json!(text.background.map_or(0.0, |b| b.corner_radius)),
        _ => return Err(unknown(path)),
    })
}

// ------------------------------------------------------------------ writing

/// The operation that sets `path` of `clip_id` to `value` as a static (unanimated) value.
pub fn set_operation(
    project: &Project,
    clip_id: Id,
    path: &str,
    value: &Value,
) -> Result<Operation> {
    let clip = project
        .clip(clip_id)
        .ok_or_else(|| AppError::missing(format!("clip {} does not exist", clip_id.0)))?;
    let path = &*resolved(clip, path);
    let c = clip_id;
    let t = clip.transform;
    let mut audio = clip.audio.clone();
    Ok(match path {
        "opacity" => Operation::SetOpacity {
            clip: c,
            opacity: number(path, value)?,
        },
        "blend" => Operation::SetBlend {
            clip: c,
            blend: serde_json::from_value::<BlendMode>(value.clone())
                .map_err(|_| AppError::invalid(format!("{value} is not a blend mode")))?,
        },
        p if p.starts_with("transform.") => {
            let mut t = t;
            match p {
                "transform.position_x" => t.position_x = number(p, value)?,
                "transform.position_y" => t.position_y = number(p, value)?,
                "transform.scale_x" => t.scale_x = number(p, value)?,
                "transform.scale_y" => t.scale_y = number(p, value)?,
                "transform.rotation" => t.rotation = number(p, value)?,
                "transform.anchor_x" => t.anchor_x = number(p, value)?,
                "transform.anchor_y" => t.anchor_y = number(p, value)?,
                "transform.flip_h" => t.flip_h = boolean(p, value)?,
                "transform.flip_v" => t.flip_v = boolean(p, value)?,
                _ => return Err(unknown(p)),
            }
            Operation::SetTransform {
                clip: c,
                transform: t,
            }
        }
        p if p.starts_with("crop.") => {
            let mut crop = t.crop;
            match p {
                "crop.left" => crop.left = number(p, value)?,
                "crop.top" => crop.top = number(p, value)?,
                "crop.right" => crop.right = number(p, value)?,
                "crop.bottom" => crop.bottom = number(p, value)?,
                _ => return Err(unknown(p)),
            }
            Operation::SetCrop { clip: c, crop }
        }
        "speed" => {
            let rate = number(path, value)?;
            let scaled = (rate * SPEED_STEPS as f64).round();
            if !(1.0..=1.0e9).contains(&scaled) {
                return Err(AppError::invalid(format!("{rate} is not a usable speed")));
            }
            Operation::SetSpeed {
                clip: c,
                rate: Rational::new(scaled as i64, SPEED_STEPS)
                    .map_err(|e| AppError::invalid(e.to_string()))?,
            }
        }
        "speed.curve" => Operation::SetSpeedCurve {
            clip: c,
            curve: match string(path, value)? {
                NONE => None,
                name => {
                    let preset = SpeedPreset::from_name(name).ok_or_else(|| {
                        AppError::missing(format!("there is no speed curve {name:?}"))
                    })?;
                    let span = clip
                        .time_map()
                        .map_err(|e| AppError::invalid(e.to_string()))?
                        .source_span();
                    let curve = preset
                        .curve_for_source(span)
                        .map_err(|e| AppError::invalid(e.to_string()))?;
                    Some(curve)
                }
            },
        },
        "stabilization" => {
            let strength = number(path, value)? / 100.0;
            let analysis = clip.stabilization.and_then(|s| s.analysis);
            Operation::SetSmartProcessing {
                clip: c,
                stabilization: (strength > 0.0).then_some(Stabilization { strength, analysis }),
                deflicker: clip.deflicker,
                slowmo: clip.slowmo,
                cutout: clip.cutout,
            }
        }
        "deflicker" => Operation::SetSmartProcessing {
            clip: c,
            stabilization: clip.stabilization,
            deflicker: boolean(path, value)?.then(|| Deflicker {
                analysis: clip.deflicker.and_then(|d| d.analysis),
            }),
            slowmo: clip.slowmo,
            cutout: clip.cutout,
        },
        "source_color" => Operation::SetSourceColor {
            clip: c,
            source_color: if boolean(path, value)? {
                SourceColor::Automatic
            } else {
                SourceColor::Off
            },
        },
        "motion_blur" => Operation::SetMotionBlur {
            clip: c,
            shutter: number(path, value)?,
        },
        "reverse" => Operation::Reverse {
            clip: c,
            reverse: boolean(path, value)?,
        },
        p if p.starts_with("adjust.") => {
            let param =
                AdjustmentParam::from_name(&p["adjust.".len()..]).ok_or_else(|| unknown(p))?;
            let mut adjustments = clip.adjustments.clone();
            adjustments.set(param, number(p, value)?);
            Operation::SetAdjustment {
                clip: c,
                adjustments,
            }
        }
        p if p.starts_with("audio.") => {
            match p {
                "audio.volume" => audio.gain_db = number(p, value)?,
                "audio.pan" => audio.pan = number(p, value)?,
                "audio.mute" => audio.mute = boolean(p, value)?,
                "audio.fade_in" => audio.fade_in = secs_to_ticks(number(p, value)?)?,
                "audio.fade_out" => audio.fade_out = secs_to_ticks(number(p, value)?)?,
                "audio.noise_reduction" => audio.noise_reduction = boolean(p, value)?,
                "audio.enhance_voice" => audio.enhance_voice = boolean(p, value)?,
                "audio.hum_removal" => audio.hum_removal = boolean(p, value)?,
                "audio.vocal_isolation" => {
                    let name = string(p, value)?;
                    audio.vocal_isolation = VocalIsolation::from_name(name).ok_or_else(|| {
                        AppError::invalid(format!("{p} must be off, isolate or remove"))
                    })?;
                }
                "audio.loudness_normalize" => audio.loudness_normalize = boolean(p, value)?,
                "audio.duck" => {
                    audio.duck = if boolean(p, value)? {
                        Some(audio.duck.unwrap_or_default())
                    } else {
                        None
                    };
                }
                "audio.duck.amount_db" => {
                    audio.duck.get_or_insert_with(Duck::default).amount_db = number(p, value)?;
                }
                "audio.duck.attack" => {
                    audio.duck.get_or_insert_with(Duck::default).attack =
                        secs_to_ticks(number(p, value)?)?;
                }
                "audio.duck.release" => {
                    audio.duck.get_or_insert_with(Duck::default).release =
                        secs_to_ticks(number(p, value)?)?;
                }
                "audio.voice_effect" => {
                    let id = string(p, value)?;
                    audio.voice_effect = if id == "none" || id.is_empty() {
                        None
                    } else if voice_ids().contains(&id) {
                        Some(id.to_owned())
                    } else {
                        return Err(AppError::missing(format!(
                            "there is no voice preset {id:?}"
                        )));
                    };
                }
                _ => return Err(unknown(p)),
            }
            Operation::SetAudioProps { clip: c, audio }
        }
        p if p.starts_with("mask.") => set_mask(clip, p, value)?,
        p if p.starts_with("chroma.") => {
            let mut key = clip.chroma_key.ok_or_else(|| unknown(p))?;
            match p {
                "chroma.intensity" => key.intensity = number(p, value)?,
                "chroma.shadow" => key.shadow = number(p, value)?,
                "chroma.color" => key.color = color(p, value)?,
                _ => return Err(unknown(p)),
            }
            Operation::SetChromaKey {
                clip: c,
                chroma_key: Some(key),
            }
        }
        "filter.intensity" => {
            let filter = clip.filter.as_ref().ok_or_else(|| unknown(path))?;
            Operation::SetFilter {
                clip: c,
                filter: Some(Filter {
                    id: filter.id.clone(),
                    intensity: number(path, value)?,
                }),
            }
        }
        "transition_in.duration" | "transition_out.duration" => {
            let (edge, current) = if path.starts_with("transition_in") {
                (Edge::Head, clip.transition_in.as_ref())
            } else {
                (Edge::Tail, clip.transition_out.as_ref())
            };
            let current = current.ok_or_else(|| unknown(path))?;
            Operation::SetTransition {
                clip: c,
                edge,
                transition: Some(Transition {
                    kind: current.kind.clone(),
                    duration: secs_to_ticks(number(path, value)?)?,
                    ease: current.ease,
                }),
            }
        }
        path if animation_slot(path).is_some() => {
            let slot = animation_slot(path).ok_or_else(|| unknown(path))?;
            let current = clip.animation(slot).ok_or_else(|| unknown(path))?;
            Operation::SetAnimation {
                clip: c,
                slot,
                animation: Some(AnimationPreset {
                    id: current.preset.clone(),
                    duration: secs_to_ticks(number(path, value)?)?,
                }),
            }
        }
        p if p.starts_with("effect.") => set_effect(clip, p, value)?,
        p if p.starts_with("text.") => set_text(clip, p, value)?,
        p if p.starts_with("node.") => set_device(clip, p, value)?,
        _ => return Err(unknown(path)),
    })
}

fn animation_slot(path: &str) -> Option<AnimationSlot> {
    Some(match path {
        "animation_in.duration" => AnimationSlot::In,
        "animation_out.duration" => AnimationSlot::Out,
        "animation_loop.duration" => AnimationSlot::Loop,
        _ => return None,
    })
}

fn set_mask(clip: &Clip, path: &str, value: &Value) -> Result<Operation> {
    let mut mask: Mask = clip.mask.clone().ok_or_else(|| {
        AppError::state("the clip has no mask; add one with the set_mask action first")
    })?;
    match path {
        "mask.center_x" => mask.center_x = number(path, value)?,
        "mask.center_y" => mask.center_y = number(path, value)?,
        "mask.width" => mask.width = number(path, value)?,
        "mask.height" => mask.height = number(path, value)?,
        "mask.rotation" => mask.rotation = number(path, value)?,
        "mask.feather" => mask.feather = number(path, value)?,
        "mask.expansion" => mask.expansion = number(path, value)?,
        "mask.invert" => mask.invert = boolean(path, value)?,
        "mask.shape" => mask.shape = mask_shape_from_name(string(path, value)?)?,
        "mask.roundness" => match &mut mask.shape {
            MaskShape::Rectangle { corner_radius } => *corner_radius = number(path, value)?,
            _ => return Err(unknown(path)),
        },
        _ => return Err(unknown(path)),
    }
    Ok(Operation::SetMask {
        clip: clip.id,
        mask: Some(mask),
    })
}

fn set_effect(clip: &Clip, path: &str, value: &Value) -> Result<Operation> {
    let (uid, param) = split_effect(&path["effect.".len()..]).ok_or_else(|| unknown(path))?;
    let instance = clip
        .effects
        .iter()
        .find(|e| e.uid.0 == uid)
        .ok_or_else(|| unknown(path))?;
    if param == "enabled" {
        return Ok(Operation::UpdateEffect {
            clip: clip.id,
            uid: instance.uid,
            params: None,
            enabled: Some(boolean(path, value)?),
        });
    }
    let current = effect_param_value(clip, uid, param).ok_or_else(|| unknown(path))?;
    let new = match current {
        ParamValue::Float(_) => ParamValue::Float(number(path, value)?),
        ParamValue::Int(_) => {
            let v = number(path, value)?;
            if v.fract() != 0.0 {
                return Err(AppError::invalid(format!("{path} needs a whole number")));
            }
            ParamValue::Int(v as i64)
        }
        ParamValue::Bool(_) => ParamValue::Bool(boolean(path, value)?),
        ParamValue::Text(_) => ParamValue::Text(string(path, value)?.to_owned()),
        ParamValue::Color(_) => {
            let rgba = color(path, value)?;
            ParamValue::Color([
                f64::from(rgba.r) / 255.0,
                f64::from(rgba.g) / 255.0,
                f64::from(rgba.b) / 255.0,
                f64::from(rgba.a) / 255.0,
            ])
        }
    };
    let mut params = BTreeMap::new();
    params.insert(param.to_owned(), new);
    Ok(Operation::UpdateEffect {
        clip: clip.id,
        uid: instance.uid,
        params: Some(params),
        enabled: None,
    })
}

/// The box of a text after one of its settings changed. Without a width there is none, and only one
/// with a height can make letters smaller.
fn text_area(
    area: Option<TextArea>,
    name: &str,
    path: &str,
    value: &Value,
) -> Result<Option<TextArea>> {
    let mut area = area.unwrap_or(TextArea {
        width: 0.0,
        height: None,
        vertical: Place::Center,
        fit: TextFit::Grow,
    });
    match name {
        "box_width" => area.width = number(path, value)?,
        "box_height" => area.height = Some(number(path, value)?).filter(|height| *height > 0.0),
        _ if boolean(path, value)? => area.fit = TextFit::Shrink,
        _ => area.fit = TextFit::Grow,
    }
    if area.width > 0.0 && area.fit == TextFit::Shrink && area.height.is_none() {
        if name == "box_shrink" {
            return Err(AppError::state("give the text a box with a height first"));
        }
        area.fit = TextFit::Grow;
    }
    if area.width <= 0.0 && name != "box_width" {
        return Err(AppError::state("give the text a box with a width first"));
    }
    Ok(Some(area).filter(|area| area.width > 0.0))
}

fn set_text(clip: &Clip, path: &str, value: &Value) -> Result<Operation> {
    let ClipKind::Text(text) = &clip.kind else {
        return Err(unknown(path));
    };
    let mut t = (**text).clone();
    let name = &path["text.".len()..];
    let stroke = t.stroke.unwrap_or(reframe_core::text::Stroke {
        color: Rgba::BLACK,
        width: 0.0,
    });
    let shadow = t.shadow.unwrap_or(reframe_core::text::Shadow {
        color: Rgba::BLACK,
        dx: 0.0,
        dy: 0.0,
        blur: 0.0,
    });
    let boxed = t.background.unwrap_or(reframe_core::text::TextBox {
        color: Rgba::new(0, 0, 0, 160),
        padding: 0.0,
        corner_radius: 0.0,
    });
    match name {
        "text" => t.set_text(string(path, value)?),
        "role" => {
            t.role = match string(path, value)? {
                NONE => None,
                "heading" => Some(TypeRole::Heading),
                "body" => Some(TypeRole::Body),
                other => {
                    return Err(AppError::missing(format!(
                        "there is no brand style {other:?}"
                    )));
                }
            };
        }
        // A font or weight of its own takes the text out of the kit, which would set it back.
        "font_family" => {
            t.font_family = string(path, value)?.to_owned();
            t.role = None;
        }
        "animation" => {
            t.char_animation = match string(path, value)? {
                NONE => None,
                id if text_animation_ids().any(|known| known == id) => Some(CharAnimation {
                    id: id.to_owned(),
                    stagger: t.char_animation.map_or(TEXT_STAGGER, |a| a.stagger),
                }),
                id => {
                    return Err(AppError::missing(format!(
                        "there is no text animation {id:?}"
                    )));
                }
            }
        }
        "size" => t.size = number(path, value)?,
        "color" => t.color = color(path, value)?,
        "bold" => {
            t.weight = if boolean(path, value)? { BOLD } else { REGULAR };
            t.role = None;
        }
        "weight" => {
            t.weight = number(path, value)?.round().clamp(100.0, 900.0) as u16;
            t.role = None;
        }
        "max_lines" => {
            let lines = number(path, value)?.round().clamp(0.0, 1000.0) as u16;
            t.max_lines = (lines > 0).then_some(lines);
        }
        "balance" => t.balance = boolean(path, value)?,
        "box_width" | "box_height" | "box_shrink" => t.area = text_area(t.area, name, path, value)?,
        "italic" => t.italic = boolean(path, value)?,
        "underline" => t.underline = boolean(path, value)?,
        "align" => {
            t.align = match string(path, value)? {
                "left" => reframe_core::text::Align::Left,
                "center" => reframe_core::text::Align::Center,
                "right" => reframe_core::text::Align::Right,
                other => return Err(AppError::invalid(format!("{other:?} is not an alignment"))),
            }
        }
        "letter_spacing" => t.letter_spacing = number(path, value)?,
        "line_spacing" => t.line_spacing = number(path, value)?,
        "stroke_width" => {
            let width = number(path, value)?;
            t.stroke = (width != 0.0).then_some(reframe_core::text::Stroke { width, ..stroke });
        }
        "stroke_color" => {
            t.stroke = Some(reframe_core::text::Stroke {
                color: color(path, value)?,
                ..stroke
            });
        }
        "shadow_blur" | "shadow_dx" | "shadow_dy" => {
            let v = number(path, value)?;
            let mut s = shadow;
            match name {
                "shadow_blur" => s.blur = v,
                "shadow_dx" => s.dx = v,
                _ => s.dy = v,
            }
            t.shadow = Some(s);
        }
        "shadow_color" => {
            t.shadow = Some(reframe_core::text::Shadow {
                color: color(path, value)?,
                ..shadow
            });
        }
        "background_color" => {
            t.background = Some(reframe_core::text::TextBox {
                color: color(path, value)?,
                ..boxed
            });
        }
        "background_padding" => {
            t.background = Some(reframe_core::text::TextBox {
                padding: number(path, value)?,
                ..boxed
            });
        }
        "background_radius" => {
            t.background = Some(reframe_core::text::TextBox {
                corner_radius: number(path, value)?,
                ..boxed
            });
        }
        _ => return Err(unknown(path)),
    }
    Ok(Operation::UpdateText {
        clip: clip.id,
        content: t,
    })
}

// ------------------------------------------------------------------ inspector listing

struct Def {
    path: String,
    label: String,
    kind: &'static str,
    default: Value,
    min: Option<f64>,
    max: Option<f64>,
    step: Option<f64>,
    unit: Option<&'static str>,
    options: Vec<String>,
}

fn def(path: &str, label: &str, kind: &'static str, default: Value) -> Def {
    Def {
        path: path.to_owned(),
        label: label.to_owned(),
        kind,
        default,
        min: None,
        max: None,
        step: None,
        unit: None,
        options: Vec::new(),
    }
}

fn num(
    path: &str,
    label: &str,
    range: (f64, f64),
    step: f64,
    default: f64,
    unit: Option<&'static str>,
) -> Def {
    Def {
        min: Some(range.0),
        max: Some(range.1),
        step: Some(step),
        unit,
        ..def(path, label, "number", json!(default))
    }
}

fn secs(path: &str, label: &str, max: f64, default: f64) -> Def {
    Def {
        min: Some(0.0),
        max: Some(max),
        step: Some(0.01),
        unit: Some("s"),
        ..def(path, label, "seconds", json!(default))
    }
}

fn flag(path: &str, label: &str, default: bool) -> Def {
    def(path, label, "bool", json!(default))
}

fn choice(path: &str, label: &str, options: Vec<String>, default: &str) -> Def {
    Def {
        options,
        ..def(path, label, "choice", json!(default))
    }
}

fn section(id: &str, label: &str, defs: Vec<Def>) -> (String, String, Vec<Def>) {
    (id.to_owned(), label.to_owned(), defs)
}

fn defs_for(project: &Project, clip: &Clip) -> Vec<(String, String, Vec<Def>)> {
    let mut out = Vec::new();
    let audio_only = is_audio_clip(project, clip);
    let range = |p: PropertyPath| p.range();
    if !audio_only {
        out.push(section(
            "transform",
            "Transform",
            vec![
                num(
                    "transform.position_x",
                    "Position X",
                    range(PropertyPath::PositionX),
                    1.0,
                    0.0,
                    Some("px"),
                ),
                num(
                    "transform.position_y",
                    "Position Y",
                    range(PropertyPath::PositionY),
                    1.0,
                    0.0,
                    Some("px"),
                ),
                num(
                    "transform.scale_x",
                    "Scale X",
                    range(PropertyPath::ScaleX),
                    0.01,
                    1.0,
                    None,
                ),
                num(
                    "transform.scale_y",
                    "Scale Y",
                    range(PropertyPath::ScaleY),
                    0.01,
                    1.0,
                    None,
                ),
                num(
                    "transform.rotation",
                    "Rotation",
                    range(PropertyPath::Rotation),
                    1.0,
                    0.0,
                    Some("deg"),
                ),
                num(
                    "transform.anchor_x",
                    "Anchor X",
                    (0.0, 1.0),
                    0.01,
                    0.5,
                    None,
                ),
                num(
                    "transform.anchor_y",
                    "Anchor Y",
                    (0.0, 1.0),
                    0.01,
                    0.5,
                    None,
                ),
                flag("transform.flip_h", "Flip horizontally", false),
                flag("transform.flip_v", "Flip vertically", false),
            ],
        ));
        out.push(section(
            "crop",
            "Crop",
            ["left", "top", "right", "bottom"]
                .into_iter()
                .map(|s| {
                    num(
                        &format!("crop.{s}"),
                        &humanize(s),
                        (0.0, 0.99),
                        0.01,
                        0.0,
                        None,
                    )
                })
                .collect(),
        ));
        out.push(section(
            "opacity",
            "Opacity",
            vec![
                num("opacity", "Opacity", (0.0, 1.0), 0.01, 1.0, None),
                num("motion_blur", "Motion blur", (0.0, 1.0), 0.05, 0.0, None),
            ],
        ));
        out.push(section(
            "blend",
            "Blend",
            vec![choice(
                "blend",
                "Blend mode",
                BlendMode::ALL.into_iter().map(blend_name).collect(),
                "normal",
            )],
        ));
        out.push(section(
            "adjust",
            "Adjust",
            AdjustmentParam::ALL
                .into_iter()
                .map(|p| {
                    num(
                        &format!("adjust.{}", p.name()),
                        &humanize(p.name()),
                        p.range(),
                        1.0,
                        0.0,
                        None,
                    )
                })
                .collect(),
        ));
    }
    let mut steady = Vec::new();
    if clip.stabilization.is_some() {
        let strength = (0.0, 100.0);
        steady.push(num(
            "stabilization",
            "Strength",
            strength,
            1.0,
            0.0,
            Some("%"),
        ));
    }
    if clip.deflicker.is_some() {
        steady.push(flag("deflicker", "Remove flicker", false));
    }
    if !steady.is_empty() {
        out.push(section("steady", "Stabilization", steady));
    }
    let facts = clip
        .asset()
        .and_then(|id| project.asset(id)?.facts.as_ref());
    if !audio_only && facts.is_some_and(|f| f.color.is_some_and(|color| color.beyond_sdr())) {
        let convert = flag("source_color", "Convert HDR to normal colours", true);
        out.push(section("source_color", "HDR video", vec![convert]));
    }
    if matches!(
        clip.kind,
        ClipKind::Media { .. }
            | ClipKind::Freeze { .. }
            | ClipKind::Compound { .. }
            | ClipKind::Page(_)
    ) {
        let speed = vec![
            num("speed", "Speed", (0.01, 100.0), 0.01, 1.0, Some("x")),
            choice(
                "speed.curve",
                "Speed curve",
                std::iter::once(NONE)
                    .chain(SpeedPreset::ALL.into_iter().map(SpeedPreset::name))
                    .map(str::to_owned)
                    .collect(),
                NONE,
            ),
            flag("reverse", "Reverse", false),
        ];
        out.push(section("speed", "Speed", speed));
    }
    if !matches!(
        clip.kind,
        ClipKind::Text(_)
            | ClipKind::Sticker { .. }
            | ClipKind::Effect
            | ClipKind::Graphic(_)
            | ClipKind::Page(_)
    ) && !matches!(clip.kind, ClipKind::Freeze { .. })
    {
        let fade_max = ticks_to_secs(clip.duration);
        out.push(section(
            "audio",
            "Audio",
            vec![
                num(
                    "audio.volume",
                    "Volume",
                    range(PropertyPath::Volume),
                    0.1,
                    0.0,
                    Some("dB"),
                ),
                num(
                    "audio.pan",
                    "Pan",
                    range(PropertyPath::Pan),
                    0.01,
                    0.0,
                    None,
                ),
                flag("audio.mute", "Mute", false),
                secs("audio.fade_in", "Fade in", fade_max, 0.0),
                secs("audio.fade_out", "Fade out", fade_max, 0.0),
                flag("audio.noise_reduction", "Noise reduction", false),
                flag("audio.enhance_voice", "Enhance voice", false),
                flag("audio.hum_removal", "Remove mains hum", false),
                flag("audio.duck", "Auto-duck under speech", false),
                num(
                    "audio.duck.amount_db",
                    "Duck amount",
                    (1.0, 60.0),
                    0.5,
                    12.0,
                    Some("dB"),
                ),
                secs("audio.duck.attack", "Duck attack", fade_max, 0.02),
                secs("audio.duck.release", "Duck release", fade_max, 0.4),
                choice(
                    "audio.vocal_isolation",
                    "Classical vocal mode",
                    vec!["off".into(), "isolate".into(), "remove".into()],
                    "off",
                ),
                flag("audio.loudness_normalize", "Normalize loudness", false),
                choice(
                    "audio.voice_effect",
                    "Voice effect",
                    std::iter::once("none".to_owned())
                        .chain(voice_ids().into_iter().map(str::to_owned))
                        .collect(),
                    "none",
                ),
            ],
        ));
    }
    if clip.mask.is_some() {
        let mut defs: Vec<Def> = MaskParam::ALL
            .into_iter()
            .map(|p| {
                let default = match p {
                    MaskParam::CenterX | MaskParam::CenterY => 0.5,
                    MaskParam::Width | MaskParam::Height => 1.0,
                    _ => 0.0,
                };
                num(
                    &format!("mask.{}", p.name()),
                    &humanize(p.name()),
                    p.range(),
                    0.01,
                    default,
                    None,
                )
            })
            .collect();
        if let Some(Mask {
            shape: MaskShape::Rectangle { corner_radius },
            ..
        }) = clip.mask.as_ref()
        {
            defs.push(num(
                "mask.roundness",
                "Roundness",
                (0.0, 1.0),
                0.01,
                *corner_radius,
                None,
            ));
        }
        defs.push(flag("mask.invert", "Invert", false));
        out.push(section("mask", "Mask", defs));
    }
    if clip.chroma_key.is_some() {
        out.push(section(
            "chroma",
            "Chroma key",
            vec![
                num(
                    "chroma.intensity",
                    "Intensity",
                    (0.0, 100.0),
                    1.0,
                    0.0,
                    None,
                ),
                num("chroma.shadow", "Shadow", (0.0, 100.0), 1.0, 0.0, None),
                def("chroma.color", "Key colour", "color", json!("#00FF00FF")),
            ],
        ));
    }
    if clip.filter.is_some() {
        out.push(section(
            "filter",
            "Filter",
            vec![num(
                "filter.intensity",
                "Intensity",
                (0.0, 1.0),
                0.01,
                1.0,
                None,
            )],
        ));
    }
    if let Some((node, device)) = device_of(clip) {
        out.insert(0, section("device", "Device", device_defs(node, device)));
    }
    if is_text(clip) {
        // the words come before where they stand
        out.insert(0, section("text", "Text", text_defs()));
    }
    out
}

/// How long a text animation spreads the starts of its letters, words or lines over.
const TEXT_STAGGER: Ticks = Ticks(TICKS_PER_SECOND / 2);

/// Every text animation a clip can carry: each effect by letter, word and line.
fn text_animation_ids() -> impl Iterator<Item = String> {
    use reframe_fx::text::{Effect, Unit};
    [Unit::Character, Unit::Word, Unit::Line]
        .into_iter()
        .flat_map(|unit| {
            Effect::ALL
                .into_iter()
                .map(move |effect| crate::text::char_animation_id(unit, effect))
        })
}

fn text_defs() -> Vec<Def> {
    vec![
        def("text.text", "Text", "text", json!("")),
        def("text.font_family", "Font", "font", json!("sans-serif")),
        choice(
            "text.role",
            "Brand style",
            [NONE, "heading", "body"].map(str::to_owned).to_vec(),
            NONE,
        ),
        num("text.size", "Size", (1.0, 4000.0), 1.0, 64.0, Some("px")),
        def("text.color", "Colour", "color", json!("#FFFFFFFF")),
        flag("text.bold", "Bold", false),
        num("text.weight", "Weight", (100.0, 900.0), 50.0, 400.0, None),
        flag("text.italic", "Italic", false),
        flag("text.underline", "Underline", false),
        choice(
            "text.align",
            "Align",
            ["left", "center", "right"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            "center",
        ),
        choice(
            "text.animation",
            "Animation",
            std::iter::once(NONE.to_owned())
                .chain(text_animation_ids())
                .collect(),
            NONE,
        ),
        num(
            "text.letter_spacing",
            "Letter spacing",
            (-1000.0, 1000.0),
            0.5,
            0.0,
            Some("px"),
        ),
        num(
            "text.line_spacing",
            "Line spacing",
            (0.1, 10.0),
            0.05,
            1.0,
            None,
        ),
        num(
            "text.stroke_width",
            "Outline",
            (0.0, 500.0),
            0.5,
            0.0,
            Some("px"),
        ),
        def(
            "text.stroke_color",
            "Outline colour",
            "color",
            json!("#000000FF"),
        ),
        num(
            "text.shadow_blur",
            "Shadow blur",
            (0.0, 500.0),
            0.5,
            0.0,
            Some("px"),
        ),
        num(
            "text.shadow_dx",
            "Shadow X",
            (-2000.0, 2000.0),
            0.5,
            0.0,
            Some("px"),
        ),
        num(
            "text.shadow_dy",
            "Shadow Y",
            (-2000.0, 2000.0),
            0.5,
            0.0,
            Some("px"),
        ),
        def(
            "text.shadow_color",
            "Shadow colour",
            "color",
            json!("#000000FF"),
        ),
        num("text.max_lines", "Most lines", (0.0, 50.0), 1.0, 0.0, None),
        flag("text.balance", "Even lines", false),
        num(
            "text.box_width",
            "Box width",
            (0.0, 32_768.0),
            1.0,
            0.0,
            Some("px"),
        ),
        num(
            "text.box_height",
            "Box height",
            (0.0, 32_768.0),
            1.0,
            0.0,
            Some("px"),
        ),
        flag("text.box_shrink", "Shrink to fit the box", false),
        def(
            "text.background_color",
            "Box colour",
            "color",
            json!("#000000A0"),
        ),
        num(
            "text.background_padding",
            "Box padding",
            (0.0, 1000.0),
            0.5,
            0.0,
            Some("px"),
        ),
        num(
            "text.background_radius",
            "Box radius",
            (0.0, 1000.0),
            0.5,
            0.0,
            Some("px"),
        ),
    ]
}

fn finish(clip: &Clip, defs: Vec<Def>, at: Option<Ticks>, moves: bool) -> Vec<PropertyJson> {
    defs.into_iter()
        .map(|d| {
            let parsed = PropertyPath::from_str(&d.path).ok();
            let keyframed = parsed
                .as_ref()
                .is_some_and(|p| clip.keyframes.contains_key(p));
            let key_here = at.is_some_and(|at| {
                parsed
                    .as_ref()
                    .and_then(|p| clip.keyframes.get(p))
                    .is_some_and(|t| t.keys().iter().any(|k| k.time == at))
            });
            let value = get(clip, &d.path, at).unwrap_or_else(|_| d.default.clone());
            PropertyJson {
                keyframable: moves && parsed.is_some(),
                keyframed,
                key_here,
                value,
                path: d.path,
                label: d.label,
                kind: d.kind.to_owned(),
                default: d.default,
                min: d.min,
                max: d.max,
                step: d.step,
                unit: d.unit.map(str::to_owned),
                options: d.options,
            }
        })
        .collect()
}

/// The effect instances of the clip with their parameters from the effect registry.
pub fn effect_instances(
    clip: &Clip,
    at: Option<Ticks>,
    moves: bool,
) -> Vec<crate::schema::EffectInstanceJson> {
    clip.effects
        .iter()
        .map(|instance| {
            let spec = reframe_render::unavailable::effect(instance);
            let defs = spec
                .map(|s| {
                    s.params
                        .iter()
                        .map(|p| {
                            let path = format!("effect.{}.{}", instance.uid.0, p.name);
                            match p.kind {
                                ParamKind::Bool => flag(&path, &humanize(p.name), p.default != 0.0),
                                ParamKind::Int | ParamKind::Seed => Def {
                                    step: Some(1.0),
                                    ..num(
                                        &path,
                                        &humanize(p.name),
                                        (p.min, p.max),
                                        1.0,
                                        p.default,
                                        None,
                                    )
                                },
                                ParamKind::Angle => num(
                                    &path,
                                    &humanize(p.name),
                                    (p.min, p.max),
                                    1.0,
                                    p.default,
                                    Some("deg"),
                                ),
                                ParamKind::Float => num(
                                    &path,
                                    &humanize(p.name),
                                    (p.min, p.max),
                                    (p.max - p.min) / 100.0,
                                    p.default,
                                    None,
                                ),
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            crate::schema::EffectInstanceJson {
                uid: instance.uid.0,
                id: instance.id.clone(),
                name: spec.map_or_else(|| instance.id.clone(), |s| s.name.to_owned()),
                enabled: instance.enabled,
                available: spec.is_some(),
                properties: finish(clip, defs, at, moves),
            }
        })
        .collect()
}

/// The inspector sections of a clip, values filled in. `at` is the playhead relative to the
/// clip when the playhead is inside it.
pub fn sections(project: &Project, clip: &Clip, at: Option<Ticks>) -> Vec<SectionJson> {
    let moves = project.still_of(clip.id).is_none();
    defs_for(project, clip)
        .into_iter()
        .map(|(id, label, defs)| SectionJson {
            id,
            label,
            properties: finish(clip, defs, at, moves),
        })
        .collect()
}

/// The smallest and the largest number of a property, as the inspector offers them.
pub fn range(project: &Project, clip: &Clip, path: &str) -> Option<(f64, f64)> {
    let sections = sections(project, clip, None).into_iter();
    let effects = effect_instances(clip, None, true).into_iter();
    let mut all = sections
        .flat_map(|section| section.properties)
        .chain(effects.flat_map(|effect| effect.properties));
    let found = all.find(|property| property.path == path)?;
    Some((found.min?, found.max?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_to_ticks_is_exact_and_guarded() {
        assert_eq!(secs_to_ticks(1.0).unwrap(), Ticks(TICKS_PER_SECOND));
        assert_eq!(secs_to_ticks(0.0).unwrap(), Ticks::ZERO);
        for bad in [-0.1, f64::NAN, f64::INFINITY, 1.0e9] {
            assert!(secs_to_ticks(bad).is_err());
        }
        assert_eq!(ticks_to_secs(Ticks(TICKS_PER_SECOND / 2)), 0.5);
    }

    #[test]
    fn keyframable_paths() {
        assert!(keyframable("opacity"));
        assert!(keyframable("audio.volume"));
        assert!(keyframable("adjust.contrast"));
        assert!(keyframable("mask.feather"));
        assert!(keyframable("effect.4.radius"));
        assert!(!keyframable("blend"));
        assert!(!keyframable("mask.invert"));
        assert!(!keyframable("text.size"));
    }

    #[test]
    fn mask_shapes_round_trip_by_name() {
        for name in ["linear", "mirror", "circle", "rectangle", "heart", "star"] {
            assert_eq!(mask_shape_name(&mask_shape_from_name(name).unwrap()), name);
        }
        assert!(mask_shape_from_name("blob").is_err());
        assert_eq!(mask_shape_name(&MaskShape::Path { points: vec![] }), "path");
    }
}
