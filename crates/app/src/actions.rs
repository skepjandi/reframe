//! The editing actions: everything the UI can do to the project, as methods on [`EditorState`].
//! Each builds core `Operation`s (one undo step per action), applies them through
//! [`EditorState::apply`] and returns an [`Outcome`]; every refusal is a typed [`AppError`] with a
//! readable message. Nothing here panics on input.

use std::collections::BTreeMap;
use std::str::FromStr;

use reframe_core::camera;
use reframe_core::caption::{CaptionStyle, Captions, Cue};
use reframe_core::caption_io::{self, CaptionFormat};
use reframe_core::color::Rgba;
use reframe_core::effects::ParamValue;
use reframe_core::keyframe::Interpolation;
use reframe_core::op::{AnimationSlot, Edge, TrackSwitch};
use reframe_core::property::PropertyPath;
use reframe_core::visual::{Animation, ChromaKey, Filter, Mask, Transition};
use reframe_core::{
    AspectPreset, AssetKind, Background, Canvas, Clip, ClipKind, FrameRate, Id, Operation,
    TICKS_PER_SECOND, Ticks, TrackKind,
};
use reframe_engine::TransitionKind;
use reframe_fx::{effects, filters};
use reframe_render::anim::{IN_OUT, LOOPS};
use serde_json::{Value, json};

use crate::error::{AppError, Result};
use crate::export_job::size_for_short_side;
use crate::props;
use crate::registries::{DEFAULT_TRANSITION_SECS, aspect_from_id};
use crate::state::EditorState;
use crate::text::content_from_preset;

/// What an action reports besides success.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outcome {
    /// Ids the action created.
    pub created: Vec<u64>,
    pub data: Value,
}

impl Outcome {
    pub fn none() -> Outcome {
        Outcome::default()
    }

    pub fn created(ids: &[Id]) -> Outcome {
        Outcome {
            created: ids.iter().map(|i| i.0).collect(),
            data: Value::Null,
        }
    }

    pub fn data(data: Value) -> Outcome {
        Outcome {
            created: Vec::new(),
            data,
        }
    }
}

/// A new text clip is this many seconds long.
pub const TEXT_DURATION: Ticks = Ticks(3 * TICKS_PER_SECOND);
/// A new freeze frame is this many seconds long.
pub const FREEZE_DURATION: Ticks = Ticks(2 * TICKS_PER_SECOND);
/// Text is this fraction of the canvas's shorter side tall by default.
const TEXT_SIZE_FRACTION: f64 = 0.07;

fn secs(value: f64) -> Ticks {
    Ticks((value * TICKS_PER_SECOND as f64).round() as i64)
}

impl EditorState {
    // ------------------------------------------------------------ lookups

    fn clip(&self, id: Id) -> Result<Clip> {
        self.project()
            .timeline
            .clip(id)
            .cloned()
            .ok_or_else(|| AppError::missing(format!("clip {} does not exist", id.0)))
    }

    /// The clips an action works on: the ones named, else the selection.
    fn targets(&self, named: Option<&[Id]>) -> Result<Vec<Id>> {
        let ids: Vec<Id> = match named {
            Some(ids) => ids.to_vec(),
            None => self.selection.clips().to_vec(),
        };
        if ids.is_empty() {
            return Err(AppError::state("select a clip first"));
        }
        for id in &ids {
            self.clip(*id)?;
        }
        Ok(ids)
    }

    fn primary_or(&self, clip: Option<Id>) -> Result<Id> {
        let id = clip
            .or_else(|| self.selection.primary())
            .ok_or_else(|| AppError::state("select a clip first"))?;
        self.clip(id)?;
        Ok(id)
    }

    fn batch(&mut self, mut ops: Vec<Operation>) -> Result<Outcome> {
        let applied = if ops.len() == 1 {
            self.apply(ops.remove(0))?
        } else {
            self.apply(Operation::Batch { ops })?
        };
        Ok(Outcome::created(&applied.created))
    }

    // ------------------------------------------------------------ project

    pub fn rename_project(&mut self, name: &str) -> Result<Outcome> {
        let applied = self.apply_keyed(
            Operation::RenameProject {
                name: name.to_owned(),
            },
            "rename_project",
        )?;
        Ok(Outcome::created(&applied.created))
    }

