//! Clips that belong together: links, groups, and items that follow the main track.
//!
//! - **Linked** clips play in sync, such as a picture and its sound. Cutting, trimming, moving,
//!   retiming or deleting one does the same to the others.
//! - A **group** is moved together and otherwise edited clip by clip.
//! - An item that **follows** holds on to the main-track clip under its start.
//!
//! No operation moves the others itself. [`Ties`] notes the positions before an operation, and
//! [`Ties::settle`] restores the relations after it, whatever moved: the operation, the main track
//! closing a gap, or a clip inserted earlier.

use std::collections::{BTreeMap, BTreeSet};

use crate::apply_helpers::{clip_mut, get_clip, locate, refuse_clip_locked, take_clip};
use crate::clip::{Clip, ClipKind, Link};
use crate::clipedit::{sort_track, trim_head};
use crate::op::OpError;
use crate::project::{Group, Id, Project, Timeline, Track, TrackKind};
use crate::speed::TimeMap;
use crate::time::{TICKS_PER_SECOND, Ticks};

/// Linked clips less than this apart are in sync: a millisecond, far less than can be heard. It
/// also keeps the rounding of speed changes from adding up.
pub const IN_SYNC: Ticks = Ticks(TICKS_PER_SECOND / 1000);

impl Project {
    /// The other clips linked to `clip`.
    pub fn linked_with(&self, clip: Id) -> Vec<Id> {
        let link = self.timeline.clip(clip).and_then(|clip| clip.link);
        let Some(link) = link else {
            return Vec::new();
        };
        let mut found = members(&self.timeline, link.id);
        found.retain(|id| *id != clip);
        found
    }

    /// The clips that move together with `clip` because of its outermost group, itself included.
    /// Empty for a clip without a group.
    pub fn grouped_with(&self, clip: Id) -> Vec<Id> {
        let group = self.timeline.clip(clip).and_then(|clip| clip.group);
        let Some(outermost) = group.map(|group| self.outermost(group)) else {
            return Vec::new();
        };
        clips(&self.timeline)
            .filter(|clip| clip.group.is_some_and(|g| self.outermost(g) == outermost))
            .map(|clip| clip.id)
            .collect()
    }

    /// The group around `group`, or `group` itself when it is not inside another.
    pub fn outermost(&self, group: Id) -> Id {
        let found = self.groups.iter().find(|known| known.id == group);
        found.and_then(|known| known.parent).unwrap_or(group)
    }

    /// How much later than the clip it is linked to `clip` plays its material; negative is earlier.
    /// `None` when it is in sync, or is the clip the others are measured against: the one on the
    /// main track, else the first.
    pub fn out_of_sync(&self, clip: Id) -> Option<Ticks> {
        let link = self.timeline.clip(clip)?.link?;
        let lead = lead(&self.timeline, &members(&self.timeline, link.id))?;
        if lead == clip {
            return None;
        }
        let lead = Span::of(self.timeline.clip(lead)?)?;
        let late = lead.lateness(&Span::of(self.timeline.clip(clip)?)?)?;
        (late.abs() > IN_SYNC.0).then_some(Ticks(late))
    }
}

fn clips(timeline: &Timeline) -> impl Iterator<Item = &Clip> {
    timeline.tracks().flat_map(|(track, _)| &track.clips)
}

fn members(timeline: &Timeline, link: Id) -> Vec<Id> {
    let linked = clips(timeline).filter(|clip| clip.link.is_some_and(|l| l.id == link));
    linked.map(|clip| clip.id).collect()
}

fn on_main(timeline: &Timeline, clip: Id) -> bool {
    timeline.main.clips.iter().any(|known| known.id == clip)
}

/// The clip that the others of a link are measured against.
fn lead(timeline: &Timeline, members: &[Id]) -> Option<Id> {
    let main = members.iter().find(|id| on_main(timeline, **id));
    main.or(members.first()).copied()
}

