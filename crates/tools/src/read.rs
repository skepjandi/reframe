//! Tools that read the project. Times are written so that they can be given back unchanged.

use std::collections::BTreeMap;

use reframe_core::brand::{Brand, Type};
use reframe_core::color::Role;
use reframe_core::motion::AnimationSlot;
use reframe_core::pin::Pin;
use reframe_core::property::PropertyPath;
use reframe_core::still::Still;
use reframe_core::{AssetKind, Clip, ClipKind, Id, Project, Ticks, TrackKind};
use reframe_session::state::EditorState;
use reframe_session::{props, registries};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::edit::Ref;
use crate::error::{Result, ToolError};
use crate::export;
use crate::reply::{Reply, page};
use crate::time::{Time, show};

const ROOM: usize = 16_000;
const NAME: usize = 80;
/// HTML longer than this is left out of an answer.
const MOST_HTML: usize = 60_000;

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
pub enum Catalog {
    Properties,
    Effects,
    Filters,
    Transitions,
    Animations,
    GraphicProperties,
    StillPurposes,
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
    BrandKits,
    Templates,
    Library,
    CaptionFormats,
    ExportPresets,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListCatalog {
    pub of: Catalog,
    /// For `library`: words such as "arrow"
    pub search: Option<String>,
    pub skip: Option<usize>,
}

pub fn short(text: &str) -> String {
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
pub fn span(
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
        ClipKind::Page(page) => ("page", page.first_words().map(short).unwrap_or_default()),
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
        "kind": project.kind,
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
        out["brief"] = brief(project);
    }
    if skip == 0
        && let Some(kit) = &project.brand
    {
        out["brand"] = brand(kit);
    }
    if skip == 0 && !project.markers.is_empty() {
        let markers = project.markers.iter().take(100);
        let markers = markers
            .map(|m| json!({ "marker": m.id.0, "at": show(m.time), "label": short(&m.label) }));
        out["markers"] = markers.collect();
    }
    let open = project.pins.iter().filter(|pin| pin.is_open());
    if skip == 0 && open.clone().count() > 0 {
        out["notes_on_the_picture"] = open.take(100).map(note).collect();
    }
    if skip == 0 && !project.stills.is_empty() {
        out["stills"] = project.stills.iter().take(100).map(still).collect();
    }
    let exports = state.folder().filter(|_| skip == 0).map(export::finished);
    if let Some(exports) = exports.filter(|exports| !exports.is_empty()) {
        out["exports"] = json!(exports);
    }
    if let Some(next) = next {
        out["next"] = next.into();
    }
    Ok(Reply::json(&out)?.from_others())
}

/// The kit in short, with how to use it.
fn brand(kit: &Brand) -> Value {
    let colors = Role::ALL.map(|role| {
        (
            role.name().to_owned(),
            json!(kit.colors.get(role).with_role(role)),
        )
    });
    let font = |font: &Type| json!({ "font": font.family, "weight": font.weight });
    json!({
        "name": short(&kit.name),
        "colors": Map::from_iter(colors),
        "heading": font(&kit.heading),
        "body": font(&kit.body),
        "corner_radius": kit.corner_radius,
        "stroke_width": kit.stroke_width,
        "motion": kit.motion,
        "logos": kit.logos.iter().map(|logo| json!({ "name": short(&logo.name), "media": logo.asset.0 })).collect::<Vec<_>>(),
        "use": "Give colours as written here, with the role, so that they follow the kit. Change the kit only when the user asks.",
    })
}

/// `clip` is its graphic, which `get_clips` and `edit_graphic` take.
fn still(still: &Still) -> Value {
    let mut out = json!({
        "clip": still.clip.id.0,
        "name": short(&still.name),
        "width": still.width,
        "height": still.height,
    });
    if let Some(purpose) = &still.purpose {
        out["purpose"] = short(purpose).into();
    }
    if !still.set.is_empty() {
        out["set"] = short(&still.set).into();
    }
    if still.slices > 1 {
        out["slices"] = still.slices.into();
    }
    if !still.languages.is_empty() {
        let languages = still.languages.iter().map(|own| own.language.as_str());
        out["languages"] = languages.collect();
    }
    out
}

fn brief(project: &Project) -> Value {
    let brief = &project.brief;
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
    if let Some(id) = brief.reference.filter(|id| project.asset(*id).is_some()) {
        out.insert(
            "reference".into(),
            json!({ "media": id.0, "is": "an example of the pace and style the user wants, not footage: look at it, and compare with `check_edit`" }),
        );
    }
    let by_user = brief.by_user.iter().map(|field| field.name());
    out.insert("by_user".into(), by_user.collect());
    Value::Object(out)
}

/// A note of the user. `area` is written as `look` takes it.
fn note(pin: &Pin) -> Value {
    let mut told = json!({ "note": pin.id.0, "at": show(pin.from), "text": pin.text });
    if pin.to > pin.from {
        told["to"] = show(pin.to).into();
    }
    if let Some(area) = pin.area {
        let round = |side: f64| (side * 1000.0).round() / 1000.0;
        told["area"] = json!({
            "x": round(area.x),
            "y": round(area.y),
            "width": round(area.width),
            "height": round(area.height),
        });
    }
    if !pin.clips.is_empty() {
        told["clips"] = pin.clips.iter().map(|clip| json!(clip.0)).collect();
    }
    told
}

/// Properties outside of the lists the core keeps, as the inspector names them.
const PROPERTIES: [&str; 78] = [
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
    "text.role",
    "text.animation",
    "text.size",
    "text.bold",
    "text.weight",
    "text.max_lines",
    "text.balance",
    "text.box_width",
    "text.box_height",
    "text.box_shrink",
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
    "device.model",
    "device.flat",
    "device.finish",
    "device.entrance",
    "device.exit",
    "device.movement",
    "device.turn",
    "device.tilt",
    "device.roll",
    "device.zoom",
    "device.lens",
    "device.light",
    "device.shadow",
    "device.glare",
    "device.scroll",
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
    if let Ok(chart) = state.chart(Some(clip.id))
        && chart.data.is_object()
    {
        let part = |key: &str| chart.data[key].clone();
        out.insert(
            "chart".into(),
            json!({ "data": part("data"), "set": part("set") }),
        );
    }
    if let ClipKind::Graphic(graphic) = &clip.kind {
        out.insert("graphic".into(), crate::graphic::parts(project, clip));
        out.insert("svg".into(), crate::graphic::as_svg(graphic));
        let controls = graphic.controls_now();
        if !controls.is_empty() {
            let controls = reframe_session::templates::shown_controls(&controls);
            out.insert("controls".into(), controls);
        }
    }
    if let ClipKind::Page(page) = &clip.kind {
        match page.html().len() > MOST_HTML {
            true => out.insert(
                "html_left_out".into(),
                "it is long; `page` lists its elements".into(),
            ),
            false => out.insert("html".into(), page.html().into()),
        };
        out.insert("page".into(), crate::page::parts(clip));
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
    let animation = |slot| clip.animation(slot).map(|a| a.preset.clone());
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
        ("animation_in", animation(AnimationSlot::In)),
        ("animation_out", animation(AnimationSlot::Out)),
        ("animation_loop", animation(AnimationSlot::Loop)),
        ("camera_move", animation(AnimationSlot::Whole)),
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

pub fn answer(name: &str, items: Vec<Value>, skip: Option<usize>, mut out: Value) -> Result<Reply> {
    let (shown, next) = page(items, skip.unwrap_or(0), ROOM);
    out[name] = shown.into();
    if let Some(next) = next {
        out["next"] = next.into();
    }
    Reply::json(&out)
}

pub fn catalog(args: &ListCatalog, own: &Value) -> Result<Reply> {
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
            json!({ "slots": ["in", "out"], "for": "edit_graphic", "ids": crate::graphic::known(AnimationSlot::In) }),
            json!({ "slots": ["loop"], "for": "edit_graphic", "ids": crate::graphic::known(AnimationSlot::Loop) }),
            json!({ "slots": ["once"], "for": "edit_graphic", "ids": crate::graphic::known(AnimationSlot::Once) }),
            json!({ "ids": reframe_core::motion::PATHS, "for": "edit_graphic", "needs": "`d`, an SVG path: the way to go (path) or the shape to become (morph)" }),
        ],
        Catalog::StillPurposes => {
            let all = reframe_session::stills::purposes();
            all.as_array().cloned().unwrap_or_default()
        }
        Catalog::GraphicProperties => crate::graphic::properties(),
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
        Catalog::BrandKits => {
            let kits = own["kits"].as_array().into_iter().flatten();
            let entry = |kit: &Value| json!({ "id": kit["id"], "name": kit["name"], "colors": kit["brand"]["colors"] });
            kits.map(entry).collect()
        }
        Catalog::Templates => {
            let templates = own["templates"].as_array().into_iter().flatten();
            let entry = |t: &Value| json!({ "id": t["id"], "about": t["description"], "seconds": show(Ticks(t["duration"].as_i64().unwrap_or(0))), "controls": t["controls"] });
            templates.map(entry).collect()
        }
        Catalog::Library => {
            let words = args.search.as_deref().unwrap_or_default();
            let found = reframe_session::stock::search(None, words, None);
            let entry = |item: Value| json!({ "key": item["key"], "name": item["name"], "kind": item["kind"] });
            found.into_iter().map(entry).collect()
        }
        Catalog::CaptionFormats => strings(&all.caption_formats),
        Catalog::ExportPresets => {
            let presets = all.export_presets.iter();
            let presets = presets.filter(|preset| crate::export::offers(&preset.id));
            presets
                .map(|p| json!({ "id": p.id, "label": p.label }))
                .collect()
        }
    };
    answer("items", items, args.skip, json!({}))
}
