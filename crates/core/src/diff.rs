//! Comparing two project states: the [`Patch`] that turns the new state back into the old one (an
//! operation's inverse) and the [`ChangeSet`] describing what moved.
//!
//! Deriving both from a diff rather than per-operation bookkeeping makes them correct by
//! construction: whatever an operation did, undoing the patch restores the exact prior state.

use std::collections::{BTreeMap, BTreeSet};

use crate::clip::Clip;
use crate::op::{ChangeKind, ChangeSet, Layout, OpError, Operation, Patch, TrackPatch};
use crate::project::{Asset, Id, Project, Track};
use crate::time::Ticks;

fn track_ids(project: &Project) -> (Vec<Id>, Vec<Id>) {
    (
        project.timeline.overlay.iter().map(|t| t.id).collect(),
        project.timeline.audio.iter().map(|t| t.id).collect(),
    )
}

fn all_tracks(project: &Project) -> BTreeMap<Id, &Track> {
    project.timeline.tracks().map(|(t, _)| (t.id, t)).collect()
}

fn widen(range: &mut Option<(Ticks, Ticks)>, start: Ticks, end: Ticks) {
    *range = Some(match *range {
        Some((a, b)) => (a.min(start), b.max(end)),
        None => (start, end),
    });
}

fn span(clip: &Clip) -> (Ticks, Ticks) {
    (clip.start, clip.end().unwrap_or(clip.start))
}

/// The patch restoring `old` from `new`, and what changed between them.
pub(crate) fn diff(old: &Project, new: &Project) -> (Patch, ChangeSet) {
    let mut patch = Patch {
        name: None,
        kind: None,
        canvas: None,
        assets: None,
        markers: None,
        pins: None,
        stills: None,
        captions: None,
        groups: None,
        teleprompter: None,
        brief: None,
        brand: None,
        magnet: None,
        layout: None,
        tracks: Vec::new(),
        next_id: old.next_id,
    };
    let mut changes = ChangeSet::default();
    let mut kinds = BTreeSet::new();
    if old.name != new.name {
        patch.name = Some(old.name.clone());
        kinds.insert(ChangeKind::Meta);
    }
    if old.kind != new.kind {
        patch.kind = Some(old.kind);
        kinds.insert(ChangeKind::Meta);
    }
    if old.canvas != new.canvas {
        patch.canvas = Some(old.canvas.clone());
        kinds.insert(ChangeKind::Canvas);
        let end = old.duration().max(new.duration());
        widen(&mut changes.time_range, Ticks::ZERO, end);
    }
    if old.assets != new.assets {
        patch.assets = Some(old.assets.clone());
        kinds.insert(ChangeKind::Assets);
        let restated = |a: &Asset| {
            old.asset(a.id)
                .is_some_and(|b| a.lut_colors != b.lut_colors)
        };
        if new.assets.iter().any(restated) {
            let end = old.duration().max(new.duration());
            widen(&mut changes.time_range, Ticks::ZERO, end);
        }
    }
    if old.markers != new.markers {
        patch.markers = Some(old.markers.clone());
        kinds.insert(ChangeKind::Markers);
    }
    if old.pins != new.pins {
        patch.pins = Some(old.pins.clone());
        kinds.insert(ChangeKind::Pins);
    }
    if old.stills != new.stills {
        patch.stills = Some(old.stills.clone());
        kinds.insert(ChangeKind::Stills);
    }
    if old.captions != new.captions {
        patch.captions = Some(old.captions.clone());
        kinds.insert(ChangeKind::Captions);
        if old.captions.sets != new.captions.sets {
            let end = old.duration().max(new.duration());
            widen(&mut changes.time_range, Ticks::ZERO, end);
        }
        for cue in old.captions.cues.iter().chain(&new.captions.cues) {
            if !old.captions.cues.contains(cue) || !new.captions.cues.contains(cue) {
                widen(&mut changes.time_range, cue.start, cue.end);
            }
        }
    }
    if old.groups != new.groups {
        patch.groups = Some(old.groups.clone());
        kinds.insert(ChangeKind::Clips);
    }
    if old.teleprompter != new.teleprompter {
        patch.teleprompter = Some(old.teleprompter.clone());
        kinds.insert(ChangeKind::Meta);
    }
    if old.brief != new.brief {
        patch.brief = Some(old.brief.clone());
        kinds.insert(ChangeKind::Meta);
    }
    if old.brand != new.brand {
        patch.brand = Some(old.brand.clone());
        kinds.insert(ChangeKind::Meta);
    }
    if old.timeline.magnet != new.timeline.magnet {
        patch.magnet = Some(old.timeline.magnet);
        kinds.insert(ChangeKind::Magnet);
    }

    let (old_overlay, old_audio) = track_ids(old);
    let (new_overlay, new_audio) = track_ids(new);
    if old_overlay != new_overlay || old_audio != new_audio {
        patch.layout = Some(Layout {
            overlay: old_overlay,
            audio: old_audio,
        });
        kinds.insert(ChangeKind::TrackStructure);
    }

    let old_tracks = all_tracks(old);
    let new_tracks = all_tracks(new);
    let mut touched_tracks = BTreeSet::new();
    let mut touched_clips = BTreeSet::new();
    for (id, before) in &old_tracks {
        match new_tracks.get(id) {
            Some(after) if after == before => continue,
            Some(after) => {
                collect_clip_changes(before, after, &mut touched_clips, &mut changes);
                if (before.locked, sounds_and_shows(before))
                    != (after.locked, sounds_and_shows(after))
                {
                    kinds.insert(ChangeKind::TrackSwitches);
                }
                if sounds_and_shows(before) != sounds_and_shows(after) {
                    // Solo silences the other tracks, and captions of a muted clip go with it.
                    let end = old.duration().max(new.duration());
                    widen(&mut changes.time_range, Ticks::ZERO, end);
                }
            }
            None => {
                for clip in &before.clips {
                    touched_clips.insert(clip.id);
                    let (s, e) = span(clip);
                    widen(&mut changes.time_range, s, e);
                }
            }
        }
        touched_tracks.insert(*id);
        patch.tracks.push(TrackPatch {
            id: *id,
            track: Some((*before).clone()),
        });
    }
    for (id, after) in &new_tracks {
        if old_tracks.contains_key(id) {
            continue;
        }
        touched_tracks.insert(*id);
        patch.tracks.push(TrackPatch {
            id: *id,
            track: None,
        });
        for clip in &after.clips {
            touched_clips.insert(clip.id);
            let (s, e) = span(clip);
            widen(&mut changes.time_range, s, e);
        }
    }
    if !touched_clips.is_empty() {
        kinds.insert(ChangeKind::Clips);
    }
    changes.tracks = touched_tracks.into_iter().collect();
    changes.clips = touched_clips.into_iter().collect();
    changes.kinds = kinds.into_iter().collect();
    (patch, changes)
}

