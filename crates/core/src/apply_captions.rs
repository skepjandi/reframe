//! The operations that give captions to clips and take them back, and the upkeep of caption sets.

use std::collections::BTreeSet;

use crate::apply_helpers::{get_clip, refuse_clip_locked, with_clip};
use crate::caption::{CaptionSet, Cue, Word, sort_cues};
use crate::clip::{Clip, ClipKind};
use crate::op::OpError;
use crate::placed::excerpt;
use crate::project::{Id, Project};
use crate::template::visit_clips;

/// Drops the sets that hold no cue or that no clip names, so that deleting the last clip of a
/// recording deletes its captions.
pub(crate) fn drop_unused(p: &mut Project) {
    if p.captions.sets.is_empty() {
        return;
    }
    let sets = p.captions.sets.iter();
    let full: BTreeSet<Id> = sets.filter(|s| !s.cues.is_empty()).map(|s| s.id).collect();
    let mut used = BTreeSet::new();
    visit_clips(&mut p.timeline, &mut |clip| {
        clip.captions = clip.captions.filter(|set| full.contains(set));
        used.extend(clip.captions);
    });
    p.captions.sets.retain(|set| used.contains(&set.id));
}

fn media_asset(clip: &Clip) -> Result<Id, OpError> {
    match clip.kind {
        ClipKind::Media { asset } => Ok(asset),
        _ => Err(OpError::Invalid("clip kind")),
    }
}

/// `clips` without a repeated one, all of them playing one asset on tracks that are not locked.
fn clips_of_one_asset(p: &Project, clips: &[Id]) -> Result<BTreeSet<Id>, OpError> {
    let mut assets = BTreeSet::new();
    for id in clips {
        refuse_clip_locked(p, *id)?;
        assets.insert(media_asset(get_clip(&p.timeline, *id)?)?);
    }
    if assets.len() != 1 {
        return Err(OpError::Invalid("clips"));
    }
    Ok(clips.iter().copied().collect())
}

pub(crate) fn caption_clips(p: &mut Project, clips: &[Id], cues: &[Cue]) -> Result<(), OpError> {
    let clips = clips_of_one_asset(p, clips)?;
    let lanes: BTreeSet<u8> = cues.iter().map(|cue| cue.lane).collect();
    // Clips that share captions go on sharing them, and keep what they had in the other lanes.
    let mut groups: Vec<(Option<Id>, Vec<Id>)> = Vec::new();
    for id in clips {
        let set = get_clip(&p.timeline, id)?.captions;
        match groups.iter_mut().find(|(of, _)| *of == set) {
            Some((_, members)) => members.push(id),
            None => groups.push((set, vec![id])),
        }
    }
    for (old, members) in groups {
        let old = old.and_then(|id| p.captions.set(id));
        let kept = old.into_iter().flat_map(|set| &set.cues);
        let kept = kept.filter(|cue| !lanes.contains(&cue.lane)).cloned();
        let kept: Vec<Cue> = kept.collect();
        let mut fresh = Vec::with_capacity(kept.len() + cues.len());
        for mut cue in kept.into_iter().chain(cues.iter().cloned()) {
            // A copy: clips that are not named may still show the old set.
            cue.id = p.alloc_id();
            fresh.push(cue);
        }
        sort_cues(&mut fresh);
        let set = p.alloc_id();
        p.captions.sets.push(CaptionSet {
            id: set,
            cues: fresh,
        });
        for id in members {
            with_clip(p, id, |clip| clip.captions = Some(set))?;
        }
    }
    Ok(())
}

pub(crate) fn attach_cues(p: &mut Project, id: Id, cues: &[Id]) -> Result<(), OpError> {
    refuse_clip_locked(p, id)?;
    let clip = get_clip(&p.timeline, id)?.clone();
    media_asset(&clip)?;
    let wanted: BTreeSet<Id> = cues.iter().copied().collect();
    let (moved, stay): (Vec<Cue>, Vec<Cue>) = std::mem::take(&mut p.captions.cues)
        .into_iter()
        .partition(|cue| wanted.contains(&cue.id));
    p.captions.cues = stay;
    if let Some(missing) = wanted
        .iter()
        .find(|id| moved.iter().all(|cue| cue.id != **id))
    {
        return Err(OpError::MissingCue(*missing));
    }
    let moved = moved
        .iter()
        .map(|cue| in_source(&clip, cue).ok_or(OpError::Invalid("cue outside the clip")))
        .collect::<Result<Vec<Cue>, OpError>>()?;
    let set = match clip.captions {
        Some(set) => set,
        None => {
            let set = p.alloc_id();
            let cues = Vec::new();
            p.captions.sets.push(CaptionSet { id: set, cues });
            with_clip(p, id, |clip| clip.captions = Some(set))?;
            set
        }
    };
    if let Some(set) = p.captions.sets.iter_mut().find(|s| s.id == set) {
        set.cues.extend(moved);
        sort_cues(&mut set.cues);
    }
    Ok(())
}

/// A timeline cue in the source time of `clip`, held to what the clip plays.
fn in_source(clip: &Clip, cue: &Cue) -> Option<Cue> {
    let span = |start, end| {
        let (a, b) = (clip.source_time_at(start)?, clip.source_time_at(end)?);
        Some((a.min(b), a.max(b)))
    };
    let (start, end) = span(cue.start, cue.end)?;
    let mut words = Vec::with_capacity(cue.words.len());
    let mut first = None;
    for (index, word) in cue.words.iter().enumerate() {
        let (start, end) = span(word.start, word.end)?;
        // A word that begins after the clip or ends before it is not heard in it.
        if start < end {
            first.get_or_insert(index);
            let text = word.text.clone();
            words.push(Word { start, end, text });
        }
    }
    let text = match first {
        Some(first) if words.len() < cue.words.len() => excerpt(cue, first, words.len()),
        None if !cue.words.is_empty() => return None,
        _ => cue.text.clone(),
    };
    if clip.speed.reverse {
        // Heard backwards, the words are not the ones that the text says.
        words.clear();
    }
    (end > start).then(|| Cue {
        start,
        end,
        text,
        words,
        ..cue.clone()
    })
}

pub(crate) fn release_captions(p: &mut Project, id: Id) -> Result<(), OpError> {
    refuse_clip_locked(p, id)?;
    let clip = get_clip(&p.timeline, id)?.clone();
    let set = clip.captions.and_then(|set| p.captions.set(set));
    let set = set.ok_or(OpError::Invalid("clip without captions"))?;
    let shown: Vec<Cue> = set.cues.iter().filter_map(|c| clip.place_cue(c)).collect();
    for mut cue in shown {
        cue.id = p.alloc_id();
        p.captions.cues.push(cue);
    }
    p.captions.sort();
    with_clip(p, id, |clip| clip.captions = None)
}
