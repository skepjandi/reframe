//! The JSON shapes the editor publishes to QML. They are plain serde structs so the docs
//! (`docs/wiki/app-session.md`), the Rust side and the tests share one definition; the tests
//! deserialize every published string back into these types.
//!
//! Conventions: ids and times are integers (`Ticks` are 1/705,600,000 s); a time is never
//! converted to seconds for arithmetic in QML. The timeline publishes no pixel geometry: QML maps
//! ticks to pixels with the zoom (`pps`, pixels per second) it gets from the `zoom` snapshot.

use reframe_core::caption::CaptionStyle;
use reframe_core::{ColorSettings, LutColors, ProjectKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---------------------------------------------------------------- project

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectJson {
    pub name: String,
    /// What it was started as: `video`, `photo` or `design`.
    pub kind: ProjectKind,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub fps: f64,
    /// `"9:16"`, `"16:9"`... or `"custom"`.
    pub aspect: String,
    /// Project length in ticks.
    pub duration: i64,
    pub clip_count: usize,
    pub asset_count: usize,
    pub marker_count: usize,
    pub cue_count: usize,
    pub magnet: bool,
    /// The project's background as stored in the project file.
    pub background: Value,
    pub color: ColorSettings,
    /// What the player shows instead of `color` while a setting is tried.
    pub tried_color: Option<ColorSettings>,
    /// How many videos of the project have highlights only an HDR project keeps.
    pub hdr_video_count: usize,
    pub brief: BriefJson,
    /// The brand kit as in the project file; `null` without one.
    pub brand: Value,
    /// The folder the project lives in; `None` for an unsaved scratch project.
    pub folder: Option<String>,
    /// There are edits that are not in `project.json` yet.
    pub dirty: bool,
    /// Bumps on every change of the project; QML can use it as a cache key.
    pub revision: u64,
    /// Thumbnails, covers and store screenshots, in their order.
    #[serde(default)]
    pub stills: Vec<crate::stills::StillJson>,
    /// The still that the player shows in place of the video.
    #[serde(default)]
    pub open_still: Option<crate::stills::OpenStillJson>,
    /// The search for good moments: `{state, error?, moments?: [{at, room, worth}]}`.
    #[serde(default)]
    pub still_moments: Value,
    /// Edits from a crashed session wait for `recover_project` or `discard_recovery`.
    pub recovery_pending: usize,
    pub missing_media: Vec<MissingMediaJson>,
}

/// What the video is for. Empty parts are not known.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BriefJson {
    pub purpose: String,
    pub audience: String,
    pub platform: String,
    pub tone: String,
    /// In ticks; 0 without one.
    pub length: i64,
    /// An id of the aspect presets, or empty.
    pub aspect: String,
    pub must_include: Vec<String>,
    pub must_avoid: Vec<String>,
    /// The media file it takes after; 0 without one.
    pub reference: u64,
    pub notes: Vec<String>,
    /// The parts the user set, which an agent leaves alone.
    pub by_user: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MissingMediaJson {
    pub asset: u64,
    pub path: String,
}

// ---------------------------------------------------------------- timeline

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimelineHeaderJson {
    pub duration: i64,
    pub snapping: bool,
    pub magnet: bool,
    /// The player's picture size relative to the canvas (1 is full quality).
    pub preview_scale: f64,
    pub markers: Vec<MarkerJson>,
    /// Notes on the picture, in the order they were written.
    #[serde(default)]
    pub pins: Vec<crate::pins::PinJson>,
    pub teleprompter: TeleprompterJson,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimelineJson {
    #[serde(flatten)]
    pub header: TimelineHeaderJson,
    pub captions: Vec<CueJson>,
    /// Overlay tracks top to bottom, then the main track, then audio tracks.
    pub tracks: Vec<TrackJson>,
}

/// The playhead and transport. Published on its own: moving it never resends the timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayheadJson {
    pub playhead: i64,
    pub playing: bool,
    pub loop_enabled: bool,
    pub loop_start: i64,
    pub loop_end: i64,
    /// How playback keeps up: `"smooth"`, `"reduced"` (at a lower quality than chosen) or
    /// `"behind"` (late even at the lowest).
    pub load: String,
    /// Sound effects of what plays are being worked out; until then it plays without them.
    pub sound_pending: bool,
}

/// Zoom in pixels per second. Published on its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoomJson {
    pub pps: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeleprompterJson {
    pub script: String,
    pub speed: u32,
    pub font_size: f64,
    pub mirror: bool,
    pub countdown_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeleprompterLiveJson {
    pub position_lines: f64,
    pub countdown_seconds: u32,
    pub playing: bool,
    /// Ticks since the script started, countdown included, and how long all of it takes.
    pub time: i64,
    pub duration: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackRowJson {
    pub id: u64,
    /// `"overlay"`, `"main"` or `"audio"`.
    pub kind: String,
    /// Position within its group.
    pub index: usize,
    pub name: String,
    pub locked: bool,
    pub muted: bool,
    pub hidden: bool,
    pub solo: bool,
    /// The track keeps its clips packed: trims ripple and moves reorder.
    pub magnetic: bool,
    /// Clip ids in timeline order: the order a view lays the clips out in.
    pub clip_ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackJson {
    #[serde(flatten)]
    pub row: TrackRowJson,
    pub clips: Vec<ClipJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipJson {
    pub id: u64,
    pub track: u64,
    /// `"video"`, `"image"`, `"audio"`, `"text"`, `"sticker"`, `"effect"`, `"compound"`, `"freeze"`,
    /// `"graphic"`.
    pub kind: String,
    pub name: String,
    pub asset: Option<u64>,
    pub start: i64,
    pub duration: i64,
    pub end: i64,
    pub trim_in: i64,
    /// How much timeline the clip could still grow into before its start, and how long it would be
    /// showing all of its source. `None` when nothing limits it (text, images).
    pub source_offset: Option<i64>,
    pub source_duration: Option<i64>,
    pub speed: f64,
    pub reversed: bool,
    pub muted: bool,
    pub has_audio: bool,
    pub missing: bool,
    pub effect_count: usize,
    pub has_keyframes: bool,
    pub transition_in: Option<TransitionJson>,
    pub transition_out: Option<TransitionJson>,
    /// `image://thumbs/clip/<id>/<count>/<height>/<key>`: a strip of `thumb_count` pictures, stretched over the clip.
    pub thumb: Option<String>,
    pub thumb_count: usize,
    /// `image://waveforms/clip/<id>/<key>/<asset_duration>`: QML appends bars, height and colour.
    /// `None` when the clip has no audio or its asset is not probed yet.
    pub waveform: Option<String>,
    /// Clips with the same number are linked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<u64>,
    /// How much later than the clip it is linked to this one plays; negative is earlier. `None` when
    /// it is in sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_of_sync: Option<i64>,
    /// The outermost group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitionJson {
    pub kind: String,
    pub duration: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkerJson {
    pub id: u64,
    pub time: i64,
    pub label: String,
    pub color: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CueJson {
    pub id: u64,
    /// The clip the caption moves with; `null` when it is fixed to the timeline.
    pub clip: Option<u64>,
    pub start: i64,
    pub end: i64,
    /// The cue's timing in seconds, for the fields that edit it (QML never converts ticks).
    pub start_secs: f64,
    pub end_secs: f64,
    pub text: String,
    pub lane: u8,
    pub language: Option<String>,
    /// The cue's effective style: its own, or the default when it has none.
    pub style: CaptionStyle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectionJson {
    pub clips: Vec<u64>,
    pub primary: Option<u64>,
    pub track: Option<u64>,
}

// ---------------------------------------------------------------- inspector

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InspectorJson {
    /// The inspected clip (the last one selected); `None` when nothing is selected.
    pub clip: Option<u64>,
    /// How many clips are selected.
    pub count: usize,
    pub kind: String,
    pub name: String,
    pub start: i64,
    pub duration: i64,
    /// The playhead relative to the clip's start, when it is inside the clip (keyframes use it).
    pub playhead_in_clip: Option<i64>,
    /// For the pictures of the option tiles (`thumbs/look/...`): changes when they do. Empty when
    /// the clip has none.
    pub look_key: String,
    pub sections: Vec<SectionJson>,
    pub effects: Vec<EffectInstanceJson>,
    pub filter: Option<AppliedJson>,
    pub transition_in: Option<AppliedJson>,
    pub transition_out: Option<AppliedJson>,
    pub animation_in: Option<AppliedJson>,
    pub animation_out: Option<AppliedJson>,
    pub animation_loop: Option<AppliedJson>,
    /// The move of the camera over the whole clip.
    pub animation_whole: Option<AppliedJson>,
    pub mask: Option<MaskJson>,
    pub chroma_key: bool,
    /// The LUT asset applied to the clip.
    pub lut: Option<u64>,
    /// Whether the background is cut away.
    pub cutout: bool,
    /// `{stabilize, deflicker}`: `running` while the clip is shown without it because its video is
    /// being measured, `failed` when that did not work. A tool that is fine is left out.
    pub measuring: Value,
    /// Tone curves `{master, red, green, blue: [{x, y}]}`; a missing channel is untouched.
    pub curves: Value,
    /// Colour ranges `[{range, hue, saturation, luminance}]`; a missing range is untouched.
    pub hsl: Value,
    /// The clip's on-canvas geometry, for the player's transform and mask handles.
    pub stage: Option<StageJson>,
    pub keyframes: Vec<KeyframeLaneJson>,
    /// The graphic that is open to be worked in.
    pub graphic: Option<crate::drawing::GraphicJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SectionJson {
    /// `"transform"`, `"crop"`, `"opacity"`, `"blend"`, `"speed"`, `"adjust"`, `"audio"`,
    /// `"mask"`, `"chroma"`, `"filter"`, `"text"`, `"transition_in"`...
    pub id: String,
    pub label: String,
    pub properties: Vec<PropertyJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropertyJson {
    /// The path `set_property` takes, e.g. `transform.scale_x`, `adjust.contrast`.
    pub path: String,
    pub label: String,
    /// `"number"`, `"seconds"`, `"bool"`, `"choice"`, `"color"`, `"text"`.
    #[serde(rename = "type")]
    pub kind: String,
    pub value: Value,
    pub default: Value,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
    pub options: Vec<String>,
    /// Can be animated with keyframes.
    pub keyframable: bool,
    pub keyframed: bool,
    /// A keyframe exists exactly at the playhead.
    pub key_here: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectInstanceJson {
    pub uid: u64,
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// This build has the effect in the version the project uses; otherwise it is kept and skipped.
    pub available: bool,
    pub properties: Vec<PropertyJson>,
}

/// A filter, transition or animation that is applied, with its strength or length.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppliedJson {
    pub id: String,
    /// Filter intensity (0..1) or a length in ticks, depending on what it is.
    pub amount: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaskJson {
    pub shape: String,
    pub invert: bool,
    /// The rectangle's corner roundness (0 for every other shape).
    pub roundness: f64,
    /// The star's points and the inner radius as a part of the outer one (0 for other shapes).
    pub points: u8,
    pub inner_ratio: f64,
}

/// Where the selected clip sits on the canvas, in canvas pixels, so the player can host the
/// transform and mask handles without doing project math. `clip` is the clip's placed box (crop,
/// scale, rotation applied), `mask` the mask's box when the clip has one; `source_width/height`
/// are the unrotated, uncropped placed size the crop and mask fractions are taken of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageJson {
    pub clip: Option<StageBoxJson>,
    pub mask: Option<StageBoxJson>,
    pub source_width: f64,
    pub source_height: f64,
}

/// A box on the canvas: `x`/`y` name the center.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageBoxJson {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
}

impl StageBoxJson {
    pub(crate) fn holds(&self, [x, y]: [f64; 2]) -> bool {
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        let (dx, dy) = (x - self.x, y - self.y);
        let (across, down) = (cos * dx + sin * dy, cos * dy - sin * dx);
        across.abs() * 2.0 <= self.width && down.abs() * 2.0 <= self.height
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyframeLaneJson {
    pub path: String,
    pub keys: Vec<KeyJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyJson {
    /// Relative to the clip's start.
    pub time: i64,
    /// A number, `true` or `false`, or a colour as `"#RRGGBBAA"`.
    pub value: Value,
    pub interpolation: String,
}

// ---------------------------------------------------------------- assets

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetsJson {
    pub assets: Vec<AssetJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetJson {
    pub id: u64,
    /// `"video"`, `"audio"`, `"image"`, `"lut"` or `"font"`.
    pub kind: String,
    pub name: String,
    pub path: String,
    pub duration: i64,
    pub width: u32,
    pub height: u32,
    pub fps: Option<f64>,
    pub has_video: bool,
    pub has_audio: bool,
    pub missing: bool,
    pub error: Option<String>,
    /// The service that generated it, if one did.
    pub made_by: Option<String>,
    /// How many clips use it.
    pub uses: usize,
    /// `image://thumbs/asset/<id>/<key>` once the background worker made the poster.
    pub poster: Option<String>,
    /// Whose work it is, as the user said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit: Option<reframe_core::credit::Credit>,
    /// What a look expects and gives; `None` for everything else.
    pub lut_colors: Option<LutColors>,
    /// Peak count of the asset waveform once made (read them with `asset_waveform`).
    pub waveform_buckets: usize,
}

// ---------------------------------------------------------------- history

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryJson {
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
    pub undo_count: usize,
    pub redo_count: usize,
    /// The newest turn of the agent that has edits here.
    pub turn: Option<TurnJson>,
}

/// What a turn of the agent did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnJson {
    pub id: String,
    /// The name of its last edit.
    pub label: String,
    pub steps: usize,
    /// The clips it made or changed that are still there.
    pub clips: Vec<u64>,
    /// Nothing was edited after it, so it can be taken back as a whole.
    pub can_undo: bool,
}

// ---------------------------------------------------------------- export

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportJson {
    /// `"idle"`, `"running"`, `"finished"`, `"failed"` or `"cancelled"`.
    pub state: String,
    pub done: u64,
    pub total: u64,
    pub fraction: f64,
    pub output: Option<String>,
    pub error: Option<String>,
    /// What in the files is not as in the project.
    pub notes: Vec<String>,
}

// ---------------------------------------------------------------- registries

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegistriesJson {
    pub filters: Vec<FilterEntry>,
    pub effects: Vec<EffectEntry>,
    pub transitions: Vec<TransitionEntry>,
    /// The presets for a part of a graphic, by slot: `in`, `out`, `once` and `loop`.
    pub node_animations: std::collections::BTreeMap<String, Vec<String>>,
    pub animations_in_out: Vec<String>,
    pub animations_loop: Vec<String>,
    pub camera_presets: Vec<String>,
    pub hsl_ranges: Vec<String>,
    pub blend_modes: Vec<String>,
    pub text_presets: Vec<TextPresetEntry>,
    pub text_animations: TextAnimationsEntry,
    pub voice_presets: Vec<VoiceEntry>,
    pub aspect_presets: Vec<AspectEntry>,
    /// Endings of the files that can be imported, graphics included.
    pub import_endings: Vec<String>,
    pub export_presets: Vec<ExportPresetEntry>,
    pub export_resolutions: Vec<u32>,
    pub export_frame_rates: Vec<f64>,
    pub adjustments: Vec<AdjustmentEntry>,
    pub mask_shapes: Vec<String>,
    pub interpolations: Vec<String>,
    pub caption_formats: Vec<String>,
    pub scopes: ScopesEntry,
}

/// What to draw over the scopes of a normal and of an HDR project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScopesEntry {
    pub normal: ScopeScale,
    pub hdr: ScopeScale,
    /// Degrees from the right, counter-clockwise.
    pub skin_tone: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScopeScale {
    /// `"%"` or `"nits"`.
    pub unit: String,
    pub levels: Vec<ScopeLevel>,
    pub targets: Vec<ScopeTarget>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScopeLevel {
    pub value: u32,
    /// From black, 0 to 1.
    pub position: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScopeTarget {
    pub name: String,
    /// From the top left corner, 0 to 1.
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilterEntry {
    pub id: String,
    pub name: String,
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectEntry {
    pub id: String,
    pub name: String,
    pub category: String,
    pub params: Vec<ParamEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamEntry {
    pub name: String,
    /// `"float"`, `"int"`, `"bool"`, `"angle"` or `"seed"`.
    pub kind: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitionEntry {
    pub id: String,
    pub name: String,
    /// The length a new transition of this kind gets, in ticks.
    pub default_duration: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextPresetEntry {
    pub id: String,
    pub name: String,
    pub category: String,
    /// The character animation the preset includes (an id for `char_animation`).
    pub animation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextAnimationsEntry {
    pub effects: Vec<String>,
    pub units: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceEntry {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AspectEntry {
    /// The id `set_aspect` takes, e.g. `vertical9x16`.
    pub id: String,
    pub label: String,
    pub ratio_w: u32,
    pub ratio_h: u32,
    /// The canvas for a 1920-pixel long side.
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportPresetEntry {
    pub id: String,
    pub label: String,
    pub extension: String,
    /// `"video"`, `"audio"`, `"gif"` (pictures in motion) or `"pictures"` (a folder of them).
    pub kind: String,
    /// Whether the file can be transparent.
    pub alpha: bool,
    /// Whether quality can be traded for size.
    pub lossy: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdjustmentEntry {
    pub path: String,
    pub label: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

// ---------------------------------------------------------------- shortcuts

/// One bindable action in the shortcut sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortcutEntryJson {
    pub id: String,
    pub label: String,
    /// The bound sequences ("Ctrl+B" style; empty means unbound).
    pub keys: Vec<String>,
    /// True when the user rebound this action away from its default.
    pub custom: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortcutGroupJson {
    pub title: String,
    pub items: Vec<ShortcutEntryJson>,
}

/// The `shortcuts` snapshot: the sheet's groups and the id-to-sequences map QML dispatches
/// against (the same sequences, keyed by action id).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortcutsJson {
    pub groups: Vec<ShortcutGroupJson>,
    pub bindings: std::collections::BTreeMap<String, Vec<String>>,
}

// ---------------------------------------------------------------- action results

/// What every action returns to QML (as JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionResult {
    pub ok: bool,
    /// The error message when `ok` is false.
    pub error: Option<String>,
    /// Ids the action created (clips, tracks, assets, markers, effects).
    pub created: Vec<u64>,
    /// Anything else an action reports (a count, a path, a list). With an error: `offer`, the
    /// models to download so that it works, or `recovery`, how many edits of a crashed session
    /// wait to be recovered or discarded first.
    pub data: Value,
}

impl ActionResult {
    pub fn ok(created: Vec<u64>, data: Value) -> ActionResult {
        ActionResult {
            ok: true,
            error: None,
            created,
            data,
        }
    }

    pub fn err(message: impl Into<String>) -> ActionResult {
        ActionResult {
            ok: false,
            error: Some(message.into()),
            created: Vec::new(),
            data: Value::Null,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self)
            .unwrap_or_else(|_| "{\"ok\":false,\"error\":\"unserializable result\"}".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_results_round_trip() {
        let ok = ActionResult::ok(vec![1, 2], serde_json::json!({"n": 3}));
        let back: ActionResult = serde_json::from_str(&ok.to_json()).unwrap();
        assert_eq!(back, ok);
        let err = ActionResult::err("nope");
        let back: ActionResult = serde_json::from_str(&err.to_json()).unwrap();
        assert!(!back.ok);
        assert_eq!(back.error.as_deref(), Some("nope"));
        assert_eq!(back.data, Value::Null);
    }
}
