//! Applying operations. An operation runs on a scratch copy of the project, the whole result is
//! validated, and only then does it replace the real project: a failed operation leaves the
//! project untouched, byte for byte.

use crate::apply_captions::{attach_cues, caption_clips, release_captions};
use crate::apply_helpers::*;
use crate::caption::{Captions, Cue, sort_cues};
use crate::clip::{Clip, ClipKind, Link};
use crate::clipedit::{
    close_gaps, fit_to_duration, place, shift_from, single_key, sort_track, split, trim_head,
    trim_tail,
};
use crate::diff::{diff, restore};
use crate::effects::{EffectInstance, EffectRegistry, SyntaxOnly};
use crate::graphic::edit as nodes;
use crate::keyframe::{Interpolation, Keyframe, KeyframeTrack, MAX_KEYFRAMES};
use crate::links::{self, Ties};
use crate::motion::{edit as motions, to_keyframes};
use crate::op::{Applied, Edge, MAX_BATCH, MAX_BATCH_DEPTH, OpError, Operation, TrackSwitch};
use crate::page;
use crate::project::{
    Asset, AssetKind, Id, Marker, Project, ProjectError, Timeline, Track, TrackKind,
};
use crate::property::PropertyPath;
use crate::rational::Rational;
use crate::speed::{Speed, TimeMap};
use crate::time::Ticks;

/// Apply `op`, validating effect ids and parameters by syntax only.
pub fn apply(project: &mut Project, op: Operation) -> Result<Applied, OpError> {
    apply_with(project, op, &SyntaxOnly)
}

/// Apply `op`, additionally validating effects against `registry`.
pub fn apply_with(
    project: &mut Project,
    op: Operation,
    registry: &dyn EffectRegistry,
) -> Result<Applied, OpError> {
    let mut work = project.clone();
    let first_id = work.next_id();
    let mut run = Run::default();
    run.execute(&mut work, &op, 0, false)?;
    links::regroup(&mut work, &run.copies);
    crate::apply_captions::drop_unused(&mut work);
    crate::brand::bind(&mut work);
    work.stamp();
    work.validate_with(registry)?;
    let (patch, changes) = diff(project, &work);
    let created = (first_id..work.next_id()).map(Id).collect();
    *project = work;
    Ok(Applied {
        inverse: Operation::Restore {
            patch: Box::new(patch),
        },
        changes,
        created,
    })
}

#[derive(Default)]
struct Run {
    main_touched: bool,
    /// Clips made by the operation, each with the one it was cut or copied from.
    born: Vec<(Id, Id)>,
    /// Every copy that the whole operation made, with its original.
    copies: Vec<(Id, Id)>,
}

impl Run {
    fn execute(
        &mut self,
        p: &mut Project,
        op: &Operation,
        depth: usize,
        alone: bool,
    ) -> Result<(), OpError> {
        match op {
            Operation::Batch { ops } | Operation::Alone { ops } => {
                if depth >= MAX_BATCH_DEPTH || ops.len() > MAX_BATCH {
                    return Err(OpError::BatchTooLarge);
                }
                let alone = alone || matches!(op, Operation::Alone { .. });
                return ops
                    .iter()
                    .try_for_each(|inner| self.execute(p, inner, depth + 1, alone));
            }
            Operation::Restore { .. } => return self.leaf(p, op),
            // These change what belongs together, so there is nothing to keep.
            Operation::LinkClips { .. }
            | Operation::UnlinkClips { .. }
            | Operation::SyncLink { .. }
            | Operation::GroupClips { .. }
            | Operation::ReleaseGroup { .. }
            | Operation::SetFollow { .. } => {
                self.leaf(p, op)?;
                links::tidy(p);
                return Ok(());
            }
            _ => {}
        }
        // On a packed main track a copy is inserted behind its original, which decides where the
        // copies of the clips linked to that one go.
        let held = match op {
            Operation::DuplicateClip { clip, .. } if !alone && p.timeline.magnet => {
                let main = &p.timeline.main.clips;
                let linked = p.linked_with(*clip);
                let held = linked
                    .into_iter()
                    .find(|id| main.iter().any(|c| c.id == *id));
                held.map(|clip| Operation::DuplicateClip {
                    clip,
                    track: None,
                    start: None,
                })
            }
            _ => None,
        };
        let op = held.as_ref().unwrap_or(op);
        let retimed = op.retimed_clip();
        let moved = match op {
            Operation::MoveClip { clip, .. } => Some(*clip),
            _ => None,
        };
        let ties = Ties::of(p, moved);
        let partners = match retimed {
            Some(clip) if !alone => p.linked_with(clip),
            _ => Vec::new(),
        };
        for id in &partners {
            refuse_clip_locked(p, *id)?;
        }
        let before = match retimed {
            Some(clip) => p.timeline.clip(clip).cloned(),
            None => None,
        };
        self.leaf(p, op)?;
        if let Some(before) = &before {
            self.with_partners(p, op, before, &partners)?;
        }
        if self.main_touched && p.timeline.magnet {
            close_gaps(&mut p.timeline.main)?;
        }
        self.main_touched = false;
        if let Some(ties) = ties {
            let apart = alone && (moved.is_some() || op.changes_speed());
            ties.settle(p, moved.or(retimed), apart, &self.born)?;
        }
        if let (Operation::DuplicateClip { clip, .. }, false) = (op, partners.is_empty()) {
            self.copy_partners(p, *clip, &partners)?;
        }
        self.born.clear();
        links::tidy(p);
        Ok(())
    }