    pub fn set_canvas(
        &mut self,
        width: u32,
        height: u32,
        fps: Option<FrameRate>,
    ) -> Result<Outcome> {
        let old = self.project().canvas.clone();
        let canvas = Canvas {
            width,
            height,
            frame_rate: fps.unwrap_or(old.frame_rate),
            background: old.background,
        };
        self.batch(vec![Operation::SetCanvas { canvas }])
    }

    /// Sets the canvas to a named aspect preset at `long_side` pixels on its longer side
    /// (default: the current canvas's longer side, so switching ratio keeps the resolution).
    pub fn set_aspect(&mut self, preset: &str, long_side: Option<u32>) -> Result<Outcome> {
        let preset: AspectPreset = aspect_from_id(preset)
            .ok_or_else(|| AppError::missing(format!("there is no aspect preset {preset:?}")))?;
        let current = &self.project().canvas;
        let long_side = long_side.unwrap_or_else(|| current.width.max(current.height));
        let (width, height) = preset.size_for_long_side(long_side)?;
        self.set_canvas(width, height, None)
    }

    pub fn set_background(&mut self, background: Background) -> Result<Outcome> {
        self.batch(vec![Operation::SetBackground { background }])
    }

    pub fn set_magnet(&mut self, on: bool) -> Result<Outcome> {
        self.batch(vec![Operation::SetMagnet { on }])
    }

    // ------------------------------------------------------------ assets

    pub fn remove_asset(&mut self, asset: Id) -> Result<Outcome> {
        self.batch(vec![Operation::RemoveAsset { asset }])
    }

    /// Imports one generated starter-pack file through the same validated, undoable path as
    /// ordinary media. Templates are data files, not media imports.
    pub fn import_bundled(&mut self, key: &str) -> Result<Outcome> {
        let (path, kind) = crate::bundled::asset_path(key)
            .ok_or_else(|| AppError::missing(format!("there is no bundled asset {key:?}")))?;
        if kind == "template" {
            return Err(AppError::invalid(
                "a template is project data, not a media asset",
            ));
        }
        let report = self.import_media(&[path])?;
        if let Some((_, message)) = report.failed.first() {
            return Err(AppError::state(message.clone()));
        }
        Ok(Outcome::created(&report.imported))
    }

    // ------------------------------------------------------------ tracks

    pub fn add_track(&mut self, kind: TrackKind, index: Option<usize>) -> Result<Outcome> {
        if kind == TrackKind::Main {
            return Err(AppError::invalid("the main track always exists"));
        }
        self.batch(vec![Operation::AddTrack { kind, index }])
    }

    pub fn remove_track(&mut self, track: Id) -> Result<Outcome> {
        self.batch(vec![Operation::RemoveTrack { track }])
    }

    pub fn reorder_track(&mut self, track: Id, index: usize) -> Result<Outcome> {
        self.batch(vec![Operation::ReorderTrack { track, index }])
    }

    pub fn set_track_switch(
        &mut self,
        track: Id,
        switch: TrackSwitch,
        on: bool,
    ) -> Result<Outcome> {
        self.batch(vec![Operation::SetTrackSwitch { track, switch, on }])
    }

    /// The first track of `kind` where `[start, start + duration)` is free, if any.
    fn free_track(&self, kind: TrackKind, start: Ticks, duration: Ticks) -> Option<Id> {
        let timeline = &self.project().timeline;
        let end = start.0.saturating_add(duration.0);
        let tracks: Vec<&reframe_core::Track> = match kind {
            TrackKind::Main => vec![&timeline.main],
            TrackKind::Overlay => timeline.overlay.iter().collect(),
            TrackKind::Audio => timeline.audio.iter().collect(),
        };
        tracks
            .into_iter()
            .find(|t| {
                t.clips
                    .iter()
                    .all(|c| c.end().map_or(true, |e| e <= start) || c.start.0 >= end)
            })
            .map(|t| t.id)
    }

    // ------------------------------------------------------------ placing clips

