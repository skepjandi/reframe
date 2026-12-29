//! The JSON entry point: `invoke(action, args)` runs any action by name with a JSON object of
//! arguments and returns an [`ActionResult`]. The `Editor` QObject exposes it as one invokable so
//! QML can call every action without a bespoke binding per action; the list and the arguments of
//! each action are documented in `docs/wiki/app-session.md` and pinned by `ACTIONS`.
//!
//! Ids and times may be JSON integers or decimal strings (a JavaScript number cannot hold every
//! `i64`). Colours are `#RRGGBB[AA]` strings. Durations in `set_property` are seconds; everywhere
//! else times are ticks.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::str::FromStr;

use reframe_ai::planner::AutoCutConfig;
use reframe_core::brief::{BriefChange, Who};
use reframe_core::camera::Aim;
use reframe_core::caption::CaptionStyle;
use reframe_core::color::Rgba;
use reframe_core::credit::{self, Credit};
use reframe_core::effects::ParamValue;
use reframe_core::graphic::points::Side;
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::AnimationSlot;
use reframe_core::op::{Edge, TrackSwitch};
use reframe_core::otio::Draw;
use reframe_core::store::StoreError;
use reframe_core::{
    Background, ColorSettings, FrameRate, Id, LutColors, OpError, ProjectError, ProjectKind,
    TICKS_PER_SECOND, Ticks, Track, TrackKind,
};
use reframe_fx::effects::{self, ParamKind};
use reframe_media::{CameraData, VideoColors};
use reframe_render::Window;
use serde_json::{Map, Value, json};

use crate::actions::Outcome;
use crate::begin::NewProject;
use crate::downloads::Consent;
use crate::drawing::{
    BrushFor, BrushLook, CropEdit, GradientEdit, Grip, Hold, PartEdit, PenPoint, Tool, Way,
};
use crate::error::{AppError, Result};
use crate::export_job::{ExportSettings, available_colors};
use crate::pick::{FlatRequest, Then};
use crate::registries::brief_aspect;
use crate::remake::Marker;
use crate::schema::ActionResult;
use crate::selection::SelectMode;
use crate::smart::SmartRequest;
use crate::snapshots::track_name;
use crate::state::EditorState;
use crate::stills::Output;
use crate::stills::{self, NewStill, StillChange, StillExport};

/// Every action name `invoke` understands.
pub const ACTIONS: &[&str] = &[
    // session
    "new_project",
    "open_project",
    "save_project",
    "save_project_as",
    "set_project_library",
    "delete_project",
    "recover_project",
    "discard_recovery",
    "recent_projects",
    "forget_recent",
    "discard_changes",
    "shortcuts",
    "rebind_shortcut",
    "reset_shortcuts",
    // history
    "undo",
    "redo",
    "undo_turn",
    "versions",
    "restore_version",
    "drafts",
    "look_at_draft",
    "accept_draft",
    "discard_draft",
    "begin_gesture",
    "end_gesture",
    // selection
    "select",
    "select_under",
    "select_track",
    "clear_selection",
    "select_all",
    // transport and view
    "play",
    "pause",
    "toggle_play",
    "seek",
    "seek_frame",
    "step_frames",
    "jump_to_edge",
    "set_loop",
    "set_snapping",
    "set_zoom",
    "zoom_by",
    "zoom_to_fit",
    "set_preview_scale",
    // project
    "rename_project",
    "set_project_kind",
    "set_canvas",
    "set_aspect",
    "set_background",
    "set_color",
    "try_color",
    "set_scopes",
    "set_hdr_view",
    "set_magnet",
    // assets
    "bundled_assets",
    "fonts",
    "licences",
    "licence_text",
    "import_bundled",
    "search_library",
    "add_from_library",
    "listen_to_library",
    "set_favourite",
    "set_library_folder",
    "suggest_sounds",
    "set_credit",
    "credits",
    "import_media",
    "start_import",
    "import_vector",
    "save_vector",
    "paste_svg",
    "pages",
    "add_page",
    "add_ready_page",
    "import_page",
    "paste_page",
    "page_words_at",
    "page_to_layers",
    "save_page",
    "set_page",
    "set_page_element",
    "cancel_import",
    "remove_asset",
    "asset_waveform",
    "clip_waveform",
    // tracks
    "add_track",
    "remove_track",
    "reorder_track",
    "set_track_switch",
    // clips
    "add_to_timeline",
    "add_text",
    "add_chart",
    "chart",
    "set_chart",
    "add_sticker",
    "split_at_playhead",
    "delete_clips",
    "duplicate_clips",
    "trim_clip",
    "move_clip",
    "move_clips",
    "group_clips",
    "ungroup_clip",
    "link_clips",
    "unlink_clips",
    "sync_link",
    "make_group",
    "release_group",
    "set_follow",
    // properties
    "set_property",
    "get_property",
    "set_keyframe",
    "remove_keyframe",
    "toggle_keyframe",
    // looks
    "apply_filter",
    "remove_filter",
    "set_lut",
    "set_lut_colors",
    "set_curves",
    "set_hsl",
    "add_effect",
    "remove_effect",
    "reorder_effect",
    "set_transition",
    "remove_transition",
    "set_animation",
    "remove_animation",
    "set_camera_move",
    "remove_camera_move",
    "put_on_device",
    "set_mask",
    "remove_mask",
    "set_chroma_key",
    "remove_chroma_key",
    "start_color_pick",
    "pick_color",
    "colors_around",
    "used_colors",
    // speed, audio
    "set_speed",
    "reverse",
    "freeze_frame",
    "extract_audio",
    // markers
    "add_marker",
    "add_picture",
    "move_marker",
    "remove_marker",
    // notes on the picture
    "add_pin",
    "set_pin",
    "remove_pin",
    // stills
    "still_purposes",
    "add_still",
    "copy_still",
    "set_still",
    "translate_still",
    "remove_still",
    "open_still",
    "look_at",
    "find_moments",
    "close_moments",
    "export_stills",
    "copy_as",
    "still_to_video",
    // captions
    "import_captions",
    "export_captions",
    "export_timeline",
    "add_cue",
    "update_cue",
    "remove_cue",
    "split_cue",
    "merge_cues",
    "style_cues",
    "attach_captions",
    "remove_all_captions",
    // prompter
    "set_brief",
    // brand kit
    "kits",
    "use_kit",
    "set_brand",
    "save_kit",
    "delete_kit",
    "import_kit",
    "export_kit",
    "set_default_kit",
    "suggest_palette",
    "set_teleprompter",
    "run_teleprompter",
    // smart
    "start_smart",
    "cancel_smart",
    "follow_motion",
    "auto_cut",
    "beat_markers",
    "remove_silences",
    "mark_silences",
    "mark_scenes",
    "attach_track",
    "stabilize",
    "deflicker",
    "slowmo",
    "color_match",
    "auto_reframe",
    "living_photo",
    "find_shorts",
    "add_short",
    "set_cutout",
    "transcribe",
    "cancel_transcription",
    // inside of a graphic
    "open_graphic",
    "close_graphic",
    "pick_node",
    "pick_nodes",
    "select_nodes",
    "step_node",
    "leave_group",
    "start_drag",
    "drag_to",
    "end_drag",
    "nudge_nodes",
    "arrange_nodes",
    "move_layer",
    "set_layer",
    "draw_node",
    "draw_path",
    "pen_end",
    "open_points",
    "close_points",
    "pick_point",
    "pick_points",
    "add_point",
    "nudge_handle",
    "edit_points",
    "edit_gradient",
    "open_crop",
    "close_crop",
    "crop_photo",
    "turn_photo",
    "flip_photo",
    "level_photo",
    "show_original",
    "place_part",
    "open_brush",
    "close_brush",
    "brush_stroke",
    "take_from",
    "clear_brush",
    "turn_brush_over",
    "open_pick",
    "close_pick",
    "pick_at",
    "pick_in",
    "pick_back",
    "use_pick",
    "open_mark",
    "close_mark",
    "mark",
    "mark_back",
    "show_result",
    "unused_results",
    "delete_unused_results",
    "to_path",
    "set_node",
    "toggle_node_key",
    "style_words",
    "try_motion",
    "add_motion",
    "set_motion",
    "remove_motion",
    "templates",
    "add_template",
    "controls",
    "set_control",
    "detach_template",
    "save_template",
    "delete_template",
    "import_template",
    "export_template",
    "generate_proxies",
    "cancel_proxies",
    "set_use_proxies",
    "start_voiceover",
    "stop_voiceover",
    "cancel_voiceover",
    // models
    "model_offer",
    "download_models",
    "cancel_download",
    "delete_model",
    // check
    "check_edit",
    "close_check",
    // dictation
    "start_dictation",
    "stop_dictation",
    "close_dictation",
    // export
    "start_export",
    "start_batch",
    "save_batch_table",
    "export_colors",
    "cancel_export",
];

struct Args<'a>(&'a Map<String, Value>);

fn bad(key: &str, wanted: &str) -> AppError {
    AppError::invalid(format!("argument {key:?} must be {wanted}"))
}

fn id_of(key: &str, v: &Value) -> Result<Id> {
    match v {
        Value::Number(n) => n.as_u64().map(Id).ok_or_else(|| bad(key, "an id")),
        Value::String(s) => s.parse::<u64>().map(Id).map_err(|_| bad(key, "an id")),
        _ => Err(bad(key, "an id")),
    }
}

fn ticks_of(key: &str, v: &Value) -> Result<Ticks> {
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(Ticks(i))
            } else if let Some(f) = n.as_f64()
                && f.fract() == 0.0
                && f.abs() <= 9_007_199_254_740_992.0
            {
                Ok(Ticks(f as i64))
            } else {
                Err(bad(key, "a whole number of ticks"))
            }
        }
        Value::String(s) => s
            .parse::<i64>()
            .map(Ticks)
            .map_err(|_| bad(key, "a whole number of ticks")),
        _ => Err(bad(key, "a whole number of ticks")),
    }
}

