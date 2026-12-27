//! Clip-level editing mechanics shared by the operations: trimming through the time map, splitting,
//! fitting timed decorations to a new length, and placing clips on tracks.

use crate::clip::{Clip, ClipKind};
use crate::graphic::NodeKind;
use crate::keyframe::{KeyValue, KeyframeTrack};
use crate::motion;
use crate::op::OpError;
use crate::project::{Id, Timeline, Track, TrackKind};
use crate::speed::TimeMap;
use crate::time::Ticks;

/// Whether the clip's `trim_in` and speed describe a source range (as opposed to a generated clip).
fn plays_source(clip: &Clip) -> bool {
    matches!(
        clip.kind,
        ClipKind::Media { .. }
            | ClipKind::Sticker { .. }
            | ClipKind::Compound { .. }
            | ClipKind::Page(_)
    )
}

fn bad_duration() -> OpError {
    OpError::Invalid("duration")
}

/// Shrink the decorations that no longer fit the clip's duration: out-edges first, then in-edges.
pub(crate) fn fit_to_duration(clip: &mut Clip) {
    let d = clip.duration;
    let clamp_pair = |first: &mut Ticks, second: &mut Ticks| {
        if first.0.saturating_add(second.0) > d.0 {
            *second = Ticks((d.0 - first.0).max(0));
            if first.0 > d.0 {
                *first = d;
            }
        }
    };
    clamp_pair(&mut clip.audio.fade_in, &mut clip.audio.fade_out);
    if let (Some(a), Some(b)) = (&mut clip.transition_in, &mut clip.transition_out) {
        clamp_pair(&mut a.duration, &mut b.duration);
    }
    for t in [&mut clip.transition_in, &mut clip.transition_out]
        .into_iter()
        .flatten()
    {
        t.duration = t.duration.min(d);
    }
    for slot in [&mut clip.transition_in, &mut clip.transition_out] {
        if slot.as_ref().is_some_and(|t| t.duration <= Ticks::ZERO) {
            *slot = None;
        }
    }
}

/// What an edge that a split made lies away from the true end of the animated length once `more` is
/// cut off. A true end stays one, so entrances and exits move with it.
fn still_cut(cut: Ticks, more: Ticks) -> Ticks {
    if cut > Ticks::ZERO {
        Ticks(cut.0.saturating_add(more.0).max(0))
    } else {
        cut
    }
}

/// Move the clip's start edge by `delta` (positive shortens it). The clip keeps showing the same
/// source frames at the same timeline times: `start`, `trim_in`, the speed-curve offset and the
/// keyframes follow.
pub(crate) fn trim_head(clip: &mut Clip, delta: Ticks) -> Result<(), OpError> {
    let old_duration = clip.duration;
    let new_duration = old_duration.checked_sub(delta)?;
    if new_duration <= Ticks::ZERO {
        return Err(bad_duration());
    }
    if plays_source(clip) {
        let mut probe = clip.speed.clone();
        if delta < Ticks::ZERO && probe.curve.is_some() {
            probe.curve_offset = probe.curve_offset.checked_add(delta)?;
        }
        let region =
            TimeMap::new(&probe, Ticks::ZERO, Ticks(delta.0.saturating_abs()))?.source_span();
        if !clip.speed.reverse {
            clip.trim_in = if delta >= Ticks::ZERO {
                clip.trim_in.checked_add(region)?
            } else {
                clip.trim_in.checked_sub(region)?
            };
            if clip.trim_in < Ticks::ZERO {
                return Err(OpError::Invalid("trim_in"));
            }
        }
        if clip.speed.curve.is_some() {
            clip.speed.curve_offset = clip.speed.curve_offset.checked_add(delta)?;
        }
    }
    if let ClipKind::Graphic(graphic) = &mut clip.kind {
        graphic.visit_mut(&mut |node| {
            if let NodeKind::Device(device) = &mut node.kind {
                device.begin_later(delta);
            }
        });
    }
    clip.start = clip.start.checked_add(delta)?;
    clip.duration = new_duration;
    clip.animation_cut.head = still_cut(clip.animation_cut.head, delta);
    let keyframes = std::mem::take(&mut clip.keyframes);
    for (path, track) in keyframes {
        let moved = if delta >= Ticks::ZERO {
            track.slice(delta, old_duration)
        } else {
            track.shifted(Ticks(-delta.0))?
        };
        if !moved.is_empty() {
            clip.keyframes.insert(path, moved);
        }
    }
    fit_to_duration(clip);
    Ok(())
}