/// What a clip plays, and when.
#[derive(Clone)]
struct Span {
    start: i64,
    duration: i64,
    trim_in: i64,
    reverse: bool,
    map: TimeMap,
    /// See [`Link::sync`].
    sync: i64,
}

impl Span {
    fn new(clip: &Clip, sync: Ticks) -> Option<Span> {
        Some(Span {
            start: clip.start.0,
            duration: clip.duration.0,
            trim_in: clip.trim_in.0,
            reverse: clip.speed.reverse,
            map: clip.time_map().ok()?,
            sync: sync.0,
        })
    }

    /// Of a linked clip.
    fn of(clip: &Clip) -> Option<Span> {
        Span::new(clip, clip.link?.sync)
    }

    /// Where the timeline shows `moment`, a time in the source. Outside of what the clip plays, it
    /// is where the clip would show it if it were longer.
    fn when(&self, moment: i64) -> Option<i64> {
        let span = self.map.source_span().0;
        let consumed = if self.reverse {
            self.trim_in.checked_add(span)?.checked_sub(moment)?
        } else {
            moment.checked_sub(self.trim_in)?
        };
        let rel = if (0..=span).contains(&consumed) {
            self.map.timeline_duration(Ticks(consumed)).ok()?.0
        } else {
            let scaled = i128::from(consumed) * i128::from(self.duration);
            i64::try_from(scaled / i128::from(span.max(1))).ok()?
        };
        self.start.checked_add(rel)
    }

    /// How much later `other` plays the material that both are linked by.
    fn lateness(&self, other: &Span) -> Option<i64> {
        let from = |span: &Span| span.trim_in.checked_sub(span.sync);
        let shared = from(self)?.max(from(other)?);
        let here = self.when(shared.checked_add(self.sync)?)?;
        let there = other.when(shared.checked_add(other.sync)?)?;
        there.checked_sub(here)
    }
}

/// A clip, marker or note that holds on to a main-track clip.
struct Hold {
    item: Id,
    on: Id,
    /// The source time of that clip where the item starts.
    moment: Ticks,
    /// The timeline position of `moment` before the operation.
    at: Ticks,
}

/// The relations of a project before an operation.
pub(crate) struct Ties {
    /// The linked clips.
    spans: BTreeMap<Id, Span>,
    holds: Vec<Hold>,
    /// Where the clip that the operation moves began.
    moved: Option<(Id, Ticks)>,
    /// Main-track clips made by the operation have at least this id.
    first_new: u64,
}

impl Ties {
    /// `None` when nothing in the project is tied, so most projects do no work here.
    pub(crate) fn of(p: &Project, moves: Option<Id>) -> Option<Ties> {
        let tied = |clip: &Clip| clip.link.is_some() || clip.group.is_some() || clip.follow;
        let follows = !p.pins.is_empty() || p.markers.iter().any(|marker| marker.follow);
        if !clips(&p.timeline).any(tied) && !follows {
            return None;
        }
        let spans = clips(&p.timeline)
            .filter_map(|clip| Some((clip.id, Span::of(clip)?)))
            .collect();
        let followers = clips(&p.timeline)
            .filter(|clip| clip.follow)
            .map(|clip| (clip.id, clip.start));
        let markers = p.markers.iter().filter(|marker| marker.follow);
        let holds = followers
            .chain(markers.map(|marker| (marker.id, marker.time)))
            .chain(p.pins.iter().map(|pin| (pin.id, pin.from)))
            .filter_map(|(item, at)| {
                let under = p.timeline.main.clips.iter().find(|clip| {
                    clip.start <= at && clip.end().is_ok_and(|end| at < end) && clip.id != item
                })?;
                Some(Hold {
                    item,
                    on: under.id,
                    moment: under.source_time_at(at)?,
                    at,
                })
            })
            .collect();
        let moved = moves.and_then(|id| Some((id, p.timeline.clip(id)?.start)));
        Some(Ties {
            spans,
            holds,
            moved,
            first_new: p.next_id(),
        })
    }

