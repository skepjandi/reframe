//! Small lookups and cue editing used by the operation layer.

use crate::caption::{Cue, Word};
use crate::clip::Clip;
use crate::op::OpError;
use crate::project::{ClipLoc, Id, Project, Timeline, TrackKind};
use crate::time::Ticks;

pub(crate) fn locate(timeline: &Timeline, id: Id) -> Result<ClipLoc, OpError> {
    timeline.find_clip(id).ok_or(OpError::MissingClip(id))
}

pub(crate) fn get_clip(timeline: &Timeline, id: Id) -> Result<&Clip, OpError> {
    timeline.clip(id).ok_or(OpError::MissingClip(id))
}

/// Refuse an operation that would edit a locked track.
pub(crate) fn refuse_locked(project: &Project, track: Id) -> Result<(), OpError> {
    if let Some((t, _)) = project.timeline.track(track)
        && t.locked
    {
        return Err(OpError::TrackLocked(track));
    }
    Ok(())
}

/// Refuse an operation that would edit the locked track a clip sits on.
pub(crate) fn refuse_clip_locked(project: &Project, clip: Id) -> Result<(), OpError> {
    if project.still_of(clip).is_some() {
        return Ok(());
    }
    let loc = locate(&project.timeline, clip)?;
    refuse_locked(project, loc.track)
}

/// A clip of the timeline, or the picture of a still. What moves, cuts or sorts clips looks for them
/// with [`locate`] and so never finds a still.
pub(crate) fn clip_mut(project: &mut Project, id: Id) -> Result<&mut Clip, OpError> {
    if let Some(at) = project.stills.iter().position(|still| still.clip.id == id) {
        return Ok(&mut project.stills[at].clip);
    }
    let loc = locate(&project.timeline, id)?;
    let (track, _) = project
        .timeline
        .track_mut(loc.track)
        .ok_or(OpError::MissingTrack(loc.track))?;
    track
        .clips
        .get_mut(loc.index)
        .ok_or(OpError::MissingClip(id))
}

/// The picture of a still is shown at rest, so a key or an animation in it would never be seen.
pub(crate) fn refuse_still(project: &Project, clip: Id) -> Result<(), OpError> {
    match project.still_of(clip) {
        Some(_) => Err(OpError::StillMoves),
        None => Ok(()),
    }
}

pub(crate) fn with_clip(
    project: &mut Project,
    id: Id,
    change: impl FnOnce(&mut Clip),
) -> Result<(), OpError> {
    change(clip_mut(project, id)?);
    Ok(())
}

pub(crate) fn with_clip_result(
    project: &mut Project,
    id: Id,
    change: impl FnOnce(&mut Clip) -> Result<(), OpError>,
) -> Result<(), OpError> {
    change(clip_mut(project, id)?)
}

/// Remove a clip from its track and return it with the kind of track it left.
pub(crate) fn take_clip(timeline: &mut Timeline, id: Id) -> Result<(Clip, TrackKind), OpError> {
    let loc = locate(timeline, id)?;
    let (track, kind) = timeline
        .track_mut(loc.track)
        .ok_or(OpError::MissingTrack(loc.track))?;
    Ok((track.clips.remove(loc.index), kind))
}

fn join_words(words: &[Word]) -> String {
    words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Split a cue at `at`; the second half carries a placeholder id the caller replaces.
pub(crate) fn split_cue(cue: &Cue, at: Ticks) -> Result<(Cue, Cue), OpError> {
    if at <= cue.start || at >= cue.end {
        return Err(OpError::Invalid("split point"));
    }
    let mut first = cue.clone();
    let mut second = cue.clone();
    first.end = at;
    second.start = at;
    if cue.words.is_empty() {
        let tokens: Vec<&str> = cue.text.split_whitespace().collect();
        if tokens.len() < 2 {
            return Err(OpError::Invalid("cue split"));
        }
        let total = i128::from(cue.end.0 - cue.start.0);
        let done = i128::from(at.0 - cue.start.0);
        let count = tokens.len() as i128;
        let cut = ((count * done + total / 2) / total).clamp(1, count - 1) as usize;
        first.text = tokens[..cut].join(" ");
        second.text = tokens[cut..].join(" ");
    } else {
        let (mut head, mut tail) = (Vec::new(), Vec::new());
        for word in &cue.words {
            if word.start >= at {
                tail.push(word.clone());
            } else {
                let mut kept = word.clone();
                kept.end = kept.end.min(at);
                head.push(kept);
            }
        }
        if head.is_empty() || tail.is_empty() {
            return Err(OpError::Invalid("cue split"));
        }
        first.text = join_words(&head);
        second.text = join_words(&tail);
        first.words = head;
        second.words = tail;
    }
    Ok((first, second))
}

/// Join two cues in time order into one with the first cue's id and styling.
pub(crate) fn merge_cues(a: &Cue, b: &Cue) -> Cue {
    let (early, late) = if (a.start, a.id) <= (b.start, b.id) {
        (a, b)
    } else {
        (b, a)
    };
    let mut merged = a.clone();
    merged.start = early.start.min(late.start);
    merged.end = early.end.max(late.end);
    merged.text = format!("{} {}", early.text, late.text);
    merged.words = if early.words.is_empty() || late.words.is_empty() {
        Vec::new()
    } else {
        early.words.iter().chain(&late.words).cloned().collect()
    };
    merged
}
