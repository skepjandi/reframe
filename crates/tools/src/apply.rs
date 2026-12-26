//! Carrying out a batch of edits. They run one after the other through the editor's own actions, on
//! a copy of the project (`EditorState::agent_edit`), so the first one that fails takes all of them
//! back.

use std::collections::HashMap;
use std::str::FromStr;

use reframe_core::brief::{BriefChange, Who};
use reframe_core::camera::{Aim, TRAVEL};
use reframe_core::canvas::Background;
use reframe_core::caption::CaptionStyle;
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::AnimationSlot;
use reframe_core::op::{Edge, TrackSwitch};
use reframe_core::property::PropertyPath;
use reframe_core::visual::{CurvePoint, Curves, HslQualifier};
use reframe_core::{Clip, ClipKind, FrameRate, Id, Operation, Project, Rgba, Ticks, TrackKind};
use reframe_session::actions::Outcome;
use reframe_session::error::AppError;
use reframe_session::registries::{self, brief_aspect};
use reframe_session::state::EditorState;
use reframe_session::stills::{NewStill, StillChange};
use reframe_session::{dispatch, props, stock};
use serde_json::{Map, Value, json};

use crate::edit::{
    AgentEdit, Change, ControlValue, Ease, Key, Layer, NewTrack, Point, Ref, Setting, Side, Slot,
};
use crate::error::{Code, Result, ToolError, refused_field};
use crate::time::{Time, show};

/// More than any edit needs, few enough that the interface does not wait.
pub const MAX_EDITS: usize = 200;
const MAX_ITEMS: usize = 500;

/// Runs `edits` and returns what they were asked to name, in order.
pub fn run(state: &mut EditorState, edits: &[AgentEdit]) -> Result<Vec<(String, Id)>> {
    let mut run = Run {
        state,
        names: HashMap::new(),
        made: Vec::new(),
    };
    for (index, edit) in edits.iter().enumerate() {
        run.edit(edit).map_err(|error| ToolError {
            edit: Some(index + 1),
            ..error
        })?;
    }
    Ok(run.made)
}

struct Run<'a> {
    state: &'a mut EditorState,
    names: HashMap<String, Id>,
    made: Vec<(String, Id)>,
}