    /// Puts an imported asset on the timeline: video and images on the main track (or the given
    /// track), sounds on an audio track (a free one, else a new one), at `start` (default the
    /// playhead).
    pub fn add_to_timeline(
        &mut self,
        asset: Id,
        track: Option<Id>,
        start: Option<Ticks>,
    ) -> Result<Outcome> {
        let info = self
            .assets
            .get(asset)
            .cloned()
            .ok_or_else(|| AppError::missing(format!("asset {} does not exist", asset.0)))?;
        if info.missing {
            return Err(AppError::state(format!(
                "{} is missing from the project's media folder",
                info.name
            )));
        }
        if let Some(error) = &info.error {
            return Err(AppError::state(format!(
                "{} cannot be read: {error}",
                info.name
            )));
        }
        let start = start.unwrap_or(self.playhead);
        if start < Ticks::ZERO {
            return Err(AppError::invalid("a clip cannot start before 0"));
        }
        let duration = info.default_duration();
        if duration <= Ticks::ZERO {
            return Err(AppError::state(format!("{} has no length", info.name)));
        }
        let kind = ClipKind::Media { asset };
        match info.kind {
            AssetKind::Lut => Err(AppError::invalid(
                "a LUT is applied to a clip's color settings, it is not placed on the timeline",
            )),
            AssetKind::Video | AssetKind::Image => {
                let track = track.unwrap_or(self.project().timeline.main.id);
                self.batch(vec![Operation::AddClip {
                    track,
                    kind,
                    start,
                    duration,
                    trim_in: Ticks::ZERO,
                }])
            }
            AssetKind::Audio => {
                if let Some(track) =
                    track.or_else(|| self.free_track(TrackKind::Audio, start, duration))
                {
                    return self.batch(vec![Operation::AddClip {
                        track,
                        kind,
                        start,
                        duration,
                        trim_in: Ticks::ZERO,
                    }]);
                }
                let new_track = Id(self.project().next_id());
                self.batch(vec![
                    Operation::AddTrack {
                        kind: TrackKind::Audio,
                        index: None,
                    },
                    Operation::AddClip {
                        track: new_track,
                        kind,
                        start,
                        duration,
                        trim_in: Ticks::ZERO,
                    },
                ])
            }
        }
    }

    /// An overlay track where the span is free (the topmost such track), else a new one on top
    /// created inside the same batch. Returns the track id and the ops that must run first.
    fn overlay_for(
        &self,
        start: Ticks,
        duration: Ticks,
        track: Option<Id>,
    ) -> (Id, Vec<Operation>) {
        if let Some(track) = track {
            return (track, Vec::new());
        }
        if let Some(free) = self.free_track(TrackKind::Overlay, start, duration) {
            return (free, Vec::new());
        }
        (
            Id(self.project().next_id()),
            vec![Operation::AddTrack {
                kind: TrackKind::Overlay,
                index: Some(0),
            }],
        )
    }

    pub fn add_text(
        &mut self,
        text: &str,
        preset: Option<&str>,
        track: Option<Id>,
        start: Option<Ticks>,
        duration: Option<Ticks>,
    ) -> Result<Outcome> {
        let canvas = &self.project().canvas;
        let size = (f64::from(canvas.width.min(canvas.height)) * TEXT_SIZE_FRACTION).round();
        let content = content_from_preset(text, preset, size)?;
        let start = start.unwrap_or(self.playhead);
        let duration = duration.unwrap_or(TEXT_DURATION);
        let (track, mut ops) = self.overlay_for(start, duration, track);
        ops.push(Operation::AddText {
            track,
            content,
            start,
            duration,
        });
        self.batch(ops)
    }

    pub fn add_sticker(
        &mut self,
        asset: Id,
        track: Option<Id>,
        start: Option<Ticks>,
        duration: Option<Ticks>,
    ) -> Result<Outcome> {
        let info = self
            .assets
            .get(asset)
            .cloned()
            .ok_or_else(|| AppError::missing(format!("asset {} does not exist", asset.0)))?;
        if !matches!(info.kind, AssetKind::Image | AssetKind::Video) {
            return Err(AppError::invalid("a sticker is an image or a video"));
        }
        let start = start.unwrap_or(self.playhead);
        let duration = duration.unwrap_or_else(|| info.default_duration());
        let (track, mut ops) = self.overlay_for(start, duration, track);
        ops.push(Operation::AddSticker {
            track,
            asset,
            start,
            duration,
        });
        self.batch(ops)
    }

    // ------------------------------------------------------------ cutting

    /// Cuts at the playhead: the selected clips under it, else every clip under it. One undo
    /// step. The playhead must be strictly inside each clip.
    pub fn split_at_playhead(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let at = self.playhead;
        let candidates: Vec<Id> = match clip {
            Some(c) => {
                self.clip(c)?;
                vec![c]
            }
            None if !self.selection.is_empty() => self.selection.clips().to_vec(),
            None => self
                .project()
                .timeline
                .tracks()
                .flat_map(|(t, _)| t.clips.iter().map(|c| c.id))
                .collect(),
        };
        let ops: Vec<Operation> = candidates
            .into_iter()
            .filter(|id| {
                self.project()
                    .timeline
                    .clip(*id)
                    .is_some_and(|c| c.start < at && c.end().is_ok_and(|e| at < e))
            })
            .map(|clip| Operation::SplitClip { clip, at })
            .collect();
        if ops.is_empty() {
            return Err(AppError::state(
                "there is no clip under the playhead to split",
            ));
        }
        self.batch(ops)
    }

