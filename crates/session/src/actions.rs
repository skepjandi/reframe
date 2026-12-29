//! The editing actions: everything the UI can do to the project, as methods on [`EditorState`].
//! Each builds core `Operation`s (one undo step per action), applies them through
//! [`EditorState::apply`] and returns an [`Outcome`]; every refusal is a typed [`AppError`] with a
//! readable message. Nothing here panics on input.

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;

use reframe_core::brief::{BriefChange, Who};
use reframe_core::camera::{self, Aim};
use reframe_core::caption::{CaptionStyle, Cue};
use reframe_core::caption_io::{self, CaptionFormat};
use reframe_core::color::Rgba;
use reframe_core::credit::{self, Credit};
use reframe_core::effects::ParamValue;
use reframe_core::graphic::NodeKind;
use reframe_core::graphic::device::{Device, DeviceModel};
use reframe_core::graphic::photo::Photo;
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::{Animation, AnimationPreset, AnimationSlot, IN_OUT, LOOPS, ONCE};
use reframe_core::op::{Edge, TrackSwitch};
use reframe_core::otio::Draw;
use reframe_core::placed::PlacedCue;
use reframe_core::property::PropertyPath;
use reframe_core::visual::{
    Adjustments, ChromaKey, Curves, Filter, HslQualifier, Mask, Transition,
};
use reframe_core::{
    AspectPreset, AssetKind, Background, Canvas, Clip, ClipKind, ColorSettings, FrameRate, Graphic,
    Id, LutColors, Operation, ProjectError, ProjectKind, TICKS_PER_SECOND, Ticks, Track, TrackKind,
};
use reframe_engine::TransitionKind;
use reframe_fx::{effects, filters};
use serde_json::{Value, json};

use crate::error::{AppError, Result};
use crate::export_job::size_for_short_side;
use crate::props;
use crate::registries::{DEFAULT_TRANSITION_SECS, aspect_from_id};
use crate::selection::SelectMode;
use crate::state::EditorState;
use crate::text::content_from_preset;
use crate::timeline_file::TimelineFile;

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

/// Whether nothing of `track` lies in `[start, start + duration)`.
fn is_free(track: &Track, start: Ticks, duration: Ticks) -> bool {
    let end = start.0.saturating_add(duration.0);
    let mut clips = track.clips.iter();
    clips.all(|c| c.end().map_or(true, |e| e <= start) || c.start.0 >= end)
}

