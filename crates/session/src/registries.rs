//! Everything a picker needs, from the engine's own tables: filters, effects with their
//! parameter schemas, transitions, blend modes, text presets, voice presets, aspect presets and
//! export presets. The lists are static, so the JSON is built once.

use std::sync::OnceLock;

use reframe_audio::voice::VoicePreset;
use reframe_core::camera::PRESETS as CAMERA_PRESETS;
use reframe_core::caption_io::CaptionFormat;
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::{IN_OUT, LOOPS};
use reframe_core::store::MEDIA_ENDINGS;
use reframe_core::visual::{AdjustmentParam, BlendMode};
use reframe_core::{AspectPreset, TICKS_PER_SECOND};
use reframe_engine::{TransitionKind, scopes};
use reframe_fx::effects::{self, ParamKind};
use reframe_fx::filters;
use reframe_fx::text::{Effect as TextEffect, Unit, presets};
use reframe_render::{ExportKind, Preset};

use crate::error::{AppError, Result};
use crate::schema::*;

/// Resolutions offered for export, as the shorter side in pixels.
pub const EXPORT_RESOLUTIONS: [u32; 5] = [480, 720, 1080, 1440, 2160];
pub const EXPORT_FRAME_RATES: [f64; 5] = [24.0, 25.0, 30.0, 50.0, 60.0];

/// The colour ranges HSL adjustments work on, as the project file names them.
pub const HSL_RANGES: [&str; 8] = [
    "red", "orange", "yellow", "green", "cyan", "blue", "purple", "magenta",
];

/// A new transition lasts this long unless the picker says otherwise.
pub const DEFAULT_TRANSITION_SECS: f64 = 0.5;

pub fn voice_id(preset: VoicePreset) -> &'static str {
    match preset {
        VoicePreset::Chipmunk => "chipmunk",
        VoicePreset::Deep => "deep",
        VoicePreset::Robot => "robot",
        VoicePreset::Echo => "echo",
        VoicePreset::Telephone => "telephone",
        VoicePreset::Megaphone => "megaphone",
        VoicePreset::Cave => "cave",
    }
}

pub fn voice_ids() -> Vec<&'static str> {
    VoicePreset::ALL.into_iter().map(voice_id).collect()
}

/// `dip_to_black` -> `Dip to black`.
pub fn humanize(id: &str) -> String {
    let mut text = id.replace('_', " ");
    text = text.replace("color", "colour");
    if let Some(first) = text.get(..1) {
        let upper = first.to_uppercase();
        text.replace_range(..1, &upper);
    }
    text
}

/// The serde name of a blend mode (`color_dodge`).
pub fn blend_name(mode: BlendMode) -> String {
    serde_json::to_value(mode)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub fn aspect_id(preset: AspectPreset) -> String {
    match preset {
        AspectPreset::Vertical9x16 => "vertical9x16".to_owned(),
        AspectPreset::Landscape16x9 => "landscape16x9".to_owned(),
        AspectPreset::Square1x1 => "square1x1".to_owned(),
        AspectPreset::Portrait4x5 => "portrait4x5".to_owned(),
        AspectPreset::Landscape4x3 => "landscape4x3".to_owned(),
        AspectPreset::Portrait3x4 => "portrait3x4".to_owned(),
        AspectPreset::Ultrawide21x9 => "ultrawide21x9".to_owned(),
        AspectPreset::Cinema2_35 => "cinema2_35".to_owned(),
        AspectPreset::Custom { .. } => "custom".to_owned(),
    }
}

pub fn aspect_from_id(id: &str) -> Option<AspectPreset> {
    AspectPreset::NAMED
        .into_iter()
        .find(|p| aspect_id(*p) == id)
}

/// The aspect of a brief: an id of the list above, or nothing to clear it.
pub fn brief_aspect(id: &str) -> Result<Option<AspectPreset>> {
    if id.is_empty() {
        return Ok(None);
    }
    let known = aspect_from_id(id).map(Some);
    known.ok_or_else(|| AppError::invalid(format!("there is no aspect {id:?}")))
}

pub fn aspect_label(preset: AspectPreset) -> String {
    let (w, h) = preset.ratio();
    match preset {
        AspectPreset::Cinema2_35 => "2.35:1".to_owned(),
        AspectPreset::Custom { .. } => "Custom".to_owned(),
        _ => format!("{w}:{h}"),
    }
}

fn export_label(preset: Preset) -> &'static str {
    match preset {
        Preset::Mp4H264 => "MP4 (H.264)",
        Preset::MovH264 => "MOV (H.264)",
        Preset::AppPreview => "App Store preview",
        Preset::Mp4Hevc => "MP4 (HEVC)",
        Preset::WebmVp9 => "WebM (VP9)",
        Preset::WebmAv1 => "WebM (AV1)",
        Preset::MkvFfv1 => "MKV (lossless)",
        Preset::Mp3 => "MP3 audio",
        Preset::Wav => "WAV audio",
        Preset::Flac => "FLAC audio",
        Preset::M4a => "M4A audio",
        Preset::Ogg => "Ogg audio",
        Preset::Gif => "Animated GIF",
        Preset::Webp => "Animated WebP (graphics)",
        Preset::MovProRes => "MOV (ProRes 4444)",
        Preset::Pngs => "PNG pictures, one per frame",
    }
}