    /// Puts linked and grouped clips and followers back in their relations. `target` is the clip
    /// the operation named. When `alone`, the user moved it away from its partners on purpose.
    /// `born` pairs each new clip with the one it was cut or copied from.
    pub(crate) fn settle(
        &self,
        p: &mut Project,
        target: Option<Id>,
        alone: bool,
        born: &[(Id, Id)],
    ) -> Result<(), OpError> {
        let mut shifts = if alone {
            BTreeMap::new()
        } else {
            self.group_shifts(p)?
        };
        self.link_shifts(p, target, alone, born, &mut shifts)?;
        for id in shifts.keys() {
            refuse_clip_locked(p, *id)?;
        }
        shift_clips(p, &shifts)?;

        let mut follows = BTreeMap::new();
        for hold in &self.holds {
            let Some(delta) = self.pull(p, hold).filter(|delta| *delta != 0) else {
                continue;
            };
            if let Some(marker) = p.markers.iter_mut().find(|marker| marker.id == hold.item) {
                marker.time = Ticks(marker.time.0.saturating_add(delta).max(0));
                continue;
            }
            if let Some(pin) = p.pins.iter_mut().find(|pin| pin.id == hold.item) {
                let length = pin.to.0 - pin.from.0;
                pin.from = Ticks(pin.from.0.saturating_add(delta).max(0));
                pin.to = Ticks(pin.from.0.saturating_add(length));
                continue;
            }
            let led = |clip: &Clip| {
                let main = |link: Link| {
                    let members = members(&p.timeline, link.id);
                    members.iter().any(|id| on_main(&p.timeline, *id))
                };
                clip.link.is_some_and(main)
            };
            let explicit = |id| shifts.contains_key(&id) || self.moved.is_some_and(|m| m.0 == id);
            let Some(clip) = p.timeline.clip(hold.item).filter(|clip| !led(clip)) else {
                continue;
            };
            let with = clip.link.map(|link| members(&p.timeline, link.id));
            for id in with.unwrap_or_else(|| vec![clip.id]) {
                // A locked clip stays, and so does one that this operation placed.
                if refuse_clip_locked(p, id).is_ok() && !explicit(id) && !on_main(&p.timeline, id) {
                    follows.entry(id).or_insert(delta);
                }
            }
        }
        shift_clips(p, &follows)?;
        p.markers.sort_by_key(|marker| (marker.time, marker.id));
        Ok(())
    }

    /// How far the clips of the moved clip's group go with it.
    fn group_shifts(&self, p: &Project) -> Result<BTreeMap<Id, i64>, OpError> {
        let mut shifts = BTreeMap::new();
        let Some((moved, from)) = self.moved else {
            return Ok(shifts);
        };
        let delta = get_clip(&p.timeline, moved)?.start.0 - from.0;
        if delta == 0 {
            return Ok(shifts);
        }
        let lead_on_main = on_main(&p.timeline, moved);
        for id in p.grouped_with(moved) {
            let packed = on_main(&p.timeline, id) && p.timeline.magnet;
            if id == moved || (packed && lead_on_main) {
                continue;
            }
            if packed {
                return Err(OpError::HeldByMain(id));
            }
            shifts.insert(id, delta);
        }
        Ok(shifts)
    }