/// Move the clip's end edge by `delta` (positive lengthens it).
pub(crate) fn trim_tail(clip: &mut Clip, delta: Ticks) -> Result<(), OpError> {
    let new_duration = clip.duration.checked_add(delta)?;
    if new_duration <= Ticks::ZERO {
        return Err(bad_duration());
    }
    if plays_source(clip) && clip.speed.reverse {
        let old_span = TimeMap::new(&clip.speed, clip.trim_in, clip.duration)?.source_span();
        let new_span = TimeMap::new(&clip.speed, clip.trim_in, new_duration)?.source_span();
        let trim_in = clip.trim_in.checked_add(old_span)?.checked_sub(new_span)?;
        if trim_in < Ticks::ZERO {
            return Err(OpError::Invalid("trim_in"));
        }
        clip.trim_in = trim_in;
    }
    clip.duration = new_duration;
    clip.animation_cut.tail = still_cut(clip.animation_cut.tail, Ticks(-delta.0));
    fit_to_duration(clip);
    Ok(())
}

/// Cut `clip` at absolute timeline time `at`. Both halves keep the original id and effect uids;
/// the caller gives the right half fresh ones.
pub(crate) fn split(clip: &Clip, at: Ticks) -> Result<(Clip, Clip), OpError> {
    let offset = at.checked_sub(clip.start)?;
    if offset <= Ticks::ZERO || offset >= clip.duration {
        return Err(OpError::Invalid("split point"));
    }
    let mut left = clip.clone();
    left.transition_out = None;
    left.audio.fade_out = Ticks::ZERO;
    let mut right = clip.clone();
    right.transition_in = None;
    right.audio.fade_in = Ticks::ZERO;
    for track in left.keyframes.values_mut() {
        *track = track.slice(Ticks::ZERO, offset);
    }
    trim_tail(&mut left, Ticks(offset.0 - clip.duration.0))?;
    trim_head(&mut right, offset)?;
    let halves = motion::split(clip, offset);
    for (half, (animations, cut)) in [&mut left, &mut right].into_iter().zip(halves) {
        (half.animations, half.animation_cut) = (animations, cut);
    }
    Ok((left, right))
}

/// Shift every clip of `track` that starts at or after `from` by `delta`, except `skip`.
pub(crate) fn shift_from(
    track: &mut Track,
    from: Ticks,
    delta: Ticks,
    skip: Option<Id>,
) -> Result<(), OpError> {
    for clip in &mut track.clips {
        if clip.start >= from && Some(clip.id) != skip {
            clip.start = clip.start.checked_add(delta)?;
        }
    }
    Ok(())
}

/// Pack the track's clips end to end from zero (the main-track magnet).
pub(crate) fn close_gaps(track: &mut Track) -> Result<(), OpError> {
    let mut cursor = Ticks::ZERO;
    for clip in &mut track.clips {
        clip.start = cursor;
        cursor = cursor.checked_add(clip.duration)?;
    }
    Ok(())
}

pub(crate) fn sort_track(track: &mut Track) {
    track.clips.sort_by_key(|c| (c.start, c.id));
}

/// Put `clip` on `track`. On a magnetic main track the clip is inserted and later clips ripple
/// right; everywhere else it must fit between its neighbours. Returns whether the main track
/// changed (the caller then closes gaps).
pub(crate) fn place(timeline: &mut Timeline, track_id: Id, clip: Clip) -> Result<bool, OpError> {
    let magnet = timeline.magnet;
    let (track, kind) = timeline
        .track_mut(track_id)
        .ok_or(OpError::MissingTrack(track_id))?;
    let start = clip.start;
    let end = clip.end()?;
    let rippling = kind == TrackKind::Main && magnet;
    for other in &track.clips {
        let other_end = other.end()?;
        let collides = if rippling {
            other.start < start && other_end > start
        } else {
            other.start < end && start < other_end
        };
        if collides {
            return Err(OpError::Overlap {
                track: track_id,
                clip: clip.id,
                other: other.id,
            });
        }
    }
    if rippling {
        shift_from(track, start, clip.duration, None)?;
    }
    track.clips.push(clip);
    sort_track(track);
    Ok(kind == TrackKind::Main)
}

/// A keyframe track holding only `key`.
pub(crate) fn single_key(
    time: Ticks,
    value: KeyValue,
    interpolation: crate::keyframe::Interpolation,
) -> Result<KeyframeTrack<KeyValue>, OpError> {
    Ok(KeyframeTrack::new(vec![crate::keyframe::Keyframe {
        time,
        value,
        interpolation,
    }])?)
}