fn export_entry(preset: Preset) -> ExportPresetEntry {
    let kind = reframe_render::ExportRequest::from_preset(preset, "x").kind;
    let name = match kind {
        ExportKind::Video(_) => "video",
        ExportKind::Audio(_) => "audio",
        ExportKind::Gif(_) | ExportKind::Webp => "gif",
        ExportKind::Pictures => "pictures",
    };
    ExportPresetEntry {
        id: preset.name().to_owned(),
        label: export_label(preset).to_owned(),
        extension: preset.extension().to_owned(),
        kind: name.to_owned(),
        alpha: kind.stores_alpha(),
        lossy: name == "video" && !matches!(preset, Preset::MkvFfv1 | Preset::MovProRes),
    }
}

/// The picker JSON for effects/filters/etc.
fn scope_scale(hdr: bool) -> ScopeScale {
    let names = ["R", "Y", "G", "C", "B", "M"];
    let levels = scopes::levels(hdr).into_iter();
    let targets = names.into_iter().zip(scopes::targets(hdr));
    ScopeScale {
        unit: if hdr { "nits" } else { "%" }.to_owned(),
        levels: levels
            .map(|(value, position)| ScopeLevel { value, position })
            .collect(),
        targets: targets
            .map(|(name, [x, y])| ScopeTarget {
                name: name.to_owned(),
                x,
                y,
            })
            .collect(),
    }
}