    fn link_shifts(
        &self,
        p: &Project,
        target: Option<Id>,
        alone: bool,
        born: &[(Id, Id)],
        shifts: &mut BTreeMap<Id, i64>,
    ) -> Result<(), OpError> {
        let origin = |id: Id| {
            let parent = born.iter().find(|(child, _)| *child == id);
            self.spans.get(&parent.map_or(id, |(_, parent)| *parent))
        };
        let links: BTreeSet<Id> = clips(&p.timeline)
            .filter_map(|clip| Some(clip.link?.id))
            .collect();
        let explicit = shifts.clone();
        for link in links {
            let members = members(&p.timeline, link);
            if alone && target.is_some_and(|id| members.contains(&id)) {
                continue;
            }
            let placed = |id: &&Id| {
                explicit.contains_key(id) || self.moved.is_some_and(|moved| moved.0 == **id)
            };
            let changed = |id: &&Id| {
                let start = p.timeline.clip(**id).map(|clip| clip.start.0);
                origin(**id).is_some_and(|span| Some(span.start) != start)
            };
            let main = |id: &&Id| on_main(&p.timeline, **id);
            let anchor = members
                .iter()
                .find(placed)
                .or_else(|| members.iter().find(main))
                .or_else(|| members.iter().find(changed))
                .or_else(|| members.iter().find(|id| Some(**id) == target))
                .copied();
            let Some(anchor) = anchor else { continue };
            let span = |id: Id| -> Option<Span> {
                let mut span = Span::of(p.timeline.clip(id)?)?;
                span.start = span
                    .start
                    .checked_add(explicit.get(&id).copied().unwrap_or(0))?;
                Some(span)
            };
            for id in members {
                if id == anchor || explicit.contains_key(&id) {
                    continue;
                }
                let late = || {
                    let before = origin(anchor)?.lateness(origin(id)?)?;
                    let now = span(anchor)?.lateness(&span(id)?)?;
                    let wanted = if before.abs() <= IN_SYNC.0 { 0 } else { before };
                    wanted.checked_sub(now)
                };
                let delta = late().unwrap_or(0);
                if delta == 0 {
                    continue;
                }
                if on_main(&p.timeline, id) && p.timeline.magnet {
                    if delta.abs() <= IN_SYNC.0 {
                        continue;
                    }
                    return Err(OpError::HeldByMain(id));
                }
                shifts.insert(id, delta);
            }
        }
        Ok(())
    }

    /// How far the clip that an item holds on to carried it.
    fn pull(&self, p: &Project, hold: &Hold) -> Option<i64> {
        let plays = |clip: &&Clip| {
            let Ok(map) = clip.time_map() else {
                return false;
            };
            let from = clip.trim_in.0;
            (from..from.saturating_add(map.source_span().0)).contains(&hold.moment.0)
        };
        let main = &p.timeline.main.clips;
        let held = main.iter().find(|clip| clip.id == hold.on);
        // A cut can leave the moment to the new half.
        let new = || main.iter().filter(|clip| clip.id.0 >= self.first_new);
        let found = held.filter(plays).or_else(|| new().find(plays));
        let clip = found.or(held)?;
        let span = Span::new(clip, Ticks::ZERO)?;
        let last = span.trim_in.checked_add(span.map.source_span().0)?;
        let moment = hold.moment.0.clamp(span.trim_in, last);
        let delta = span.when(moment)?.checked_sub(hold.at.0)?;
        // Rounding of a speed change must not make the item creep.
        (delta.abs() > 1).then_some(delta)
    }
}

/// Moves each clip by its own distance, all at once. A clip that no longer fits on its track goes
/// to a free one of the same kind; one that would begin before zero loses what lies before it.
fn shift_clips(p: &mut Project, shifts: &BTreeMap<Id, i64>) -> Result<(), OpError> {
    let mut lifted = Vec::with_capacity(shifts.len());
    for (id, delta) in shifts {
        let track = locate(&p.timeline, *id)?.track;
        let (mut clip, kind) = take_clip(&mut p.timeline, *id)?;
        clip.start = clip.start.checked_add(Ticks(*delta))?;
        if clip.start < Ticks::ZERO {
            let before_zero = Ticks(-clip.start.0);
            trim_head(&mut clip, before_zero)?;
        }
        lifted.push((clip, track, kind));
    }
    lifted.sort_by_key(|(clip, _, _)| (clip.start, clip.id));
    for (clip, track, kind) in lifted {
        put(p, clip, track, kind)?;
    }
    Ok(())
}