    pub fn delete_clips(&mut self, clips: Option<&[Id]>, ripple: bool) -> Result<Outcome> {
        let ids = self.targets(clips)?;
        let ops = ids
            .into_iter()
            .map(|clip| Operation::DeleteClip { clip, ripple })
            .collect();
        self.batch(ops)
    }

    pub fn duplicate_clips(&mut self, clips: Option<&[Id]>) -> Result<Outcome> {
        let ids = self.targets(clips)?;
        let ops = ids
            .into_iter()
            .map(|clip| Operation::DuplicateClip {
                clip,
                track: None,
                start: None,
            })
            .collect();
        self.batch(ops)
    }

    /// Moves one edge of a clip by `delta` ticks (positive is later). With `snap` the edge is
    /// pulled to a nearby clip edge, marker or the playhead first.
    pub fn trim_clip(
        &mut self,
        clip: Id,
        edge: Edge,
        delta: Ticks,
        ripple: bool,
        snap: bool,
    ) -> Result<Outcome> {
        let c = self.clip(clip)?;
        let mut delta = delta;
        if snap && self.snapping {
            let end = c.end()?;
            let edge_time = match edge {
                Edge::Head => c.start,
                Edge::Tail => end,
            };
            let wanted = edge_time.checked_add(delta)?;
            let snapped = self.snapped(wanted, &[clip]);
            delta = Ticks(snapped.0 - edge_time.0);
        }
        self.batch(vec![Operation::TrimClip {
            clip,
            edge,
            delta,
            ripple,
        }])
    }

    /// Moves a clip to `start` on `track` (default its own). With `snap` either edge is pulled
    /// to a nearby target.
    pub fn move_clip(
        &mut self,
        clip: Id,
        track: Option<Id>,
        start: Ticks,
        snap: bool,
    ) -> Result<Outcome> {
        let c = self.clip(clip)?;
        let mut start = start;
        if snap && self.snapping {
            let shift = reframe_core::snap::snap_span(
                &self.project().timeline,
                start,
                c.duration,
                self.snap_tolerance(),
                &self.snap_extras(),
                &[clip],
            );
            if let Some(shift) = shift {
                start = start.checked_add(shift)?;
            }
        }
        let track = match track {
            Some(t) => t,
            None => self
                .project()
                .timeline
                .find_clip(clip)
                .map(|l| l.track)
                .ok_or_else(|| AppError::missing(format!("clip {} does not exist", clip.0)))?,
        };
        self.batch(vec![Operation::MoveClip { clip, track, start }])
    }

    // ------------------------------------------------------------ properties and keyframes