    /// Does to the clips linked to `before`, a clip as it was, what `op` just did to that one.
    fn with_partners(
        &mut self,
        p: &mut Project,
        op: &Operation,
        before: &Clip,
        partners: &[Id],
    ) -> Result<(), OpError> {
        match op {
            // Only edges that lie together move together, so a sound that begins before its
            // picture goes on doing so.
            Operation::TrimClip { edge, delta, .. } => {
                let place = |clip: &Clip| match edge {
                    Edge::Head => Ok(clip.start),
                    Edge::Tail => clip.end(),
                };
                let edge_at = place(before)?;
                for id in partners {
                    let apart = place(get_clip(&p.timeline, *id)?)?.0 - edge_at.0;
                    if apart.abs() <= links::IN_SYNC.0 {
                        self.trim(p, *id, *edge, *delta, false)?;
                    }
                }
            }
            Operation::SplitClip { at, .. } | Operation::Freeze { at, .. } => {
                let Some(right) = self.born.last().map(|(child, _)| *child) else {
                    return Ok(());
                };
                let mut after = vec![right];
                for id in partners {
                    let clip = get_clip(&p.timeline, *id)?;
                    if clip.start >= *at {
                        after.push(*id);
                    } else if *at < clip.end()? {
                        self.split(p, *id, *at)?;
                        after.extend(self.born.last().map(|(child, _)| *child));
                    }
                }
                links::relink(p, &after)?;
            }
            Operation::DeleteClip { .. } => {
                for id in partners {
                    let clip = *id;
                    self.leaf(
                        p,
                        &Operation::DeleteClip {
                            clip,
                            ripple: false,
                        },
                    )?;
                }
            }
            Operation::SetSpeed { .. }
            | Operation::SetSpeedCurve { .. }
            | Operation::Reverse { .. } => {
                for id in partners {
                    let clip = get_clip(&p.timeline, *id)?;
                    let begins = |clip: &Clip| {
                        let link = clip.link?;
                        clip.trim_in.0.checked_sub(link.sync.0)
                    };
                    let same = clip.duration == before.duration
                        && clip.speed == before.speed
                        && begins(clip)
                            .zip(begins(before))
                            .is_some_and(|(a, b)| a.abs_diff(b) <= links::IN_SYNC.0.unsigned_abs());
                    // A curve runs over the whole clip, so different parts would drift.
                    let curved = match op {
                        Operation::SetSpeedCurve { curve, .. } => curve.is_some(),
                        Operation::Reverse { .. } => before.speed.curve.is_some(),
                        _ => false,
                    };
                    if curved && !same {
                        return Err(OpError::Invalid(
                            "speed curve: the linked clips do not play the same part",
                        ));
                    }
                    let clip = *id;
                    let op = match op {
                        Operation::SetSpeed { rate, .. } => {
                            Operation::SetSpeed { clip, rate: *rate }
                        }
                        Operation::SetSpeedCurve { curve, .. } => Operation::SetSpeedCurve {
                            clip,
                            curve: curve.clone(),
                        },
                        _ => Operation::Reverse {
                            clip,
                            reverse: matches!(op, Operation::Reverse { reverse: true, .. }),
                        },
                    };
                    self.leaf(p, &op)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// After `original` was copied, copies the clips linked to it to the same distance.
    fn copy_partners(
        &mut self,
        p: &mut Project,
        original: Id,
        partners: &[Id],
    ) -> Result<(), OpError> {
        let Some((copy, _)) = self.born.first().copied() else {
            return Ok(());
        };
        let from = get_clip(&p.timeline, original)?;
        let (start, link) = (from.start, from.link);
        let distance = get_clip(&p.timeline, copy)?.start.checked_sub(start)?;
        clip_mut(p, copy)?.link = link;
        let mut copies = vec![copy];
        for id in partners {
            let loc = locate(&p.timeline, *id)?;
            let mut clip = get_clip(&p.timeline, *id)?.clone();
            clip.refresh_ids(&mut || p.alloc_id());
            clip.group = None;
            clip.start = clip.start.checked_add(distance)?;
            if clip.start < Ticks::ZERO {
                let before_zero = Ticks(-clip.start.0);
                trim_head(&mut clip, before_zero)?;
            }
            copies.push(clip.id);
            self.copies.push((clip.id, *id));
            links::put(p, clip, loc.track, loc.kind)?;
        }
        links::relink(p, &copies)
    }

    fn placed(&mut self, p: &mut Project, track: Id, clip: Clip) -> Result<(), OpError> {
        self.main_touched |= place(&mut p.timeline, track, clip)?;
        Ok(())
    }

    fn leaf(&mut self, p: &mut Project, op: &Operation) -> Result<(), OpError> {
        use Operation as O;
        match op {
            O::Batch { .. } | O::Alone { .. } => Err(OpError::BatchTooLarge),
            O::Restore { patch } => restore(p, patch),

            O::ImportAsset { kind, path, made } => {
                if p.assets.iter().any(|a| &a.path == path) {
                    return Err(OpError::DuplicateAsset(path.clone()));
                }
                let id = p.alloc_id();
                p.assets.push(Asset {
                    made: made.clone(),
                    ..Asset::new(id, *kind, path.clone())
                });
                Ok(())
            }
            O::SetCredit { asset, credit } => {
                let known = p.assets.iter_mut().find(|known| known.id == *asset);
                let known = known.ok_or(OpError::MissingAsset(*asset))?;
                known.credit = credit.clone().filter(|credit| !credit.is_empty());
                Ok(())
            }
            O::RemoveAsset { asset } => {
                if page::Page::needed(&p.timeline, *asset) {
                    return Err(OpError::Invalid("a page needs this file"));
                }
                let before = p.assets.len();
                p.assets.retain(|a| a.id != *asset);
                if p.assets.len() == before {
                    return Err(OpError::MissingAsset(*asset));
                }
                Ok(())
            }

            O::AddTrack { kind, index } => self.add_track(p, *kind, *index),
            O::RemoveTrack { track } => {
                if *track == p.timeline.main.id {
                    return Err(OpError::MainTrack);
                }
                let tl = &mut p.timeline;
                let before = tl.overlay.len() + tl.audio.len();
                tl.overlay.retain(|t| t.id != *track);
                tl.audio.retain(|t| t.id != *track);
                if tl.overlay.len() + tl.audio.len() == before {
                    return Err(OpError::MissingTrack(*track));
                }
                Ok(())
            }
            O::ReorderTrack { track, index } => reorder_track(&mut p.timeline, *track, *index),
            O::SetMagnet { on } => {
                p.timeline.magnet = *on;
                self.main_touched = true;
                Ok(())
            }
            O::SetTrackSwitch { track, switch, on } => {
                let Some((_, kind)) = p.timeline.track(*track) else {
                    return Err(OpError::MissingTrack(*track));
                };
                match (switch, kind) {
                    (TrackSwitch::Solo, TrackKind::Main | TrackKind::Overlay) => {
                        return Err(OpError::Invalid("solo is an audio-track switch"));
                    }
                    (TrackSwitch::Hidden, TrackKind::Audio) => {
                        return Err(OpError::Invalid("hidden is a picture-track switch"));
                    }
                    _ => {}
                }
                let Some((t, _)) = p.timeline.track_mut(*track) else {
                    return Err(OpError::MissingTrack(*track));
                };
                match switch {
                    TrackSwitch::Locked => t.locked = *on,
                    TrackSwitch::Muted => t.muted = *on,
                    TrackSwitch::Hidden => t.hidden = *on,
                    TrackSwitch::Solo => t.solo = *on,
                }
                Ok(())
            }

            O::AddClip {
                track,
                kind,
                start,
                duration,
                trim_in,
            } => {
                refuse_locked(p, *track)?;
                let id = p.alloc_id();
                let mut clip = Clip::new(id, kind.clone(), *start, *duration, *trim_in);
                if let ClipKind::Page(page) = &clip.kind {
                    page.accept()?;
                }
                if let ClipKind::Graphic(graphic) = &mut clip.kind {
                    nodes::adopt_graphic(graphic, &mut || p.alloc_id())?;
                }
                self.placed(p, *track, clip)
            }
            O::MoveClip { clip, track, start } => {
                refuse_clip_locked(p, *clip)?;
                refuse_locked(p, *track)?;
                let (mut moved, source_kind) = take_clip(&mut p.timeline, *clip)?;
                self.main_touched |= source_kind == TrackKind::Main;
                moved.start = *start;
                self.placed(p, *track, moved)
            }
            O::TrimClip {
                clip,
                edge,
                delta,
                ripple,
            } => {
                refuse_clip_locked(p, *clip)?;
                self.trim(p, *clip, *edge, *delta, *ripple)
            }
            O::SplitClip { clip, at } => {
                refuse_clip_locked(p, *clip)?;
                self.split(p, *clip, *at)
            }
            O::DeleteClip { clip, ripple } => {
                let loc = locate(&p.timeline, *clip)?;
                refuse_locked(p, loc.track)?;
                let (removed, kind) = take_clip(&mut p.timeline, *clip)?;
                self.main_touched |= kind == TrackKind::Main;
                let packed = kind == TrackKind::Main && p.timeline.magnet;
                if *ripple && !packed {
                    let end = removed.end()?;
                    let neg = Ticks(-removed.duration.0);
                    if let Some((track, _)) = p.timeline.track_mut(loc.track) {
                        shift_from(track, end, neg, None)?;
                    }
                }
                Ok(())
            }
            O::DuplicateClip { clip, track, start } => {
                let loc = locate(&p.timeline, *clip)?;
                refuse_locked(p, loc.track)?;
                let target = track.unwrap_or(loc.track);
                refuse_locked(p, target)?;
                let mut copy = get_clip(&p.timeline, *clip)?.clone();
                copy.refresh_ids(&mut || p.alloc_id());
                (copy.link, copy.group) = (None, None);
                self.born.push((copy.id, *clip));
                self.copies.push((copy.id, *clip));
                copy.start = match start {
                    Some(start) => *start,
                    None => copy.end()?,
                };
                self.placed(p, target, copy)
            }

            O::SetTransform { clip, transform } => with_clip(p, *clip, |c| {
                let moved = [
                    (
                        PropertyPath::PositionX,
                        transform.position_x - c.transform.position_x,
                    ),
                    (
                        PropertyPath::PositionY,
                        transform.position_y - c.transform.position_y,
                    ),
                ];
                for (path, by) in moved {
                    c.shift_keys(&path, [by, 0.0]);
                }
                c.transform = *transform;
            }),
            O::SetOpacity { clip, opacity } => with_clip(p, *clip, |c| c.opacity = *opacity),
            O::SetBlend { clip, blend } => with_clip(p, *clip, |c| c.blend = *blend),
            O::SetCrop { clip, crop } => with_clip(p, *clip, |c| c.transform.crop = *crop),
            O::SetMask { clip, mask } => with_clip(p, *clip, |c| {
                if mask.is_none() {
                    c.keyframes
                        .retain(|path, _| !matches!(path, crate::property::PropertyPath::Mask(_)));
                }
                c.mask = mask.clone();
            }),
            O::SetChromaKey { clip, chroma_key } => {
                with_clip(p, *clip, |c| c.chroma_key = *chroma_key)
            }
            O::SetSourceColor { clip, source_color } => {
                with_clip(p, *clip, |c| c.source_color = *source_color)
            }
            O::SetMotionBlur { clip, shutter } => with_clip(p, *clip, |c| c.motion_blur = *shutter),
            O::SetAdjustment { clip, adjustments } => {
                with_clip(p, *clip, |c| c.adjustments = adjustments.clone())
            }
            O::SetFilter { clip, filter } => with_clip(p, *clip, |c| c.filter = filter.clone()),
            O::SetLut { clip, lut } => with_clip(p, *clip, |c| c.lut = *lut),
            O::SetLutColors { asset, colors } => {
                let found = p.assets.iter_mut().find(|a| a.id == *asset);
                let lut = found.ok_or(OpError::MissingAsset(*asset))?;
                if lut.kind != AssetKind::Lut {
                    return Err(ProjectError::WrongAssetKind {
                        owner: asset.0,
                        asset: asset.0,
                    }
                    .into());
                }
                lut.lut_colors = *colors;
                Ok(())
            }
            O::SetTransition {
                clip,
                edge,
                transition,
            } => with_clip(p, *clip, |c| match edge {
                Edge::Head => c.transition_in = transition.clone(),
                Edge::Tail => c.transition_out = transition.clone(),
            }),
            O::SetAnimation {
                clip,
                slot,
                animation,
            } => {
                refuse_still(p, *clip)?;
                let mut set = get_clip(&p.timeline, *clip)?.clone();
                motions::set(&mut set, *slot, animation.as_ref(), &mut || p.alloc_id());
                with_clip(p, *clip, |c| *c = set)
            }
            O::AddAnimations { clip, animations } => {
                refuse_still(p, *clip)?;
                let mut added = get_clip(&p.timeline, *clip)?.clone();
                motions::add(&mut added, animations, &mut || p.alloc_id())?;
                with_clip(p, *clip, |c| *c = added)
            }
            O::UpdateAnimation {
                clip,
                animation,
                changes,
            } => with_clip_result(p, *clip, |c| motions::update(c, *animation, changes)),
            O::RemoveAnimation { clip, animation } => {
                with_clip_result(p, *clip, |c| motions::remove(c, *animation))
            }
            O::AnimationsToKeyframes { clip, animation } => {
                let canvas = p.canvas.clone();
                with_clip_result(p, *clip, |c| to_keyframes(c, &canvas, *animation))
            }

            O::SetSpeed { clip, rate } => {
                let speed = Speed::constant(*rate);
                self.retime(p, *clip, speed)
            }
            O::SetSpeedCurve { clip, curve } => {
                let reverse = get_clip(&p.timeline, *clip)?.speed.reverse;
                let speed = Speed {
                    curve: curve.clone(),
                    reverse,
                    ..Speed::default()
                };
                self.retime(p, *clip, speed)
            }
            O::Reverse { clip, reverse } => with_clip(p, *clip, |c| c.speed.reverse = *reverse),
            O::Freeze { clip, at, duration } => self.freeze(p, *clip, *at, *duration),

            O::AddEffect {
                clip,
                id,
                params,
                index,
            } => {
                let uid = p.alloc_id();
                let effect = EffectInstance {
                    uid,
                    version: 1,
                    id: id.clone(),
                    params: params.clone(),
                    enabled: true,
                };
                let at = *index;
                with_clip_result(p, *clip, |c| {
                    let position = at.unwrap_or(c.effects.len());
                    if position > c.effects.len() {
                        return Err(OpError::Invalid("effect index"));
                    }
                    c.effects.insert(position, effect);
                    Ok(())
                })
            }
            O::RemoveEffect { clip, uid } => with_clip_result(p, *clip, |c| {
                let position = effect_index(c, *uid)?;
                c.effects.remove(position);
                c.keyframes.retain(|path, _| !path_uses_effect(path, *uid));
                Ok(())
            }),
            O::UpdateEffect {
                clip,
                uid,
                params,
                enabled,
            } => with_clip_result(p, *clip, |c| {
                let position = effect_index(c, *uid)?;
                if let Some(params) = params {
                    c.effects[position].params = params.clone();
                    let effect = &c.effects[position];
                    let keep: Vec<_> = c
                        .keyframes
                        .keys()
                        .filter(|path| match path {
                            crate::property::PropertyPath::Effect { uid: u, param } => {
                                *u != *uid || effect.params.contains_key(param)
                            }
                            _ => true,
                        })
                        .cloned()
                        .collect();
                    c.keyframes.retain(|path, _| keep.contains(path));
                }
                if let Some(enabled) = enabled {
                    c.effects[position].enabled = *enabled;
                }
                Ok(())
            }),
            O::ReorderEffect { clip, uid, index } => with_clip_result(p, *clip, |c| {
                let position = effect_index(c, *uid)?;
                if *index >= c.effects.len() {
                    return Err(OpError::Invalid("effect index"));
                }
                let effect = c.effects.remove(position);
                c.effects.insert(*index, effect);
                Ok(())
            }),

            O::SetKeyframe {
                clip,
                path,
                time,
                value,
                interpolation,
            } => {
                refuse_still(p, *clip)?;
                with_clip_result(p, *clip, |c| {
                    let key = Keyframe {
                        time: *time,
                        value: *value,
                        interpolation: *interpolation,
                    };
                    match c.keyframes.get_mut(path) {
                        Some(track) => track.insert(key)?,
                        None => {
                            c.keyframes
                                .insert(path.clone(), single_key(*time, *value, *interpolation)?);
                        }
                    }
                    Ok(())
                })
            }
            O::RemoveKeyframe { clip, path, time } => with_clip_result(p, *clip, |c| {
                let track = c
                    .keyframes
                    .get_mut(path)
                    .ok_or(OpError::Invalid("keyframe"))?;
                track.remove(*time).ok_or(OpError::Invalid("keyframe"))?;
                if track.is_empty() {
                    c.keyframes.remove(path);
                }
                Ok(())
            }),
            O::AttachTrack { clip, keys } => with_clip_result(p, *clip, |c| {
                if !matches!(c.kind, ClipKind::Text(_) | ClipKind::Sticker { .. }) {
                    return Err(OpError::Invalid("attach_track clip"));
                }
                if keys.len() > MAX_KEYFRAMES {
                    return Err(OpError::Invalid("attach_track keyframe count"));
                }
                if keys.windows(2).any(|pair| pair[0].time >= pair[1].time) {
                    return Err(OpError::Invalid("attach_track keyframe times"));
                }
                if let Some(last) = keys.last()
                    && (last.time < Ticks::ZERO || last.time > c.duration)
                {
                    return Err(OpError::Invalid("attach_track keyframe time"));
                }
                let mut tracks = [
                    (PropertyPath::PositionX, KeyframeTrack::default()),
                    (PropertyPath::PositionY, KeyframeTrack::default()),
                    (PropertyPath::ScaleX, KeyframeTrack::default()),
                    (PropertyPath::ScaleY, KeyframeTrack::default()),
                    (PropertyPath::Rotation, KeyframeTrack::default()),
                ];
                for key in keys {
                    let values = [
                        key.position_x,
                        key.position_y,
                        key.scale_x,
                        key.scale_y,
                        key.rotation,
                    ];
                    for ((_, track), value) in tracks.iter_mut().zip(values) {
                        track.insert(Keyframe {
                            time: key.time,
                            value: value.into(),
                            interpolation: Interpolation::Linear,
                        })?;
                    }
                }
                c.keyframes
                    .retain(|path, _| !tracks.iter().any(|(tracked, _)| tracked == path));
                for (path, track) in tracks {
                    if !track.is_empty() {
                        c.keyframes.insert(path, track);
                    }
                }
                Ok(())
            }),

            O::AddText {
                track,
                content,
                start,
                duration,
            } => {
                let id = p.alloc_id();
                let kind = ClipKind::Text(Box::new(content.clone()));
                let clip = Clip::new(id, kind, *start, *duration, Ticks::ZERO);
                self.placed(p, *track, clip)
            }
            O::UpdateText { clip, content } => with_clip_result(p, *clip, |c| match &mut c.kind {
                ClipKind::Text(text) => {
                    **text = content.clone();
                    Ok(())
                }
                _ => Err(OpError::Invalid("clip kind")),
            }),
            O::AddSticker {
                track,
                asset,
                start,
                duration,
            } => {
                let id = p.alloc_id();
                let kind = ClipKind::Sticker { asset: *asset };
                let clip = Clip::new(id, kind, *start, *duration, Ticks::ZERO);
                self.placed(p, *track, clip)
            }

            O::AddNode {
                clip,
                parent,
                index,
                node,
            } => {
                let mut node = [(**node).clone()];
                nodes::adopt(&mut node, &mut || p.alloc_id())?;
                let [node] = node;
                with_clip_result(p, *clip, |c| nodes::add(c, *parent, *index, node))
            }
            O::UpdateNode {
                clip,
                node,
                changes,
            } => with_clip_result(p, *clip, |c| nodes::update(c, *node, changes)),
            O::MoveNode {
                clip,
                node,
                parent,
                index,
            } => with_clip_result(p, *clip, |c| nodes::relocate(c, &[*node], *parent, *index)),
            O::MoveNodes {
                clip,
                nodes,
                parent,
                index,
            } => with_clip_result(p, *clip, |c| nodes::relocate(c, nodes, *parent, *index)),
            O::DeleteNode { clip, node } => with_clip_result(p, *clip, |c| nodes::delete(c, *node)),
            O::SetGraphicSize {
                clip,
                width,
                height,
                fit,
            } => with_clip_result(p, *clip, |c| nodes::resize(c, *width, *height, *fit)),
            O::SetGraphicCamera { clip, camera } => {
                with_clip_result(p, *clip, |c| nodes::film(c, *camera))
            }
            O::PutOnDevice { clip, device } => nodes::put_on_device(p, *clip, device.clone()),
            O::ConvertToGraphic { clip } => nodes::convert(p, *clip),

            O::AddMarker {
                time,
                label,
                color,
                follow,
            } => {
                let id = p.alloc_id();
                p.markers.push(Marker {
                    id,
                    time: *time,
                    label: label.clone(),
                    color: *color,
                    follow: *follow,
                });
                p.markers.sort_by_key(|m| (m.time, m.id));
                Ok(())
            }
            O::MoveMarker { marker, time } => {
                let found = p
                    .markers
                    .iter_mut()
                    .find(|m| m.id == *marker)
                    .ok_or(OpError::MissingMarker(*marker))?;
                found.time = *time;
                p.markers.sort_by_key(|m| (m.time, m.id));
                Ok(())
            }
            O::AddPin { pin } => {
                let id = p.alloc_id();
                let mut pin = (**pin).clone();
                pin.id = id;
                p.pins.push(pin);
                Ok(())
            }
            O::SetPin { pin } => {
                let mut pins = p.pins.iter_mut();
                let old = pins.find(|old| old.id == pin.id);
                *old.ok_or(OpError::MissingPin(pin.id))? = (**pin).clone();
                Ok(())
            }
            O::RemovePin { pin } => {
                let before = p.pins.len();
                p.pins.retain(|old| old.id != *pin);
                match p.pins.len() == before {
                    true => Err(OpError::MissingPin(*pin)),
                    false => Ok(()),
                }
            }
            O::AddStill { still } => {
                let mut still = (**still).clone();
                still.refresh_ids(&mut || p.alloc_id());
                p.stills.push(still);
                Ok(())
            }
            O::SetStill { still } => {
                let mut stills = p.stills.iter_mut();
                let old = stills.find(|old| old.id == still.id);
                *old.ok_or(OpError::MissingStill(still.id))? = (**still).clone();
                Ok(())
            }
            O::RemoveStill { still } => {
                let at = still_at(p, *still)?;
                p.stills.remove(at);
                Ok(())
            }
            O::MoveStill { still, index } => {
                let at = still_at(p, *still)?;
                let moved = p.stills.remove(at);
                p.stills.insert((*index).min(p.stills.len()), moved);
                Ok(())
            }
            O::RemoveMarker { marker } => {
                let before = p.markers.len();
                p.markers.retain(|m| m.id != *marker);
                if p.markers.len() == before {
                    return Err(OpError::MissingMarker(*marker));
                }
                Ok(())
            }

            O::SetCanvas { canvas } => {
                p.canvas = canvas.clone();
                Ok(())
            }
            O::SetBackground { background } => {
                p.canvas.background = *background;
                Ok(())
            }
            O::SetColor { color } => {
                p.canvas.color = *color;
                Ok(())
            }
            O::RenameProject { name } => {
                p.name.clone_from(name);
                Ok(())
            }

            O::SetAudioProps { clip, audio } => with_clip(p, *clip, |c| c.audio = audio.clone()),
            O::SetSmartProcessing {
                clip,
                stabilization,
                deflicker,
                slowmo,
                cutout,
            } => with_clip(p, *clip, |c| {
                c.stabilization = *stabilization;
                c.deflicker = *deflicker;
                c.slowmo = *slowmo;
                c.cutout = *cutout;
            }),
            O::ExtractAudio { clip, track } => self.extract_audio(p, *clip, *track),

            O::CreateCompound { clips } => self.create_compound(p, clips),
            O::Ungroup { clip } => self.ungroup(p, *clip),

            O::ImportCaptions { cues, replace } => {
                let mut fresh = Vec::with_capacity(cues.len());
                for cue in cues {
                    let mut cue = cue.clone();
                    cue.id = p.alloc_id();
                    fresh.push(cue);
                }
                if *replace {
                    p.captions = Captions::default();
                    crate::project::visit_clips(&mut p.timeline, &mut |clip| clip.captions = None);
                }
                p.captions.cues.extend(fresh);
                p.captions.sort();
                Ok(())
            }
            O::AddCue { cue } => {
                let mut cue = cue.clone();
                cue.id = p.alloc_id();
                p.captions.cues.push(cue);
                p.captions.sort();
                Ok(())
            }
            O::UpdateCue { cue } => {
                let list = cue_list(p, cue.id)?;
                list.retain(|c| c.id != cue.id);
                list.push(cue.clone());
                sort_cues(list);
                Ok(())
            }
            O::RemoveCue { cue } => {
                cue_list(p, *cue)?.retain(|c| c.id != *cue);
                Ok(())
            }
            O::SplitCue { cue, at } => {
                let original = cue_mut(p, *cue)?.clone();
                let (first, mut second) = split_cue(&original, *at)?;
                second.id = p.alloc_id();
                *cue_mut(p, *cue)? = first;
                let list = cue_list(p, *cue)?;
                list.push(second);
                sort_cues(list);
                Ok(())
            }
            O::MergeCues { first, second } => {
                if first == second {
                    return Err(OpError::Invalid("cue merge"));
                }
                let other = cue_mut(p, *second)?.clone();
                let kept = cue_mut(p, *first)?;
                if kept.lane != other.lane {
                    return Err(OpError::Invalid("cue merge across caption lanes"));
                }
                let merged = merge_cues(kept, &other);
                *cue_mut(p, *first)? = merged;
                let list = cue_list(p, *first)?;
                let before = list.len();
                list.retain(|c| c.id != *second);
                if list.len() == before {
                    return Err(OpError::Invalid("cue merge across clips"));
                }
                sort_cues(list);
                Ok(())
            }
            O::StyleCues { cues, style } => {
                for id in cues {
                    cue_mut(p, *id)?.style = style.clone();
                }
                Ok(())
            }
            O::CaptionClips { clips, cues } => caption_clips(p, clips, cues),
            O::AttachCues { clip, cues } => attach_cues(p, *clip, cues),
            O::ReleaseCaptions { clip } => release_captions(p, *clip),

            O::LinkClips { clips } => links::link(p, clips),
            O::UnlinkClips { clips } => clips
                .iter()
                .try_for_each(|clip| with_clip(p, *clip, |c| c.link = None)),
            O::SyncLink { clip } => links::sync(p, *clip),
            O::GroupClips { clips, name } => links::group(p, clips, name.clone()),
            O::ReleaseGroup { group } => links::ungroup(p, *group),
            O::SetFollow { item, on } => {
                if let Some(marker) = p.markers.iter_mut().find(|marker| marker.id == *item) {
                    marker.follow = *on;
                    return Ok(());
                }
                if locate(&p.timeline, *item)?.kind == TrackKind::Main {
                    return Err(OpError::MainTrack);
                }
                with_clip(p, *item, |c| c.follow = *on)
            }

            O::SetTeleprompter { teleprompter } => {
                p.teleprompter = teleprompter.clone();
                Ok(())
            }
            O::SetProjectKind { kind } => {
                p.kind = *kind;
                Ok(())
            }
            O::SetBrief { brief } => {
                p.brief = (**brief).clone();
                Ok(())
            }
            O::SetBrand { brand } => {
                p.brand = brand.clone();
                Ok(())
            }

            O::AddTemplate {
                track,
                start,
                duration,
                template,
                values,
            } => {
                refuse_locked(p, *track)?;
                let clip = template.clip(*start, *duration, values, &mut || p.alloc_id())?;
                self.placed(p, *track, clip)
            }
            O::SetControl { clip, name, value } => {
                with_clip_result(p, *clip, |c| nodes::set_control(c, name, value))
            }
            O::SetPage { clip, html, fit } => with_clip_result(p, *clip, |c| {
                page::change(c, |page| {
                    let mut new = page.with_html(html)?;
                    new.fit = fit.unwrap_or(page.fit);
                    Ok(new)
                })
            }),
            O::SetPageElement {
                clip,
                element,
                html,
            } => with_clip_result(p, *clip, |c| {
                page::change(c, |page| page.with_element(element, html))
            }),
            O::SetPagePicture { clip, old, new } => with_clip_result(p, *clip, |c| {
                page::change(c, |page| page.with_picture(*old, *new))
            }),
            O::PageToGraphic { clip, graphic } => {
                let mut graphic = graphic.clone();
                graphic.refresh_ids(&mut || p.alloc_id());
                with_clip_result(p, *clip, |c| page::to_graphic(c, graphic))
            }
            O::SetControls { clip, controls } => {
                with_clip_result(p, *clip, |c| nodes::set_controls(c, controls))
            }
        }
    }

    fn add_track(
        &mut self,
        p: &mut Project,
        kind: TrackKind,
        index: Option<usize>,
    ) -> Result<(), OpError> {
        let id = p.alloc_id();
        let track = Track::new(id);
        let overlay = kind == TrackKind::Overlay;
        let list = match kind {
            TrackKind::Main => return Err(OpError::MainTrack),
            TrackKind::Overlay => &mut p.timeline.overlay,
            TrackKind::Audio => &mut p.timeline.audio,
        };
        let position = match index {
            Some(i) if i > list.len() => return Err(OpError::Invalid("track index")),
            Some(i) => i,
            None if overlay => 0,
            None => list.len(),
        };
        list.insert(position, track);
        Ok(())
    }

    fn trim(
        &mut self,
        p: &mut Project,
        id: Id,
        edge: Edge,
        delta: Ticks,
        ripple: bool,
    ) -> Result<(), OpError> {
        let loc = locate(&p.timeline, id)?;
        let magnet = loc.kind == TrackKind::Main && p.timeline.magnet;
        let rippling = ripple || magnet;
        let old_end = get_clip(&p.timeline, id)?.end()?;
        let old_start = get_clip(&p.timeline, id)?.start;
        let clip = clip_mut(p, id)?;
        match edge {
            Edge::Head => {
                trim_head(clip, delta)?;
                if rippling {
                    clip.start = old_start;
                }
            }
            Edge::Tail => trim_tail(clip, delta)?,
        }
        if rippling {
            let shift = match edge {
                Edge::Head => Ticks(-delta.0),
                Edge::Tail => delta,
            };
            let (track, _) = p
                .timeline
                .track_mut(loc.track)
                .ok_or(OpError::MissingTrack(loc.track))?;
            shift_from(track, old_end, shift, Some(id))?;
        }
        let (track, kind) = p
            .timeline
            .track_mut(loc.track)
            .ok_or(OpError::MissingTrack(loc.track))?;
        sort_track(track);
        self.main_touched |= kind == TrackKind::Main;
        Ok(())
    }

    fn split(&mut self, p: &mut Project, id: Id, at: Ticks) -> Result<(), OpError> {
        let loc = locate(&p.timeline, id)?;
        let (left, mut right) = split(get_clip(&p.timeline, id)?, at)?;
        right.refresh_ids(&mut || p.alloc_id());
        self.born.push((right.id, id));
        *clip_mut(p, id)? = left;
        let (track, kind) = p
            .timeline
            .track_mut(loc.track)
            .ok_or(OpError::MissingTrack(loc.track))?;
        track.clips.push(right);
        sort_track(track);
        self.main_touched |= kind == TrackKind::Main;
        Ok(())
    }

    /// Change a clip's speed while keeping the source range it plays.
    fn retime(&mut self, p: &mut Project, id: Id, speed: Speed) -> Result<(), OpError> {
        let loc = locate(&p.timeline, id)?;
        let frame = p.canvas.frame_rate.ticks_per_frame();
        {
            let clip = clip_mut(p, id)?;
            let span = clip.time_map()?.source_span();
            clip.speed = speed;
            let probe = TimeMap::new(&clip.speed, clip.trim_in, Ticks(1))?;
            let length = probe.timeline_duration(span)?.max(Ticks(1));
            clip.duration = without_rounding(length, frame, clip.speed.rate);
            fit_to_duration(clip);
        }
        self.main_touched |= loc.kind == TrackKind::Main;
        Ok(())
    }

    fn freeze(&mut self, p: &mut Project, id: Id, at: Ticks, hold: Ticks) -> Result<(), OpError> {
        let loc = locate(&p.timeline, id)?;
        let clip = get_clip(&p.timeline, id)?.clone();
        let asset = match &clip.kind {
            ClipKind::Media { asset } => *asset,
            _ => return Err(OpError::Invalid("freeze source")),
        };
        let is_visual = p
            .asset(asset)
            .is_some_and(|a| matches!(a.kind, AssetKind::Video | AssetKind::Image));
        if !is_visual {
            return Err(OpError::Invalid("freeze source"));
        }
        let offset = at.checked_sub(clip.start)?;
        if offset < Ticks::ZERO || offset >= clip.duration {
            return Err(OpError::Invalid("freeze point"));
        }
        if hold <= Ticks::ZERO {
            return Err(OpError::Invalid("duration"));
        }
        let source_time = clip.time_map()?.source_time(offset)?;
        let freeze_id = p.alloc_id();
        let freeze = Clip::new(
            freeze_id,
            ClipKind::Freeze { asset, source_time },
            at,
            hold,
            Ticks::ZERO,
        );
        let old_end = clip.end()?;
        let mut right = if offset > Ticks::ZERO {
            let (left, mut right) = split(&clip, at)?;
            right.refresh_ids(&mut || p.alloc_id());
            self.born.push((right.id, id));
            *clip_mut(p, id)? = left;
            right
        } else {
            take_clip(&mut p.timeline, id)?.0
        };
        right.start = at.checked_add(hold)?;
        let (track, kind) = p
            .timeline
            .track_mut(loc.track)
            .ok_or(OpError::MissingTrack(loc.track))?;
        shift_from(track, old_end, hold, None)?;
        track.clips.push(right);
        track.clips.push(freeze);
        sort_track(track);
        self.main_touched |= kind == TrackKind::Main;
        Ok(())
    }

    fn extract_audio(&mut self, p: &mut Project, id: Id, track: Option<Id>) -> Result<(), OpError> {
        let source = get_clip(&p.timeline, id)?.clone();
        let ClipKind::Media { asset } = source.kind else {
            return Err(OpError::Invalid("clip kind"));
        };
        if p.asset(asset).map(|a| a.kind) != Some(AssetKind::Video) {
            return Err(OpError::Invalid("clip kind"));
        }
        let target = match track {
            Some(target) => {
                if p.timeline.audio.iter().all(|t| t.id != target) {
                    return Err(OpError::MissingTrack(target));
                }
                target
            }
            None => {
                let free = p.timeline.audio.iter().find(|t| {
                    t.clips.iter().all(|c| {
                        let end = c.end().unwrap_or(c.start);
                        let source_end = source.end().unwrap_or(source.start);
                        c.start >= source_end || end <= source.start
                    })
                });
                match free {
                    Some(t) => t.id,
                    None => {
                        let new_id = p.alloc_id();
                        p.timeline.audio.push(Track::new(new_id));
                        new_id
                    }
                }
            }
        };
        let audio_id = p.alloc_id();
        let mut audio = Clip::new(
            audio_id,
            ClipKind::Media { asset },
            source.start,
            source.duration,
            source.trim_in,
        );
        audio.speed = source.speed.clone();
        audio.audio = source.audio.clone();
        audio.audio.extracted_from = Some(id);
        // The captions stay with the sound, and the sound stays with its picture.
        audio.captions = source.captions;
        let link = source.link.unwrap_or_else(|| Link {
            id: p.alloc_id(),
            sync: Ticks::ZERO,
        });
        audio.link = Some(link);
        self.placed(p, target, audio)?;
        with_clip(p, id, |c| {
            c.audio.mute = true;
            c.captions = None;
            c.link = Some(link);
        })
    }

    fn create_compound(&mut self, p: &mut Project, ids: &[Id]) -> Result<(), OpError> {
        let first = *ids.first().ok_or(OpError::Invalid("clips"))?;
        let loc = locate(&p.timeline, first)?;
        if loc.kind == TrackKind::Audio {
            return Err(OpError::Invalid("track kind"));
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut start = Ticks(i64::MAX);
        let mut end = Ticks::ZERO;
        for id in ids {
            if !seen.insert(*id) {
                return Err(OpError::Invalid("clips"));
            }
            let found = locate(&p.timeline, *id)?;
            if found.track != loc.track {
                return Err(OpError::Invalid("clips"));
            }
            let clip = get_clip(&p.timeline, *id)?;
            start = start.min(clip.start);
            end = end.max(clip.end()?);
        }
        let track_clips = p
            .timeline
            .track(loc.track)
            .ok_or(OpError::MissingTrack(loc.track))?
            .0
            .clips
            .clone();
        for other in &track_clips {
            if !seen.contains(&other.id) && other.start < end && start < other.end()? {
                return Err(OpError::Overlap {
                    track: loc.track,
                    clip: first,
                    other: other.id,
                });
            }
        }
        let mut moved = Vec::new();
        let mut link = None;
        let mut groups = std::collections::BTreeSet::new();
        let mut follow = false;
        for id in ids {
            let (mut clip, _) = take_clip(&mut p.timeline, *id)?;
            clip.start = clip.start.checked_sub(start)?;
            // The compound takes the place of its clips in links and groups.
            groups.insert(clip.group.take());
            follow |= std::mem::take(&mut clip.follow);
            if let Some(own) = clip.link.take().filter(|_| clip.speed.is_default()) {
                let sync = clip
                    .start
                    .checked_sub(clip.trim_in)?
                    .checked_add(own.sync)?;
                link = link.or(Some((clip.id, Link { id: own.id, sync })));
            }
            moved.push(clip);
        }
        moved.sort_by_key(|c| (c.start, c.id));
        let nested_track = p.alloc_id();
        let nested_main = p.alloc_id();
        let mut nested = Timeline::new(nested_main);
        nested.magnet = false;
        if loc.kind == TrackKind::Main {
            nested.main.clips = moved;
        } else {
            nested.overlay.push(Track {
                id: nested_track,
                clips: moved,
                ..Track::new(nested_track)
            });
        }
        let compound_id = p.alloc_id();
        let mut compound = Clip::new(
            compound_id,
            ClipKind::Compound {
                timeline: Box::new(nested),
            },
            start,
            end.checked_sub(start)?,
            Ticks::ZERO,
        );
        if let Some((inner, link)) = link {
            self.born.push((compound_id, inner));
            compound.link = Some(link);
        }
        compound.group = groups.pop_first().flatten().filter(|_| groups.is_empty());
        compound.follow = follow;
        self.placed(p, loc.track, compound)
    }

    fn ungroup(&mut self, p: &mut Project, id: Id) -> Result<(), OpError> {
        let loc = locate(&p.timeline, id)?;
        let (compound, _) = take_clip(&mut p.timeline, id)?;
        let ClipKind::Compound { timeline } = compound.kind else {
            return Err(OpError::Invalid("clip kind"));
        };
        if !compound.speed.is_default() || compound.trim_in != Ticks::ZERO {
            return Err(OpError::Invalid("compound speed"));
        }
        let mut nested = *timeline;
        let offset = compound.start;
        let shift = |track: &mut Track| -> Result<(), OpError> {
            for clip in &mut track.clips {
                clip.start = clip.start.checked_add(offset)?;
            }
            Ok(())
        };
        shift(&mut nested.main)?;
        for track in nested.overlay.iter_mut().chain(nested.audio.iter_mut()) {
            shift(track)?;
        }
        let tracks = std::iter::once(&mut nested.main).chain(&mut nested.overlay);
        let mut link = compound.link;
        for clip in tracks.flat_map(|track| &mut track.clips) {
            clip.group = compound.group;
            clip.follow = compound.follow;
            let timed = matches!(
                clip.kind,
                ClipKind::Media { .. } | ClipKind::Compound { .. }
            );
            if let Some(own) = link.take_if(|_| timed && clip.speed.is_default()) {
                let inside = clip.start.checked_sub(offset)?;
                let sync = own.sync.checked_sub(inside)?.checked_add(clip.trim_in)?;
                clip.link = Some(Link { id: own.id, sync });
                self.born.push((clip.id, id));
            }
        }
        self.main_touched |= loc.kind == TrackKind::Main;
        let reuse_track = loc.kind == TrackKind::Overlay && nested.main.clips.is_empty();
        for clip in nested.main.clips {
            self.placed(p, loc.track, clip)?;
        }
        for (position, track) in nested.overlay.into_iter().enumerate() {
            if reuse_track && position == 0 {
                for clip in track.clips {
                    self.placed(p, loc.track, clip)?;
                }
            } else {
                let at = position.min(p.timeline.overlay.len());
                p.timeline.overlay.insert(at, track);
            }
        }
        p.timeline.audio.extend(nested.audio);
        Ok(())
    }
}

/// `length`, or the whole frames it stands for: a speed that is dragged and set back leaves some
/// millionths of a second from rounding at every step. Never more than 0.1 ms of the source.
fn without_rounding(length: Ticks, frame: Ticks, rate: Rational) -> Ticks {
    let rounding = (70_000 * rate.den() / rate.num().max(1)).clamp(1, 70_000);
    let frames = (length.0 + frame.0 / 2) / frame.0;
    let whole = frames * frame.0;
    match frames > 0 && whole.abs_diff(length.0) <= rounding.unsigned_abs() {
        true => Ticks(whole),
        false => length,
    }
}

fn effect_index(clip: &Clip, uid: Id) -> Result<usize, OpError> {
    clip.effects
        .iter()
        .position(|e| e.uid == uid)
        .ok_or(OpError::MissingEffect { clip: clip.id, uid })
}

fn path_uses_effect(path: &crate::property::PropertyPath, uid: Id) -> bool {
    matches!(path, crate::property::PropertyPath::Effect { uid: u, .. } if *u == uid)
}

fn still_at(p: &Project, id: Id) -> Result<usize, OpError> {
    let mut stills = p.stills.iter();
    let at = stills.position(|still| still.id == id);
    at.ok_or(OpError::MissingStill(id))
}

fn cue_list(p: &mut Project, id: Id) -> Result<&mut Vec<Cue>, OpError> {
    p.captions.list_mut(id).ok_or(OpError::MissingCue(id))
}

fn cue_mut(p: &mut Project, id: Id) -> Result<&mut Cue, OpError> {
    let mut list = cue_list(p, id)?.iter_mut();
    list.find(|c| c.id == id).ok_or(OpError::MissingCue(id))
}

fn reorder_track(timeline: &mut Timeline, track: Id, index: usize) -> Result<(), OpError> {
    if track == timeline.main.id {
        return Err(OpError::MainTrack);
    }
    for list in [&mut timeline.overlay, &mut timeline.audio] {
        if let Some(position) = list.iter().position(|t| t.id == track) {
            if index >= list.len() {
                return Err(OpError::Invalid("track index"));
            }
            let moved = list.remove(position);
            list.insert(index, moved);
            return Ok(());
        }
    }
    Err(OpError::MissingTrack(track))
}