/// Puts `clip` on `track`, or beside it when something is in the way.
pub(crate) fn put(p: &mut Project, clip: Clip, track: Id, kind: TrackKind) -> Result<(), OpError> {
    let end = clip.end()?;
    let free = |t: &Track| {
        let hits = |other: &Clip| {
            other.start < end && other.end().is_ok_and(|other_end| clip.start < other_end)
        };
        !t.clips.iter().any(hits)
    };
    let list = match kind {
        TrackKind::Main => {
            let main = &mut p.timeline.main;
            if let Some(other) = main.clips.iter().find(|other| {
                other.start < end && other.end().is_ok_and(|other_end| clip.start < other_end)
            }) {
                return Err(OpError::Overlap {
                    track,
                    clip: clip.id,
                    other: other.id,
                });
            }
            main.clips.push(clip);
            sort_track(main);
            return Ok(());
        }
        TrackKind::Overlay => &p.timeline.overlay,
        TrackKind::Audio => &p.timeline.audio,
    };
    let own = list.iter().position(|t| t.id == track).unwrap_or(0);
    // Overlays are listed from the top. The nearest one above keeps the picture order best.
    let order = (0..=own).rev().chain(own + 1..list.len());
    let found = order
        .filter(|at| list.get(*at).is_some_and(|t| !t.locked && free(t)))
        .find(|at| *at <= own || kind == TrackKind::Audio);
    let at = match found {
        Some(at) => at,
        None => {
            let id = p.alloc_id();
            let (list, at) = match kind {
                TrackKind::Audio => (&mut p.timeline.audio, own + 1),
                _ => (&mut p.timeline.overlay, own),
            };
            let at = at.min(list.len());
            list.insert(at, Track::new(id));
            at
        }
    };
    let list = match kind {
        TrackKind::Audio => &mut p.timeline.audio,
        _ => &mut p.timeline.overlay,
    };
    let track = list.get_mut(at).ok_or(OpError::MissingTrack(track))?;
    track.clips.push(clip);
    sort_track(track);
    Ok(())
}

/// Links `ids`. What the first plays is the reference: the others keep their present position
/// against it, but clips of one recording belong together by what they play.
pub(crate) fn link(p: &mut Project, ids: &[Id]) -> Result<(), OpError> {
    let first = distinct(p, ids)?;
    let base = get_clip(&p.timeline, first)?.clone();
    let id = p.alloc_id();
    let mut mains = 0;
    for clip_id in ids {
        refuse_clip_locked(p, *clip_id)?;
        mains += usize::from(on_main(&p.timeline, *clip_id));
        let clip = get_clip(&p.timeline, *clip_id)?;
        let timed = matches!(
            clip.kind,
            ClipKind::Media { .. } | ClipKind::Compound { .. }
        );
        let overlaps = clip.start < base.end()? && base.start < clip.end()?;
        if !timed || !overlaps || clip.speed != base.speed || mains > 1 {
            return Err(OpError::CannotLink(*clip_id));
        }
        let sync = if clip.kind == base.kind {
            Ticks::ZERO
        } else {
            let at = clip.start.max(base.start);
            let source = |clip: &Clip| clip.source_time_at(at).ok_or(OpError::CannotLink(clip.id));
            source(clip)?.checked_sub(source(&base)?)?
        };
        clip_mut(p, *clip_id)?.link = Some(Link { id, sync });
    }
    Ok(())
}

/// Moves the clips linked to `id` so that they play in sync again.
pub(crate) fn sync(p: &mut Project, id: Id) -> Result<(), OpError> {
    let link = get_clip(&p.timeline, id)?.link;
    let link = link.ok_or(OpError::Invalid("link"))?;
    let shifts: BTreeMap<Id, i64> = members(&p.timeline, link.id)
        .into_iter()
        .filter_map(|id| Some((id, p.out_of_sync(id)?.0.checked_neg()?)))
        .collect();
    for id in shifts.keys() {
        refuse_clip_locked(p, *id)?;
    }
    shift_clips(p, &shifts)
}