    /// Sets a property by path (see the wiki for the list). On a keyframed property inside the
    /// clip the value becomes a keyframe at the playhead instead. Edits of the same property in a
    /// row merge into one undo step.
    pub fn set_property(&mut self, clip: Option<Id>, path: &str, value: &Value) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        if let Ok(parsed) = PropertyPath::from_str(path)
            && c.keyframes.contains_key(&parsed)
            && let Some(at) = self.playhead_in(&c)
        {
            let number = value
                .as_f64()
                .filter(|v| v.is_finite())
                .ok_or_else(|| AppError::invalid(format!("{path} needs a number")))?;
            let interpolation = c
                .keyframes
                .get(&parsed)
                .and_then(|t| t.keys().iter().find(|k| k.time == at))
                .map_or(Interpolation::Linear, |k| k.interpolation);
            let applied = self.apply_keyed(
                Operation::SetKeyframe {
                    clip: id,
                    path: parsed,
                    time: at,
                    value: number,
                    interpolation,
                },
                &format!("prop:{}:{path}", id.0),
            )?;
            return Ok(Outcome::created(&applied.created));
        }
        let op = props::set_operation(self.project(), id, path, value)?;
        let applied = self.apply_keyed(op, &format!("prop:{}:{path}", id.0))?;
        Ok(Outcome::created(&applied.created))
    }

    /// Reads a property (sampling keyframes at the playhead).
    pub fn get_property(&self, clip: Option<Id>, path: &str) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        let at = self.playhead_in(&c);
        Ok(Outcome::data(props::get(&c, path, at)?))
    }

    /// Adds a keyframe of `path` at the playhead; `value` defaults to the current value.
    pub fn set_keyframe(
        &mut self,
        clip: Option<Id>,
        path: &str,
        value: Option<f64>,
        interpolation: Option<Interpolation>,
    ) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        let parsed = PropertyPath::from_str(path).map_err(|e| AppError::invalid(e.to_string()))?;
        let at = self.playhead_in(&c).ok_or_else(|| {
            AppError::state("move the playhead inside the clip to add a keyframe")
        })?;
        let value = match value {
            Some(v) => v,
            None => props::get(&c, path, Some(at))?
                .as_f64()
                .ok_or_else(|| AppError::invalid(format!("{path} cannot be keyframed")))?,
        };
        let applied = self.apply(Operation::SetKeyframe {
            clip: id,
            path: parsed,
            time: at,
            value,
            interpolation: interpolation.unwrap_or(Interpolation::Linear),
        })?;
        Ok(Outcome::created(&applied.created))
    }

    /// Removes the keyframe of `path` at the playhead.
    pub fn remove_keyframe(&mut self, clip: Option<Id>, path: &str) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        let parsed = PropertyPath::from_str(path).map_err(|e| AppError::invalid(e.to_string()))?;
        let at = self
            .playhead_in(&c)
            .ok_or_else(|| AppError::state("move the playhead onto the keyframe to remove it"))?;
        let exists = c
            .keyframes
            .get(&parsed)
            .is_some_and(|t| t.keys().iter().any(|k| k.time == at));
        if !exists {
            return Err(AppError::missing(format!(
                "{path} has no keyframe at the playhead"
            )));
        }
        self.batch(vec![Operation::RemoveKeyframe {
            clip: id,
            path: parsed,
            time: at,
        }])
    }

    /// Adds the keyframe if there is none at the playhead, else removes it.
    pub fn toggle_keyframe(&mut self, clip: Option<Id>, path: &str) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        let parsed = PropertyPath::from_str(path).map_err(|e| AppError::invalid(e.to_string()))?;
        let here = self.playhead_in(&c).is_some_and(|at| {
            c.keyframes
                .get(&parsed)
                .is_some_and(|t| t.keys().iter().any(|k| k.time == at))
        });
        if here {
            self.remove_keyframe(Some(id), path)
        } else {
            self.set_keyframe(Some(id), path, None, None)
        }
    }

    // ------------------------------------------------------------ looks

    pub fn apply_filter(
        &mut self,
        clip: Option<Id>,
        filter: &str,
        intensity: Option<f64>,
    ) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        if filters::get(filter).is_none() {
            return Err(AppError::missing(format!("there is no filter {filter:?}")));
        }
        self.batch(vec![Operation::SetFilter {
            clip: id,
            filter: Some(Filter {
                id: filter.to_owned(),
                intensity: intensity.unwrap_or(1.0),
            }),
        }])
    }

    pub fn remove_filter(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::SetFilter {
            clip: id,
            filter: None,
        }])
    }

    pub fn add_effect(
        &mut self,
        clip: Option<Id>,
        effect: &str,
        params: BTreeMap<String, ParamValue>,
    ) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let def = effects::get(effect)
            .ok_or_else(|| AppError::missing(format!("there is no effect {effect:?}")))?;
        for (name, value) in &params {
            let spec =
                def.params.iter().find(|p| p.name == name).ok_or_else(|| {
                    AppError::missing(format!("{effect} has no parameter {name:?}"))
                })?;
            if let Some(v) = value.as_f64() {
                spec.validate(v)
                    .map_err(|e| AppError::invalid(e.to_string()))?;
            }
        }
        self.batch(vec![Operation::AddEffect {
            clip: id,
            id: effect.to_owned(),
            params,
            index: None,
        }])
    }

    pub fn remove_effect(&mut self, clip: Option<Id>, uid: Id) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::RemoveEffect { clip: id, uid }])
    }

    pub fn reorder_effect(&mut self, clip: Option<Id>, uid: Id, index: usize) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::ReorderEffect {
            clip: id,
            uid,
            index,
        }])
    }

    /// Sets a transition on a clip's head or tail edge. `duration` defaults to half a second,
    /// shortened to fit a clip shorter than that.
    pub fn set_transition(
        &mut self,
        clip: Option<Id>,
        edge: Edge,
        kind: &str,
        duration: Option<Ticks>,
    ) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        if !TransitionKind::catalog().iter().any(|k| k.name() == kind) {
            return Err(AppError::missing(format!(
                "there is no transition {kind:?}"
            )));
        }
        let default = secs(DEFAULT_TRANSITION_SECS).min(Ticks(c.duration.0 / 2));
        self.batch(vec![Operation::SetTransition {
            clip: id,
            edge,
            transition: Some(Transition {
                kind: kind.to_owned(),
                duration: duration.unwrap_or(default),
                ease: Interpolation::Linear,
            }),
        }])
    }

    pub fn remove_transition(&mut self, clip: Option<Id>, edge: Edge) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::SetTransition {
            clip: id,
            edge,
            transition: None,
        }])
    }

    pub fn set_animation(
        &mut self,
        clip: Option<Id>,
        slot: AnimationSlot,
        animation: &str,
        duration: Option<Ticks>,
    ) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        let known = match slot {
            AnimationSlot::In | AnimationSlot::Out => IN_OUT.contains(&animation),
            AnimationSlot::Loop => LOOPS.contains(&animation),
        };
        if !known {
            return Err(AppError::missing(format!(
                "there is no {slot:?} animation {animation:?}"
            )));
        }
        let default = secs(0.5).min(c.duration);
        self.batch(vec![Operation::SetAnimation {
            clip: id,
            slot,
            animation: Some(Animation {
                id: animation.to_owned(),
                duration: duration.unwrap_or(default),
            }),
        }])
    }

    pub fn remove_animation(&mut self, clip: Option<Id>, slot: AnimationSlot) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::SetAnimation {
            clip: id,
            slot,
            animation: None,
        }])
    }

    pub fn set_camera_move(&mut self, clip: Option<Id>, preset: &str) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        let ops =
            camera::expand(&c, &self.project().canvas, preset).map_err(|error| match error {
                camera::CameraError::Unknown(name) => {
                    AppError::missing(format!("there is no camera preset {name:?}"))
                }
                other => AppError::invalid(other.to_string()),
            })?;
        self.batch(ops)
    }

    pub fn remove_camera_move(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        let ops = camera::clear(&c);
        if ops.is_empty() {
            return Ok(Outcome::none());
        }
        self.batch(ops)
    }

    pub fn set_mask(&mut self, clip: Option<Id>, shape: &str) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let shape = props::mask_shape_from_name(shape)?;
        self.batch(vec![Operation::SetMask {
            clip: id,
            mask: Some(Mask::new(shape)),
        }])
    }

    pub fn remove_mask(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::SetMask {
            clip: id,
            mask: None,
        }])
    }

    pub fn set_chroma_key(
        &mut self,
        clip: Option<Id>,
        color: Option<Rgba>,
        intensity: Option<f64>,
        shadow: Option<f64>,
    ) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::SetChromaKey {
            clip: id,
            chroma_key: Some(ChromaKey {
                color: color.unwrap_or(Rgba::GREEN),
                intensity: intensity.unwrap_or(40.0),
                shadow: shadow.unwrap_or(0.0),
            }),
        }])
    }

    pub fn remove_chroma_key(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::SetChromaKey {
            clip: id,
            chroma_key: None,
        }])
    }

    // ------------------------------------------------------------ speed, freeze, audio

    pub fn set_speed(&mut self, clip: Option<Id>, rate: f64) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.set_property(Some(id), "speed", &json!(rate))
    }

    pub fn reverse(&mut self, clip: Option<Id>, on: bool) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::Reverse {
            clip: id,
            reverse: on,
        }])
    }

    /// Holds the picture at the playhead for `duration` (default 2 s), splitting the clip there.
    pub fn freeze_frame(&mut self, clip: Option<Id>, duration: Option<Ticks>) -> Result<Outcome> {
        let at = self.playhead;
        let id = match clip {
            Some(c) => c,
            None => self
                .selection
                .primary()
                .or_else(|| self.clip_at(at))
                .ok_or_else(|| AppError::state("there is no clip under the playhead"))?,
        };
        self.clip(id)?;
        self.batch(vec![Operation::Freeze {
            clip: id,
            at,
            duration: duration.unwrap_or(FREEZE_DURATION),
        }])
    }

    /// The first clip on the main track (then overlays) that contains time `t`.
    fn clip_at(&self, t: Ticks) -> Option<Id> {
        let timeline = &self.project().timeline;
        std::iter::once(&timeline.main)
            .chain(timeline.overlay.iter())
            .flat_map(|track| track.clips.iter())
            .find(|c| c.start <= t && c.end().is_ok_and(|e| t < e))
            .map(|c| c.id)
    }

    pub fn extract_audio(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::ExtractAudio {
            clip: id,
            track: None,
        }])
    }

    // ------------------------------------------------------------ markers

    pub fn add_marker(
        &mut self,
        label: &str,
        time: Option<Ticks>,
        color: Option<Rgba>,
    ) -> Result<Outcome> {
        self.batch(vec![Operation::AddMarker {
            time: time.unwrap_or(self.playhead),
            label: label.to_owned(),
            color: color.unwrap_or(Rgba::GREEN),
        }])
    }

    pub fn move_marker(&mut self, marker: Id, time: Ticks) -> Result<Outcome> {
        self.batch(vec![Operation::MoveMarker { marker, time }])
    }

    pub fn remove_marker(&mut self, marker: Id) -> Result<Outcome> {
        self.batch(vec![Operation::RemoveMarker { marker }])
    }

    // ------------------------------------------------------------ captions

    /// Imports captions; `lane` assigns a stacked track and `language` tags it without translation.
    pub fn import_captions(
        &mut self,
        text: &str,
        format: &str,
        replace: bool,
        lane: u8,
        language: Option<&str>,
    ) -> Result<Outcome> {
        let format = CaptionFormat::from_name(format)
            .ok_or_else(|| AppError::missing(format!("there is no caption format {format:?}")))?;
        if lane >= reframe_core::caption::MAX_LANES {
            return Err(AppError::invalid("caption lane is out of range"));
        }
        let mut captions = caption_io::parse(format, text)?;
        let count = captions.cues.len();
        for cue in &mut captions.cues {
            cue.lane = lane;
            cue.language = language.map(str::to_owned);
            if lane > 0 && cue.style.is_none() {
                cue.style = Some(CaptionStyle {
                    size: 32.0,
                    color: Rgba {
                        r: 185,
                        g: 220,
                        b: 255,
                        a: 255,
                    },
                    ..CaptionStyle::default()
                });
            }
        }
        let mut outcome = self.batch(vec![Operation::ImportCaptions {
            cues: captions.cues,
            replace,
        }])?;
        outcome.data = json!({ "cues": count });
        Ok(outcome)
    }
    /// Adds a caption cue with optional timing and lane metadata.
    pub fn add_cue(
        &mut self,
        text: &str,
        start: Option<Ticks>,
        end: Option<Ticks>,
        lane: u8,
        language: Option<&str>,
    ) -> Result<Outcome> {
        if lane >= reframe_core::caption::MAX_LANES {
            return Err(AppError::invalid("caption lane is out of range"));
        }
        let start = start.unwrap_or(self.playhead);
        let end = end.unwrap_or(Ticks(start.0.saturating_add(2 * TICKS_PER_SECOND)));
        let mut cue = Cue::new(start, end, text);
        cue.lane = lane;
        cue.language = language.map(str::to_owned);
        if lane > 0 {
            cue.style = Some(CaptionStyle {
                size: 32.0,
                color: Rgba {
                    r: 185,
                    g: 220,
                    b: 255,
                    a: 255,
                },
                ..CaptionStyle::default()
            });
        }
        self.batch(vec![Operation::AddCue { cue }])
    }

    pub fn update_cue(
        &mut self,
        id: Id,
        text: Option<&str>,
        start: Option<Ticks>,
        end: Option<Ticks>,
    ) -> Result<Outcome> {
        let mut cue = self
            .project()
            .captions
            .cues
            .iter()
            .find(|cue| cue.id == id)
            .cloned()
            .ok_or_else(|| AppError::missing(format!("caption cue {id:?} does not exist")))?;
        if let Some(text) = text {
            cue.text = text.to_owned();
        }
        if let Some(start) = start {
            cue.start = start;
        }
        if let Some(end) = end {
            cue.end = end;
        }
        self.batch(vec![Operation::UpdateCue { cue }])
    }

    pub fn remove_cue(&mut self, cue: Id) -> Result<Outcome> {
        self.batch(vec![Operation::RemoveCue { cue }])
    }

    pub fn split_cue(&mut self, cue: Id, at: Option<Ticks>) -> Result<Outcome> {
        self.batch(vec![Operation::SplitCue {
            cue,
            at: at.unwrap_or(self.playhead),
        }])
    }

    pub fn merge_cues(&mut self, cue: Id) -> Result<Outcome> {
        let cues = &self.project().captions.cues;
        let index = cues
            .iter()
            .position(|item| item.id == cue)
            .ok_or_else(|| AppError::missing(format!("caption cue {cue:?} does not exist")))?;
        let second = cues
            .get(index + 1)
            .ok_or_else(|| AppError::state("there is no next caption cue to merge"))?
            .id;
        self.batch(vec![Operation::MergeCues { first: cue, second }])
    }

    pub fn style_cues(
        &mut self,
        cues: Option<&[Id]>,
        style: Option<CaptionStyle>,
    ) -> Result<Outcome> {
        let ids = cues.map_or_else(
            || {
                self.project()
                    .captions
                    .cues
                    .iter()
                    .map(|cue| cue.id)
                    .collect()
            },
            ToOwned::to_owned,
        );
        if ids.is_empty() {
            return Err(AppError::state("there are no caption cues"));
        }
        self.batch(vec![Operation::StyleCues { cues: ids, style }])
    }

    /// The project's captions in `format`, optionally restricted to one stacked lane.
    pub fn export_captions(&self, format: &str, lane: Option<u8>) -> Result<Outcome> {
        let format = CaptionFormat::from_name(format)
            .ok_or_else(|| AppError::missing(format!("there is no caption format {format:?}")))?;
        let cues: Vec<Cue> = self
            .project()
            .captions
            .cues
            .iter()
            .filter(|cue| lane.is_none_or(|lane| cue.lane == lane))
            .cloned()
            .collect();
        if cues.is_empty() {
            return Err(AppError::state("the selected caption lane has no captions"));
        }
        let text = caption_io::write(format, &Captions { cues });
        Ok(Outcome::data(
            json!({ "format": format.extension(), "text": text }),
        ))
    }


    /// Saves partial teleprompter settings as one undoable project operation.
    pub fn set_teleprompter(
        &mut self,
        script: Option<&str>,
        speed: Option<u32>,
        font_size: Option<f64>,
        mirror: Option<bool>,
        countdown: Option<Ticks>,
    ) -> Result<Outcome> {
        let mut prompter = self.project().teleprompter.clone();
        if let Some(script) = script {
            prompter.script = script.to_owned();
        }
        if let Some(speed) = speed {
            prompter.speed = speed;
        }
        if let Some(font_size) = font_size {
            prompter.font_size = font_size;
        }
        if let Some(mirror) = mirror {
            prompter.mirror = mirror;
        }
        if let Some(countdown) = countdown {
            prompter.countdown = countdown;
        }
        let applied = self.apply_keyed(
            Operation::SetTeleprompter {
                teleprompter: prompter,
            },
            "teleprompter",
        )?;
        Ok(Outcome::created(&applied.created))
    }

    pub fn remove_all_captions(&mut self) -> Result<Outcome> {
        let ids: Vec<Id> = self.project().captions.cues.iter().map(|c| c.id).collect();
        if ids.is_empty() {
            return Err(AppError::state("the project has no captions"));
        }
        self.batch(
            ids.into_iter()
                .map(|cue| Operation::RemoveCue { cue })
                .collect(),
        )
    }

    /// The output size an export at `short_side` would have.
    pub fn export_size(&self, short_side: u32) -> Result<(u32, u32)> {
        let canvas = &self.project().canvas;
        size_for_short_side(canvas.width, canvas.height, short_side)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_helpers() {
        assert_eq!(Outcome::none(), Outcome::default());
        assert_eq!(Outcome::created(&[Id(3), Id(4)]).created, [3, 4]);
        assert_eq!(Outcome::data(json!(1)).data, json!(1));
    }

    #[test]
    fn secs_rounds_to_ticks() {
        assert_eq!(secs(1.0), Ticks(TICKS_PER_SECOND));
        assert_eq!(secs(0.5), Ticks(TICKS_PER_SECOND / 2));
    }

    #[test]
    fn rejected_action_keeps_project_unchanged_and_error_typed() {
        let mut state = EditorState::with_audio(crate::audio_engine::silent_factory());
        let before = state.project().clone();

        let error = state
            .add_track(TrackKind::Main, None)
            .expect_err("the main track is permanent");
        assert!(matches!(error, AppError::Invalid(_)));
        assert_eq!(*state.project(), before);

        let error = state
            .set_aspect("not-an-aspect", None)
            .expect_err("unknown aspect");
        assert!(matches!(error, AppError::NotFound(_)));
        assert_eq!(*state.project(), before);
    }
}