/// The names of the fields that differ, so edits of different settings are different undo steps.
fn changed_fields<T: serde::Serialize>(before: &T, after: &T) -> String {
    let (before, after) = (json!(before), json!(after));
    let (Some(old), Some(new)) = (before.as_object(), after.as_object()) else {
        return String::new();
    };
    let names = old.keys().chain(new.keys());
    let changed: std::collections::BTreeSet<&str> = names
        .filter(|name| old.get(*name) != new.get(*name))
        .map(String::as_str)
        .collect();
    changed.into_iter().collect::<Vec<_>>().join(",")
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

    pub(crate) fn clip(&self, id: Id) -> Result<Clip> {
        self.project()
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

    pub(crate) fn primary_or(&self, clip: Option<Id>) -> Result<Id> {
        let id = clip
            .or_else(|| self.selection.primary())
            .ok_or_else(|| AppError::state("select a clip first"))?;
        self.clip(id)?;
        Ok(id)
    }

    /// `ids` without those that the edit of an earlier one reaches anyway, because they are linked.
    /// A clip on the main track stands for its link, since the others are held by it.
    fn one_per_link(&self, ids: &[Id]) -> Vec<Id> {
        let project = self.project();
        if self.alone {
            return ids.to_vec();
        }
        let main = &project.timeline.main.clips;
        let on_main = |id: &Id| main.iter().any(|clip| clip.id == *id);
        let covered = |at: usize, id: Id| {
            let linked = project.linked_with(id);
            let mut chosen = ids.iter().enumerate().filter(|(_, id)| linked.contains(id));
            chosen.any(|(other, id)| on_main(id) || (other < at && !on_main(&ids[at])))
        };
        let kept = ids
            .iter()
            .enumerate()
            .filter(|(at, id)| !covered(*at, **id));
        kept.map(|(_, id)| *id).collect()
    }

    /// The clips that an edit of `clip` moves along, itself included: nothing to snap to.
    fn moves_with(&self, clip: Id) -> Vec<Id> {
        let mut ids = vec![clip];
        if !self.alone {
            ids.extend(self.project().linked_with(clip));
            ids.extend(self.project().grouped_with(clip));
        }
        ids
    }

    /// Runs `edit` on the clips it names only, not on those linked to them or grouped with them.
    pub fn alone<T>(&mut self, edit: impl FnOnce(&mut Self) -> T) -> T {
        self.alone = true;
        let result = edit(self);
        self.alone = false;
        result
    }

    pub(crate) fn batch(&mut self, ops: Vec<Operation>) -> Result<Outcome> {
        let op = self.as_one(ops);
        Ok(Outcome::created(&self.apply(op)?.created))
    }

    /// One edit of a slider: it merges with the one before it, see [`EditorState::apply_keyed`].
    fn slide(&mut self, op: Operation, key: &str) -> Result<Outcome> {
        let op = self.as_one(vec![op]);
        Ok(Outcome::created(&self.apply_keyed(op, key)?.created))
    }

    fn as_one(&self, mut ops: Vec<Operation>) -> Operation {
        if self.alone {
            Operation::Alone { ops }
        } else if ops.len() == 1 {
            ops.remove(0)
        } else {
            Operation::Batch { ops }
        }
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

    /// What is shown first when the project is opened; nothing in it changes.
    pub fn set_project_kind(&mut self, kind: ProjectKind) -> Result<Outcome> {
        self.batch(vec![Operation::SetProjectKind { kind }])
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
            color: old.color,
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
        self.slide(Operation::SetBackground { background }, "background")
    }

    pub fn set_color(&mut self, color: ColorSettings) -> Result<Outcome> {
        self.try_color(None);
        self.batch(vec![Operation::SetColor { color }])
    }

    pub fn set_magnet(&mut self, on: bool) -> Result<Outcome> {
        self.batch(vec![Operation::SetMagnet { on }])
    }

    // ------------------------------------------------------------ assets

    pub fn remove_asset(&mut self, asset: Id) -> Result<Outcome> {
        let removed = self.batch(vec![Operation::RemoveAsset { asset }]);
        removed.map_err(|error| match error.of_core() {
            (_, Some(ProjectError::MissingAsset { .. })) => {
                AppError::state("that file is used in the project; delete what shows it first")
            }
            _ => error,
        })
    }

    /// Says whose work a file is. Empty parts are left out; an empty credit removes it.
    pub fn set_credit(&mut self, asset: Id, credit: Credit) -> Result<Outcome> {
        let credit = Some(credit);
        self.batch(vec![Operation::SetCredit { asset, credit }])
    }

    /// The files the video uses, what their licences ask for, and the text for beside the video.
    pub fn credits(&self) -> Outcome {
        let used = credit::used(self.project());
        let entries = used.iter().map(|used| {
            json!({ "asset": used.asset.0.to_string(), "name": used.name, "terms": used.terms,
                "credit": used.credit })
        });
        Outcome::data(json!({
            "used": entries.collect::<Vec<_>>(),
            "text": credit::text(self.project()),
        }))
    }

    /// Imports one generated starter-pack file through the same validated, undoable path as
    /// ordinary media. Templates are data files, not media imports.
    pub fn import_bundled(&mut self, key: &str) -> Result<Outcome> {
        let (path, _) = crate::stock::file(key)?;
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

    /// The first audio track where `[start, start + duration)` is free, if any.
    fn free_audio_track(&self, start: Ticks, duration: Ticks) -> Option<Id> {
        let mut tracks = self.project().timeline.audio.iter();
        tracks
            .find(|t| !t.locked && is_free(t, start, duration))
            .map(|t| t.id)
    }

    /// The start closest to what was asked for where `[start, start + duration)` can go on
    /// `track`. The magnetic main track takes a clip at any cut, so inside a clip the nearer of its
    /// two edges is used; elsewhere the clip goes after whatever is in its way.
    fn place_on(&self, track: Id, start: Ticks, duration: Ticks) -> Ticks {
        let timeline = &self.project().timeline;
        let Some((t, kind)) = timeline.track(track) else {
            return start;
        };
        let end_of = |c: &Clip| c.start.0.saturating_add(c.duration.0);
        if kind == TrackKind::Main && timeline.magnet {
            let hit = t
                .clips
                .iter()
                .find(|c| c.start < start && start.0 < end_of(c));
            return hit.map_or(start, |c| {
                if start.0 - c.start.0 < c.duration.0 / 2 {
                    c.start
                } else {
                    Ticks(end_of(c))
                }
            });
        }
        t.clips.iter().fold(start, |at, c| {
            let blocked = c.start.0 < at.0.saturating_add(duration.0) && at.0 < end_of(c);
            if blocked { Ticks(end_of(c)) } else { at }
        })
    }

    // ------------------------------------------------------------ placing clips

    /// Puts an imported asset on the timeline: video and images on the main track (or the given
    /// track), sounds on an audio track (a free one, else a new one), at `start` (default the
    /// playhead). With neither a track nor a start a picture goes behind the clip at the playhead,
    /// and the playhead to it, so that what is added one after another follows one another.
    pub fn add_to_timeline(
        &mut self,
        asset: Id,
        track: Option<Id>,
        start: Option<Ticks>,
    ) -> Result<Outcome> {
        let kind = self.assets.get(asset).map(|info| info.kind);
        let follow = track.is_none()
            && start.is_none()
            && matches!(kind, Some(AssetKind::Video | AssetKind::Image));
        if !follow {
            return self.place_asset(asset, None, track, start);
        }
        let made = self.place_asset(asset, None, None, Some(self.behind_shown()))?;
        self.show_last_picture(&made)?;
        Ok(made)
    }

    /// The end of the main clip at the playhead, or the playhead where there is none.
    fn behind_shown(&self) -> Ticks {
        let clips = &self.project().timeline.main.clips;
        let mut ends = clips
            .iter()
            .filter(|clip| clip.start <= self.playhead)
            .filter_map(|clip| clip.end().ok());
        ends.find(|end| *end > self.playhead)
            .unwrap_or(self.playhead)
    }

    /// Moves the playhead to the last clip on the main track that `made` holds.
    fn show_last_picture(&mut self, made: &Outcome) -> Result<()> {
        let clips = &self.project().timeline.main.clips;
        let last = clips.iter().rfind(|clip| made.created.contains(&clip.id.0));
        match last.map(|clip| clip.start) {
            Some(start) => self.seek(start),
            None => Ok(()),
        }
    }

    /// The same with only the span `part` of the file.
    pub fn place_asset(
        &mut self,
        asset: Id,
        part: Option<std::ops::Range<Ticks>>,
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
        let whole = info.default_duration();
        if whole <= Ticks::ZERO {
            return Err(AppError::state(format!("{} has no length", info.name)));
        }
        let part = part.unwrap_or(Ticks::ZERO..whole);
        let (trim_in, duration) = (part.start, Ticks(part.end.0.saturating_sub(part.start.0)));
        let too_long = info.kind != AssetKind::Image && part.end > whole;
        if trim_in < Ticks::ZERO || duration <= Ticks::ZERO || too_long {
            return Err(AppError::invalid(format!(
                "that part is not in {}, which lasts {:.3} seconds",
                info.name,
                whole.as_secs_f64()
            )));
        }
        let kind = ClipKind::Media { asset };
        if let Some(target) = track
            && self.project().timeline.track(target).is_none()
        {
            return Err(AppError::missing("that track does not exist"));
        }
        match info.kind {
            AssetKind::Lut => Err(AppError::invalid(
                "a LUT is applied to a clip's color settings, it is not placed on the timeline",
            )),
            AssetKind::Font => Err(AppError::invalid(
                "a font is chosen in the settings of a text, it is not placed on the timeline",
            )),
            AssetKind::Video | AssetKind::Image => {
                let track = track.unwrap_or(self.project().timeline.main.id);
                let start = self.place_on(track, start, duration);
                self.batch(vec![Operation::AddClip {
                    track,
                    kind,
                    start,
                    duration,
                    trim_in,
                }])
            }
            AssetKind::Audio => {
                if let Some(track) = track.or_else(|| self.free_audio_track(start, duration)) {
                    let start = self.place_on(track, start, duration);
                    return self.batch(vec![Operation::AddClip {
                        track,
                        kind,
                        start,
                        duration,
                        trim_in,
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
                        trim_in,
                    },
                ])
            }
        }
    }

    /// [`EditorState::add_to_timeline`] for several assets, as one undo step: pictures follow one
    /// another from `start`, sounds all begin there. `track` takes the assets of its kind; what has
    /// no place on a timeline (a LUT) is left out, and one unreadable file does not stop the rest.
    pub fn add_all_to_timeline(
        &mut self,
        assets: &[Id],
        track: Option<Id>,
        start: Option<Ticks>,
    ) -> Result<Outcome> {
        let follow = track.is_none() && start.is_none();
        let first = if follow {
            self.behind_shown()
        } else {
            start.unwrap_or(self.playhead)
        };
        let start = start.unwrap_or(self.playhead);
        let track_kind = track.and_then(|t| self.project().timeline.track(t).map(|(_, k)| k));
        let grouped = self.gesture_active();
        if !grouped {
            self.begin_gesture();
        }
        let mut next = first;
        let mut all = Outcome::none();
        let mut failure = None;
        for &asset in assets {
            let kind = self.assets.get(asset).map(|i| i.kind);
            if matches!(kind, Some(AssetKind::Lut | AssetKind::Font)) {
                continue;
            }
            let sound = kind == Some(AssetKind::Audio);
            let track = track.filter(|_| (track_kind == Some(TrackKind::Audio)) == sound);
            let at = if sound { start } else { next };
            match self.add_to_timeline(asset, track, Some(at)) {
                Ok(made) => {
                    let timeline = &self.project().timeline;
                    let clip = made.created.iter().find_map(|id| timeline.clip(Id(*id)));
                    if let Some(clip) = clip.filter(|_| !sound) {
                        next = Ticks(clip.start.0.saturating_add(clip.duration.0));
                    }
                    all.created.extend(made.created);
                }
                Err(error) => failure = failure.or(Some(error)),
            }
        }
        if !grouped {
            self.end_gesture();
        }
        if follow {
            self.show_last_picture(&all)?;
        }
        match failure {
            Some(error) if all.created.is_empty() => Err(error),
            Some(error) => {
                self.set_error(Some(error.to_string()));
                Ok(all)
            }
            None => Ok(all),
        }
    }

    /// An overlay track where the span is free (the topmost such track), else a new one on top
    /// created inside the same batch. Returns the track id and the ops that must run first.
    pub fn overlay_for(
        &self,
        start: Ticks,
        duration: Ticks,
        track: Option<Id>,
    ) -> (Id, Vec<Operation>) {
        if let Some(track) = track {
            return (track, Vec::new());
        }
        // What is added goes over everything that is there at the time: under it, it could be hidden.
        let upper = self.project().timeline.overlay.first();
        if let Some(upper) = upper.filter(|t| !t.locked && is_free(t, start, duration)) {
            return (upper.id, Vec::new());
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
        self.follow_new(&mut ops, start);
        let made = self.batch(ops)?;
        Ok(self.selecting(made))
    }

    /// Lets the clip that the last of `ops` adds hold on to the main-track clip under it, so that
    /// editing before it does not shift it against the picture.
    pub(crate) fn follow_new(&self, ops: &mut Vec<Operation>, start: Ticks) {
        let main = &self.project().timeline.main.clips;
        let over = |clip: &Clip| clip.start <= start && clip.end().is_ok_and(|end| start < end);
        if main.iter().any(over) {
            // A new track before it takes the first id.
            let item = Id(self.project().next_id() + ops.len() as u64 - 1);
            ops.push(Operation::SetFollow { item, on: true });
        }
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
        self.follow_new(&mut ops, start);
        let made = self.batch(ops)?;
        Ok(self.selecting(made))
    }

    /// Places a drawing above the main track.
    pub fn add_graphic(
        &mut self,
        graphic: Graphic,
        start: Ticks,
        duration: Option<Ticks>,
    ) -> Result<Outcome> {
        let duration = duration.unwrap_or(TEXT_DURATION);
        let (track, mut ops) = self.overlay_for(start, duration, None);
        ops.push(Operation::AddClip {
            track,
            kind: ClipKind::Graphic(Box::new(graphic)),
            start,
            duration,
            trim_in: Ticks::ZERO,
        });
        self.follow_new(&mut ops, start);
        let made = self.batch(ops)?;
        Ok(self.selecting(made))
    }

    // ------------------------------------------------------------ cutting

    /// Cuts at the playhead: the selected clips under it, else every clip under it. One undo
    /// step. The playhead must be strictly inside each clip.
    pub fn split_at_playhead(&mut self, clip: Option<Id>) -> Result<Outcome> {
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
                .filter(|(t, _)| !t.locked)
                .flat_map(|(t, _)| t.clips.iter().map(|c| c.id))
                .collect(),
        };
        self.split_clips(&candidates)
    }

    /// Cuts those of `clips` that are under the playhead there, as one step.
    pub fn split_clips(&mut self, clips: &[Id]) -> Result<Outcome> {
        let at = self.playhead;
        let clips = self.one_per_link(clips);
        let ops: Vec<Operation> = clips
            .iter()
            .copied()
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
        let ids = self.one_per_link(&self.targets(clips)?);
        let ops = ids
            .into_iter()
            .map(|clip| Operation::DeleteClip { clip, ripple })
            .collect();
        self.batch(ops)
    }

    /// Copies the clips (default the selection) to the first free place behind each on its own
    /// track, and selects the copies.
    pub fn duplicate_clips(&mut self, clips: Option<&[Id]>) -> Result<Outcome> {
        let ids = self.one_per_link(&self.targets(clips)?);
        let timeline = &self.project().timeline;
        // Where the copies made so far go; they are not on the timeline yet.
        let mut taken: Vec<(Id, i64, i64)> = Vec::new();
        let mut ops = Vec::with_capacity(ids.len());
        for clip in ids {
            let c = self.clip(clip)?;
            let at = timeline
                .find_clip(clip)
                .ok_or_else(|| AppError::missing(format!("clip {clip} does not exist")))?;
            let packed = timeline.magnet && at.track == timeline.main.id;
            let start = if packed {
                None // inserted right behind; the later clips make room
            } else {
                let mut spans: Vec<(i64, i64)> = timeline
                    .track(at.track)
                    .map(|(t, _)| t.clips.as_slice())
                    .unwrap_or_default()
                    .iter()
                    .map(|c| (c.start.0, c.start.0.saturating_add(c.duration.0)))
                    .chain(
                        taken
                            .iter()
                            .filter(|(track, _, _)| *track == at.track)
                            .map(|(_, start, end)| (*start, *end)),
                    )
                    .collect();
                spans.sort_unstable();
                let free = spans.iter().fold(c.end()?.0, |free, (start, end)| {
                    let blocked = *start < free.saturating_add(c.duration.0) && free < *end;
                    if blocked { *end } else { free }
                });
                taken.push((at.track, free, free.saturating_add(c.duration.0)));
                Some(Ticks(free))
            };
            ops.push(Operation::DuplicateClip {
                clip,
                track: None,
                start,
            });
        }
        let copies = self.batch(ops)?;
        Ok(self.selecting(copies))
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
            let snapped = self.snapped(wanted, &self.moves_with(clip));
            delta = Ticks(snapped.0 - edge_time.0);
        }
        // An edge that is pulled past the other one stops where one frame is left.
        let frame = self.project().canvas.frame_rate.ticks_per_frame();
        let room = (c.duration.0 - frame.0).max(0);
        delta = match edge {
            Edge::Head => Ticks(delta.0.min(room)),
            Edge::Tail => Ticks(delta.0.max(-room)),
        };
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
                &self.moves_with(clip),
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
        let main = &self.project().timeline.main;
        if track == main.id && self.project().timeline.magnet {
            start = self.place_on(track, start, c.duration);
        }
        self.batch(vec![Operation::MoveClip { clip, track, start }])
    }

    /// Moves several clips by the same `delta`, as one step. They keep their tracks and their
    /// distances; the move is refused as a whole when any of them has no room. On a magnetic main
    /// track, which has no gaps to move into, they change places with the clips they are moved
    /// past.
    pub fn move_clips(&mut self, clips: &[Id], delta: Ticks) -> Result<Outcome> {
        let ids = self.one_per_link(&self.targets(Some(clips))?);
        let timeline = &self.project().timeline;
        let mut moves = Vec::with_capacity(ids.len());
        let mut packed = Vec::new();
        for id in ids {
            let clip = self.clip(id)?;
            let at = timeline
                .find_clip(id)
                .ok_or_else(|| AppError::missing(format!("clip {id} does not exist")))?;
            if timeline.magnet && at.track == timeline.main.id {
                packed.push(id);
            } else {
                moves.push((clip.start, id, at.track));
            }
        }
        if !self.alone {
            // One clip of a group takes the others along.
            let mut led = packed.clone();
            moves.retain(|(_, id, _)| {
                let group = self.project().grouped_with(*id);
                let first = !led.iter().any(|other| group.contains(other));
                led.push(*id);
                first
            });
        }
        // The clip in front moves first, into free space, so the group never runs into itself.
        moves.sort_by_key(|(start, _, _)| if delta.0 > 0 { -start.0 } else { start.0 });
        let mut ops = reorder(&timeline.main, &packed, delta);
        for (start, clip, track) in moves {
            ops.push(Operation::MoveClip {
                clip,
                track,
                start: start.checked_add(delta)?,
            });
        }
        self.batch(ops)
    }

    /// Selects the clips an edit just made, so the next edit applies to them.
    pub(crate) fn selecting(&mut self, made: Outcome) -> Outcome {
        let timeline = &self.project().timeline;
        let clips: Vec<Id> = made
            .created
            .iter()
            .map(|id| Id(*id))
            .filter(|id| timeline.clip(*id).is_some())
            .collect();
        if !clips.is_empty() {
            self.select(&clips, SelectMode::Replace);
        }
        made
    }

    /// Keeps clips (default the selection) in sync from now on.
    pub fn link_clips(&mut self, clips: Option<&[Id]>) -> Result<Outcome> {
        let clips = self.targets(clips)?;
        self.batch(vec![Operation::LinkClips { clips }])
    }

    pub fn unlink_clips(&mut self, clips: Option<&[Id]>) -> Result<Outcome> {
        let mut clips = self.targets(clips)?;
        clips.retain(|id| !self.project().linked_with(*id).is_empty());
        if clips.is_empty() {
            return Err(AppError::state("these clips are not linked"));
        }
        self.batch(vec![Operation::UnlinkClips { clips }])
    }

    /// Moves the clips linked to `clip` so that they play in sync again.
    pub fn sync_link(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let clip = self.primary_or(clip)?;
        if self.project().linked_with(clip).is_empty() {
            return Err(AppError::state("this clip is not linked"));
        }
        self.batch(vec![Operation::SyncLink { clip }])
    }

    /// Moves clips (default the selection) together from now on. [`EditorState::group_clips`] is
    /// the other kind: it makes one clip of them.
    pub fn make_group(&mut self, clips: Option<&[Id]>, name: Option<&str>) -> Result<Outcome> {
        let clips = self.targets(clips)?;
        let name = name.map(str::to_owned);
        self.batch(vec![Operation::GroupClips { clips, name }])
    }

    /// Takes the outermost group around `clip` (default the selected one) apart.
    pub fn release_group(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let clip = self.primary_or(clip)?;
        let group = self.clip(clip)?.group;
        let group = group.ok_or_else(|| AppError::state("this clip is in no group"))?;
        let group = self.project().outermost(group);
        self.batch(vec![Operation::ReleaseGroup { group }])
    }

    /// Whether clips (default the selection) or one marker keep their place on the main-track clip
    /// under them.
    pub fn set_follow(
        &mut self,
        clips: Option<&[Id]>,
        marker: Option<Id>,
        on: bool,
    ) -> Result<Outcome> {
        let items = match marker {
            Some(marker) => vec![marker],
            None => self.targets(clips)?,
        };
        let ops = items.into_iter();
        self.batch(ops.map(|item| Operation::SetFollow { item, on }).collect())
    }

    /// Joins the clips (default the selection) into one compound clip.
    pub fn group_clips(&mut self, clips: Option<&[Id]>) -> Result<Outcome> {
        let clips = self.targets(clips)?;
        let timeline = &self.project().timeline;
        let mut tracks = clips.iter().filter_map(|id| timeline.find_clip(*id));
        if let Some(first) = tracks.next()
            && (first.kind == TrackKind::Audio || tracks.any(|at| at.track != first.track))
        {
            return Err(AppError::invalid(
                "a compound clip is made of clips on one track of pictures",
            ));
        }
        let made = self.batch(vec![Operation::CreateCompound { clips }])?;
        Ok(self.selecting(made))
    }

    /// Takes a compound clip apart again.
    pub fn ungroup_clip(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let clip = self.primary_or(clip)?;
        if !matches!(self.clip(clip)?.kind, ClipKind::Compound { .. }) {
            return Err(AppError::invalid("only a grouped clip can be ungrouped"));
        }
        let ids = |state: &EditorState| -> Vec<Id> {
            let tracks = state.project().timeline.tracks();
            tracks
                .flat_map(|(t, _)| t.clips.iter().map(|c| c.id))
                .collect()
        };
        let before = ids(self);
        let outcome = self.batch(vec![Operation::Ungroup { clip }])?;
        let mut parts = ids(self);
        parts.retain(|id| !before.contains(id));
        self.select(&parts, SelectMode::Replace);
        Ok(outcome)
    }

    // ------------------------------------------------------------ properties and keyframes

    /// Sets a property by path (see the wiki for the list). On a keyframed property inside the
    /// clip the value becomes a keyframe at the playhead instead. Edits of the same property in a
    /// row merge into one undo step.
    pub fn set_property(&mut self, clip: Option<Id>, path: &str, value: &Value) -> Result<Outcome> {
        if let Some(path) = self.picture_path(clip, path) {
            return self.set_node(&path, value);
        }
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        if let Ok(parsed) = PropertyPath::from_str(path)
            && c.keyframes.contains_key(&parsed)
            && let Some(at) = self.playhead_in(&c)
        {
            let value = props::key_value(&parsed, value)?;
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
                    value,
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
        value: Option<&Value>,
        interpolation: Option<Interpolation>,
    ) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        let parsed = PropertyPath::from_str(path).map_err(|e| AppError::invalid(e.to_string()))?;
        let at = self.playhead_in(&c).ok_or_else(|| {
            AppError::state("move the playhead inside the clip to add a keyframe")
        })?;
        let value = match value {
            Some(value) => props::key_value(&parsed, value)?,
            None => c
                .key_value_at(&parsed, at)
                .ok_or_else(|| AppError::invalid(format!("this clip has no {path}")))?,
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
        if let Some(path) = self.picture_path(clip, path) {
            return self.toggle_node_key(&path);
        }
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
        if filters::get(filter).is_none() {
            return Err(AppError::missing(format!("there is no filter {filter:?}")));
        }
        let filter = Some(Filter {
            id: filter.to_owned(),
            intensity: intensity.unwrap_or(1.0),
        });
        let on_pictures = |photo: &mut Photo| photo.filter.clone_from(&filter);
        if let Some(done) = self.change_pictures(clip, "filter", on_pictures) {
            return done;
        }
        let clip = self.primary_or(clip)?;
        let key = format!("filter:{clip}:{}", filter.as_ref().map_or("", |f| &f.id));
        self.slide(Operation::SetFilter { clip, filter }, &key)
    }

    pub fn remove_filter(&mut self, clip: Option<Id>) -> Result<Outcome> {
        if let Some(done) = self.change_pictures(clip, "filter", |photo| photo.filter = None) {
            return done;
        }
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::SetFilter {
            clip: id,
            filter: None,
        }])
    }

    /// Applies a `.cube` look from the media pool to the clip, or takes it off (`None`).
    pub fn set_lut(&mut self, clip: Option<Id>, lut: Option<Id>) -> Result<Outcome> {
        if let Some(done) = self.change_pictures(clip, "lut", |photo| photo.lut = lut) {
            return done;
        }
        let clip = self.primary_or(clip)?;
        self.batch(vec![Operation::SetLut { clip, lut }])
    }

    /// States which colours a look from the media pool expects and gives.
    pub fn set_lut_colors(&mut self, asset: Id, colors: LutColors) -> Result<Outcome> {
        self.batch(vec![Operation::SetLutColors { asset, colors }])
    }

    /// Replaces the clip's tone curves. One undo step per drag, like a property.
    pub fn set_curves(&mut self, clip: Option<Id>, curves: Curves) -> Result<Outcome> {
        let on_pictures = |photo: &mut Photo| photo.adjustments.curves.clone_from(&curves);
        if let Some(done) = self.change_pictures(clip, "curves", on_pictures) {
            return done;
        }
        let id = self.primary_or(clip)?;
        let mut adjustments = self.clip(id)?.adjustments;
        adjustments.curves = curves;
        let op = Operation::SetAdjustment {
            clip: id,
            adjustments,
        };
        self.apply_keyed(op, &format!("curves:{id}"))?;
        Ok(Outcome::none())
    }

    /// Sets how one colour range is shifted; a range at rest is not stored.
    pub fn set_hsl(&mut self, clip: Option<Id>, shift: HslQualifier) -> Result<Outcome> {
        let shifted = |adjustments: &mut Adjustments| {
            adjustments.hsl.retain(|h| h.range != shift.range);
            if shift.hue != 0.0 || shift.saturation != 0.0 || shift.luminance != 0.0 {
                adjustments.hsl.push(shift);
            }
        };
        let on_pictures = |photo: &mut Photo| shifted(&mut photo.adjustments);
        if let Some(done) = self.change_pictures(clip, "hsl", on_pictures) {
            return done;
        }
        let id = self.primary_or(clip)?;
        let mut adjustments = self.clip(id)?.adjustments;
        shifted(&mut adjustments);
        let op = Operation::SetAdjustment {
            clip: id,
            adjustments,
        };
        self.apply_keyed(op, &format!("hsl:{id}"))?;
        Ok(Outcome::none())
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
        let op = Operation::SetTransition {
            clip: id,
            edge,
            transition: Some(Transition {
                kind: kind.to_owned(),
                duration: duration.unwrap_or(default),
                ease: Interpolation::Linear,
            }),
        };
        self.slide(op, &format!("transition:{id}:{edge:?}:{kind}"))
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
            AnimationSlot::Once => ONCE.contains(&animation),
            AnimationSlot::Whole => camera::PRESETS.contains(&animation),
        };
        if !known {
            return Err(AppError::missing(format!(
                "there is no {slot:?} animation {animation:?}"
            )));
        }
        let default = secs(0.5).min(c.duration);
        let op = Operation::SetAnimation {
            clip: id,
            slot,
            animation: Some(AnimationPreset {
                id: animation.to_owned(),
                duration: duration.unwrap_or(default),
            }),
        };
        self.slide(op, &format!("animation:{id}:{slot:?}:{animation}"))
    }

    pub fn remove_animation(&mut self, clip: Option<Id>, slot: AnimationSlot) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::SetAnimation {
            clip: id,
            slot,
            animation: None,
        }])
    }

    /// Moves the camera over the whole clip. `travel` goes from one node of a graphic to another,
    /// where nothing stands for the whole picture; `still_text` keeps the texts in it still.
    pub fn set_camera_move(
        &mut self,
        clip: Option<Id>,
        preset: &str,
        aim: Option<Aim>,
        still_text: bool,
    ) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        let mut ops = match (preset, aim) {
            (camera::TRAVEL, Some(aim)) => {
                let whole = AnimationSlot::Whole;
                let travel = Animation {
                    aim: Some(aim),
                    ..Animation::new(preset, whole, c.duration)
                };
                let clear = Operation::SetAnimation {
                    clip: id,
                    slot: whole,
                    animation: None,
                };
                let add = Operation::AddAnimations {
                    clip: id,
                    animations: vec![travel],
                };
                vec![clear, add]
            }
            (camera::TRAVEL, None) => {
                let what = "travel needs a node of a graphic to go from or to";
                return Err(AppError::invalid(what));
            }
            (_, Some(_)) => {
                return Err(AppError::invalid("only travel goes from or to a node"));
            }
            _ if camera::PRESETS.contains(&preset) => vec![camera::set(&c, preset)],
            _ => {
                let what = format!("there is no camera preset {preset:?}");
                return Err(AppError::missing(what));
            }
        };
        if let (true, ClipKind::Graphic(graphic)) = (still_text, &c.kind) {
            let texts = graphic
                .nodes
                .iter()
                .filter(|node| matches!(node.kind, NodeKind::Text { .. }) && node.depth != 0.0);
            ops.extend(texts.map(|node| Operation::UpdateNode {
                clip: id,
                node: node.id,
                changes: serde_json::Map::from_iter([("depth".to_owned(), 0.0.into())]),
            }));
        }
        self.batch(ops)
    }

    /// Shows a clip on the screen of a device. The sound of a video goes on in a clip of its own. A
    /// clip that is on one already gets the other model.
    pub fn put_on_device(&mut self, clip: Option<Id>, model: Option<&str>) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let c = self.clip(id)?;
        let known = |name: &str| {
            let mut all = DeviceModel::ALL.into_iter();
            all.find(|model| model.name() == name)
                .ok_or_else(|| AppError::missing(format!("there is no device {name:?}")))
        };
        let model = model.map(known).transpose()?;
        if props::device_of(&c).is_some() {
            let model = model.unwrap_or_default().name();
            let op = props::set_operation(self.project(), id, "device.model", &json!(model))?;
            return self.batch(vec![op]);
        }
        let mut ops = Vec::new();
        let info = c.asset().and_then(|asset| self.asset_info(asset));
        let sounds = info.is_some_and(|info| info.kind == AssetKind::Video && info.has_audio);
        // Captions belong to the sound and go with it.
        if sounds && (!c.audio.mute || c.captions.is_some()) {
            ops.push(Operation::ExtractAudio {
                clip: id,
                track: None,
            });
        }
        // A recording of a computer looks wrong on a phone.
        let shape = info.map(|info| f64::from(info.width) / f64::from(info.height.max(1)));
        let fitting = match shape {
            Some(shape) if shape > 1.0 => DeviceModel::Laptop,
            Some(shape) if shape > 0.65 => DeviceModel::Tablet,
            _ => DeviceModel::Phone,
        };
        ops.push(Operation::PutOnDevice {
            clip: id,
            device: Device {
                model: model.unwrap_or(fitting),
                turn: -24.0,
                tilt: 8.0,
                ..Device::default()
            },
        });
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

    /// Gives the clip a mask of this shape. One it has already keeps its place, size and softness;
    /// a new one covers the middle, since one as large as the picture would show no change.
    pub fn set_mask(&mut self, clip: Option<Id>, shape: &str) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        let shape = props::mask_shape_from_name(shape)?;
        let mask = match self.clip(id)?.mask.clone() {
            Some(mask) => Mask { shape, ..mask },
            None => Mask {
                width: 0.6,
                height: 0.6,
                ..Mask::new(shape)
            },
        };
        self.batch(vec![Operation::SetMask {
            clip: id,
            mask: Some(mask),
        }])
    }

    pub fn remove_mask(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let id = self.primary_or(clip)?;
        self.batch(vec![Operation::SetMask {
            clip: id,
            mask: None,
        }])
    }

    /// Starts (or, with `on` false, gives up) picking a colour from the player: the clip is shown
    /// without its chroma key until [`EditorState::pick_color`].
    pub fn start_color_pick(&mut self, clip: Option<Id>, on: bool) -> Result<Outcome> {
        let clip = if on {
            Some(self.primary_or(clip)?)
        } else {
            None
        };
        self.show_unkeyed(clip);
        Ok(Outcome::none())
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
        let time = time.unwrap_or(self.playhead);
        let mut markers = self.project().markers.iter();
        if label.is_empty()
            && let Some(there) = markers.find(|marker| marker.time == time)
        {
            return Ok(Outcome::created(&[there.id]));
        }
        self.batch(vec![Operation::AddMarker {
            time,
            label: label.to_owned(),
            color: color.unwrap_or(Rgba::GREEN),
            follow: true,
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
                    color: Rgba::new(185, 220, 255, 255),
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
                color: Rgba::new(185, 220, 255, 255),
                ..CaptionStyle::default()
            });
        }
        // Written for what is heard there, the caption stays with that clip.
        let host = self
            .heard_at(start)
            .filter(|clip| clip.end().is_ok_and(|last| end <= last));
        let id = Id(self.project().next_id());
        let attach = host.map(|clip| Operation::AttachCues {
            clip: clip.id,
            cues: vec![id],
        });
        let ops = std::iter::once(Operation::AddCue { cue }).chain(attach);
        self.batch(ops.collect())
    }

    /// Edits a caption as the timeline shows it. `clip` names the clip it is shown on when more than
    /// one plays the same words; the edit itself reaches all of them.
    pub fn update_cue(
        &mut self,
        id: Id,
        clip: Option<Id>,
        text: Option<&str>,
        start: Option<Ticks>,
        end: Option<Ticks>,
    ) -> Result<Outcome> {
        let shown = self.placed_cue(id, clip)?;
        let mut cue = self.stored_cue(id)?.clone();
        if let Some(text) = text.filter(|text| *text != shown.cue.text) {
            // A clip that was cut inside the caption shows, and edits, only a part of the text.
            let whole = cue.text.replacen(&shown.cue.text, text, 1);
            cue.set_text(if whole == cue.text { text } else { &whole });
        }
        // An edge that was not moved keeps its stored time: the clip may hide a part of the caption.
        let moved = |edge: Option<Ticks>, now: Ticks| edge.filter(|edge| *edge != now);
        let edges = (moved(start, shown.cue.start), moved(end, shown.cue.end));
        if edges != (None, None) {
            let (mut from, mut to) = (cue.start, cue.end);
            let owner = shown.clip.map(|id| self.clip(id)).transpose()?;
            let stored = |time| match &owner {
                Some(clip) => source_time(clip, time),
                None => Ok(time),
            };
            let reverse = owner.as_ref().is_some_and(|clip| clip.speed.reverse);
            let (first, last) = if reverse {
                (&mut to, &mut from)
            } else {
                (&mut from, &mut to)
            };
            if let Some(start) = edges.0 {
                *first = stored(start)?;
            }
            if let Some(end) = edges.1 {
                *last = stored(end)?;
            }
            cue.set_times(from, to);
        }
        self.batch(vec![Operation::UpdateCue { cue }])
    }

    fn stored_cue(&self, id: Id) -> Result<&Cue> {
        self.project()
            .captions
            .cue(id)
            .ok_or_else(|| AppError::missing(format!("caption cue {} does not exist", id.0)))
    }

    /// The cue `id` as shown on `clip`, or where it is shown first.
    fn placed_cue(&self, id: Id, clip: Option<Id>) -> Result<PlacedCue> {
        self.stored_cue(id)?;
        self.project()
            .placed_cues()
            .into_iter()
            .find(|placed| placed.cue.id == id && (clip.is_none() || placed.clip == clip))
            .ok_or_else(|| AppError::state("no clip on the timeline plays that caption"))
    }

    pub fn remove_cue(&mut self, cue: Id) -> Result<Outcome> {
        self.batch(vec![Operation::RemoveCue { cue }])
    }

    pub fn split_cue(&mut self, cue: Id, clip: Option<Id>, at: Option<Ticks>) -> Result<Outcome> {
        let at = at.unwrap_or(self.playhead);
        let at = match self.placed_cue(cue, clip)?.clip {
            Some(clip) => source_time(&self.clip(clip)?, at)?,
            None => at,
        };
        self.batch(vec![Operation::SplitCue { cue, at }])
    }

    /// Joins a caption with the next one of its lane, on the same clip when it belongs to one.
    pub fn merge_cues(&mut self, cue: Id) -> Result<Outcome> {
        let captions = &self.project().captions;
        let lane = self.stored_cue(cue)?.lane;
        let sets = captions.sets.iter().map(|set| &set.cues);
        let second = std::iter::once(&captions.cues)
            .chain(sets)
            .find_map(|cues| {
                let index = cues.iter().position(|item| item.id == cue)?;
                cues[index + 1..].iter().find(|item| item.lane == lane)
            })
            .ok_or_else(|| AppError::state("there is no next caption cue to merge"))?
            .id;
        self.batch(vec![Operation::MergeCues { first: cue, second }])
    }

    /// Ties timeline captions to the clips they are heard on, so that they move with them. With
    /// `preview` it only counts: `attached`, `shortened` (reaches past its clip and loses that
    /// part) and `left` (no clip with sound under it).
    pub fn attach_captions(&mut self, preview: bool) -> Result<Outcome> {
        let project = self.project();
        let mut by_clip: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        let (mut shortened, mut left) = (0, 0);
        for cue in &project.captions.cues {
            let Some(clip) = self.heard_at(Ticks(cue.start.0 + (cue.end.0 - cue.start.0) / 2))
            else {
                left += 1;
                continue;
            };
            if cue.start < clip.start || cue.end > clip.end()? {
                shortened += 1;
            }
            by_clip.entry(clip.id).or_default().push(cue.id);
        }
        let attached: usize = by_clip.values().map(Vec::len).sum();
        let data = json!({
            "attached": attached,
            "shortened": shortened,
            "left": left,
            "clips": by_clip.len(),
        });
        if preview {
            return Ok(Outcome::data(data));
        }
        if attached == 0 {
            return Err(AppError::state("no caption lies on a clip with sound"));
        }
        let ops = by_clip.into_iter();
        let ops = ops.map(|(clip, cues)| Operation::AttachCues { clip, cues });
        let mut outcome = self.batch(ops.collect())?;
        outcome.data = data;
        Ok(outcome)
    }

    /// The clip whose sound a caption at `time` most likely belongs to: the main track first, then
    /// the sound tracks, then the overlays.
    fn heard_at(&self, time: Ticks) -> Option<&Clip> {
        let timeline = &self.project().timeline;
        let tracks = std::iter::once(&timeline.main)
            .chain(&timeline.audio)
            .chain(&timeline.overlay);
        tracks
            .filter(|track| !track.muted)
            .flat_map(|track| &track.clips)
            .filter(|clip| clip.start <= time && clip.end().is_ok_and(|end| time < end))
            .find(|clip| {
                let ClipKind::Media { asset } = clip.kind else {
                    return false;
                };
                !clip.audio.mute
                    && self
                        .asset_info(asset)
                        .is_some_and(|info| info.has_audio || info.kind == AssetKind::Audio)
            })
    }

    pub fn style_cues(
        &mut self,
        cues: Option<&[Id]>,
        style: Option<CaptionStyle>,
    ) -> Result<Outcome> {
        let ids = cues.map_or_else(
            || {
                let captions = &self.project().captions;
                let sets = captions.sets.iter().flat_map(|set| &set.cues);
                captions.cues.iter().chain(sets).map(|cue| cue.id).collect()
            },
            ToOwned::to_owned,
        );
        if ids.is_empty() {
            return Err(AppError::state("there are no caption cues"));
        }
        let shown = |id: &Id| {
            let captions = &self.project().captions;
            let sets = captions.sets.iter().flat_map(|set| &set.cues);
            let mut cues = captions.cues.iter().chain(sets);
            cues.find(|cue| cue.id == *id)?.style.as_ref()
        };
        let changed = changed_fields(&ids.first().and_then(shown), &style.as_ref());
        let key = format!("cues:{ids:?}:{changed}");
        self.slide(Operation::StyleCues { cues: ids, style }, &key)
    }

    /// The project's captions in `format`, optionally restricted to one stacked lane.
    pub fn export_captions(&self, format: &str, lane: Option<u8>) -> Result<Outcome> {
        let format = CaptionFormat::from_name(format)
            .ok_or_else(|| AppError::missing(format!("there is no caption format {format:?}")))?;
        let mut captions = self.project().placed_captions();
        captions
            .cues
            .retain(|cue| lane.is_none_or(|lane| cue.lane == lane));
        if captions.is_empty() {
            return Err(AppError::state("the selected caption lane has no captions"));
        }
        let text = caption_io::write(format, &captions);
        Ok(Outcome::data(
            json!({ "format": format.extension(), "text": text }),
        ))
    }

    /// The cut as an OpenTimelineIO file for other editors. The answer lists what did not go along.
    /// With clips to draw, an export starts and the file is there when it ends.
    pub fn export_timeline(&mut self, path: &Path, draw: Draw) -> Result<Outcome> {
        let folder = self.folder().ok_or_else(|| {
            AppError::state("save the project first: the other editor reads its media folder")
        })?;
        let file = TimelineFile::new(self.project(), folder, path, draw)?;
        let answer = json!({
            "path": file.path.display().to_string(),
            "lost": file.lost(),
            "drawing": file.requests.len(),
        });
        if file.requests.is_empty() {
            file.write()?;
        } else {
            self.export_clips(file)?;
        }
        Ok(Outcome::data(answer))
    }

    /// Changes parts of the brief. An agent cannot replace what the user set.
    pub fn set_brief(&mut self, change: BriefChange, who: Who) -> Result<Outcome> {
        if let Some(Some(id)) = change.reference {
            self.is_video(id)?;
        }
        let brief = self.project().brief.change(change, who);
        let brief = brief.map_err(|field| {
            AppError::state(format!(
                "`{}` of the brief is up to the user; leave it, or tell them what you suggest",
                field.name()
            ))
        })?;
        if brief == self.project().brief {
            return Ok(Outcome::none());
        }
        let brief = Box::new(brief);
        let applied = self.apply_keyed(Operation::SetBrief { brief }, "brief")?;
        Ok(Outcome::created(&applied.created))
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
        let changed = changed_fields(&self.project().teleprompter, &prompter);
        let op = Operation::SetTeleprompter {
            teleprompter: prompter,
        };
        self.apply_keyed(op, &format!("teleprompter:{changed}"))?;
        Ok(Outcome::none())
    }

    pub fn remove_all_captions(&mut self) -> Result<Outcome> {
        if self.project().captions.is_empty() {
            return Err(AppError::state("the project has no captions"));
        }
        self.batch(vec![Operation::ImportCaptions {
            cues: Vec::new(),
            replace: true,
        }])
    }

    /// The output size an export at `short_side` would have.
    pub fn export_size(&self, short_side: u32) -> Result<(u32, u32)> {
        let canvas = &self.project().canvas;
        size_for_short_side(canvas.width, canvas.height, short_side)
    }
}