/// Groups `ids`. A group that they contain whole goes inside the new one.
pub(crate) fn group(p: &mut Project, ids: &[Id], name: Option<String>) -> Result<(), OpError> {
    distinct(p, ids)?;
    let chosen: BTreeSet<Id> = ids.iter().copied().collect();
    let id = p.alloc_id();
    let mut whole = BTreeSet::new();
    for clip in ids {
        let Some(group) = get_clip(&p.timeline, *clip)?.group else {
            continue;
        };
        if p.grouped_with(*clip).iter().all(|id| chosen.contains(id)) {
            if p.outermost(group) != group {
                return Err(OpError::Invalid("group: groups nest once"));
            }
            whole.insert(group);
        }
    }
    let mut others = 0;
    for clip in ids {
        let clip = clip_mut(p, *clip)?;
        if !clip.group.is_some_and(|group| whole.contains(&group)) {
            clip.group = Some(id);
            others += 1;
        }
    }
    if whole.len() + others < 2 {
        return Err(OpError::Invalid("group: these clips are a group already"));
    }
    let nests = |group: &Group| group.parent.is_some_and(|parent| whole.contains(&parent));
    if p.groups.iter().any(nests) {
        return Err(OpError::Invalid("group: groups nest once"));
    }
    for group in &mut p.groups {
        if whole.contains(&group.id) {
            group.parent = Some(id);
        }
    }
    p.groups.push(Group {
        id,
        name,
        parent: None,
    });
    Ok(())
}

/// Takes a group apart. What was in it stays in the group around it, if there is one.
pub(crate) fn ungroup(p: &mut Project, group: Id) -> Result<(), OpError> {
    let at = p.groups.iter().position(|known| known.id == group);
    let gone = p.groups.remove(at.ok_or(OpError::Invalid("group"))?);
    for known in &mut p.groups {
        if known.parent == Some(group) {
            known.parent = gone.parent;
        }
    }
    for clip in all_clips_mut(&mut p.timeline) {
        if clip.group == Some(group) {
            clip.group = gone.parent;
        }
    }
    Ok(())
}

fn all_clips_mut(timeline: &mut Timeline) -> impl Iterator<Item = &mut Clip> {
    std::iter::once(&mut timeline.main)
        .chain(&mut timeline.overlay)
        .chain(&mut timeline.audio)
        .flat_map(|track| &mut track.clips)
}

/// The first of at least two different clips that exist.
fn distinct(p: &Project, ids: &[Id]) -> Result<Id, OpError> {
    for id in ids {
        locate(&p.timeline, *id)?;
    }
    let count = ids.iter().collect::<BTreeSet<_>>().len();
    match ids.first() {
        Some(first) if ids.len() > 1 && count == ids.len() => Ok(*first),
        _ => Err(OpError::Invalid("clips: two or more are needed")),
    }
}

/// Gives the clips `ids` a link of their own, keeping what each is in sync with. One clip alone
/// loses its link.
pub(crate) fn relink(p: &mut Project, ids: &[Id]) -> Result<(), OpError> {
    let id = (ids.len() > 1).then(|| p.alloc_id());
    for clip in ids {
        let clip = clip_mut(p, *clip)?;
        clip.link = clip.link.and_then(|link| Some(Link { id: id?, ..link }));
    }
    Ok(())
}