/// The switches that change picture or sound. Taking the track apart by name makes a new field fail to
/// compile here until it counts as a change.
fn sounds_and_shows(track: &Track) -> [bool; 3] {
    let Track {
        id: _,
        clips: _,
        locked: _,
        muted,
        hidden,
        solo,
    } = track;
    [*muted, *hidden, *solo]
}

fn collect_clip_changes(
    before: &Track,
    after: &Track,
    touched: &mut BTreeSet<Id>,
    changes: &mut ChangeSet,
) {
    let old: BTreeMap<Id, &Clip> = before.clips.iter().map(|c| (c.id, c)).collect();
    let new: BTreeMap<Id, &Clip> = after.clips.iter().map(|c| (c.id, c)).collect();
    for (id, clip) in &old {
        if new.get(id) != Some(clip) {
            touched.insert(*id);
            let (s, e) = span(clip);
            widen(&mut changes.time_range, s, e);
            if let Some(moved) = new.get(id) {
                let (s, e) = span(moved);
                widen(&mut changes.time_range, s, e);
            }
        }
    }
    for (id, clip) in &new {
        if !old.contains_key(id) {
            touched.insert(*id);
            let (s, e) = span(clip);
            widen(&mut changes.time_range, s, e);
        }
    }
}

/// Put back what `patch` recorded. The caller validates the result.
/// The operation that turns `current` into `target`, for example into an earlier version of it.
pub(crate) fn change_into(current: &Project, target: &Project) -> Operation {
    let (patch, _) = diff(target, current);
    Operation::Restore {
        patch: Box::new(patch),
    }
}

pub(crate) fn restore(project: &mut Project, patch: &Patch) -> Result<(), OpError> {
    if patch.next_id == 0 {
        return Err(OpError::BadPatch);
    }
    if let Some(name) = &patch.name {
        project.name.clone_from(name);
    }
    if let Some(canvas) = &patch.canvas {
        project.canvas = canvas.clone();
    }
    if let Some(assets) = &patch.assets {
        project.assets.clone_from(assets);
    }
    if let Some(markers) = &patch.markers {
        project.markers.clone_from(markers);
    }
    if let Some(pins) = &patch.pins {
        project.pins.clone_from(pins);
    }
    if let Some(stills) = &patch.stills {
        project.stills.clone_from(stills);
    }
    if let Some(captions) = &patch.captions {
        project.captions = captions.clone();
    }
    if let Some(groups) = &patch.groups {
        project.groups.clone_from(groups);
    }
    if let Some(teleprompter) = &patch.teleprompter {
        project.teleprompter = teleprompter.clone();
    }
    if let Some(kind) = patch.kind {
        project.kind = kind;
    }
    if let Some(brief) = &patch.brief {
        project.brief = brief.clone();
    }
    if let Some(brand) = &patch.brand {
        project.brand.clone_from(brand);
    }
    if let Some(magnet) = patch.magnet {
        project.timeline.magnet = magnet;
    }

    let timeline = &mut project.timeline;
    let current_overlay: Vec<Id> = timeline.overlay.iter().map(|t| t.id).collect();
    let current_audio: Vec<Id> = timeline.audio.iter().map(|t| t.id).collect();
    let mut pool: BTreeMap<Id, Track> = BTreeMap::new();
    pool.insert(timeline.main.id, timeline.main.clone());
    for track in timeline.overlay.drain(..).chain(timeline.audio.drain(..)) {
        pool.insert(track.id, track);
    }
    for entry in &patch.tracks {
        match &entry.track {
            Some(track) => {
                pool.insert(entry.id, track.clone());
            }
            None => {
                if entry.id == timeline.main.id {
                    return Err(OpError::BadPatch);
                }
                pool.remove(&entry.id);
            }
        }
    }
    let main = pool.remove(&timeline.main.id).ok_or(OpError::BadPatch)?;
    let (overlay_ids, audio_ids) = match &patch.layout {
        Some(layout) => (layout.overlay.clone(), layout.audio.clone()),
        None => (current_overlay, current_audio),
    };
    let take = |ids: &[Id], pool: &mut BTreeMap<Id, Track>| -> Result<Vec<Track>, OpError> {
        ids.iter()
            .map(|id| pool.remove(id).ok_or(OpError::BadPatch))
            .collect()
    };
    let overlay = take(&overlay_ids, &mut pool)?;
    let audio = take(&audio_ids, &mut pool)?;
    if !pool.is_empty() {
        return Err(OpError::BadPatch);
    }
    project.timeline.main = main;
    project.timeline.overlay = overlay;
    project.timeline.audio = audio;
    project.next_id = patch.next_id;
    Ok(())
}