pub fn build() -> RegistriesJson {
    let filters = filters::all()
        .iter()
        .map(|f| FilterEntry {
            id: f.id.to_owned(),
            name: f.name.to_owned(),
            category: f.category.label().to_owned(),
        })
        .collect();
    let effects = effects::all()
        .iter()
        .map(|e| EffectEntry {
            id: e.id.to_owned(),
            name: e.name.to_owned(),
            category: e.category.label().to_owned(),
            params: e
                .params
                .iter()
                .map(|p| ParamEntry {
                    name: p.name.to_owned(),
                    kind: match p.kind {
                        ParamKind::Float => "float",
                        ParamKind::Int => "int",
                        ParamKind::Bool => "bool",
                        ParamKind::Angle => "angle",
                        ParamKind::Seed => "seed",
                    }
                    .to_owned(),
                    min: p.min,
                    max: p.max,
                    default: p.default,
                })
                .collect(),
        })
        .collect();
    let transitions = TransitionKind::catalog()
        .into_iter()
        .map(|k| TransitionEntry {
            id: k.name().to_owned(),
            name: humanize(k.name()),
            default_duration: (DEFAULT_TRANSITION_SECS * TICKS_PER_SECOND as f64) as i64,
        })
        .collect();
    let text_presets = presets::all()
        .iter()
        .map(|p| TextPresetEntry {
            id: p.id.to_owned(),
            name: p.name.to_owned(),
            category: p.category.label().to_owned(),
            animation: p
                .animation
                .map(|a| crate::text::char_animation_id(a.unit, a.effect)),
        })
        .collect();
    let voices = VoicePreset::ALL
        .into_iter()
        .map(|v| VoiceEntry {
            id: voice_id(v).to_owned(),
            name: humanize(voice_id(v)),
        })
        .collect();
    let aspects = AspectPreset::NAMED
        .into_iter()
        .filter_map(|p| {
            let (w, h) = p.size_for_long_side(1920).ok()?;
            let (rw, rh) = p.ratio();
            Some(AspectEntry {
                id: aspect_id(p),
                label: aspect_label(p),
                ratio_w: rw,
                ratio_h: rh,
                width: w,
                height: h,
            })
        })
        .collect();
    let export_presets = Preset::ALL.into_iter().map(export_entry).collect();
    let adjustments = AdjustmentParam::ALL
        .into_iter()
        .map(|p| {
            let (min, max) = p.range();
            AdjustmentEntry {
                path: format!("adjust.{}", p.name()),
                label: humanize(p.name()),
                min,
                max,
                default: 0.0,
            }
        })
        .collect();
    RegistriesJson {
        filters,
        effects,
        transitions,
        node_animations: ["in", "out", "once", "loop"]
            .map(|slot| {
                let presets = crate::drawing::presets(slot).into_iter();
                (slot.to_owned(), presets.map(str::to_owned).collect())
            })
            .into(),
        animations_in_out: IN_OUT.iter().map(|s| (*s).to_owned()).collect(),
        animations_loop: LOOPS.iter().map(|s| (*s).to_owned()).collect(),
        camera_presets: CAMERA_PRESETS.iter().map(|id| (*id).to_owned()).collect(),
        hsl_ranges: HSL_RANGES.iter().map(|s| (*s).to_owned()).collect(),
        blend_modes: BlendMode::ALL.into_iter().map(blend_name).collect(),
        text_presets,
        text_animations: TextAnimationsEntry {
            effects: TextEffect::ALL
                .into_iter()
                .map(|e| e.label().to_lowercase())
                .collect(),
            units: [Unit::Character, Unit::Word, Unit::Line]
                .into_iter()
                .map(|u| unit_prefix(u).to_owned())
                .collect(),
        },
        voice_presets: voices,
        aspect_presets: aspects,
        import_endings: MEDIA_ENDINGS
            .iter()
            .flat_map(|(_, endings)| endings.iter())
            .chain(&crate::vector::ENDINGS)
            .chain(&crate::page::ENDINGS)
            .map(|ending| (*ending).to_owned())
            .collect(),
        export_presets,
        export_resolutions: EXPORT_RESOLUTIONS.to_vec(),
        export_frame_rates: EXPORT_FRAME_RATES.to_vec(),
        adjustments,
        mask_shapes: ["linear", "mirror", "circle", "rectangle", "heart", "star"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        interpolations: Interpolation::NAMED
            .iter()
            .map(|(name, _)| *name)
            .chain(["cubic"])
            .map(str::to_owned)
            .collect(),
        caption_formats: [
            CaptionFormat::Srt,
            CaptionFormat::Vtt,
            CaptionFormat::Lrc,
            CaptionFormat::Ass,
        ]
        .into_iter()
        .map(|f| f.extension().to_owned())
        .collect(),
        scopes: ScopesEntry {
            normal: scope_scale(false),
            hdr: scope_scale(true),
            skin_tone: scopes::SKIN_TONE_DEGREES,
        },
    }
}

pub fn unit_prefix(unit: Unit) -> &'static str {
    match unit {
        Unit::Character => "char",
        Unit::Word => "word",
        Unit::Line => "line",
    }
}

/// The registries, built once.
pub fn registries() -> &'static RegistriesJson {
    static BUILT: OnceLock<RegistriesJson> = OnceLock::new();
    BUILT.get_or_init(build)
}