impl Run<'_> {
    fn project(&self) -> &Project {
        self.state.project()
    }

    fn rate(&self) -> FrameRate {
        self.project().canvas.frame_rate
    }

    fn time(&self, time: &Time, field: &str) -> Result<Ticks> {
        time.ticks(self.rate()).map_err(|error| error.at(field))
    }

    fn opt_time(&self, time: Option<&Time>, field: &str) -> Result<Option<Ticks>> {
        time.map(|time| self.time(time, field)).transpose()
    }

    /// Remembers what an edit made under the name it asked for.
    fn name(&mut self, name: Option<&String>, id: Option<Id>) -> Result<()> {
        let (Some(name), Some(id)) = (name, id) else {
            return Ok(());
        };
        let name = name.trim_start_matches('$');
        if name.is_empty() || name.len() > 60 || self.names.contains_key(name) {
            let reason = format!("the name {name:?} is empty, too long or used twice");
            return Err(ToolError::invalid(reason).at("as"));
        }
        self.names.insert(name.to_owned(), id);
        self.made.push((name.to_owned(), id));
        Ok(())
    }

    // ------------------------------------------------------------ what a reference means

    fn id(&self, given: &Ref, field: &str) -> Result<Id> {
        match given {
            Ref::Id(id) => Ok(Id(*id)),
            Ref::Name(name) => {
                let plain = name.trim_start_matches('$');
                if let Some(id) = self.names.get(plain) {
                    return Ok(*id);
                }
                plain.parse().map(Id).map_err(|_| {
                    let names = self.names.keys().map(|name| format!("${name}"));
                    ToolError::unknown("name", name, names).at(field)
                })
            }
        }
    }

    /// An id that `known` holds.
    fn known(&self, given: &Ref, field: &str, what: &str, known: Vec<Id>) -> Result<Id> {
        let id = self.id(given, field)?;
        if known.contains(&id) {
            return Ok(id);
        }
        Err(missing(what, id, known).at(field))
    }

    fn clip(&self, given: &Ref) -> Result<Clip> {
        let id = self.id(given, "clip")?;
        let clip = self.project().clip(id).cloned();
        clip.ok_or_else(|| missing("clip", id, clip_ids(self.project())).at("clip"))
    }

    /// A node of a graphic, by its number or its name in the graphic.
    fn node(&self, clip: &Clip, given: &Ref, field: &str) -> Result<Id> {
        let mut known = Vec::new();
        let mut named = None;
        if let ClipKind::Graphic(graphic) = &clip.kind {
            graphic.visit(&mut |node| {
                known.push(node.id);
                let same = matches!(given, Ref::Name(name) if *name == node.name);
                named = named.or(same.then_some(node.id));
            });
        }
        match named {
            Some(id) => Ok(id),
            None => self.known(given, field, "node", known),
        }
    }

    fn clips(&self, given: &[Ref]) -> Result<Vec<Id>> {
        some(given, "clips")?;
        let clips = given.iter().map(|clip| Ok(self.clip(clip)?.id));
        clips.collect::<Result<_>>().map_err(|e| ToolError {
            field: Some("clips".to_owned()),
            ..e
        })
    }

    fn track(&self, given: &Ref) -> Result<Id> {
        let tracks = self.project().timeline.tracks().map(|(track, _)| track.id);
        self.known(given, "track", "track", tracks.collect())
    }

    fn opt_track(&self, given: Option<&Ref>) -> Result<Option<Id>> {
        given.map(|track| self.track(track)).transpose()
    }

    fn media(&self, given: &Ref) -> Result<Id> {
        let media = self.project().assets.iter().map(|asset| asset.id);
        self.known(given, "media", "media file", media.collect())
    }

    fn marker(&self, given: &Ref, field: &str) -> Result<Id> {
        let markers = self.project().markers.iter().map(|marker| marker.id);
        self.known(given, field, "marker", markers.collect())
    }

    fn caption(&self, given: &Ref, field: &str) -> Result<Id> {
        self.known(given, field, "caption", caption_ids(self.project()))
    }

    fn effect(&self, clip: &Clip, given: &Ref) -> Result<Id> {
        let effects = clip.effects.iter().map(|effect| effect.uid);
        self.known(given, "effect", "effect on this clip", effects.collect())
    }

    // ------------------------------------------------------------ doing it

    fn op(&mut self, op: Operation) -> Result<Vec<Id>> {
        Ok(self.state.apply(op)?.created)
    }

    /// Runs an action, on the named clips only when the edit says so.
    fn act(
        &mut self,
        alone: Option<bool>,
        action: impl FnOnce(&mut EditorState) -> Result<Outcome, AppError>,
    ) -> Result<Vec<Id>> {
        let done = if alone == Some(true) {
            self.state.alone(action)
        } else {
            action(self.state)
        };
        Ok(done?.created.into_iter().map(Id).collect())
    }

    /// The clip among `made`; new tracks and links get ids too.
    fn new_clip(&self, made: &[Id]) -> Option<Id> {
        let is_clip = |id: &&Id| self.project().clip(**id).is_some();
        made.iter().find(is_clip).copied()
    }

    fn set(&mut self, clip: Id, changes: &[Change]) -> Result<()> {
        some(changes, "changes")?;
        for change in changes {
            let now = self.project().clip(clip).cloned();
            let now = now.ok_or_else(|| missing("clip", clip, Vec::new()))?;
            let path = &*props::resolved(&now, &change.property);
            if PropertyPath::from_str(path).is_ok_and(|path| now.keyframes.contains_key(&path)) {
                return Err(ToolError::invalid(format!(
                    "{path} of clip {clip} moves over time; write new keyframes or remove them first"
                ))
                .at(path));
            }
            let op = props::set_operation(self.project(), clip, path, &(&change.value).into())
                .map_err(|error| match error {
                    AppError::NotFound(message) if props::get(&now, path, None).is_err() => {
                        let known = crate::read::properties(&now);
                        let known = known.iter().map(|(name, _)| name.as_str());
                        ToolError {
                            message,
                            ..ToolError::unknown("property", path, known)
                        }
                    }
                    other => other.into(),
                })
                .map_err(|error| error.at(path))?;
            self.state
                .apply(op)
                .map_err(|error| self.out_of_range(&now, path, &change.value, error).at(path))?;
        }
        Ok(())
    }

    /// The core names the field it refused, by its own name and without a reason.
    fn out_of_range(&self, clip: &Clip, path: &str, value: &Setting, error: AppError) -> ToolError {
        let vague = matches!(&error, AppError::Op(op) if refused_field(op).is_some());
        let range = props::range(self.project(), clip, path).filter(|_| vague);
        let (Some((low, high)), Setting::Number(value)) = (range, value) else {
            return error.into();
        };
        let within = (low..=high).contains(value);
        let but = if within { ", but not this one" } else { "" };
        ToolError::invalid(format!(
            "{value} is not possible for {path}; it takes numbers from {low} to {high}{but}"
        ))
    }

    #[expect(clippy::too_many_lines, reason = "one arm for each edit")]
    fn edit(&mut self, edit: &AgentEdit) -> Result<()> {
        match edit {
            AgentEdit::AddMedia {
                media,
                at,
                from,
                to,
                layer,
                track,
                r#as,
            } => {
                let clip = self.add_media(media, at, (from, to), *layer, track.as_ref())?;
                self.name(r#as.as_ref(), clip)?;
            }
            AgentEdit::AddText {
                text,
                at,
                duration,
                preset,
                changes,
                track,
                r#as,
            } => {
                let at = self.time(at, "at")?;
                let duration = self.opt_time(duration.as_ref(), "duration")?;
                let track = self.opt_track(track.as_ref())?;
                let preset = preset.as_deref();
                if let Some(preset) = preset {
                    listed("text preset", preset, "preset", |r| {
                        r.text_presets.iter().map(|p| p.id.clone()).collect()
                    })?;
                }
                let made = self.act(None, |state| {
                    state.add_text(text, preset, track, Some(at), duration)
                })?;
                let clip = self.new_clip(&made);
                if let (Some(clip), Some(changes)) = (clip, changes) {
                    self.set(clip, changes)?;
                }
                self.name(r#as.as_ref(), clip)?;
            }
            AgentEdit::AddChart {
                data,
                kind,
                title,
                source,
                at,
                duration,
                r#as,
            } => {
                let at = self.time(at, "at")?;
                let duration = self.opt_time(duration.as_ref(), "duration")?;
                let set = given(json!({ "kind": kind, "title": title, "source": source }));
                let made = self.act(None, |state| {
                    state.add_chart(data, &set, None, Some(at), duration)
                })?;
                let clip = self.new_clip(&made);
                self.name(r#as.as_ref(), clip)?;
            }
            AgentEdit::SetChart {
                clip,
                data,
                kind,
                title,
                source,
                values,
                stacked,
                horizontal,
            } => {
                let clip = self.clip(clip)?.id;
                let set = given(json!({
                    "kind": kind,
                    "title": title,
                    "source": source,
                    "values": values,
                    "stacked": stacked,
                    "horizontal": horizontal,
                }));
                self.act(None, |state| {
                    state.set_chart(Some(clip), data.as_deref(), &set)
                })?;
            }
            AgentEdit::AddTemplate {
                template,
                values,
                at,
                duration,
                r#as,
            } => {
                let at = self.time(at, "at")?;
                let duration = self.opt_time(duration.as_ref(), "duration")?;
                let values = values.iter().map(|v| (v.control.clone(), json!(v.value)));
                let values = values.collect();
                let made = self.act(None, |state| {
                    state.add_template(template, &values, None, Some(at), duration)
                })?;
                let clip = self.new_clip(&made);
                self.name(r#as.as_ref(), clip)?;
            }
            AgentEdit::AddFromLibrary {
                key,
                at,
                colors,
                r#as,
            } => {
                // Files in the user's own folders have keys, too, and are not for an agent.
                if !stock::has(key) {
                    let reason = "take a `key` of `list_catalog` library";
                    return Err(ToolError::invalid(reason).at("key"));
                }
                let at = self.time(at, "at")?;
                let colors = colors.iter().flatten().map(|text| text.parse::<Rgba>());
                let colors: Result<Vec<Rgba>, _> = colors.collect();
                let colors =
                    colors.map_err(|error| ToolError::invalid(error.to_string()).at("colors"))?;
                let made =
                    self.act(None, |state| state.add_from_library(key, Some(at), &colors))?;
                let clip = self.new_clip(&made);
                self.name(r#as.as_ref(), clip)?;
            }
            AgentEdit::SetControls { clip, values } => {
                let clip = self.clip(clip)?.id;
                for ControlValue { control, value } in values {
                    self.act(None, |state| {
                        state.set_control(Some(clip), control, json!(value))
                    })?;
                }
            }
            AgentEdit::AddSticker {
                media,
                at,
                duration,
                track,
                r#as,
            } => {
                let media = self.media(media)?;
                let at = self.time(at, "at")?;
                let duration = self.opt_time(duration.as_ref(), "duration")?;
                let track = self.opt_track(track.as_ref())?;
                let made = self.act(None, |state| {
                    state.add_sticker(media, track, Some(at), duration)
                })?;
                let clip = self.new_clip(&made);
                self.name(r#as.as_ref(), clip)?;
            }
            AgentEdit::RemoveRange { from, to } => {
                let (from, to) = (self.time(from, "from")?, self.time(to, "to")?);
                self.remove_range(from, to)?;
            }
            AgentEdit::Split { clip, at, r#as } => {
                let (clip, at) = (self.clip(clip)?, self.time(at, "at")?);
                inside(&clip, at)?;
                let made = self.op(Operation::SplitClip { clip: clip.id, at })?;
                let later = self.new_clip(&made);
                self.name(r#as.as_ref(), later)?;
            }
            AgentEdit::Trim {
                clip,
                start,
                end,
                ripple,
                alone,
            } => {
                let clip = self.clip(clip)?;
                let start = self.opt_time(start.as_ref(), "start")?;
                let end = self.opt_time(end.as_ref(), "end")?;
                if start.is_none() && end.is_none() {
                    return Err(ToolError::invalid("give `start`, `end` or both"));
                }
                let ripple = ripple.unwrap_or(false);
                // The end first: cutting the beginning may move it.
                let last = Ticks(clip.start.0 + clip.duration.0);
                let edges = [
                    (Edge::Tail, end.map(|end| Ticks(end.0 - last.0))),
                    (Edge::Head, start.map(|start| Ticks(start.0 - clip.start.0))),
                ];
                for (edge, delta) in edges {
                    if let Some(delta) = delta.filter(|delta| *delta != Ticks::ZERO) {
                        self.act(*alone, |state| {
                            state.trim_clip(clip.id, edge, delta, ripple, false)
                        })?;
                    }
                }
            }
            AgentEdit::Delete {
                clips,
                ripple,
                alone,
            } => {
                let clips = self.clips(clips)?;
                let ripple = ripple.unwrap_or(false);
                self.act(*alone, |state| state.delete_clips(Some(&clips), ripple))?;
            }
            AgentEdit::Move {
                clip,
                to,
                track,
                alone,
            } => {
                let (clip, to) = (self.clip(clip)?.id, self.time(to, "to")?);
                let track = self.opt_track(track.as_ref())?;
                self.act(*alone, |state| state.move_clip(clip, track, to, false))?;
            }
            AgentEdit::MoveBy { clips, by, alone } => {
                let clips = self.clips(clips)?;
                let by = by.signed(self.rate()).map_err(|error| error.at("by"))?;
                self.act(*alone, |state| state.move_clips(&clips, by))?;
            }
            AgentEdit::Duplicate {
                clip,
                at,
                track,
                r#as,
            } => {
                let clip = self.clip(clip)?.id;
                let start = self.opt_time(at.as_ref(), "at")?;
                let track = self.opt_track(track.as_ref())?;
                let made = if start.is_none() && track.is_none() {
                    self.act(None, |state| state.duplicate_clips(Some(&[clip])))?
                } else {
                    self.op(Operation::DuplicateClip { clip, track, start })?
                };
                let copy = self.new_clip(&made);
                self.name(r#as.as_ref(), copy)?;
            }
            AgentEdit::Freeze {
                clip,
                at,
                duration,
                r#as,
            } => {
                let (clip, at) = (self.clip(clip)?, self.time(at, "at")?);
                inside(&clip, at)?;
                let duration = self.time(duration, "duration")?;
                let made = self.op(Operation::Freeze {
                    clip: clip.id,
                    at,
                    duration,
                })?;
                let frozen = self.new_clip(&made);
                self.name(r#as.as_ref(), frozen)?;
            }
            AgentEdit::Set { clips, changes } => {
                for clip in self.clips(clips)? {
                    self.set(clip, changes)?;
                }
            }
            AgentEdit::Keyframes {
                clip,
                property,
                keys,
            } => {
                let clip = self.clip(clip)?;
                self.keyframes(&clip, property, keys)?;
            }
            AgentEdit::RemoveKeyframes { clip, property } => {
                let clip = self.clip(clip)?;
                self.clear_keyframes(&clip, &animated(&props::resolved(&clip, property))?)?;
            }
            AgentEdit::Filter {
                clips,
                filter,
                intensity,
            } => {
                for clip in self.clips(clips)? {
                    self.act(None, |state| match filter {
                        Some(filter) => state.apply_filter(Some(clip), filter, *intensity),
                        None => state.remove_filter(Some(clip)),
                    })
                    .map_err(|error| {
                        let names =
                            |r: &Registries| r.filters.iter().map(|f| f.id.clone()).collect();
                        listed_or(error, "filter", filter.as_deref(), "filter", names)
                    })?;
                }
            }
            AgentEdit::Lut { clip, media } => {
                let clip = self.clip(clip)?.id;
                let lut = media.as_ref().map(|media| self.media(media)).transpose()?;
                self.op(Operation::SetLut { clip, lut })?;
            }
            AgentEdit::Curves {
                clip,
                master,
                red,
                green,
                blue,
            } => {
                let clip = self.clip(clip)?.id;
                let curves = Curves {
                    master: points(master.as_deref()),
                    red: points(red.as_deref()),
                    green: points(green.as_deref()),
                    blue: points(blue.as_deref()),
                };
                self.act(None, |state| state.set_curves(Some(clip), curves))?;
            }
            AgentEdit::Hsl {
                clip,
                range,
                hue,
                saturation,
                luminance,
            } => {
                let clip = self.clip(clip)?.id;
                listed("colour range", range, "range", |r| r.hsl_ranges.clone())?;
                let shift = json!({
                    "range": range,
                    "hue": hue.unwrap_or(0.0),
                    "saturation": saturation.unwrap_or(0.0),
                    "luminance": luminance.unwrap_or(0.0),
                });
                let shift: HslQualifier = serde_json::from_value(shift)
                    .map_err(|_| ToolError::invalid("not a colour range").at("range"))?;
                self.act(None, |state| state.set_hsl(Some(clip), shift))?;
            }
            AgentEdit::AddEffect {
                clip,
                effect,
                params,
                r#as,
            } => {
                let clip = self.clip(clip)?.id;
                listed("effect", effect, "effect", |r| {
                    r.effects.iter().map(|e| e.id.clone()).collect()
                })?;
                let mut values = std::collections::BTreeMap::new();
                for Change { property, value } in params.iter().flatten() {
                    let value = dispatch::param_value(effect, property, &value.into())
                        .map_err(|error| ToolError::from(error).at(property))?;
                    values.insert(property.clone(), value);
                }
                let made = self.act(None, |state| state.add_effect(Some(clip), effect, values))?;
                self.name(r#as.as_ref(), made.first().copied())?;
            }
            AgentEdit::RemoveEffect { clip, effect } => {
                let clip = self.clip(clip)?;
                let (clip, uid) = (clip.id, self.effect(&clip, effect)?);
                self.op(Operation::RemoveEffect { clip, uid })?;
            }
            AgentEdit::MoveEffect {
                clip,
                effect,
                index,
            } => {
                let clip = self.clip(clip)?;
                let (clip, uid) = (clip.id, self.effect(&clip, effect)?);
                self.op(Operation::ReorderEffect {
                    clip,
                    uid,
                    index: *index,
                })?;
            }
            AgentEdit::Transition {
                clip,
                side,
                transition,
                duration,
            } => {
                let clip = self.clip(clip)?.id;
                let duration = self.opt_time(duration.as_ref(), "duration")?;
                let edge = match side {
                    Side::Start => Edge::Head,
                    Side::End => Edge::Tail,
                };
                if let Some(name) = transition {
                    listed("transition", name, "transition", |r| {
                        r.transitions.iter().map(|t| t.id.clone()).collect()
                    })?;
                }
                self.act(None, |state| match transition {
                    Some(name) => state.set_transition(Some(clip), edge, name, duration),
                    None => state.remove_transition(Some(clip), edge),
                })?;
            }
            AgentEdit::Animation {
                clip,
                slot,
                animation,
                duration,
            } => {
                let clip = self.clip(clip)?.id;
                let duration = self.opt_time(duration.as_ref(), "duration")?;
                let slot = match slot {
                    Slot::In => AnimationSlot::In,
                    Slot::Out => AnimationSlot::Out,
                    Slot::Loop => AnimationSlot::Loop,
                };
                if let Some(name) = animation {
                    listed(
                        "animation for this slot",
                        name,
                        "animation",
                        |r| match slot {
                            AnimationSlot::Loop => r.animations_loop.clone(),
                            _ => r.animations_in_out.clone(),
                        },
                    )?;
                }
                self.act(None, |state| match animation {
                    Some(name) => state.set_animation(Some(clip), slot, name, duration),
                    None => state.remove_animation(Some(clip), slot),
                })?;
            }
            AgentEdit::CameraMove {
                clip,
                preset,
                from,
                to,
                still_text,
            } => {
                let clip = self.clip(clip)?;
                let node = |given: &Option<Ref>, field| {
                    let given = given.as_ref();
                    given
                        .map(|given| self.node(&clip, given, field))
                        .transpose()
                };
                let aim = Aim {
                    from: node(from, "from")?,
                    to: node(to, "to")?,
                };
                let aim = (aim != Aim::default()).then_some(aim);
                let (clip, still) = (clip.id, still_text.unwrap_or_default());
                if let Some(preset) = preset {
                    listed("camera move", preset, "preset", |r| {
                        let mut all = r.camera_presets.clone();
                        all.push(TRAVEL.to_owned());
                        all
                    })?;
                }
                self.act(None, |state| match preset {
                    Some(preset) => state.set_camera_move(Some(clip), preset, aim, still),
                    None => state.remove_camera_move(Some(clip)),
                })?;
            }
            AgentEdit::Device { clip, model } => {
                let clip = self.clip(clip)?.id;
                let model = model.as_deref();
                self.act(None, |state| state.put_on_device(Some(clip), model))?;
            }
            AgentEdit::Mask { clip, shape } => {
                let clip = self.clip(clip)?.id;
                if let Some(shape) = shape {
                    listed("mask shape", shape, "shape", |r| r.mask_shapes.clone())?;
                }
                self.act(None, |state| match shape {
                    Some(shape) => state.set_mask(Some(clip), shape),
                    None => state.remove_mask(Some(clip)),
                })?;
            }
            AgentEdit::ChromaKey {
                clip,
                color,
                intensity,
                shadow,
            } => {
                let clip = self.clip(clip)?.id;
                let color = color.as_deref().map(|c| rgba(c, "color")).transpose()?;
                self.act(None, |state| match color {
                    Some(_) => state.set_chroma_key(Some(clip), color, *intensity, *shadow),
                    None => state.remove_chroma_key(Some(clip)),
                })?;
            }
            AgentEdit::Cutout { clip, on } => {
                let clip = self.clip(clip)?.id;
                self.act(None, |state| state.set_cutout(Some(clip), *on))?;
            }
            AgentEdit::SmoothSlowMotion { clip } => {
                let clip = self.clip(clip)?.id;
                self.act(None, |state| state.slowmo(Some(clip)))?;
            }
            AgentEdit::ExtractAudio { clip, r#as } => {
                let clip = self.clip(clip)?.id;
                let made = self.act(None, |state| state.extract_audio(Some(clip)))?;
                let sound = self.new_clip(&made);
                self.name(r#as.as_ref(), sound)?;
            }
            AgentEdit::AddTrack { kind, index, r#as } => {
                let kind = match kind {
                    NewTrack::Overlay => TrackKind::Overlay,
                    NewTrack::Audio => TrackKind::Audio,
                };
                let made = self.op(Operation::AddTrack {
                    kind,
                    index: *index,
                })?;
                self.name(r#as.as_ref(), made.first().copied())?;
            }
            AgentEdit::RemoveTrack { track } => {
                let track = self.track(track)?;
                self.op(Operation::RemoveTrack { track })?;
            }
            AgentEdit::MoveTrack { track, index } => {
                let track = self.track(track)?;
                self.op(Operation::ReorderTrack {
                    track,
                    index: *index,
                })?;
            }
            AgentEdit::SetTrack {
                track,
                muted,
                hidden,
                locked,
                solo,
            } => {
                let track = self.track(track)?;
                let switches = [
                    (TrackSwitch::Muted, muted),
                    (TrackSwitch::Hidden, hidden),
                    (TrackSwitch::Locked, locked),
                    (TrackSwitch::Solo, solo),
                ];
                for (switch, on) in switches {
                    if let Some(on) = *on {
                        self.op(Operation::SetTrackSwitch { track, switch, on })?;
                    }
                }
            }
            AgentEdit::Link { clips } => {
                let clips = self.clips(clips)?;
                self.op(Operation::LinkClips { clips })?;
            }
            AgentEdit::Unlink { clips } => {
                let clips = self.clips(clips)?;
                self.act(None, |state| state.unlink_clips(Some(&clips)))?;
            }
            AgentEdit::SyncLink { clip } => {
                let clip = self.clip(clip)?.id;
                self.act(None, |state| state.sync_link(Some(clip)))?;
            }
            AgentEdit::Group { clips, name } => {
                let clips = self.clips(clips)?;
                let name = name.clone();
                self.op(Operation::GroupClips { clips, name })?;
            }
            AgentEdit::Ungroup { clip } => {
                let clip = self.clip(clip)?.id;
                self.act(None, |state| state.release_group(Some(clip)))?;
            }
            AgentEdit::MakeCompound { clips, r#as } => {
                let clips = self.clips(clips)?;
                let made = self.op(Operation::CreateCompound { clips })?;
                let compound = self.new_clip(&made);
                self.name(r#as.as_ref(), compound)?;
            }
            AgentEdit::OpenCompound { clip } => {
                let clip = self.clip(clip)?.id;
                self.act(None, |state| state.ungroup_clip(Some(clip)))?;
            }
            AgentEdit::Follow { item, on } => {
                let project = self.project();
                let mut known = clip_ids(project);
                known.extend(project.markers.iter().map(|marker| marker.id));
                let item = self.known(item, "item", "clip or marker", known)?;
                self.op(Operation::SetFollow { item, on: *on })?;
            }
            AgentEdit::AddMarker {
                at,
                label,
                color,
                r#as,
            } => {
                let at = self.time(at, "at")?;
                let color = color.as_deref().map(|c| rgba(c, "color")).transpose()?;
                let label = label.as_deref().unwrap_or_default();
                let made = self.act(None, |state| state.add_marker(label, Some(at), color))?;
                self.name(r#as.as_ref(), made.first().copied())?;
            }
            AgentEdit::MoveMarker { marker, to } => {
                let marker = self.marker(marker, "marker")?;
                let time = self.time(to, "to")?;
                self.op(Operation::MoveMarker { marker, time })?;
            }
            AgentEdit::RemoveMarkers { markers } => {
                some(markers, "markers")?;
                for marker in markers {
                    let marker = self.marker(marker, "markers")?;
                    self.op(Operation::RemoveMarker { marker })?;
                }
            }
            AgentEdit::AnswerNote { note, answer } => {
                let known = self.project().pins.iter().map(|pin| pin.id);
                let known = known.collect();
                let note = self.known(note, "note", "note", known)?;
                if answer.trim().is_empty() {
                    return Err(ToolError::invalid("say what was done").at("answer"));
                }
                self.act(None, |state| state.set_pin(note, None, Some(Some(answer))))?;
            }
            AgentEdit::AddCaption {
                text,
                from,
                to,
                lane,
                language,
                r#as,
            } => {
                let (from, to) = (self.time(from, "from")?, self.time(to, "to")?);
                let (lane, language) = (lane.unwrap_or(0), language.as_deref());
                let made = self.act(None, |state| {
                    state.add_cue(text, Some(from), Some(to), lane, language)
                })?;
                self.name(r#as.as_ref(), made.first().copied())?;
            }
            AgentEdit::ImportCaptions {
                text,
                format,
                replace,
                lane,
                language,
            } => {
                let format = format.to_lowercase();
                listed("caption format", &format, "format", |r| {
                    r.caption_formats.clone()
                })?;
                let (replace, lane) = (replace.unwrap_or(false), lane.unwrap_or(0));
                let language = language.as_deref();
                self.act(None, |state| {
                    state.import_captions(text, &format, replace, lane, language)
                })?;
            }
            AgentEdit::SetCaption {
                caption,
                text,
                from,
                to,
            } => {
                let caption = self.caption(caption, "caption")?;
                let from = self.opt_time(from.as_ref(), "from")?;
                let to = self.opt_time(to.as_ref(), "to")?;
                self.act(None, |state| {
                    state.update_cue(caption, None, text.as_deref(), from, to)
                })?;
            }
            AgentEdit::SplitCaption { caption, at } => {
                let caption = self.caption(caption, "caption")?;
                let at = self.time(at, "at")?;
                self.act(None, |state| state.split_cue(caption, None, Some(at)))?;
            }
            AgentEdit::JoinCaption { caption } => {
                let caption = self.caption(caption, "caption")?;
                self.act(None, |state| state.merge_cues(caption))?;
            }
            AgentEdit::RemoveCaptions { captions } => {
                some(captions, "captions")?;
                for caption in captions {
                    let cue = self.caption(caption, "captions")?;
                    self.op(Operation::RemoveCue { cue })?;
                }
            }
            AgentEdit::RemoveAllCaptions => {
                self.act(None, EditorState::remove_all_captions)?;
            }
            AgentEdit::StyleCaptions { captions, changes } => {
                let cues = match captions {
                    Some(captions) => {
                        some(captions, "captions")?;
                        let cues = captions.iter().map(|cue| self.caption(cue, "captions"));
                        cues.collect::<Result<_>>()?
                    }
                    None => caption_ids(self.project()),
                };
                self.style_captions(&cues, changes)?;
            }
            AgentEdit::AttachCaptions => {
                self.act(None, |state| state.attach_captions(false))?;
            }
            AgentEdit::Rename { name } => {
                self.act(None, |state| state.rename_project(name))?;
            }
            AgentEdit::Canvas {
                width,
                height,
                fps,
                aspect,
            } => self.canvas((*width, *height), *fps, aspect.as_deref())?,
            AgentEdit::Background { color, media, blur } => {
                let background = match (color, media, blur) {
                    (Some(color), None, None) => Background::Solid(rgba(color, "color")?),
                    (None, Some(media), None) => Background::Image {
                        asset: self.media(media)?,
                    },
                    (None, None, Some(radius)) => Background::BlurMain { radius: *radius },
                    _ => {
                        let reason = "give one of `color`, `media` and `blur`";
                        return Err(ToolError::invalid(reason));
                    }
                };
                self.op(Operation::SetBackground { background })?;
            }
            AgentEdit::Magnet { on } => {
                self.op(Operation::SetMagnet { on: *on })?;
            }
            AgentEdit::Script { text } => {
                self.act(None, |state| {
                    state.set_teleprompter(Some(text), None, None, None, None)
                })?;
            }
            AgentEdit::Brief {
                purpose,
                audience,
                platform,
                tone,
                length,
                aspect,
                must_include,
                must_avoid,
                reference,
            } => {
                if let Some(aspect) = aspect.as_deref().filter(|aspect| !aspect.is_empty()) {
                    listed_aspect(aspect)?;
                }
                let length = length.as_ref().map(|length| self.time(length, "length"));
                let change = BriefChange {
                    purpose: purpose.clone(),
                    audience: audience.clone(),
                    platform: platform.clone(),
                    tone: tone.clone(),
                    length: length.transpose()?,
                    aspect: aspect.as_deref().map(brief_aspect).transpose()?,
                    must_include: must_include.clone(),
                    must_avoid: must_avoid.clone(),
                    reference: reference.map(|id| (id != 0).then_some(Id(id))),
                    notes: None,
                };
                self.act(None, |state| state.set_brief(change, Who::Agent))?;
            }
            AgentEdit::Still {
                clip,
                like,
                purpose,
                width,
                height,
                at,
                template,
                title,
                name,
                set,
                slices,
                r#as,
            } => {
                let size = match (width, height) {
                    (Some(width), Some(height)) => Some((*width, *height)),
                    (None, None) => None,
                    _ => {
                        let reason = "give both `width` and `height`";
                        return Err(ToolError::invalid(reason).at("width"));
                    }
                };
                let (mut id, mut made) = (None, Vec::new());
                if let Some(clip) = clip {
                    id = Some(self.still(clip, "clip")?);
                } else if let Some(like) = like {
                    let like = self.still(like, "like")?;
                    made = self.act(None, |state| {
                        state.copy_still(like, purpose.as_deref(), size)
                    })?;
                } else {
                    let new = NewStill {
                        purpose: purpose.clone(),
                        size,
                        name: name.clone(),
                        at: self.opt_time(at.as_ref(), "at")?,
                        template: template.clone(),
                        title: title.clone(),
                        set: set.clone(),
                    };
                    made = self.act(None, |state| state.add_still(&new))?;
                }
                let is_new = id.is_none();
                let id = id.or(made.first().copied());
                let id = id.ok_or_else(|| ToolError::not_now("the still was not made"))?;
                let change = StillChange {
                    name: name.clone(),
                    size: size.filter(|_| !is_new),
                    purpose: purpose.clone().filter(|_| !is_new).map(Some),
                    slices: *slices,
                    set: set.clone(),
                    ..StillChange::default()
                };
                if change != StillChange::default() {
                    self.act(None, |state| state.set_still(id, &change))?;
                }
                let clip = self.project().still(id).map(|still| still.clip.id);
                self.name(r#as.as_ref(), clip)?;
            }
            AgentEdit::TranslateStill {
                clip,
                language,
                words,
            } => {
                let id = self.still(clip, "clip")?;
                let graphic = self.project().still(id).and_then(|still| still.graphic());
                let mut said = Vec::new();
                for word in words {
                    let node = graphic.map(|graphic| crate::graphic::part(graphic, &word.node));
                    let node = node.ok_or_else(|| ToolError::not_now("the still is empty"))?;
                    let node = node.map_err(|error| error.at("words"))?;
                    said.push((node.id, word.text.clone()));
                }
                self.act(None, |state| state.translate_still(id, language, &said))?;
            }
            AgentEdit::RemoveStill { clip } => {
                let id = self.still(clip, "clip")?;
                self.act(None, |state| state.remove_still(id))?;
            }
            AgentEdit::BrandKit { kit } => {
                self.act(None, |state| state.use_kit(kit))?;
            }
        }
        Ok(())
    }

    /// The still with this graphic.
    fn still(&self, clip: &Ref, field: &str) -> Result<Id> {
        let clip = self.clip(clip).map_err(|error| error.at(field))?.id;
        let still = self.project().still_of(clip).map(|still| still.id);
        still.ok_or_else(|| ToolError::invalid("this clip is in the video and no still").at(field))
    }

    // ------------------------------------------------------------ the longer ones

    fn add_media(
        &mut self,
        media: &Ref,
        at: &Option<Time>,
        (from, to): (&Option<Time>, &Option<Time>),
        layer: Option<Layer>,
        track: Option<&Ref>,
    ) -> Result<Option<Id>> {
        let media = self.media(media)?;
        let info = self.state.asset_info(media).cloned();
        let info = info.ok_or_else(|| ToolError::not_now("this file was not read yet"))?;
        let picture = info.has_video || info.width > 0;
        let from = self.opt_time(from.as_ref(), "from")?;
        let to = self.opt_time(to.as_ref(), "to")?;
        let whole = info.default_duration();
        let part = (from.is_some() || to.is_some())
            .then(|| from.unwrap_or(Ticks::ZERO)..to.unwrap_or(whole));
        let length = part
            .as_ref()
            .map_or(whole, |part| Ticks(part.end.0 - part.start.0));
        let main = &self.project().timeline.main.clips;
        let end = main.last().map_or(0, |clip| clip.start.0 + clip.duration.0);
        let at = self.opt_time(at.as_ref(), "at")?;
        let at = at.unwrap_or(if picture { Ticks(end) } else { Ticks::ZERO });
        let mut track = self.opt_track(track)?;
        if track.is_none() && picture && layer == Some(Layer::Overlay) {
            let (free, ops) = self.state.overlay_for(at, length, None);
            for op in ops {
                self.op(op)?;
            }
            track = Some(free);
        }
        let made = self.act(None, |state| {
            state.place_asset(media, part, track, Some(at))
        })?;
        Ok(self.new_clip(&made))
    }

    /// Cuts `[from, to)` out of every track that is not locked. What is linked or follows goes along
    /// by the editor's own rules, so clips are looked up again after each step.
    fn remove_range(&mut self, from: Ticks, to: Ticks) -> Result<()> {
        if from >= to {
            return Err(ToolError::invalid("`from` must be before `to`").at("from"));
        }
        let crossing = |project: &Project, at: Ticks| {
            let tracks = project.timeline.tracks().filter(|(track, _)| !track.locked);
            let mut clips = tracks.flat_map(|(track, _)| &track.clips);
            clips.find(|clip| inside(clip, at).is_ok()).map(|c| c.id)
        };
        for at in [to, from] {
            while let Some(clip) = crossing(self.project(), at) {
                self.op(Operation::SplitClip { clip, at })?;
            }
        }
        let length = Ticks(from.0 - to.0);
        let main = self.project().timeline.main.id;
        let packed = self.project().timeline.magnet && !self.project().timeline.main.locked;
        let within = |project: &Project| -> Vec<Id> {
            let tracks = project.timeline.tracks().filter(|(track, _)| !track.locked);
            let clips = tracks.flat_map(|(track, _)| &track.clips);
            let cut = clips.filter(|c| c.start >= from && c.start.0 + c.duration.0 <= to.0);
            cut.map(|clip| clip.id).collect()
        };
        let gone = within(self.project());
        let markers = self.project().markers.iter();
        let markers: Vec<(Id, Ticks)> = markers.map(|marker| (marker.id, marker.time)).collect();
        // Where every clip behind the cut belongs afterwards.
        let tracks = self.project().timeline.tracks();
        let behind: Vec<(Id, Id, Ticks)> = tracks
            .filter(|(track, _)| !track.locked)
            .flat_map(|(track, _)| track.clips.iter().map(move |clip| (track.id, clip)))
            .filter(|(_, clip)| clip.start >= to)
            .map(|(track, clip)| (track, clip.id, Ticks(clip.start.0 + length.0)))
            .collect();
        if gone.is_empty() && behind.is_empty() {
            return Err(ToolError::invalid("nothing is on the timeline there").at("from"));
        }
        self.state.alone(|state| {
            if !gone.is_empty() {
                state.delete_clips(Some(&gone), false)?;
            }
            for (track, clip, start) in &behind {
                let now = state.project().clip(*clip).map(|clip| clip.start);
                if (packed && *track == main) || now == Some(*start) {
                    continue;
                }
                state.move_clip(*clip, Some(*track), *start, false)?;
            }
            Ok::<_, AppError>(())
        })?;
        self.close_gap(from, to, markers)
    }

    /// Markers, and captions that are fixed to the timeline, close the gap too. `markers` holds
    /// where they were.
    fn close_gap(&mut self, from: Ticks, to: Ticks, markers: Vec<(Id, Ticks)>) -> Result<()> {
        let shift = |time: Ticks| Ticks(time.0 - (time.0.clamp(from.0, to.0) - from.0));
        let mut cues = self.project().captions.cues.clone();
        cues.retain(|cue| cue.end > from);
        for mut cue in cues {
            let (start, end) = (shift(cue.start), shift(cue.end));
            let op = if start >= end {
                Operation::RemoveCue { cue: cue.id }
            } else {
                cue.set_times(start, end);
                Operation::UpdateCue { cue }
            };
            self.op(op)?;
        }
        for (marker, before) in markers {
            let cut = from < before && before < to;
            let mut now = self.project().markers.iter().filter(|m| m.id == marker);
            let time = shift(before);
            match now.next().map(|marker| marker.time) {
                Some(_) if cut => self.op(Operation::RemoveMarker { marker })?,
                Some(now) if now != time => self.op(Operation::MoveMarker { marker, time })?,
                _ => continue,
            };
        }
        Ok(())
    }

    fn keyframes(&mut self, clip: &Clip, property: &str, keys: &[Key]) -> Result<()> {
        some(keys, "keys")?;
        let path = animated(&props::resolved(clip, property))?;
        self.clear_keyframes(clip, &path)?;
        for key in keys {
            let at = self.time(&key.at, "keys")?;
            let time = Ticks(at.0 - clip.start.0);
            if time < Ticks::ZERO || time > clip.duration {
                let span = (
                    show(clip.start),
                    show(Ticks(clip.start.0 + clip.duration.0)),
                );
                return Err(ToolError::invalid(format!(
                    "{} is not in clip {}, which shows from {} to {}",
                    show(at),
                    clip.id,
                    span.0,
                    span.1
                ))
                .at("keys"));
            }
            let value = props::key_value(&path, &(&key.value).into())
                .map_err(|error| ToolError::from(error).at("keys"))?;
            let interpolation = match key.ease.unwrap_or(Ease::Linear) {
                Ease::Linear => Interpolation::Linear,
                Ease::Hold => Interpolation::Hold,
                Ease::EaseIn => Interpolation::EaseIn,
                Ease::EaseOut => Interpolation::EaseOut,
                Ease::EaseInOut => Interpolation::EaseInOut,
            };
            self.op(Operation::SetKeyframe {
                clip: clip.id,
                path: path.clone(),
                time,
                value,
                interpolation,
            })?;
        }
        Ok(())
    }

    fn clear_keyframes(&mut self, clip: &Clip, path: &PropertyPath) -> Result<()> {
        let keys = clip.keyframes.get(path).map(|track| track.keys());
        let times: Vec<Ticks> = keys.into_iter().flatten().map(|key| key.time).collect();
        for time in times {
            self.op(Operation::RemoveKeyframe {
                clip: clip.id,
                path: path.clone(),
                time,
            })?;
        }
        Ok(())
    }

    fn style_captions(&mut self, cues: &[Id], changes: &[Change]) -> Result<()> {
        some(changes, "changes")?;
        let styles: HashMap<Id, CaptionStyle> = {
            let captions = &self.project().captions;
            let sets = captions.sets.iter().flat_map(|set| &set.cues);
            let all = captions.cues.iter().chain(sets);
            all.map(|cue| (cue.id, cue.style.clone().unwrap_or_default()))
                .collect()
        };
        if cues.is_empty() {
            return Err(ToolError::not_now("there are no captions"));
        }
        for cue in cues {
            let style = styles.get(cue).cloned().unwrap_or_default();
            let style = changed_style(&style, changes)?;
            self.op(Operation::StyleCues {
                cues: vec![*cue],
                style: Some(style),
            })?;
        }
        Ok(())
    }

    fn canvas(
        &mut self,
        size: (Option<u32>, Option<u32>),
        fps: Option<f64>,
        aspect: Option<&str>,
    ) -> Result<()> {
        if let Some(aspect) = aspect {
            listed_aspect(aspect)?;
            self.act(None, |state| state.set_aspect(aspect, None))?;
        }
        let now = self.project().canvas.clone();
        let fps = fps.map(frame_rate).transpose()?;
        let (width, height) = (size.0.unwrap_or(now.width), size.1.unwrap_or(now.height));
        if (width, height) != (now.width, now.height) || fps.is_some() {
            self.act(None, |state| state.set_canvas(width, height, fps))?;
        }
        Ok(())
    }
}

type Registries = reframe_session::schema::RegistriesJson;

fn listed_aspect(aspect: &str) -> Result<()> {
    listed("aspect", aspect, "aspect", |r| {
        r.aspect_presets.iter().map(|a| a.id.clone()).collect()
    })
}

/// Refuses a name that the catalogue does not have, with the closest ones it has.
fn listed(
    what: &str,
    given: &str,
    field: &str,
    names: impl FnOnce(&Registries) -> Vec<String>,
) -> Result<()> {
    let names = names(registries::registries());
    if names.iter().any(|name| name == given) {
        return Ok(());
    }
    Err(ToolError::unknown(what, given, names).at(field))
}

fn listed_or(
    error: ToolError,
    what: &str,
    given: Option<&str>,
    field: &str,
    names: impl FnOnce(&Registries) -> Vec<String>,
) -> ToolError {
    let unknown = given.map(|given| listed(what, given, field, names));
    unknown.and_then(Result::err).unwrap_or(error)
}

fn some<T>(items: &[T], field: &str) -> Result<()> {
    if items.is_empty() || items.len() > MAX_ITEMS {
        let reason = format!("`{field}` needs 1 to {MAX_ITEMS} entries");
        return Err(ToolError::invalid(reason).at(field));
    }
    Ok(())
}

fn missing(what: &str, id: Id, mut known: Vec<Id>) -> ToolError {
    known.sort_by_key(|other| other.0.abs_diff(id.0));
    let near = known.iter().take(8).map(Id::to_string);
    ToolError {
        choices: near.collect(),
        ..ToolError::new(Code::NotFound, format!("there is no {what} {id}"))
    }
}

fn clip_ids(project: &Project) -> Vec<Id> {
    let clips = project
        .timeline
        .tracks()
        .flat_map(|(track, _)| &track.clips);
    clips.map(|clip| clip.id).collect()
}

fn caption_ids(project: &Project) -> Vec<Id> {
    let sets = project.captions.sets.iter().flat_map(|set| &set.cues);
    let cues = project.captions.cues.iter().chain(sets);
    cues.map(|cue| cue.id).collect()
}

/// A cut has to leave something on both sides.
fn inside(clip: &Clip, at: Ticks) -> Result<()> {
    let end = Ticks(clip.start.0 + clip.duration.0);
    if clip.start < at && at < end {
        return Ok(());
    }
    Err(ToolError::invalid(format!(
        "{} is not inside clip {}, which shows from {} to {}",
        show(at),
        clip.id,
        show(clip.start),
        show(end)
    ))
    .at("at"))
}

fn animated(property: &str) -> Result<PropertyPath> {
    PropertyPath::from_str(property).map_err(|_| {
        let known = PropertyPath::fixed()
            .into_iter()
            .map(|path| path.to_string());
        ToolError::unknown("property that can move over time", property, known).at("property")
    })
}

fn rgba(text: &str, field: &str) -> Result<Rgba> {
    Rgba::from_str(text).map_err(|_| {
        ToolError::invalid("a colour is written #rrggbb or #rrggbbaa".to_owned()).at(field)
    })
}

fn points(given: Option<&[Point]>) -> Vec<CurvePoint> {
    let points = given.unwrap_or_default().iter();
    points.map(|p| CurvePoint { x: p.x, y: p.y }).collect()
}

/// 29.97 means 30000/1001, as every editor writes it.
fn frame_rate(fps: f64) -> Result<FrameRate> {
    let whole = [24, 25, 30, 48, 50, 60, 120].map(|n| (n, 1));
    let film = [(24_000, 1001), (30_000, 1001), (60_000, 1001)];
    let mut rates = whole.into_iter().chain(film);
    let rate = rates.find(|(num, den)| (f64::from(*num) / f64::from(*den) - fps).abs() < 0.005);
    let (num, den) = rate.ok_or_else(|| {
        let reason =
            "frames per second must be 23.976, 24, 25, 29.97, 30, 48, 50, 59.94, 60 or 120";
        ToolError::invalid(reason).at("fps")
    })?;
    FrameRate::new(num, den).map_err(|error| ToolError::invalid(error.to_string()).at("fps"))
}

fn changed_style(style: &CaptionStyle, changes: &[Change]) -> Result<CaptionStyle> {
    let failed = |_| ToolError::new(Code::Failed, "the caption style could not be read");
    let whole = serde_json::to_value(style).map_err(failed)?;
    let mut fields = whole.as_object().cloned().unwrap_or_default();
    for name in ["outline_color", "highlight_color"] {
        fields.entry(name).or_insert(Value::Null);
    }
    for Change { property, value } in changes {
        let Some(slot) = fields.get_mut(property) else {
            let error = ToolError::unknown("caption property", property, fields.keys());
            return Err(error.at(property));
        };
        *slot = match value {
            Setting::Text(text) if text == "none" => Value::Null,
            other => other.into(),
        };
    }
    let style: CaptionStyle = serde_json::from_value(Value::Object(fields)).map_err(|error| {
        ToolError::invalid(format!("not a caption style: {error}")).at("changes")
    })?;
    Ok(style)
}

/// The fields that are there.
fn given(all: Value) -> Map<String, Value> {
    match all {
        Value::Object(all) => all.into_iter().filter(|(_, v)| !v.is_null()).collect(),
        _ => Map::new(),
    }
}