impl Args<'_> {
    /// The path in `key`. With `keep_existing` nobody was asked about replacing a file, so one that is there
    /// stays and the new one gets a number.
    fn new_file(&self, key: &str) -> Result<PathBuf> {
        let path = self.path(key)?;
        if !self.flag("keep_existing", false)? {
            return Ok(path);
        }
        Ok(crate::files::free_name(&path))
    }

    fn export_settings(&self) -> Result<ExportSettings> {
        let mut settings = ExportSettings::new(self.new_file("output")?);
        settings.preset = self.opt_str("preset")?.map(str::to_owned);
        if let Some(name) = self.opt_str("colors")? {
            settings.colors =
                VideoColors::parse(name).ok_or_else(|| bad("colors", "normal, deep, hlg or pq"))?;
        }
        settings.also_normal = self.flag("also_normal", false)?;
        settings.short_side = self.opt_u32("short_side")?;
        settings.frame_rate = match (self.opt_u32("fps_num")?, self.opt_u32("fps_den")?) {
            (Some(n), d) => Some((n, d.unwrap_or(1))),
            (None, None) => None,
            (None, Some(_)) => return Err(AppError::invalid("fps_den needs fps_num")),
        };
        settings.start = self.opt_ticks("start")?;
        settings.end = self.opt_ticks("end")?;
        settings.loudness = self.opt_f64("loudness")?;
        settings.software = self.flag("software", false)?;
        settings.crf = self
            .opt_u32("crf")?
            .map(|n| u8::try_from(n).map_err(|_| bad("crf", "0 to 51")))
            .transpose()?;
        settings.bitrate_kbps = self.opt_u32("bitrate_kbps")?;
        settings.upscale = self.opt_f64("upscale")?;
        settings.cover = self.flag("cover", false)?;
        settings.cover_time = self.opt_ticks("cover_time")?;
        settings.transparent = self.flag("transparent", false)?;
        settings.clip = self.opt_id("clip")?;
        Ok(settings)
    }

    fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key).filter(|v| !v.is_null())
    }

    fn req(&self, key: &str) -> Result<&Value> {
        self.get(key)
            .ok_or_else(|| AppError::invalid(format!("missing argument {key:?}")))
    }

    fn str(&self, key: &str) -> Result<&str> {
        self.req(key)?.as_str().ok_or_else(|| bad(key, "text"))
    }

    fn opt_str(&self, key: &str) -> Result<Option<&str>> {
        match self.get(key) {
            None => Ok(None),
            Some(v) => v.as_str().map(Some).ok_or_else(|| bad(key, "text")),
        }
    }

    fn f64(&self, key: &str) -> Result<f64> {
        self.req(key)?
            .as_f64()
            .filter(|v| v.is_finite())
            .ok_or_else(|| bad(key, "a number"))
    }

    fn opt_f64(&self, key: &str) -> Result<Option<f64>> {
        match self.get(key) {
            None => Ok(None),
            Some(_) => self.f64(key).map(Some),
        }
    }

    fn u32(&self, key: &str) -> Result<u32> {
        self.req(key)?
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| bad(key, "a whole number"))
    }

    /// `width` and `height`, both or none.
    fn opt_size(&self) -> Result<Option<(u32, u32)>> {
        match (self.opt_u32("width")?, self.opt_u32("height")?) {
            (Some(width), Some(height)) => Ok(Some((width, height))),
            (None, None) => Ok(None),
            _ => Err(AppError::invalid("give both width and height")),
        }
    }

    fn opt_u32(&self, key: &str) -> Result<Option<u32>> {
        match self.get(key) {
            None => Ok(None),
            Some(_) => self.u32(key).map(Some),
        }
    }

    fn opt_bool(&self, key: &str) -> Result<Option<bool>> {
        match self.get(key) {
            None => Ok(None),
            Some(v) => v
                .as_bool()
                .map(Some)
                .ok_or_else(|| bad(key, "true or false")),
        }
    }

    fn i64(&self, key: &str) -> Result<i64> {
        self.req(key)?
            .as_i64()
            .ok_or_else(|| bad(key, "a whole number"))
    }

    fn flag(&self, key: &str, default: bool) -> Result<bool> {
        match self.get(key) {
            None => Ok(default),
            Some(v) => v.as_bool().ok_or_else(|| bad(key, "true or false")),
        }
    }

    fn id(&self, key: &str) -> Result<Id> {
        id_of(key, self.req(key)?)
    }

    /// An object; empty when it is not given.
    fn fields(&self, key: &str) -> Result<serde_json::Map<String, Value>> {
        match self.get(key) {
            None => Ok(serde_json::Map::new()),
            Some(Value::Object(fields)) => Ok(fields.clone()),
            Some(_) => Err(bad(key, "an object")),
        }
    }

    fn opt_id(&self, key: &str) -> Result<Option<Id>> {
        self.get(key).map(|v| id_of(key, v)).transpose()
    }

    fn ids(&self, key: &str) -> Result<Option<Vec<Id>>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Array(items)) => items
                .iter()
                .map(|v| id_of(key, v))
                .collect::<Result<Vec<_>>>()
                .map(Some),
            Some(_) => Err(bad(key, "a list of ids")),
        }
    }

    fn texts(&self, key: &str) -> Result<Vec<String>> {
        let wrong = || bad(key, "a list of texts");
        let items = self.req(key)?.as_array().ok_or_else(wrong)?.iter();
        items
            .map(|v| v.as_str().map(str::to_owned).ok_or_else(wrong))
            .collect()
    }

    /// Files, as paths or `file:` addresses; one may stand alone.
    fn paths(&self, key: &str) -> Result<Vec<PathBuf>> {
        let wrong = || bad(key, "a list of paths");
        match self.req(key)? {
            Value::Array(items) => items
                .iter()
                .map(|v| v.as_str().map(path_from_url).ok_or_else(wrong))
                .collect(),
            Value::String(one) => Ok(vec![path_from_url(one)]),
            _ => Err(wrong()),
        }
    }

    fn quad(&self, key: &str) -> Result<[f64; 4]> {
        let Some(Value::Array(values)) = self.get(key) else {
            return Err(bad(key, "a four-number list"));
        };
        if values.len() != 4 {
            return Err(bad(key, "a four-number list"));
        }
        let mut result = [0.0; 4];
        for (slot, value) in result.iter_mut().zip(values) {
            *slot = value
                .as_f64()
                .filter(|v| v.is_finite())
                .ok_or_else(|| bad(key, "a four-number list"))?;
        }
        Ok(result)
    }

    fn ticks(&self, key: &str) -> Result<Ticks> {
        ticks_of(key, self.req(key)?)
    }

    fn opt_ticks(&self, key: &str) -> Result<Option<Ticks>> {
        self.get(key).map(|v| ticks_of(key, v)).transpose()
    }

    fn color(&self, key: &str) -> Result<Option<Rgba>> {
        match self.opt_str(key)? {
            None => Ok(None),
            Some(s) => Rgba::from_str(s)
                .map(Some)
                .map_err(|e| AppError::invalid(e.to_string())),
        }
    }

    /// A point, or a distance, in canvas pixels.
    fn point(&self, x: &str, y: &str) -> Result<[f64; 2]> {
        let side = |key| {
            let side = self
                .opt_f64(key)?
                .filter(|v| v.is_finite() && v.abs() < 1e6);
            side.ok_or_else(|| bad(key, "a number"))
        };
        Ok([side(x)?, side(y)?])
    }

    fn path(&self, key: &str) -> Result<PathBuf> {
        Ok(path_from_url(self.str(key)?))
    }
}

fn side_of(name: &str) -> Result<Side> {
    match name {
        "before" => Ok(Side::Before),
        "after" => Ok(Side::After),
        _ => Err(bad("side", "before or after")),
    }
}

fn project_kind(name: &str) -> Result<ProjectKind> {
    ProjectKind::from_name(name)
        .ok_or_else(|| AppError::invalid(format!("there is no kind of project {name:?}")))
}