/// The registries as a JSON string, built once.
pub fn registries_json() -> &'static str {
    static JSON: OnceLock<String> = OnceLock::new();
    JSON.get_or_init(|| serde_json::to_string(registries()).unwrap_or_else(|_| "{}".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registries_are_populated_and_consistent() {
        let r = build();
        assert!(r.filters.len() >= 20);
        assert!(r.effects.len() >= 30);
        assert_eq!(r.transitions.len(), 34);
        assert_eq!(r.blend_modes.len(), 17);
        assert_eq!(r.blend_modes[0], "normal");
        assert_eq!(r.voice_presets.len(), 7);
        assert_eq!(r.aspect_presets.len(), 8);
        assert_eq!(r.export_presets.len(), Preset::ALL.len());
        assert_eq!(r.adjustments.len(), 12);
        assert!(r.text_presets.iter().any(|p| p.animation.is_some()));
        assert_eq!(r.text_animations.effects.len(), 7);
        assert_eq!(r.animations_in_out.len(), IN_OUT.len());
        assert_eq!(r.animations_loop.len(), LOOPS.len());
        assert_eq!(r.camera_presets.len(), CAMERA_PRESETS.len());
        assert!(r.camera_presets.contains(&"ken_burns".to_owned()));
        assert_eq!(r.caption_formats, ["srt", "vtt", "lrc", "ass"]);
        // ids are unique inside each list
        let unique = |ids: Vec<&String>| {
            let mut sorted = ids.clone();
            sorted.sort();
            sorted.dedup();
            sorted.len() == ids.len()
        };
        assert!(unique(r.filters.iter().map(|f| &f.id).collect()));
        assert!(unique(r.effects.iter().map(|f| &f.id).collect()));
        assert!(unique(r.transitions.iter().map(|f| &f.id).collect()));
        assert!(unique(r.text_presets.iter().map(|f| &f.id).collect()));
    }

    #[test]
    fn every_effect_param_has_a_sane_range() {
        for effect in build().effects {
            for p in effect.params {
                assert!(
                    p.min <= p.default && p.default <= p.max,
                    "{}.{}",
                    effect.id,
                    p.name
                );
            }
        }
    }

    #[test]
    fn export_kinds_match_presets() {
        let r = build();
        let kind = |id: &str| {
            r.export_presets
                .iter()
                .find(|p| p.id == id)
                .unwrap()
                .kind
                .clone()
        };
        assert_eq!(kind("mp4-h264"), "video");
        assert_eq!(kind("wav"), "audio");
        assert_eq!(kind("gif"), "gif");
    }

    #[test]
    fn aspect_ids_round_trip() {
        for preset in AspectPreset::NAMED {
            assert_eq!(aspect_from_id(&aspect_id(preset)), Some(preset));
            assert!(!aspect_label(preset).is_empty());
        }
        assert_eq!(aspect_from_id("custom"), None);
        assert_eq!(
            aspect_id(AspectPreset::Custom {
                width: 2,
                height: 2
            }),
            "custom"
        );
        assert_eq!(
            aspect_label(AspectPreset::Custom {
                width: 2,
                height: 2
            }),
            "Custom"
        );
        assert_eq!(aspect_label(AspectPreset::Cinema2_35), "2.35:1");
        assert_eq!(aspect_label(AspectPreset::Vertical9x16), "9:16");
    }

    #[test]
    fn small_helpers() {
        assert_eq!(humanize("dip_to_black"), "Dip to black");
        assert_eq!(humanize("color_dodge"), "Colour dodge");
        assert_eq!(humanize(""), "");
        assert_eq!(blend_name(BlendMode::ColorDodge), "color_dodge");
        assert_eq!(voice_ids().len(), 7);
        assert_eq!(unit_prefix(Unit::Word), "word");
        assert_eq!(unit_prefix(Unit::Line), "line");
    }

    #[test]
    fn the_json_deserializes_back() {
        let parsed: RegistriesJson = serde_json::from_str(registries_json()).unwrap();
        assert_eq!(parsed, build());
        assert_eq!(registries_json().as_ptr(), registries_json().as_ptr());
    }
}