/// The source time of a caption's clip at the timeline time `time`.
fn source_time(clip: &Clip, time: Ticks) -> Result<Ticks> {
    if matches!(clip.kind, ClipKind::Compound { .. }) {
        return Err(AppError::state(
            "ungroup the compound clip to change when its captions show",
        ));
    }
    clip.source_time_at(time)
        .ok_or_else(|| AppError::state("that clip cannot be timed"))
}

/// The moves that take the clips `ids` of a gapless track, shifted by `delta`, past the
/// neighbours whose middle they cross. The clips end up side by side, in their order.
fn reorder(track: &Track, ids: &[Id], delta: Ticks) -> Vec<Operation> {
    let (block, others): (Vec<&Clip>, Vec<&Clip>) =
        track.clips.iter().partition(|c| ids.contains(&c.id));
    let (Some(first), false) = (block.first(), delta == Ticks::ZERO) else {
        return Vec::new();
    };
    let length: i64 = block.iter().map(|c| c.duration.0).sum();
    let lead = first.start.0.saturating_add(delta.0);
    let edge = if delta.0 > 0 {
        lead.saturating_add(length)
    } else {
        lead
    };
    let before = others
        .iter()
        .take_while(|c| c.start.0 + c.duration.0 / 2 < edge)
        .count();
    let mut wanted = others;
    wanted.splice(before..before, block);
    // One move at a time, each to the place its clip has in the end.
    let mut order: Vec<Id> = track.clips.iter().map(|c| c.id).collect();
    let mut start = 0i64;
    let mut ops = Vec::new();
    for (place, clip) in wanted.iter().enumerate() {
        if order[place] != clip.id {
            order.retain(|id| *id != clip.id);
            order.insert(place, clip.id);
            ops.push(Operation::MoveClip {
                clip: clip.id,
                track: track.id,
                start: Ticks(start),
            });
        }
        start = start.saturating_add(clip.duration.0);
    }
    ops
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