/// A file path from a path or a `file://` URL (what a QML file dialog returns), percent-decoded.
pub fn path_from_url(text: &str) -> PathBuf {
    let Some(rest) = text.strip_prefix("file://") else {
        return PathBuf::from(text);
    };
    let mut bytes = Vec::with_capacity(rest.len());
    let raw = rest.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && i + 2 < raw.len()
            && let Some(byte) = std::str::from_utf8(&raw[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            bytes.push(byte);
            i += 3;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    let decoded = String::from_utf8_lossy(&bytes).into_owned();
    // `file:///C:/x` carries a leading slash before the drive letter.
    let decoded = match decoded.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => decoded[1..].to_owned(),
        _ => decoded,
    };
    PathBuf::from(decoded)
}

fn edge(args: &Args<'_>) -> Result<Edge> {
    match args.str("edge")? {
        "head" => Ok(Edge::Head),
        "tail" => Ok(Edge::Tail),
        _ => Err(bad("edge", "\"head\" or \"tail\"")),
    }
}

fn slot(args: &Args<'_>) -> Result<AnimationSlot> {
    match args.str("slot")? {
        "in" => Ok(AnimationSlot::In),
        "out" => Ok(AnimationSlot::Out),
        "loop" => Ok(AnimationSlot::Loop),
        _ => Err(bad("slot", "\"in\", \"out\" or \"loop\"")),
    }
}

fn interpolation(args: &Args<'_>) -> Result<Option<Interpolation>> {
    match args.get("interpolation") {
        None => Ok(None),
        Some(v) => {
            let named = v.as_str().and_then(Interpolation::named);
            let ease = named.or_else(|| serde_json::from_value(v.clone()).ok());
            let names = Interpolation::NAMED.map(|(name, _)| name).join(", ");
            let wanted = format!("{names} or an object such as cubic");
            ease.map(Some).ok_or_else(|| bad("interpolation", &wanted))
        }
    }
}

/// An effect parameter as the kind the effect wants.
pub fn param_value(effect: &str, name: &str, v: &Value) -> Result<ParamValue> {
    let spec = effects::get(effect)
        .and_then(|d| d.params.iter().find(|p| p.name == name))
        .ok_or_else(|| AppError::missing(format!("{effect} has no parameter {name:?}")))?;
    let number = || {
        v.as_f64()
            .or_else(|| v.as_bool().map(f64::from))
            .filter(|n| n.is_finite())
            .ok_or_else(|| AppError::invalid(format!("parameter {name:?} needs a number")))
    };
    Ok(match spec.kind {
        ParamKind::Bool => ParamValue::Bool(number()? != 0.0),
        ParamKind::Int | ParamKind::Seed => {
            let n = number()?;
            if n.fract() != 0.0 {
                return Err(AppError::invalid(format!(
                    "parameter {name:?} needs a whole number"
                )));
            }
            ParamValue::Int(n as i64)
        }
        ParamKind::Float | ParamKind::Angle => ParamValue::Float(number()?),
    })
}

fn auto_cut_config(a: &Args<'_>) -> Result<AutoCutConfig> {
    let mut config = AutoCutConfig::default();
    if let Some(v) = a.opt_f64("min_shot_secs")? {
        config.min_shot_secs = v;
    }
    if let Some(v) = a.opt_f64("max_shot_secs")? {
        config.max_shot_secs = v;
    }
    if let Some(v) = a.opt_f64("target_shot_secs")? {
        config.target_shot_secs = v;
    }
    Ok(config)
}

fn color_settings(value: &Value) -> Result<ColorSettings> {
    serde_json::from_value(value.clone())
        .map_err(|e| AppError::invalid(format!("not colour settings: {e}")))
}

impl EditorState {
    /// The background form of a smart action: the same arguments as the action named `tool`.
    fn smart_request(&self, tool: &str, a: &Args<'_>) -> Result<SmartRequest> {
        let clip = || self.smart_clip(a.opt_id("clip")?);
        Ok(match tool {
            "stabilize" => SmartRequest::Stabilize { clip: clip()? },
            "deflicker" => SmartRequest::Deflicker { clip: clip()? },
            "auto_reframe" => SmartRequest::AutoReframe {
                clip: clip()?,
                aspect: a.opt_f64("aspect")?.unwrap_or(9.0 / 16.0),
            },
            "color_match" => SmartRequest::ColorMatch {
                clip: clip()?,
                reference: a.id("reference")?,
            },
            "beat_markers" => SmartRequest::BeatMarkers {
                clip: clip()?,
                beats_per_bar: a.opt_u32("beats_per_bar")?.unwrap_or(4),
            },
            "remove_silences" => SmartRequest::RemoveSilences { clip: clip()? },
            "mark_silences" => SmartRequest::MarkSilences {
                clip: clip()?,
                min_seconds: a.opt_f64("min_seconds")?.unwrap_or(0.5),
            },
            "mark_scenes" => SmartRequest::MarkScenes { clip: clip()? },
            "auto_cut" => SmartRequest::AutoCut {
                music: a.id("music")?,
                sources: a.ids("sources")?,
                config: auto_cut_config(a)?,
            },
            "living_photo" => SmartRequest::LivingPhoto {
                clip: clip()?,
                preset: a.opt_str("preset")?.unwrap_or("push_in").to_owned(),
            },
            "take_apart" => {
                let (clip, node) = self.flat_here()?;
                let lines = a.get("lines").filter(|lines| !lines.is_null());
                let lines = lines.map(|lines| serde_json::from_value(lines.clone()));
                SmartRequest::Flat(Box::new(FlatRequest {
                    clip,
                    node,
                    look: a.flag("look", false)?,
                    lines: lines
                        .transpose()
                        .map_err(|_| bad("lines", "lines with text and corners"))?,
                    shapes: a.flag("shapes", true)?,
                    by_agent: false,
                }))
            }
            "find_shorts" => SmartRequest::FindShorts {
                asset: a.id("asset")?,
            },
            other => {
                return Err(AppError::missing(format!(
                    "there is no smart tool {other:?}"
                )));
            }
        })
    }

    /// Runs the action `name` with `args` (a JSON object; `null` means no arguments) and returns
    /// its result. On failure the message is also kept as [`EditorState::last_error`].
    pub fn invoke(&mut self, name: &str, args: &Value) -> ActionResult {
        let result = self.run_action(name, args);
        match result {
            Ok(outcome) => {
                self.set_error(None);
                ActionResult::ok(outcome.created, outcome.data)
            }
            Err(error) => {
                let error = self.explained(error);
                let message = error.to_string();
                if matches!(error, AppError::Store(StoreError::RecoveryPending)) {
                    // Not a failure yet either: the interface asks what to do with those edits.
                    self.set_error(None);
                    return ActionResult {
                        data: json!({ "recovery": self.recovery_pending() }),
                        ..ActionResult::err(message)
                    };
                }
                let Some(offer) = self.offer_for(&error) else {
                    self.set_error(Some(message.clone()));
                    return ActionResult::err(message);
                };
                // Not a failure yet: the interface asks whether to download it.
                self.set_error(None);
                ActionResult {
                    data: json!({ "offer": offer }),
                    ..ActionResult::err(message)
                }
            }
        }
    }

    /// The error in words for what the user sees: core names clips, tracks and settings by their
    /// ids, which are shown nowhere.
    fn explained(&self, error: AppError) -> AppError {
        match error.of_core() {
            (Some(OpError::TrackLocked(id)), _) => {
                let timeline = &self.project().timeline;
                let at = |tracks: &[Track]| tracks.iter().position(|track| track.id == *id);
                let kind = timeline.track(*id).map_or(TrackKind::Main, |found| found.1);
                let index = at(&timeline.overlay).or_else(|| at(&timeline.audio));
                let name = track_name(kind, index.unwrap_or(0));
                AppError::state(format!("the track {name} is locked; unlock it first"))
            }
            (Some(OpError::Overlap { .. }), _) | (_, Some(ProjectError::Overlap { .. })) => {
                AppError::state("another clip is in the way there")
            }
            (_, Some(ProjectError::InvalidField { field, .. })) => match *field {
                "crop" => AppError::invalid("the crop has to leave some of the picture"),
                "audio.fade" => AppError::invalid("the fades together are longer than the clip"),
                "group.combine" => AppError::invalid("only shapes and text can be made one shape"),
                field => AppError::invalid(format!("that value for {field} is not possible")),
            },
            _ => error,
        }
    }

    /// `invoke` taking and returning JSON text.
    pub fn invoke_json(&mut self, name: &str, args_json: &str) -> String {
        let args = if args_json.trim().is_empty() {
            Ok(Value::Null)
        } else {
            serde_json::from_str::<Value>(args_json)
        };
        match args {
            Ok(args) => self.invoke(name, &args).to_json(),
            Err(error) => {
                let message = format!("the arguments are not valid JSON: {error}");
                self.set_error(Some(message.clone()));
                ActionResult::err(message).to_json()
            }
        }
    }

    fn run_action(&mut self, name: &str, args: &Value) -> Result<Outcome> {
        let empty = Map::new();
        let map = match args {
            Value::Null => &empty,
            Value::Object(map) => map,
            _ => return Err(AppError::invalid("the arguments must be a JSON object")),
        };
        let a = Args(map);
        if a.flag("alone", false)? && !self.alone {
            return self.alone(|state| state.run_action(name, args));
        }
        let none = Ok(Outcome::none());
        match name {
            // ---------------- session
            "new_project" => {
                let fps = FrameRate::new(
                    a.opt_u32("fps_num")?.unwrap_or(30),
                    a.opt_u32("fps_den")?.unwrap_or(1),
                )?;
                let kind = a.opt_str("kind")?.unwrap_or("video");
                let size = match (a.opt_u32("width")?, a.opt_u32("height")?) {
                    (Some(width), Some(height)) => Some((width, height)),
                    (None, None) => None,
                    _ => return Err(AppError::invalid("give `width` and `height`")),
                };
                let wanted = NewProject {
                    name: a.opt_str("name")?.map(str::to_owned),
                    kind: project_kind(kind)?,
                    size,
                    fps,
                    purpose: a.opt_str("purpose")?.map(str::to_owned),
                    photo: a.opt_str("photo")?.map(path_from_url),
                    drawing: a.opt_str("drawing")?.map(path_from_url),
                };
                let folder = a.opt_str("folder")?.map(path_from_url);
                self.start_project(wanted, folder.as_deref(), a.flag("discard", false)?)?;
                Ok(Outcome::data(match self.smaller_than_its_photo() {
                    Some((photo, still)) => json!({ "photo": photo, "still": still }),
                    None => Value::Null,
                }))
            }
            "open_project" => {
                let summary = self.open_project(&a.path("folder")?, a.flag("discard", false)?)?;
                Ok(Outcome::data(json!({
                    "missing_media": summary.missing_media.iter().map(|(id, p)| json!({"asset": id.0, "path": p})).collect::<Vec<_>>(),
                    "migrated_from": summary.migrated_from,
                    "unavailable": summary.unavailable.iter().map(|part| json!({"clip": part.clip.0, "what": part.what, "id": part.id})).collect::<Vec<_>>(),
                    "recoverable_ops": summary.recoverable_ops,
                    "journal_damaged": summary.journal_damaged,
                })))
            }
            "save_project" => {
                self.save_project()?;
                none
            }
            "save_project_as" => {
                let folder = a.opt_str("folder")?.map(path_from_url);
                self.save_project_as(folder.as_deref())?;
                none
            }
            "set_project_library" => {
                self.set_project_library(&a.path("folder")?)?;
                none
            }
            "delete_project" => {
                self.delete_project(&a.path("folder")?)?;
                none
            }
            "recover_project" => {
                let r = self.recover_project()?;
                Ok(Outcome::data(json!({
                    "applied": r.applied,
                    "journal_damaged": r.journal_damaged,
                    "stopped_early": r.stopped_early,
                })))
            }
            "discard_recovery" => {
                self.discard_recovery()?;
                none
            }
            "recent_projects" => Ok(Outcome::data(
                serde_json::from_str(&self.recent_json()).unwrap_or(Value::Null),
            )),
            "discard_changes" => {
                self.discard_changes()?;
                none
            }
            "forget_recent" => {
                self.forget_recent(&a.path("folder")?)?;
                none
            }
            "shortcuts" => Ok(Outcome::data(
                serde_json::from_str(&self.shortcuts_json()).unwrap_or(Value::Null),
            )),
            "rebind_shortcut" => {
                let keys = match a.req("keys")? {
                    Value::Array(items) => items
                        .iter()
                        .map(|v| {
                            v.as_str()
                                .map(str::to_owned)
                                .ok_or_else(|| bad("keys", "a list of key sequences"))
                        })
                        .collect::<Result<Vec<String>>>()?,
                    Value::String(one) => vec![one.clone()],
                    _ => return Err(bad("keys", "a list of key sequences")),
                };
                let report = self.rebind_shortcut(a.str("action")?, &keys)?;
                Ok(Outcome::data(json!({
                    "cleared": report.cleared.iter().map(|(id, label)| json!({
                        "id": id, "label": label
                    })).collect::<Vec<_>>(),
                })))
            }
            "reset_shortcuts" => {
                self.reset_shortcuts()?;
                none
            }
            // ---------------- history
            "undo" => Ok(Outcome::data(json!({ "done": self.undo()? }))),
            "redo" => Ok(Outcome::data(json!({ "done": self.redo()? }))),
            "undo_turn" => {
                let steps = self.undo_turn(a.str("turn")?)?;
                Ok(Outcome::data(json!({ "steps": steps })))
            }
            "versions" => Ok(Outcome::data(json!({ "versions": self.versions() }))),
            "restore_version" => {
                self.restore_version(a.str("version")?)?;
                none
            }
            "drafts" => Ok(Outcome::data(json!({ "drafts": self.drafts() }))),
            "look_at_draft" => {
                self.look_at_draft(a.opt_u32("draft")?)?;
                none
            }
            "accept_draft" => {
                self.accept_draft(a.u32("draft")?)?;
                none
            }
            "discard_draft" => {
                self.discard_draft(a.u32("draft")?)?;
                none
            }
            "begin_gesture" => Ok(Outcome::data(json!({ "gesture": self.begin_gesture() }))),
            "end_gesture" => {
                self.end_gesture();
                none
            }
            // ---------------- selection
            "select" => {
                let mode = match a.opt_str("mode")? {
                    None => SelectMode::Replace,
                    Some(m) => {
                        SelectMode::parse(m).ok_or_else(|| bad("mode", "replace, add or toggle"))?
                    }
                };
                let ids = a.ids("clips")?.unwrap_or_default();
                self.select(&ids, mode);
                none
            }
            "select_under" => {
                let clip = self.clip_under(a.point("x", "y")?);
                self.select(clip.as_slice(), SelectMode::Replace);
                Ok(Outcome::data(json!({ "clip": clip.map(|id| id.0) })))
            }
            "select_track" => {
                self.select_track(a.opt_id("track")?)?;
                none
            }
            "clear_selection" => {
                self.clear_selection();
                none
            }
            "select_all" => {
                self.select_all();
                none
            }
            // ---------------- transport and view
            "play" => {
                self.play()?;
                none
            }
            "pause" => {
                self.pause();
                none
            }
            "toggle_play" => {
                self.toggle_play()?;
                none
            }
            "seek" => {
                self.seek(a.ticks("time")?)?;
                none
            }
            "seek_frame" => {
                self.seek_frame(a.i64("frame")?)?;
                none
            }
            "step_frames" => {
                self.step_frames(a.i64("frames")?)?;
                none
            }
            "jump_to_edge" => {
                self.jump_to_edge(a.flag("forward", true)?)?;
                none
            }
            "set_loop" => {
                let range = match (a.opt_ticks("start")?, a.opt_ticks("end")?) {
                    (Some(s), Some(e)) => Some((s, e)),
                    (None, None) => None,
                    _ => return Err(AppError::invalid("give both start and end, or neither")),
                };
                self.set_loop(a.flag("enabled", true)?, range)?;
                none
            }
            "set_snapping" => {
                self.set_snapping(a.flag("on", true)?);
                none
            }
            "set_zoom" => {
                self.set_zoom(a.f64("pps")?)?;
                none
            }
            "zoom_by" => {
                self.zoom_by(a.f64("factor")?)?;
                none
            }
            "zoom_to_fit" => {
                self.zoom_to_fit(a.f64("width")?)?;
                none
            }
            "set_preview_scale" => {
                self.set_preview_scale(a.f64("scale")?)?;
                none
            }
            // ---------------- project
            "rename_project" => self.rename_project(a.str("name")?),
            "set_project_kind" => self.set_project_kind(project_kind(a.str("kind")?)?),
            "set_canvas" => {
                let fps = match (a.opt_u32("fps_num")?, a.opt_u32("fps_den")?) {
                    (Some(n), d) => Some(FrameRate::new(n, d.unwrap_or(1))?),
                    (None, None) => None,
                    (None, Some(_)) => return Err(AppError::invalid("fps_den needs fps_num")),
                };
                self.set_canvas(a.u32("width")?, a.u32("height")?, fps)
            }
            "set_aspect" => self.set_aspect(a.str("preset")?, a.opt_u32("long_side")?),
            "set_background" => {
                let background: Background =
                    serde_json::from_value(a.req("background")?.clone())
                        .map_err(|e| AppError::invalid(format!("not a background: {e}")))?;
                self.set_background(background)
            }
            "set_color" => self.set_color(color_settings(a.req("color")?)?),
            "try_color" => {
                self.try_color(a.get("color").map(color_settings).transpose()?);
                none
            }
            "set_scopes" => {
                self.set_scopes(a.flag("on", true)?);
                none
            }
            "set_hdr_view" => {
                self.set_hdr_view(crate::state::HdrView {
                    window: a.flag("window", false)?,
                    marks: a.flag("marks", false)?,
                });
                none
            }
            "set_magnet" => self.set_magnet(a.flag("on", true)?),
            // ---------------- assets
            "start_import" => {
                let batch = self.start_import(a.paths("paths")?, a.flag("picked", false)?)?;
                Ok(Outcome::data(json!({ "batch": batch })))
            }
            "import_vector" => self.import_vector(
                &a.path("path")?,
                a.opt_str("credit")?.unwrap_or_default(),
                a.opt_ticks("start")?,
            ),
            "paste_svg" => self.paste_svg(a.str("text")?),
            "add_page" => self.add_page(a.str("html")?, None, false, a.opt_ticks("start")?, None),
            "pages" => Ok(self.pages()),
            "add_ready_page" => self.add_ready_page(a.str("page")?, a.opt_ticks("start")?),
            "import_page" => self.import_page(
                &a.path("path")?,
                a.opt_str("credit")?.unwrap_or_default(),
                a.opt_ticks("start")?,
            ),
            "paste_page" => self.paste_page(a.str("text")?),
            "page_words_at" => {
                let name = self.page_words_at(a.opt_id("clip")?, a.point("x", "y")?)?;
                Ok(Outcome::data(json!({ "name": name })))
            }
            "page_to_layers" => self.page_to_layers(a.opt_id("clip")?),
            "save_page" => self.save_page(a.opt_id("clip")?, &a.path("path")?),
            "set_page" => self.set_page(a.opt_id("clip")?, a.str("html")?),
            "set_page_element" => {
                self.set_page_element(a.opt_id("clip")?, a.str("element")?, a.str("html")?)
            }
            "save_vector" => self.save_vector(a.id("clip")?, &a.path("path")?),
            "cancel_import" => {
                self.cancel_import()?;
                none
            }
            "import_media" => {
                let report = self.import_media(&a.paths("paths")?)?;
                Ok(Outcome {
                    created: report.imported.iter().map(|i| i.0).collect(),
                    data: json!({
                        "failed": report.failed.iter().map(|(p, m)| json!({"path": p.display().to_string(), "error": m})).collect::<Vec<_>>(),
                    }),
                })
            }
            "bundled_assets" => Ok(Outcome::data(crate::bundled::catalog_json())),
            "licences" => Ok(Outcome::data(crate::licenses::catalog_json())),
            "licence_text" => {
                let text = crate::licenses::text(a.str("file")?)
                    .map_err(|e| AppError::state(e.to_string()))?;
                Ok(Outcome::data(json!({"text": text})))
            }
            "fonts" => {
                self.load_fonts();
                let families = reframe_fx::text::font_families();
                Ok(Outcome::data(json!({"families": families})))
            }
            "import_bundled" => self.import_bundled(a.str("key")?),
            "search_library" => Ok(
                self.search_library(a.opt_str("kind")?, a.opt_str("query")?.unwrap_or_default())
            ),
            "add_from_library" => {
                let colors = a.opt_str("colors")?.unwrap_or_default().split_whitespace();
                let colors =
                    colors.map(|color| color.parse().map_err(|_| bad("colors", "#rrggbb")));
                let colors: Vec<reframe_core::Rgba> = colors.collect::<Result<_>>()?;
                self.add_from_library(a.str("key")?, a.opt_ticks("at")?, &colors)
            }
            "listen_to_library" => self.listen_to_library(a.opt_str("key")?.unwrap_or_default()),
            "set_favourite" => self.set_favourite(a.str("key")?, a.flag("on", true)?),
            "set_library_folder" => {
                self.set_library_folder(&path_from_url(a.str("folder")?), a.flag("on", true)?)
            }
            "suggest_sounds" => self.suggest_sounds(),
            "set_credit" => {
                let part = |name| -> Result<String> {
                    Ok(a.opt_str(name)?.unwrap_or_default().trim().to_owned())
                };
                let credit = Credit {
                    title: part("title")?,
                    author: part("author")?,
                    licence: part("licence")?,
                    source: part("source")?,
                };
                self.set_credit(a.id("asset")?, credit)
            }
            "credits" => Ok(self.credits()),
            "remove_asset" => self.remove_asset(a.id("asset")?),
            "asset_waveform" => self.asset_waveform(
                a.id("asset")?,
                a.opt_u32("buckets")?.unwrap_or(400) as usize,
            ),
            "clip_waveform" => {
                self.clip_waveform(a.id("clip")?, a.opt_u32("buckets")?.unwrap_or(200) as usize)
            }
            // ---------------- tracks
            "add_track" => {
                let kind = match a.str("kind")? {
                    "overlay" => TrackKind::Overlay,
                    "audio" => TrackKind::Audio,
                    "main" => TrackKind::Main,
                    _ => return Err(bad("kind", "overlay or audio")),
                };
                self.add_track(kind, a.opt_u32("index")?.map(|i| i as usize))
            }
            "remove_track" => self.remove_track(a.id("track")?),
            "reorder_track" => self.reorder_track(a.id("track")?, a.u32("index")? as usize),
            "set_track_switch" => {
                let switch = match a.str("switch")? {
                    "locked" => TrackSwitch::Locked,
                    "muted" => TrackSwitch::Muted,
                    "hidden" => TrackSwitch::Hidden,
                    "solo" => TrackSwitch::Solo,
                    _ => return Err(bad("switch", "locked, muted, hidden or solo")),
                };
                self.set_track_switch(a.id("track")?, switch, a.flag("on", true)?)
            }
            // ---------------- clips
            "add_to_timeline" => {
                let (track, start) = (a.opt_id("track")?, a.opt_ticks("start")?);
                match a.ids("assets")? {
                    Some(assets) => self.add_all_to_timeline(&assets, track, start),
                    None => self.add_to_timeline(a.id("asset")?, track, start),
                }
            }
            "add_text" => self.add_text(
                a.opt_str("text")?.unwrap_or("Text"),
                a.opt_str("preset")?,
                a.opt_id("track")?,
                a.opt_ticks("start")?,
                a.opt_ticks("duration")?,
            ),
            "add_chart" => self.add_chart(
                a.str("data")?,
                &a.fields("set")?,
                a.opt_id("track")?,
                a.opt_ticks("start")?,
                a.opt_ticks("duration")?,
            ),
            "chart" => self.chart(a.opt_id("clip")?),
            "set_chart" => self.set_chart(a.opt_id("clip")?, a.opt_str("data")?, &a.fields("set")?),
            "add_sticker" => self.add_sticker(
                a.id("asset")?,
                a.opt_id("track")?,
                a.opt_ticks("start")?,
                a.opt_ticks("duration")?,
            ),
            "split_at_playhead" => match a.ids("clips")? {
                Some(clips) => self.split_clips(&clips),
                None => self.split_at_playhead(a.opt_id("clip")?),
            },
            "delete_clips" => {
                self.delete_clips(a.ids("clips")?.as_deref(), a.flag("ripple", true)?)
            }
            "duplicate_clips" => self.duplicate_clips(a.ids("clips")?.as_deref()),
            "trim_clip" => self.trim_clip(
                a.id("clip")?,
                edge(&a)?,
                a.ticks("delta")?,
                a.flag("ripple", false)?,
                a.flag("snap", false)?,
            ),
            "move_clip" => self.move_clip(
                a.id("clip")?,
                a.opt_id("track")?,
                a.ticks("start")?,
                a.flag("snap", false)?,
            ),
            "move_clips" => {
                let clips = a.ids("clips")?.unwrap_or_default();
                self.move_clips(&clips, a.ticks("delta")?)
            }
            "group_clips" => self.group_clips(a.ids("clips")?.as_deref()),
            "ungroup_clip" => self.ungroup_clip(a.opt_id("clip")?),
            "link_clips" => self.link_clips(a.ids("clips")?.as_deref()),
            "unlink_clips" => self.unlink_clips(a.ids("clips")?.as_deref()),
            "sync_link" => self.sync_link(a.opt_id("clip")?),
            "make_group" => self.make_group(a.ids("clips")?.as_deref(), a.opt_str("name")?),
            "release_group" => self.release_group(a.opt_id("clip")?),
            "set_follow" => {
                let marker = a.opt_id("marker")?;
                self.set_follow(a.ids("clips")?.as_deref(), marker, a.flag("on", true)?)
            }
            // ---------------- properties
            "set_property" => self.set_property(a.opt_id("clip")?, a.str("path")?, a.req("value")?),
            "get_property" => self.get_property(a.opt_id("clip")?, a.str("path")?),
            "set_keyframe" => self.set_keyframe(
                a.opt_id("clip")?,
                a.str("path")?,
                a.get("value"),
                interpolation(&a)?,
            ),
            "remove_keyframe" => self.remove_keyframe(a.opt_id("clip")?, a.str("path")?),
            "toggle_keyframe" => self.toggle_keyframe(a.opt_id("clip")?, a.str("path")?),
            // ---------------- looks
            "apply_filter" => {
                self.apply_filter(a.opt_id("clip")?, a.str("filter")?, a.opt_f64("intensity")?)
            }
            "remove_filter" => self.remove_filter(a.opt_id("clip")?),
            "set_lut" => self.set_lut(a.opt_id("clip")?, a.opt_id("lut")?),
            "set_lut_colors" => {
                let colors: LutColors = serde_json::from_value(a.req("colors")?.clone())
                    .map_err(|e| AppError::invalid(format!("not the colours of a look: {e}")))?;
                self.set_lut_colors(a.id("lut")?, colors)
            }
            "set_curves" => {
                let curves = serde_json::from_value(a.req("curves")?.clone())
                    .map_err(|e| AppError::invalid(format!("not tone curves: {e}")))?;
                self.set_curves(a.opt_id("clip")?, curves)
            }
            "set_hsl" => {
                let shift = serde_json::from_value(a.req("shift")?.clone())
                    .map_err(|e| AppError::invalid(format!("not a colour range: {e}")))?;
                self.set_hsl(a.opt_id("clip")?, shift)
            }
            "add_effect" => {
                let effect = a.str("effect")?;
                let mut params = BTreeMap::new();
                match a.get("params") {
                    None => {}
                    Some(Value::Object(map)) => {
                        for (key, value) in map {
                            params.insert(key.clone(), param_value(effect, key, value)?);
                        }
                    }
                    Some(_) => return Err(bad("params", "an object")),
                }
                self.add_effect(a.opt_id("clip")?, effect, params)
            }
            "remove_effect" => self.remove_effect(a.opt_id("clip")?, a.id("uid")?),
            "reorder_effect" => {
                self.reorder_effect(a.opt_id("clip")?, a.id("uid")?, a.u32("index")? as usize)
            }
            "set_transition" => self.set_transition(
                a.opt_id("clip")?,
                edge(&a)?,
                a.str("kind")?,
                a.opt_ticks("duration")?,
            ),
            "remove_transition" => self.remove_transition(a.opt_id("clip")?, edge(&a)?),
            "set_animation" => self.set_animation(
                a.opt_id("clip")?,
                slot(&a)?,
                a.str("animation")?,
                a.opt_ticks("duration")?,
            ),
            "remove_animation" => self.remove_animation(a.opt_id("clip")?, slot(&a)?),
            "set_camera_move" => {
                let aim = Aim {
                    from: a.opt_id("from")?,
                    to: a.opt_id("to")?,
                };
                self.set_camera_move(
                    a.opt_id("clip")?,
                    a.str("preset")?,
                    (aim != Aim::default()).then_some(aim),
                    a.opt_bool("still_text")?.unwrap_or_default(),
                )
            }
            "put_on_device" => self.put_on_device(a.opt_id("clip")?, a.opt_str("model")?),
            "remove_camera_move" => self.remove_camera_move(a.opt_id("clip")?),
            "set_mask" => self.set_mask(a.opt_id("clip")?, a.str("shape")?),
            "remove_mask" => self.remove_mask(a.opt_id("clip")?),
            "start_color_pick" => self.start_color_pick(a.opt_id("clip")?, a.flag("on", true)?),
            "pick_color" => self.pick_color(a.f64("x")?, a.f64("y")?),
            "colors_around" => {
                let reach = a.opt_u32("reach")?.unwrap_or(4) as usize;
                self.colors_around(a.f64("x")?, a.f64("y")?, reach)
            }
            "used_colors" => Ok(self.used_colors()),
            "set_chroma_key" => self.set_chroma_key(
                a.opt_id("clip")?,
                a.color("color")?,
                a.opt_f64("intensity")?,
                a.opt_f64("shadow")?,
            ),
            "remove_chroma_key" => self.remove_chroma_key(a.opt_id("clip")?),
            // ---------------- speed, audio
            "set_speed" => self.set_speed(a.opt_id("clip")?, a.f64("rate")?),
            "reverse" => self.reverse(a.opt_id("clip")?, a.flag("on", true)?),
            "freeze_frame" => self.freeze_frame(a.opt_id("clip")?, a.opt_ticks("duration")?),
            "extract_audio" => self.extract_audio(a.opt_id("clip")?),
            // ---------------- markers
            "add_marker" => self.add_marker(
                a.opt_str("label")?.unwrap_or(""),
                a.opt_ticks("time")?,
                a.color("color")?,
            ),
            "move_marker" => self.move_marker(a.id("marker")?, a.ticks("time")?),
            "remove_marker" => self.remove_marker(a.id("marker")?),
            // ---------------- notes on the picture
            "add_pin" => {
                let area = a.get("area").filter(|area| !area.is_null());
                let area = area.map(|area| serde_json::from_value(area.clone()));
                let area = area
                    .transpose()
                    .map_err(|_| bad("area", "x, y, width and height"))?;
                self.add_pin(
                    a.str("text")?,
                    a.opt_ticks("from")?,
                    a.opt_ticks("to")?,
                    area,
                )
            }
            "set_pin" => {
                let answer = match a.flag("open", false)? {
                    true => Some(None),
                    false => a.opt_str("answer")?.map(Some),
                };
                self.set_pin(a.id("pin")?, a.opt_str("text")?, answer)
            }
            "remove_pin" => self.remove_pin(a.id("pin")?),
            // ---------------- stills
            "still_purposes" => Ok(Outcome::data(stills::purposes())),
            "add_still" => {
                let made = self.add_still(&NewStill {
                    purpose: a.opt_str("purpose")?.map(str::to_owned),
                    size: a.opt_size()?,
                    name: a.opt_str("name")?.map(str::to_owned),
                    at: a.opt_ticks("at")?,
                    template: a.opt_str("template")?.map(str::to_owned),
                    title: a.opt_str("title")?.map(str::to_owned),
                    set: a.opt_str("set")?.map(str::to_owned),
                })?;
                self.open_still(made.created.first().copied().map(Id), None)?;
                Ok(made)
            }
            "copy_still" => {
                let (purpose, size) = (a.opt_str("purpose")?, a.opt_size()?);
                let made = self.copy_still(a.id("still")?, purpose, size)?;
                self.open_still(made.created.first().copied().map(Id), None)?;
                Ok(made)
            }
            "set_still" => {
                // An empty purpose is none.
                let purpose = a.opt_str("purpose")?;
                let purpose = purpose.map(|id| (!id.is_empty()).then(|| id.to_owned()));
                let index = a.opt_u32("index")?.map(|index| index as usize);
                let change = StillChange {
                    name: a.opt_str("name")?.map(str::to_owned),
                    size: a.opt_size()?,
                    purpose,
                    slices: a.opt_u32("slices")?,
                    set: a.opt_str("set")?.map(str::to_owned),
                    background: a.color("background")?,
                    guides: match a.get("guides") {
                        None | Some(Value::Null) => None,
                        Some(lines) => Some(
                            serde_json::from_value(lines.clone())
                                .map_err(|_| bad("guides", "{x: [numbers], y: [numbers]}"))?,
                        ),
                    },
                    index,
                };
                self.set_still(a.id("still")?, &change)
            }
            "translate_still" => {
                let wrong = || bad("words", "a list of {node, text}");
                let mut words = Vec::new();
                for word in a.get("words").and_then(Value::as_array).ok_or_else(wrong)? {
                    let text = word["text"].as_str().ok_or_else(wrong)?;
                    words.push((id_of("words", &word["node"])?, text.to_owned()));
                }
                self.translate_still(a.id("still")?, a.str("language")?, &words)
            }
            "remove_still" => self.remove_still(a.id("still")?),
            "open_still" => {
                self.open_still(a.opt_id("still")?, a.opt_str("language")?)?;
                none
            }
            "look_at" => {
                let window = match a.opt_f64("scale")? {
                    None => None,
                    Some(scale) => Some(Window {
                        x: a.f64("x")?,
                        y: a.f64("y")?,
                        scale,
                        width: a.u32("width")?,
                        height: a.u32("height")?,
                    }),
                };
                self.look_at(window)?;
                none
            }
            "find_moments" => {
                self.start_moments(a.flag("eyes", false)?)?;
                none
            }
            "close_moments" => {
                self.close_moments();
                none
            }
            "export_stills" => {
                let format = a.opt_str("format")?.map(|name| {
                    Output::parse(name).ok_or_else(|| bad("format", "png, jpeg, webp, svg or pdf"))
                });
                self.export_stills(StillExport {
                    stills: a.ids("stills")?.unwrap_or_default(),
                    folder: a.path("folder")?,
                    format: format.transpose()?,
                    layers: a.ids("layers")?.unwrap_or_default(),
                    scale: a.opt_f64("scale")?,
                    anyway: a.flag("anyway", false)?,
                    replace: a.flag("replace", false)?,
                    camera: match a.opt_str("camera")?.unwrap_or("none") {
                        "none" => CameraData::None,
                        "without_place" => CameraData::WithoutPlace,
                        "all" => CameraData::All,
                        _ => return Err(bad("camera", "none, without_place or all")),
                    },
                })?;
                none
            }
            "copy_as" => {
                let svg = match a.str("format")? {
                    "svg" => true,
                    "png" => false,
                    _ => return Err(bad("format", "png or svg")),
                };
                self.copy_as(svg, a.opt_f64("scale")?.unwrap_or(1.0))
            }
            "still_to_video" => self.still_to_video(a.opt_id("still")?),
            // ---------------- captions
            "import_captions" => {
                let (text, format) = match (a.opt_str("text")?, a.opt_str("path")?) {
                    (Some(text), _) => (text.to_owned(), a.str("format")?.to_owned()),
                    (None, Some(path)) => {
                        let path = path_from_url(path);
                        let format = match a.opt_str("format")? {
                            Some(f) => f.to_owned(),
                            None => path
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or_default()
                                .to_owned(),
                        };
                        (read_caption_file(&path)?, format)
                    }
                    (None, None) => return Err(AppError::invalid("give text or path")),
                };
                let lane = u8::try_from(a.opt_u32("lane")?.unwrap_or(0))
                    .map_err(|_| bad("lane", "a caption lane"))?;
                self.import_captions(
                    &text,
                    &format,
                    a.flag("replace", false)?,
                    lane,
                    a.opt_str("language")?,
                )
            }
            "export_captions" => {
                let lane = a
                    .opt_u32("lane")?
                    .map(|v| u8::try_from(v).map_err(|_| bad("lane", "a caption lane")))
                    .transpose()?;
                let mut outcome = self.export_captions(a.str("format")?, lane)?;
                if let Some(path) = a.opt_str("path")? {
                    let path = path_from_url(path);
                    let text = outcome.data["text"].as_str().unwrap_or_default().to_owned();
                    std::fs::write(&path, text)
                        .map_err(|e| AppError::io(path.display().to_string(), e))?;
                    outcome.data = json!({ "format": outcome.data["format"], "path": path.display().to_string() });
                }
                Ok(outcome)
            }
            "export_timeline" => {
                let draw = a.opt_str("draw")?.unwrap_or("nothing");
                let draw =
                    Draw::parse(draw).ok_or_else(|| bad("draw", "nothing, graphics or effects"))?;
                self.export_timeline(&a.new_file("path")?, draw)
            }
            "add_cue" => {
                let start = a
                    .opt_f64("start")?
                    .map(crate::props::secs_to_ticks)
                    .transpose()?;
                let end = a
                    .opt_f64("end")?
                    .map(crate::props::secs_to_ticks)
                    .transpose()?;
                let lane = u8::try_from(a.opt_u32("lane")?.unwrap_or(0))
                    .map_err(|_| bad("lane", "a caption lane"))?;
                self.add_cue(
                    a.opt_str("text")?.unwrap_or("Caption"),
                    start,
                    end,
                    lane,
                    a.opt_str("language")?,
                )
            }
            "update_cue" => {
                // In ticks where the frame counts, in seconds for people.
                let time = |ticks, seconds| match a.opt_ticks(ticks)? {
                    Some(time) => Ok::<_, AppError>(Some(time)),
                    None => a
                        .opt_f64(seconds)?
                        .map(crate::props::secs_to_ticks)
                        .transpose(),
                };
                let (start, end) = (time("start_ticks", "start")?, time("end_ticks", "end")?);
                self.update_cue(
                    a.id("cue")?,
                    a.opt_id("clip")?,
                    a.opt_str("text")?,
                    start,
                    end,
                )
            }
            "remove_cue" => self.remove_cue(a.id("cue")?),
            "split_cue" => {
                let at = a
                    .opt_f64("at")?
                    .map(crate::props::secs_to_ticks)
                    .transpose()?;
                self.split_cue(a.id("cue")?, a.opt_id("clip")?, at)
            }
            "merge_cues" => self.merge_cues(a.id("cue")?),
            "attach_captions" => self.attach_captions(a.flag("preview", false)?),
            "style_cues" => {
                let style = a
                    .get("style")
                    .map(|value| serde_json::from_value::<CaptionStyle>(value.clone()))
                    .transpose()
                    .map_err(|e| AppError::invalid(format!("not a caption style: {e}")))?;
                self.style_cues(a.ids("cues")?.as_deref(), style)
            }
            "remove_all_captions" => self.remove_all_captions(),
            "kits" => Ok(Outcome::data(self.kits())),
            "use_kit" => self.use_kit(a.str("kit")?),
            "set_brand" => {
                let brand = a.get("brand").filter(|brand| !brand.is_null());
                let brand = brand.map(|brand| serde_json::from_value(brand.clone()));
                let brand = brand.transpose();
                let brand =
                    brand.map_err(|e| AppError::invalid(format!("not a brand kit: {e}")))?;
                self.set_brand(brand)
            }
            "save_kit" => self.save_kit(),
            "delete_kit" => self.delete_kit(a.str("kit")?),
            "import_kit" => self.import_kit(&a.path("path")?),
            "export_kit" => self.export_kit(&a.path("path")?),
            "set_default_kit" => self.set_default_kit(a.opt_str("kit")?),
            "suggest_palette" => self.suggest_palette(a.id("asset")?),
            "set_brief" => {
                let text = |key| Ok::<_, AppError>(a.opt_str(key)?.map(str::to_owned));
                let list = |key: &str| {
                    let list = a.get(key).map(|list| serde_json::from_value(list.clone()));
                    list.transpose().map_err(|_| bad(key, "a list of texts"))
                };
                let change = BriefChange {
                    purpose: text("purpose")?,
                    audience: text("audience")?,
                    platform: text("platform")?,
                    tone: text("tone")?,
                    length: a.opt_ticks("length")?,
                    aspect: a.opt_str("aspect")?.map(brief_aspect).transpose()?,
                    must_include: list("must_include")?,
                    must_avoid: list("must_avoid")?,
                    reference: a.opt_id("reference")?.map(|id| (id != Id(0)).then_some(id)),
                    notes: list("notes")?,
                };
                self.set_brief(change, Who::User)
            }
            "set_teleprompter" => {
                let countdown = match a.opt_u32("countdown_seconds")? {
                    Some(seconds) => Some(Ticks(i64::from(seconds) * TICKS_PER_SECOND)),
                    None => a.opt_ticks("countdown")?,
                };
                self.set_teleprompter(
                    a.opt_str("script")?,
                    a.opt_u32("speed")?,
                    a.opt_f64("font_size")?,
                    a.opt_bool("mirror")?,
                    countdown,
                )
            }
            "run_teleprompter" => {
                let (play, time) = (a.opt_bool("play")?, a.opt_ticks("time")?);
                self.run_teleprompter(play, time, a.opt_u32("lines")?);
                none
            }
            // ---------------- smart
            "start_smart" => {
                let tool = a.str("tool")?;
                let request = self.smart_request(tool, &a)?;
                self.start_smart(tool, request)?;
                none
            }
            "cancel_smart" => {
                self.cancel_smart()?;
                none
            }
            "follow_motion" => self.follow_motion(a.opt_id("overlay")?),
            "auto_cut" => self.auto_cut(
                a.id("music")?,
                a.ids("sources")?.as_deref(),
                &auto_cut_config(&a)?,
            ),
            "beat_markers" => {
                self.beat_markers(a.opt_id("clip")?, a.opt_u32("beats_per_bar")?.unwrap_or(4))
            }
            "remove_silences" => self.remove_silences(a.opt_id("clip")?),
            "mark_silences" => {
                self.mark_silences(a.opt_id("clip")?, a.opt_f64("min_seconds")?.unwrap_or(0.5))
            }
            "mark_scenes" => self.mark_scenes(a.opt_id("clip")?),
            "attach_track" => self.attach_track(
                a.id("target")?,
                a.id("overlay")?,
                a.quad("region")?,
                a.opt_ticks("start")?.unwrap_or_else(|| self.playhead()),
            ),
            "stabilize" => self.stabilize(a.opt_id("clip")?),
            "deflicker" => self.deflicker(a.opt_id("clip")?),
            "slowmo" => self.slowmo(a.opt_id("clip")?),
            "color_match" => self.color_match(a.opt_id("clip")?, a.id("reference")?),
            "living_photo" => {
                self.living_photo(a.opt_id("clip")?, a.opt_str("preset")?.unwrap_or("push_in"))
            }
            "auto_reframe" => self.auto_reframe(
                a.opt_id("clip")?,
                a.opt_f64("aspect")?.unwrap_or(9.0 / 16.0),
            ),
            "find_shorts" => self.find_shorts(a.id("asset")?),
            "add_short" => self.add_short(a.id("asset")?, a.ticks("start")?, a.ticks("end")?),
            "set_cutout" => self.set_cutout(a.opt_id("clip")?, a.flag("on", true)?),
            "transcribe" => {
                let asset = a.id("asset")?;
                let info = self.asset_info(asset).ok_or_else(|| {
                    AppError::missing(format!("asset {} does not exist", asset.0))
                })?;
                self.start_transcription(
                    asset,
                    Ticks::ZERO..info.duration,
                    a.opt_str("language")?.map(str::to_owned),
                )?;
                none
            }
            "cancel_transcription" => {
                self.cancel_transcription()?;
                none
            }
            "open_graphic" => self.open_graphic(a.opt_id("clip")?),
            "close_graphic" => {
                self.close_graphic();
                none
            }
            "pick_node" => self.pick_node(
                a.point("x", "y")?,
                a.opt_f64("reach")?.unwrap_or(0.0),
                a.flag("add", false)?,
                a.flag("enter", false)?,
            ),
            "pick_nodes" => self.pick_nodes(
                a.point("x", "y")?,
                a.point("x2", "y2")?,
                a.flag("add", false)?,
            ),
            "select_nodes" => match a.flag("all", false)? {
                true => self.select_every_node(),
                false => {
                    self.select_nodes(a.ids("nodes")?.unwrap_or_default(), a.flag("add", false)?)
                }
            },
            "step_node" => self.step_node(a.flag("back", false)?),
            "leave_group" => self.leave_group(),
            "start_drag" => {
                let side = |key| Ok::<_, AppError>(a.opt_f64(key)?.unwrap_or(0.0).signum() as i8);
                let grip = match a.str("grip")? {
                    "move" => Grip::Move,
                    "rotate" => Grip::Rotate,
                    "pivot" => Grip::Pivot,
                    "resize" => Grip::Resize([side("side_x")?, side("side_y")?]),
                    "points" => Grip::Path(Hold::Points),
                    "handle" => {
                        Grip::Path(Hold::Handle(a.opt_str("side")?.map(side_of).transpose()?))
                    }
                    _ => return Err(bad("grip", "move, resize, rotate, pivot, points or handle")),
                };
                self.start_drag(grip, a.point("x", "y")?)
            }
            "drag_to" => self.drag_to(
                a.point("x", "y")?,
                Way {
                    uniform: a.flag("uniform", false)?,
                    centered: a.flag("centered", false)?,
                    snap: a.opt_f64("snap")?.unwrap_or(0.0),
                    grid: a.opt_f64("grid")?.unwrap_or(0.0),
                },
            ),
            "end_drag" => {
                self.end_drag();
                none
            }
            "nudge_nodes" => self.nudge_nodes(a.point("dx", "dy")?),
            "arrange_nodes" => self.arrange_nodes(a.str("how")?),
            "move_layer" => {
                let index = a.opt_u32("index")?.unwrap_or(0) as usize;
                self.move_layer(a.id("node")?, a.opt_id("parent")?, index)
            }
            "set_layer" => self.set_layer(a.id("node")?, a.fields("set")?),
            "add_picture" => self.add_picture(a.id("asset")?),
            "draw_node" => {
                let tool = Tool::parse(a.str("tool")?);
                self.draw_node(
                    tool.ok_or_else(|| bad("tool", "something to draw"))?,
                    a.point("x", "y")?,
                    a.point("x2", "y2")?,
                    a.flag("uniform", false)?,
                    a.opt_id("picture")?,
                )
            }
            "draw_path" => {
                let points = a.get("points").cloned().unwrap_or_default();
                let points: Vec<PenPoint> = serde_json::from_value(points)
                    .map_err(|_| bad("points", "a list of points"))?;
                let closed = a.flag("closed", false)?;
                match a.get("from").filter(|from| !from.is_null()) {
                    Some(from) => {
                        let from = serde_json::from_value(from.clone())
                            .map_err(|_| bad("from", "an end as `pen_end` gives it"))?;
                        self.extend_path(from, &points, closed)
                    }
                    None => self.draw_path(&points, closed),
                }
            }
            "pen_end" => self.pen_end(a.point("x", "y")?, a.opt_f64("reach")?.unwrap_or(0.0)),
            "open_points" => self.open_points(a.opt_id("node")?),
            "close_points" => {
                self.close_points();
                none
            }
            "pick_point" => self.pick_point(
                a.point("x", "y")?,
                a.opt_f64("reach")?.unwrap_or(0.0),
                a.flag("add", false)?,
            ),
            "pick_points" => self.pick_points(
                a.point("x", "y")?,
                a.point("x2", "y2")?,
                a.flag("add", false)?,
            ),
            "add_point" => self.add_point(a.point("x", "y")?, a.opt_f64("reach")?.unwrap_or(0.0)),
            "nudge_handle" => self.nudge_handle(side_of(a.str("side")?)?, a.point("dx", "dy")?),
            "edit_points" => self.edit_points(a.str("how")?, a.opt_f64("within")?),
            "edit_gradient" => {
                let edit = GradientEdit {
                    how: a.str("how")?.to_owned(),
                    index: a.opt_u32("index")?.unwrap_or(0) as usize,
                    point: match a.opt_f64("x")? {
                        Some(_) => Some(a.point("x", "y")?),
                        None => None,
                    },
                    at: a.opt_f64("at")?,
                    color: a.color("color")?,
                };
                self.edit_gradient(a.str("path")?, &edit)
            }
            "open_crop" => self.open_crop(a.opt_id("node")?),
            "close_crop" => self.close_crop(),
            "crop_photo" => self.crop_photo(&CropEdit {
                left: a.opt_f64("left")?,
                top: a.opt_f64("top")?,
                right: a.opt_f64("right")?,
                bottom: a.opt_f64("bottom")?,
                ratio: a.opt_f64("ratio")?,
            }),
            "turn_photo" => {
                let left = a.flag("left", false)?;
                self.turn_photo(if left { -1 } else { 1 })
            }
            "flip_photo" => self.flip_photo(a.flag("down", false)?),
            "level_photo" => {
                let line = match a.opt_f64("x")? {
                    Some(_) => Some((a.point("x", "y")?, a.point("x2", "y2")?)),
                    None => None,
                };
                self.level_photo(a.opt_f64("degrees")?, line)
            }
            "place_part" => {
                let edit = PartEdit {
                    middle: match a.opt_f64("x")? {
                        Some(_) => Some(a.point("x", "y")?),
                        None => None,
                    },
                    width: a.opt_f64("width")?,
                    height: a.opt_f64("height")?,
                    rotation: a.opt_f64("rotation")?,
                    feather: a.opt_f64("feather")?,
                };
                self.place_part(a.u32("part")? as usize, &edit)
            }
            "show_original" => {
                self.show_original(a.flag("on", true)?);
                none
            }
            "open_brush" => match (a.str("for")?, a.opt_u32("part")?) {
                ("part", None) => self.paint_new_part(),
                ("part", Some(part)) => self.open_brush(BrushFor::Part(part as usize)),
                ("layer", _) => self.open_brush(BrushFor::Layer),
                ("cutout", _) => self.open_brush(BrushFor::Cutout),
                ("painting", _) => self.open_brush(BrushFor::Painting),
                ("clone", _) => self.open_brush(BrushFor::Clone),
                ("heal", _) => self.open_brush(BrushFor::Heal),
                _ => Err(bad("for", "layer, part, cutout, painting, clone or heal")),
            },
            "close_brush" => {
                self.close_brush();
                none
            }
            "brush_stroke" => {
                let way = a.get("points").cloned().unwrap_or_default();
                let way: Vec<[f64; 3]> = serde_json::from_value(way)
                    .map_err(|_| bad("points", "a list of [x, y, pressure]"))?;
                let look = BrushLook {
                    size: a.opt_f64("size")?.unwrap_or(40.0),
                    softness: a.opt_f64("softness")?.unwrap_or(0.5),
                    strength: a.opt_f64("strength")?.unwrap_or(1.0),
                    erase: a.flag("erase", false)?,
                    color: a.color("color")?,
                };
                self.brush_stroke(&way, look, a.flag("on", false)?)
            }
            "take_from" => self.take_from(a.point("x", "y")?),
            "clear_brush" => self.clear_brush(a.flag("full", false)?),
            "turn_brush_over" => self.turn_brush_over(),
            "open_pick" => self.open_pick(),
            "close_pick" => {
                self.close_pick();
                none
            }
            "pick_at" => self.pick_at(a.point("x", "y")?, a.flag("away", false)?),
            "pick_in" => self.pick_in(a.point("x", "y")?, a.point("to_x", "to_y")?),
            "pick_back" => self.pick_back(),
            "use_pick" if a.str("as")? == "mark" => self.mark_pick(),
            "open_mark" => self.open_mark(),
            "close_mark" => {
                self.close_mark();
                none
            }
            "mark" => {
                let how = Marker::parse(a.str("with")?);
                let way = a.get("points").cloned().unwrap_or_default();
                let way: Vec<[f64; 2]> =
                    serde_json::from_value(way).map_err(|_| bad("points", "a list of [x, y]"))?;
                self.mark(
                    how.ok_or_else(|| bad("with", "frame, line or brush"))?,
                    &way,
                    a.opt_f64("size")?.unwrap_or(40.0),
                    a.flag("erase", false)?,
                )
            }
            "mark_back" => self.mark_back(),
            "show_result" => self.show_result(a.id("node")?, a.id("asset")?),
            "unused_results" => Ok(self.unused_results()),
            "delete_unused_results" => self.delete_unused_results(),
            "use_pick" => {
                let then = Then::parse(a.str("as")?, a.flag("fill", true)?);
                self.use_pick(then.ok_or_else(|| bad("as", "layer, hide, keep or part"))?)
            }
            "to_path" => self.to_path(),
            "set_node" => self.set_node(a.str("path")?, a.get("value").unwrap_or(&Value::Null)),
            "toggle_node_key" => self.toggle_node_key(a.str("path")?),
            "style_words" => {
                let at = |key| Ok::<_, AppError>(a.opt_u32(key)?.unwrap_or(0) as usize);
                self.style_words(at("from")?, at("to")?, &a.fields("set")?)
            }
            "try_motion" => {
                let part = a.opt_f64("part")?.unwrap_or(1.0);
                let slot = a.opt_str("slot")?.unwrap_or("in");
                self.try_motion(a.opt_str("preset")?.map(|preset| (preset, slot, part)));
                none
            }
            "add_motion" => self.add_motion(a.str("preset")?, a.str("slot")?),
            "set_motion" => self.set_motion(a.id("animation")?, &a.fields("set")?),
            "remove_motion" => self.remove_motion(a.id("animation")?),
            "templates" => Ok(Outcome::data(self.templates())),
            "add_template" => self.add_template(
                a.str("template")?,
                &a.fields("values")?,
                a.opt_id("track")?,
                a.opt_ticks("start")?,
                a.opt_ticks("duration")?,
            ),
            "controls" => self.controls(a.opt_id("clip")?),
            "set_control" => {
                // `null` is a value: no picture.
                let value = a.0.get("value").cloned().unwrap_or_default();
                self.set_control(a.opt_id("clip")?, a.str("name")?, value)
            }
            "model_offer" => {
                let models = a.texts("models")?;
                let models: Vec<&str> = models.iter().map(String::as_str).collect();
                let offer = self.model_offer(&models)?;
                Ok(Outcome::data(json!(offer)))
            }
            "download_models" => {
                let consent = Consent {
                    models: a.texts("models")?,
                    bytes: a
                        .req("bytes")?
                        .as_u64()
                        .ok_or_else(|| bad("bytes", "a size"))?,
                    hosts: a.texts("hosts")?,
                };
                self.download_models(&consent)?;
                none
            }
            "check_edit" => {
                self.start_check()?;
                none
            }
            "close_check" => {
                self.close_check();
                none
            }
            "start_dictation" => {
                self.start_dictation()?;
                none
            }
            "stop_dictation" => {
                self.stop_dictation()?;
                none
            }
            "close_dictation" => {
                self.close_dictation();
                none
            }
            "cancel_download" => {
                self.cancel_download(a.str("model")?)?;
                none
            }
            "delete_model" => {
                self.delete_model(a.str("model")?)?;
                none
            }
            "detach_template" => self.detach_template(a.opt_id("clip")?),
            "save_template" => self.save_template(a.opt_id("clip")?, a.str("name")?),
            "delete_template" => self.delete_template(a.str("template")?),
            "import_template" => self.import_template(&a.path("path")?),
            "export_template" => self.export_template(a.opt_id("clip")?, &a.path("path")?),
            "generate_proxies" => {
                self.generate_proxies(a.opt_f64("scale")?.unwrap_or(0.5))?;
                none
            }
            "cancel_proxies" => {
                self.cancel_proxies()?;
                none
            }
            "set_use_proxies" => {
                self.set_use_proxies(a.flag("on", true)?);
                none
            }
            "start_voiceover" => self.start_voiceover(),
            "stop_voiceover" => self.stop_voiceover(),
            "cancel_voiceover" => self.cancel_voiceover(),
            // ---------------- export
            "start_export" => {
                let settings = a.export_settings()?;
                let credits = a.flag("credits", false)?;
                self.start_export(&settings)?;
                self.credits_beside = credits.then(|| credit::text(self.project())).flatten();
                none
            }
            "start_batch" => {
                self.start_batch(&read_batch_table(&a.path("table")?)?, &a.export_settings()?)?;
                none
            }
            "save_batch_table" => {
                let table = crate::batch::table_for(self.project())?;
                crate::files::write(&a.path("path")?, &table)?;
                none
            }
            "export_colors" => Ok(Outcome::data(json!(available_colors()))),
            "cancel_export" => {
                self.cancel_export()?;
                none
            }
            other => Err(AppError::missing(format!("there is no action {other:?}"))),
        }
    }
}

fn read_batch_table(path: &std::path::Path) -> Result<String> {
    let data = crate::files::read(path, crate::batch::MAX_TABLE_BYTES)?;
    String::from_utf8(data).map_err(|_| AppError::invalid("the table is not text in UTF-8"))
}

fn read_caption_file(path: &std::path::Path) -> Result<String> {
    let len = std::fs::metadata(path)
        .map_err(|e| AppError::io(path.display().to_string(), e))?
        .len();
    if len > reframe_core::caption_io::MAX_CAPTION_BYTES as u64 {
        return Err(AppError::invalid("that caption file is too large"));
    }
    let data = std::fs::read(path).map_err(|e| AppError::io(path.display().to_string(), e))?;
    String::from_utf8(data).map_err(|_| {
        AppError::invalid(
            "the captions are not text in UTF-8; save the file as UTF-8 and import it again",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_become_paths() {
        assert_eq!(path_from_url("/a/b.mp4"), PathBuf::from("/a/b.mp4"));
        assert_eq!(
            path_from_url("file:///a/b%20c.mp4"),
            PathBuf::from("/a/b c.mp4")
        );
        assert_eq!(
            path_from_url("file:///C:/x/y.png"),
            PathBuf::from("C:/x/y.png")
        );
        assert_eq!(path_from_url("file:///a/%zz"), PathBuf::from("/a/%zz"));
        assert_eq!(path_from_url("file:///a/%4"), PathBuf::from("/a/%4"));
        assert_eq!(path_from_url("file:///a/%C3%A9"), PathBuf::from("/a/é"));
        assert_eq!(path_from_url("relative/x"), PathBuf::from("relative/x"));
    }

    #[test]
    fn ids_and_ticks_accept_numbers_and_strings() {
        assert_eq!(id_of("k", &json!(5)).unwrap(), Id(5));
        assert_eq!(id_of("k", &json!("7")).unwrap(), Id(7));
        for bad in [
            json!(-1),
            json!("x"),
            json!(1.5),
            json!(true),
            json!(null),
            json!([1]),
        ] {
            assert!(id_of("k", &bad).is_err(), "{bad}");
        }
        assert_eq!(ticks_of("k", &json!(-9)).unwrap(), Ticks(-9));
        assert_eq!(ticks_of("k", &json!("123")).unwrap(), Ticks(123));
        assert_eq!(ticks_of("k", &json!(2.0)).unwrap(), Ticks(2));
        for bad in [
            json!(1.5),
            json!("1.5"),
            json!(1e30),
            json!(null),
            json!({}),
            json!(""),
        ] {
            assert!(ticks_of("k", &bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_action_list_has_no_duplicates() {
        let mut names = ACTIONS.to_vec();
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        assert_eq!(names.len(), before);
    }
    #[test]
    fn args_read_typed_values_and_reject_invalid_shapes() {
        let value = json!({
            "text": "name",
            "nullable": null,
            "number": 1.25,
            "too_large": u64::from(u32::MAX) + 1,
            "integer": -4,
            "enabled": true,
            "id": "18446744073709551615",
            "ids": [1, "2"],
            "ticks": "-3",
            "color": "#123456",
            "path": "file:///tmp/a%20b"
        });
        let args = Args(value.as_object().unwrap());
        assert_eq!(args.get("nullable"), None);
        assert_eq!(args.str("text").unwrap(), "name");
        assert_eq!(args.opt_str("nullable").unwrap(), None);
        assert!(args.opt_str("number").is_err());
        assert!(args.req("missing").is_err());
        assert_eq!(args.f64("number").unwrap(), 1.25);
        assert_eq!(args.opt_f64("missing").unwrap(), None);
        assert!(args.opt_f64("text").is_err());
        assert_eq!(args.i64("integer").unwrap(), -4);
        assert!(args.i64("number").is_err());
        assert!(args.u32("integer").is_err());
        assert!(args.u32("too_large").is_err());
        assert_eq!(args.opt_u32("missing").unwrap(), None);
        assert!(args.flag("missing", true).unwrap());
        assert!(args.flag("text", false).is_err());
        assert_eq!(args.id("id").unwrap(), Id(u64::MAX));
        assert_eq!(args.opt_id("nullable").unwrap(), None);
        assert_eq!(args.ids("ids").unwrap(), Some(vec![Id(1), Id(2)]));
        assert_eq!(args.ids("nullable").unwrap(), None);
        assert!(args.ids("text").is_err());
        assert_eq!(args.ticks("ticks").unwrap(), Ticks(-3));
        assert_eq!(args.opt_ticks("nullable").unwrap(), None);
        assert_eq!(
            args.color("color").unwrap(),
            Some(Rgba::from_str("#123456").unwrap())
        );
        assert_eq!(args.color("nullable").unwrap(), None);
        assert_eq!(args.path("path").unwrap(), PathBuf::from("/tmp/a b"));

        for invalid in [json!(null), json!(false), json!("NaN")] {
            let value = json!({ "number": invalid });
            let args = Args(value.as_object().unwrap());
            assert!(args.f64("number").is_err());
        }
    }

    #[test]
    fn edge_slot_interpolation_and_effect_parameters_are_typed() {
        let value = json!({ "edge": "head", "slot": "loop", "interpolation": "ease_in" });
        let args = Args(value.as_object().unwrap());
        assert_eq!(edge(&args).unwrap(), Edge::Head);
        assert_eq!(slot(&args).unwrap(), AnimationSlot::Loop);
        assert!(matches!(
            interpolation(&args).unwrap(),
            Some(Interpolation::EaseIn)
        ));

        let value = json!({ "edge": "tail", "slot": "out", "interpolation": { "cubic": { "x1": 0.1, "y1": 0.2, "x2": 0.8, "y2": 0.9 } } });
        let args = Args(value.as_object().unwrap());
        assert_eq!(edge(&args).unwrap(), Edge::Tail);
        assert_eq!(slot(&args).unwrap(), AnimationSlot::Out);
        assert!(interpolation(&args).unwrap().is_some());

        for value in [
            json!({ "edge": "middle", "slot": "out" }),
            json!({ "edge": "head", "slot": "middle" }),
            json!({ "edge": "head", "slot": "out", "interpolation": "spline" }),
            json!({ "edge": "head", "slot": "out", "interpolation": null }),
        ] {
            let args = Args(value.as_object().unwrap());
            if args.str("edge").unwrap() != "head" {
                assert!(edge(&args).is_err());
            }
            if args.str("slot").unwrap() == "middle" {
                assert!(slot(&args).is_err());
            }
            if args.get("interpolation").is_some() {
                assert!(interpolation(&args).is_err());
            }
        }

        assert_eq!(
            interpolation(&Args(json!({"interpolation": null}).as_object().unwrap())).unwrap(),
            None
        );
        assert!(matches!(
            param_value("gaussian_blur", "radius", &json!(3.5)).unwrap(),
            ParamValue::Float(3.5)
        ));
        assert!(matches!(
            param_value("box_blur", "radius", &json!(3)).unwrap(),
            ParamValue::Int(3)
        ));
        assert!(matches!(
            param_value("wave", "vertical", &json!(true)).unwrap(),
            ParamValue::Bool(true)
        ));
        assert!(matches!(
            param_value("glitch", "seed", &json!(9)).unwrap(),
            ParamValue::Int(9)
        ));
        assert!(param_value("box_blur", "radius", &json!(3.5)).is_err());
        assert!(param_value("wave", "vertical", &json!("yes")).is_err());
        assert!(param_value("missing", "any", &json!(1)).is_err());
        assert!(param_value("gaussian_blur", "missing", &json!(1)).is_err());
    }
}
