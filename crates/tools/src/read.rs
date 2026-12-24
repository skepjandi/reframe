//! Tools that read the project. Times are written so that they can be given back unchanged.

use std::collections::BTreeMap;

use reframe_core::brief::Brief;
use reframe_core::property::PropertyPath;
use reframe_core::{AssetKind, Clip, ClipKind, Id, Project, Ticks, TrackKind};
use reframe_session::state::EditorState;
use reframe_session::{props, registries};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::edit::Ref;
use crate::error::{Code, Result, ToolError};
use crate::reply::{Reply, page};
use crate::time::{Time, show};

const ROOM: usize = 16_000;
const NAME: usize = 80;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetProject {
    /// Only clips that show in this part
    pub from: Option<Time>,
    pub to: Option<Time>,
    /// Clips to leave out; `next` of the last answer
    pub skip: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetClips {
    pub clips: Vec<Ref>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum MediaKind {
    Video,
    Image,
    Audio,
    Lut,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindMedia {
    /// Words in the file name or spoken in it
    pub query: Option<String>,
    pub kind: Option<MediaKind>,
    pub skip: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetTranscript {
    /// The words of this file in its own time. Without it, what is heard on the timeline
    pub media: Option<Ref>,
    pub from: Option<Time>,
    pub to: Option<Time>,
    /// The time of every single word
    pub words: Option<bool>,
    pub skip: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Catalog {
    Properties,
    Effects,
    Filters,
    Transitions,
    Animations,
    CameraMoves,
    TextPresets,
    TextAnimations,
    Fonts,
    Voices,
    Adjustments,
    BlendModes,
    MaskShapes,
    HslRanges,
    SpeedCurves,
    AspectPresets,
    CaptionFormats,
    ExportPresets,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListCatalog {
    pub of: Catalog,
    pub skip: Option<usize>,
}

fn short(text: &str) -> String {
    let mut chars = text.chars();
    let mut start: String = chars.by_ref().take(NAME).collect();
    if chars.next().is_some() {
        start.push('…');
    }
    start
}

fn end(clip: &Clip) -> Ticks {
    Ticks(clip.start.0.saturating_add(clip.duration.0))
}

/// The part of the timeline a request is about.
fn span(
    project: &Project,
    from: Option<&Time>,
    to: Option<&Time>,
) -> Result<std::ops::Range<Ticks>> {
    let rate = project.canvas.frame_rate;
    let from = from.map(|t| t.ticks(rate).map_err(|e| e.at("from")));
    let to = to.map(|t| t.ticks(rate).map_err(|e| e.at("to")));
    let (from, to) = (from.transpose()?, to.transpose()?);
    let span = from.unwrap_or(Ticks::ZERO)..to.unwrap_or(Ticks(i64::MAX));
    if span.start >= span.end {
        return Err(ToolError::invalid("`from` must be before `to`").at("from"));
    }
    Ok(span)
}

fn track_kind(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Main => "main",
        TrackKind::Overlay => "overlay",
        TrackKind::Audio => "audio",
    }
}

/// What a clip is, in a few words.
fn outline(state: &EditorState, clip: &Clip) -> Map<String, Value> {
    let mut out = Map::new();
    let named = |asset: Id| {
        let info = state.asset_info(asset);
        info.map_or_else(String::new, |info| short(&info.name))
    };
    out.insert("clip".into(), clip.id.0.into());
    let (kind, name) = match &clip.kind {
        ClipKind::Media { asset } => {
            let kind = state.asset_info(*asset).map(|info| info.kind);
            let kind = match kind {
                Some(AssetKind::Image) => "image",
                Some(AssetKind::Audio) => "sound",
                _ => "video",
            };
            out.insert("media".into(), asset.0.into());
            (kind, named(*asset))
        }
        ClipKind::Sticker { asset, .. } => {
            out.insert("media".into(), asset.0.into());
            ("sticker", named(*asset))
        }
        ClipKind::Text(text) => ("text", short(&text.text)),
        ClipKind::Compound { .. } => ("compound", String::new()),
        ClipKind::Effect => ("adjustment", String::new()),
        ClipKind::Freeze { asset, .. } => ("still", named(*asset)),
        ClipKind::Graphic(graphic) => {
            let words = graphic.first_words().map(short);
            ("graphic", words.unwrap_or_default())
        }
    };
    out.insert("kind".into(), kind.into());
    if !name.is_empty() {
        out.insert("name".into(), name.into());
    }
    out.insert("from".into(), show(clip.start).into());
    out.insert("to".into(), show(end(clip)).into());
    out
}

pub fn project(state: &EditorState, args: &GetProject) -> Result<Reply> {
    let project = state.project();
    let span = span(project, args.from.as_ref(), args.to.as_ref())?;
    let mut clips: Vec<(Ticks, Value)> = Vec::new();
    let mut tracks = Vec::new();
    for (track, kind) in project.timeline.tracks() {
        let mut entry =
            json!({ "track": track.id.0, "kind": track_kind(kind), "clips": track.clips.len() });
        let switches = [
            ("muted", track.muted),
            ("hidden", track.hidden),
            ("locked", track.locked),
            ("solo", track.solo),
        ];
        for (name, _) in switches.iter().filter(|(_, on)| *on) {
            entry[*name] = true.into();
        }
        tracks.push(entry);
        let shown = track.clips.iter();
        for clip in shown.filter(|clip| clip.start < span.end && end(clip) > span.start) {
            let mut entry = outline(state, clip);
            entry.insert("track".into(), track.id.0.into());
            clips.push((clip.start, Value::Object(entry)));
        }
    }
    clips.sort_by_key(|(start, _)| *start);
    let clips = clips.into_iter().map(|(_, clip)| clip).collect();
    let skip = args.skip.unwrap_or(0);
    let (clips, next) = page(clips, skip, ROOM);
    let canvas = &project.canvas;
    let captions = project.placed_cues().len();
    let mut out = json!({
        "name": short(&project.name),
        "revision": state.revision(),
        "canvas": {
            "width": canvas.width,
            "height": canvas.height,
            "fps": (canvas.frame_rate.as_f64() * 1000.0).round() / 1000.0,
        },
        "duration": show(project.duration()),
        "main_track_closes_gaps": project.timeline.magnet,
        "media_files": project.assets.len(),
        "captions": captions,
        "tracks": tracks,
        "clips": clips,
    });
    if skip == 0 && !project.brief.is_empty() {
        out["brief"] = brief(&project.brief);
    }
    if skip == 0 && !project.markers.is_empty() {
        let markers = project.markers.iter().take(100);
        let markers = markers
            .map(|m| json!({ "marker": m.id.0, "at": show(m.time), "label": short(&m.label) }));
        out["markers"] = markers.collect();
    }
    if let Some(next) = next {
        out["next"] = next.into();
    }
    Ok(Reply::json(&out)?.from_others())
}

fn brief(brief: &Brief) -> Value {
    let mut out = Map::new();
    let texts = [
        ("purpose", &brief.purpose),
        ("audience", &brief.audience),
        ("platform", &brief.platform),
        ("tone", &brief.tone),
    ];
    for (name, text) in texts.into_iter().filter(|(_, text)| !text.is_empty()) {
        out.insert(name.into(), text.as_str().into());
    }
    if let Some(length) = brief.length {
        out.insert("length".into(), show(length).into());
    }
    if let Some(aspect) = brief.aspect {
        out.insert("aspect".into(), registries::aspect_id(aspect).into());
    }
    let lists = [
        ("must_include", &brief.must_include),
        ("must_avoid", &brief.must_avoid),
        ("notes", &brief.notes),
    ];
    for (name, list) in lists.into_iter().filter(|(_, list)| !list.is_empty()) {
        out.insert(name.into(), json!(list));
    }
    let by_user = brief.by_user.iter().map(|field| field.name());
    out.insert("by_user".into(), by_user.collect());
    Value::Object(out)
}

/// Properties outside of the lists the core keeps, as the inspector names them.
const PROPERTIES: [&str; 56] = [
    "blend",
    "transform.anchor_x",
    "transform.anchor_y",
    "speed",
    "speed.curve",
    "reverse",
    "stabilization",
    "deflicker",
    "source_color",
    "motion_blur",
    "audio.mute",
    "audio.fade_in",
    "audio.fade_out",
    "audio.noise_reduction",
    "audio.enhance_voice",
    "audio.hum_removal",
    "audio.vocal_isolation",
    "audio.loudness_normalize",
    "audio.duck",
    "audio.duck.amount_db",
    "audio.duck.attack",
    "audio.duck.release",
    "audio.voice_effect",
    "mask.shape",
    "mask.roundness",
    "mask.invert",
    "chroma.color",
    "chroma.intensity",
    "chroma.shadow",
    "filter.intensity",
    "transition_in.duration",
    "transition_out.duration",
    "animation_in.duration",
    "animation_out.duration",
    "animation_loop.duration",
    "text.text",
    "text.font_family",
    "text.animation",
    "text.size",
    "text.bold",
    "text.italic",
    "text.underline",
    "text.align",
    "text.letter_spacing",
    "text.line_spacing",
    "text.stroke_width",
    "text.stroke_color",
    "text.shadow_blur",
    "text.shadow_dx",
    "text.shadow_dy",
    "text.shadow_color",
    "text.background_color",
    "text.background_padding",
    "text.background_radius",
    "text.color",
    "opacity",
];

fn names() -> Vec<String> {
    let moving = PropertyPath::fixed().into_iter().map(|p| p.to_string());
    let mut names: Vec<String> = PROPERTIES.iter().map(|name| (*name).to_owned()).collect();
    names.extend(moving);
    names.sort();
    names.dedup();
    names
}

/// Everything that can be set on `clip`, with its value.
pub fn properties(clip: &Clip) -> Vec<(String, Value)> {
    let mut found: Vec<(String, Value)> = names()
        .into_iter()
        .filter_map(|name| {
            props::get(clip, &name, None)
                .ok()
                .map(|value| (name, value))
        })
        .collect();
    for effect in &clip.effects {
        let known = reframe_fx::effects::get(&effect.id);
        let params = known.into_iter().flat_map(|effect| effect.params);
        let params = params.map(|param| param.name);
        for param in params.chain(["enabled"]) {
            let name = format!("effect.{}.{param}", effect.uid);
            if let Ok(value) = props::get(clip, &name, None) {
                found.push((name, value));
            }
        }
    }
    found
}

pub fn clips(state: &EditorState, args: &GetClips) -> Result<Reply> {
    let project = state.project();
    if args.clips.is_empty() || args.clips.len() > 20 {
        return Err(ToolError::invalid("ask for 1 to 20 clips at once").at("clips"));
    }
    let mut found = Vec::new();
    for given in &args.clips {
        let id = id(given, "clips")?;
        let clip = project.clip(id).ok_or_else(|| {
            let all = project
                .timeline
                .tracks()
                .flat_map(|(track, _)| &track.clips);
            ToolError::unknown("clip", &id.to_string(), all.map(|c| c.id.to_string())).at("clips")
        })?;
        found.push(full(state, clip));
    }
    Ok(Reply::json(&json!({ "revision": state.revision(), "clips": found }))?.from_others())
}

/// An id where nothing was named before.
pub fn id(given: &Ref, field: &str) -> Result<Id> {
    let id = match given {
        Ref::Id(id) => Some(*id),
        Ref::Name(text) => text.parse().ok(),
    };
    id.map(Id).ok_or_else(|| {
        ToolError::invalid("give the number of it; names count inside a batch only").at(field)
    })
}

fn full(state: &EditorState, clip: &Clip) -> Value {
    let project = state.project();
    let mut out = outline(state, clip);
    if let ClipKind::Text(text) = &clip.kind {
        out.insert("text".into(), text.text.clone().into());
    }
    if matches!(clip.kind, ClipKind::Media { .. }) {
        let source = |time| clip.source_time_at(time).map(show);
        let shown = json!({ "from": source(clip.start), "to": source(end(clip)) });
        out.insert("part_of_media".into(), shown);
    }
    if let Some(at) = project.timeline.find_clip(clip.id) {
        out.insert("track".into(), at.track.0.into());
    }
    // An adjustment at zero does nothing, and there are many.
    let idle = |name: &str, value: &Value| {
        (name.starts_with("adjust.") || name.starts_with("crop.")) && value.as_f64() == Some(0.0)
    };
    let properties = properties(clip).into_iter();
    let properties: Map<String, Value> = properties.filter(|(name, v)| !idle(name, v)).collect();
    out.insert("properties".into(), properties.into());
    let moving: BTreeMap<String, Value> = clip
        .keyframes
        .iter()
        .map(|(path, track)| {
            let keys = track.keys().iter().map(|key| {
                let at = Ticks(clip.start.0 + key.time.0);
                json!({ "at": show(at), "value": props::key_json(key.value) })
            });
            (path.to_string(), keys.collect())
        })
        .collect();
    if !moving.is_empty() {
        out.insert("keyframes".into(), json!(moving));
    }
    if !clip.effects.is_empty() {
        let effects = clip.effects.iter();
        let effects = effects.map(|e| json!({ "effect": e.uid.0, "id": e.id, "on": e.enabled }));
        out.insert("effects".into(), effects.collect());
    }
    let looks = [
        ("filter", clip.filter.as_ref().map(|f| f.id.clone())),
        (
            "transition_in",
            clip.transition_in.as_ref().map(|t| t.kind.clone()),
        ),
        (
            "transition_out",
            clip.transition_out.as_ref().map(|t| t.kind.clone()),
        ),
        (
            "animation_in",
            clip.animation_in.as_ref().map(|a| a.id.clone()),
        ),
        (
            "animation_out",
            clip.animation_out.as_ref().map(|a| a.id.clone()),
        ),
        (
            "animation_loop",
            clip.animation_loop.as_ref().map(|a| a.id.clone()),
        ),
    ];
    for (name, id) in looks {
        if let Some(id) = id {
            out.insert(name.into(), id.into());
        }
    }
    for (name, on) in [("cutout", clip.cutout), ("smooth_slow_motion", clip.slowmo)] {
        if on {
            out.insert(name.into(), true.into());
        }
    }
    let ids = |ids: Vec<Id>| ids.iter().map(|id| id.0).collect::<Vec<_>>();
    let related = [
        ("linked_with", ids(project.linked_with(clip.id))),
        ("grouped_with", ids(project.grouped_with(clip.id))),
    ];
    for (name, ids) in related {
        if !ids.is_empty() {
            out.insert(name.into(), json!(ids));
        }
    }
    Value::Object(out)
}

/// The cues that were made for `media`, in the time of the file.
fn cues_of(project: &Project, media: Id) -> Vec<&reframe_core::caption::Cue> {
    let clips = project
        .timeline
        .tracks()
        .flat_map(|(track, _)| &track.clips);
    let mut sets: Vec<Id> = clips
        .filter(|clip| clip.asset() == Some(media))
        .filter_map(|clip| clip.captions)
        .collect();
    sets.sort();
    sets.dedup();
    let sets = project
        .captions
        .sets
        .iter()
        .filter(|set| sets.contains(&set.id));
    let mut cues: Vec<_> = sets
        .flat_map(|set| &set.cues)
        .filter(|c| c.lane == 0)
        .collect();
    cues.sort_by_key(|cue| cue.start);
    cues
}

pub fn media(state: &EditorState, args: &FindMedia) -> Result<Reply> {
    let project = state.project();
    let words = args.query.as_deref().unwrap_or_default().to_lowercase();
    let mut found = Vec::new();
    for asset in &project.assets {
        let kind = match asset.kind {
            AssetKind::Video => MediaKind::Video,
            AssetKind::Image => MediaKind::Image,
            AssetKind::Audio => MediaKind::Audio,
            AssetKind::Lut => MediaKind::Lut,
        };
        if args.kind.is_some_and(|wanted| wanted != kind) {
            continue;
        }
        let Some(info) = state.asset_info(asset.id) else {
            continue;
        };
        let cues = cues_of(project, asset.id);
        let said: Vec<Value> = cues
            .iter()
            .filter(|cue| !words.is_empty() && cue.text.to_lowercase().contains(&words))
            .take(10)
            .map(|cue| json!({ "from": show(cue.start), "to": show(cue.end), "text": short(&cue.text) }))
            .collect();
        if said.is_empty() && !info.name.to_lowercase().contains(&words) {
            continue;
        }
        let clips = project
            .timeline
            .tracks()
            .flat_map(|(track, _)| &track.clips);
        let used = clips.filter(|clip| clip.asset() == Some(asset.id)).count();
        let mut entry = json!({
            "media": asset.id.0,
            "kind": format!("{kind:?}").to_lowercase(),
            "name": short(&info.name),
            "used": used,
        });
        if matches!(kind, MediaKind::Video | MediaKind::Audio) {
            entry["duration"] = show(info.duration).into();
            entry["has_sound"] = (info.has_audio || kind == MediaKind::Audio).into();
            entry["has_transcript"] = (!cues.is_empty()).into();
        }
        if info.width > 0 {
            entry["size"] = json!([info.width, info.height]);
        }
        if info.missing || info.error.is_some() {
            entry["unreadable"] = true.into();
        }
        if !said.is_empty() {
            entry["said"] = said.into();
        }
        found.push(entry);
    }
    answer("media", found, args.skip, json!({})).map(Reply::from_others)
}

fn answer(name: &str, items: Vec<Value>, skip: Option<usize>, mut out: Value) -> Result<Reply> {
    let (shown, next) = page(items, skip.unwrap_or(0), ROOM);
    out[name] = shown.into();
    if let Some(next) = next {
        out["next"] = next.into();
    }
    Reply::json(&out)
}

pub fn transcript(state: &EditorState, args: &GetTranscript) -> Result<Reply> {
    let project = state.project();
    let span = span(project, args.from.as_ref(), args.to.as_ref())?;
    let with_words = args.words == Some(true);
    let entry = |cue: &reframe_core::caption::Cue| {
        let mut entry = json!({ "caption": cue.id.0, "from": show(cue.start), "to": show(cue.end), "text": cue.text });
        if with_words && !cue.words.is_empty() {
            let words = cue.words.iter();
            entry["words"] = words
                .map(|w| json!([show(w.start), show(w.end), w.text]))
                .collect();
        }
        if cue.lane > 0 {
            entry["lane"] = cue.lane.into();
        }
        for (name, value) in [("speaker", &cue.speaker), ("language", &cue.language)] {
            if let Some(value) = value {
                entry[name] = value.as_str().into();
            }
        }
        entry
    };
    let within = |cue: &reframe_core::caption::Cue| cue.start < span.end && cue.end > span.start;
    let lines: Vec<Value> = match &args.media {
        Some(media) => {
            let media = id(media, "media")?;
            if project.asset(media).is_none() {
                let all = project.assets.iter().map(|asset| asset.id.to_string());
                return Err(ToolError::unknown("media file", &media.to_string(), all).at("media"));
            }
            let cues = cues_of(project, media);
            if cues.is_empty() {
                return Err(ToolError::new(
                    Code::Missing,
                    "nothing was transcribed for this file; put it on the timeline and use smart_edit transcribe",
                ));
            }
            cues.into_iter()
                .filter(|cue| within(cue))
                .map(entry)
                .collect()
        }
        None => {
            let mut placed = project.placed_cues();
            if placed.is_empty() {
                return Err(ToolError::new(
                    Code::Missing,
                    "the timeline has no captions; use smart_edit transcribe on a file with speech",
                ));
            }
            placed.retain(|placed| within(&placed.cue));
            placed.sort_by_key(|placed| placed.cue.start);
            let lines = placed.iter().map(|placed| {
                let mut line = entry(&placed.cue);
                if let Some(clip) = placed.clip {
                    line["clip"] = clip.0.into();
                }
                line
            });
            lines.collect()
        }
    };
    let about = json!({ "revision": state.revision() });
    answer("lines", lines, args.skip, about).map(Reply::from_others)
}

pub fn catalog(args: &ListCatalog) -> Result<Reply> {
    let all = registries::registries();
    let strings = |names: &[String]| names.iter().map(|name| json!(name)).collect::<Vec<_>>();
    let number = |value: f64| (value * 1000.0).round() / 1000.0;
    let items: Vec<Value> = match args.of {
        Catalog::Properties => strings(&names()),
        Catalog::Effects => {
            let effects = all.effects.iter().map(|effect| {
                let params = effect.params.iter().map(|p| {
                    let range = json!([number(p.min), number(p.max)]);
                    json!({ "name": p.name, "kind": p.kind, "range": range, "default": number(p.default) })
                });
                json!({ "id": effect.id, "category": effect.category, "params": params.collect::<Vec<_>>() })
            });
            effects.collect()
        }
        Catalog::Filters => {
            let filters = all.filters.iter();
            filters
                .map(|f| json!({ "id": f.id, "category": f.category }))
                .collect()
        }
        Catalog::Transitions => all.transitions.iter().map(|t| json!(t.id)).collect(),
        Catalog::Animations => vec![
            json!({ "slots": ["in", "out"], "ids": all.animations_in_out }),
            json!({ "slots": ["loop"], "ids": all.animations_loop }),
        ],
        Catalog::CameraMoves => strings(&all.camera_presets),
        Catalog::TextPresets => {
            let presets = all.text_presets.iter();
            presets
                .map(|p| json!({ "id": p.id, "category": p.category }))
                .collect()
        }
        Catalog::TextAnimations => strings(&all.text_animations.effects),
        Catalog::Fonts => {
            let families = reframe_fx::text::font_families();
            families.iter().map(|family| json!(family)).collect()
        }
        Catalog::Voices => all.voice_presets.iter().map(|v| json!(v.id)).collect(),
        Catalog::Adjustments => {
            let adjustments = all.adjustments.iter();
            let entry = |a: &reframe_session::schema::AdjustmentEntry| json!({ "property": a.path, "range": [a.min, a.max] });
            adjustments.map(entry).collect()
        }
        Catalog::BlendModes => strings(&all.blend_modes),
        Catalog::MaskShapes => strings(&all.mask_shapes),
        Catalog::HslRanges => strings(&all.hsl_ranges),
        Catalog::SpeedCurves => {
            let curves = reframe_core::speed::SpeedPreset::ALL.into_iter();
            curves.map(|preset| json!(preset.name())).collect()
        }
        Catalog::AspectPresets => {
            let aspects = all.aspect_presets.iter();
            let entry = |a: &reframe_session::schema::AspectEntry| json!({ "id": a.id, "ratio": format!("{}:{}", a.ratio_w, a.ratio_h) });
            aspects.map(entry).collect()
        }
        Catalog::CaptionFormats => strings(&all.caption_formats),
        Catalog::ExportPresets => {
            let presets = all.export_presets.iter();
            presets
                .map(|p| json!({ "id": p.id, "label": p.label }))
                .collect()
        }
    };
    answer("items", items, args.skip, json!({}))
}