/// Keeps the clips linked to `id` beside it when it stops playing a recording and can no longer be
/// linked. They follow a clip of the main track, and form a group with any other.
pub(crate) fn loosen(p: &mut Project, id: Id) -> Result<(), OpError> {
    if get_clip(&p.timeline, id)?.link.is_none() {
        return Ok(());
    }
    let partners = p.linked_with(id);
    clip_mut(p, id)?.link = None;
    relink(p, &partners)?;
    if partners.is_empty() {
        return Ok(());
    }
    if on_main(&p.timeline, id) {
        for partner in partners {
            clip_mut(p, partner)?.follow = true;
        }
        return Ok(());
    }
    let own = get_clip(&p.timeline, id)?.group;
    let grouped = |id: &Id| {
        p.timeline
            .clip(*id)
            .is_some_and(|clip| clip.group.is_some())
    };
    match own {
        Some(_) => {
            for partner in partners
                .into_iter()
                .filter(|id| !grouped(id))
                .collect::<Vec<_>>()
            {
                clip_mut(p, partner)?.group = own;
            }
            Ok(())
        }
        // One that is in a group already stays there.
        None if partners.iter().any(grouped) => Ok(()),
        None => group(p, &[vec![id], partners].concat(), None),
    }
}

/// Groups the copies of a group that was copied whole, as the originals are.
pub(crate) fn regroup(p: &mut Project, copies: &[(Id, Id)]) {
    if copies.is_empty() || p.groups.is_empty() {
        return;
    }
    let copy_of: BTreeMap<Id, Id> = copies.iter().rev().map(|(copy, of)| (*of, *copy)).collect();
    let made: BTreeSet<Id> = copies.iter().map(|(copy, _)| *copy).collect();
    let mut groups = p.groups.clone();
    groups.sort_by_key(|group| group.parent.is_none());
    let mut copied: BTreeMap<Id, Id> = BTreeMap::new();
    for group in groups {
        let own = |clip: &&Clip| clip.group == Some(group.id) && !made.contains(&clip.id);
        let own: Vec<Id> = clips(&p.timeline).filter(own).map(|clip| clip.id).collect();
        let inner = p.groups.iter().filter(|g| g.parent == Some(group.id));
        let inner: Vec<Id> = inner.map(|g| g.id).collect();
        let whole = own.iter().all(|id| copy_of.contains_key(id))
            && inner.iter().all(|id| copied.contains_key(id));
        if !whole {
            continue;
        }
        let id = p.alloc_id();
        copied.insert(group.id, id);
        for clip in all_clips_mut(&mut p.timeline) {
            if own.iter().any(|of| copy_of.get(of) == Some(&clip.id)) {
                clip.group = Some(id);
            }
        }
        for known in &mut p.groups {
            if inner.iter().any(|of| copied.get(of) == Some(&known.id)) {
                known.parent = Some(id);
            }
        }
        p.groups.push(Group {
            id,
            name: group.name,
            parent: None,
        });
    }
}

/// Drops the relations that an operation left without a partner.
pub(crate) fn tidy(p: &mut Project) {
    let mut count: BTreeMap<Id, usize> = BTreeMap::new();
    let mut main = BTreeSet::new();
    for clip in &mut p.timeline.main.clips {
        clip.follow = false;
        // Clips of one track do not play at the same time, so only one can keep the link.
        if clip.link.is_some_and(|link| !main.insert(link.id)) {
            clip.link = None;
        }
    }
    for link in clips(&p.timeline).filter_map(|clip| clip.link) {
        *count.entry(link.id).or_default() += 1;
    }
    if count.values().any(|n| *n == 1) {
        for clip in all_clips_mut(&mut p.timeline) {
            clip.link = clip.link.filter(|link| count.get(&link.id) != Some(&1));
        }
    }
    // Taking a group apart can leave the one around it with a single member.
    while let Some(lone) = p.groups.iter().map(|group| group.id).find(|id| {
        let inner = p.groups.iter().filter(|g| g.parent == Some(*id)).count();
        inner + clips(&p.timeline).filter(|c| c.group == Some(*id)).count() < 2
    }) {
        if ungroup(p, lone).is_err() {
            break;
        }
    }
}
