//! Brings a draft back into its project. Both began as the same version, and both may have changed.
//! What only one side changed is taken over. What both changed is a conflict, and then nothing is
//! merged at all: a quiet guess would destroy somebody's work.
//!
//! Things are matched by id. A draft makes its new ids in a range of its own
//! ([`Project::set_apart`]), so two sides never give one id to different things.

use std::collections::BTreeMap;

use crate::brief::Brief;
use crate::caption::{CaptionSet, Captions, sort_cues};
use crate::project::{Id, Project, Timeline, Track};

/// No edit session comes near so many new things.
const APART: u64 = 1_000_000;
/// Numbers above this lose digits in programs that read JSON numbers as floating point.
const LARGEST: u64 = 1 << 53;

/// Something both sides changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Conflict {
    /// `clip`, `caption`, `main track` and so on.
    pub what: &'static str,
    pub id: Option<Id>,
}

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.id {
            Some(id) => write!(f, "{} {id}", self.what),
            None => f.write_str(self.what),
        }
    }
}

impl Project {
    /// Makes this copy a draft whose new ids meet those of nobody else: neither the project's own,
    /// nor those of a draft with another `number`. `false` when there are no numbers left.
    #[must_use]
    pub fn set_apart(&mut self, number: u32) -> bool {
        let next = (u64::from(number) + 1)
            .checked_mul(APART)
            .and_then(|apart| self.next_id.checked_add(apart))
            .filter(|next| next + APART < LARGEST);
        if let Some(next) = next {
            self.next_id = next;
        }
        next.is_some()
    }
}

/// `current` with everything `draft` changed since `base`.
///
/// # Errors
/// What both changed, or what does not fit together.
pub fn merge(base: &Project, current: &Project, draft: &Project) -> Result<Project, Vec<Conflict>> {
    // A new field does not compile here until somebody decides how it is merged. Without that it
    // would keep the project's value, and what the draft did to it would be lost without a word.
    let Project {
        format_version: _,
        min_version: _,
        name: _,
        kind: _,
        canvas: _,
        assets: _,
        timeline:
            Timeline {
                overlay: _,
                main: _,
                audio: _,
                magnet: _,
            },
        markers: _,
        pins: _,
        stills: _,
        captions: Captions { cues: _, sets: _ },
        groups: _,
        teleprompter: _,
        brief: _,
        brand: _,
        extensions: _,
        next_id: _,
    } = draft;
    let mut merge = Merge::default();
    let mut out = current.clone();
    out.name = merge.part("name", None, &base.name, &current.name, &draft.name);
    out.kind = merge.part("kind", None, &base.kind, &current.kind, &draft.kind);
    out.stamp();
    out.canvas = merge.part("canvas", None, &base.canvas, &current.canvas, &draft.canvas);
    let prompter = [base, current, draft].map(|project| &project.teleprompter);
    out.teleprompter = merge.part("teleprompter", None, prompter[0], prompter[1], prompter[2]);
    out.brief = merge.brief([base, current, draft].map(|project| &project.brief));
    let brands = [base, current, draft].map(|project| &project.brand);
    out.brand = merge.part("brand", None, brands[0], brands[1], brands[2]);
    let kept = [base, current, draft].map(|project| &project.extensions);
    out.extensions = merge.part("extension", None, kept[0], kept[1], kept[2]);

    let assets = [base, current, draft].map(|project| project.assets.as_slice());
    out.assets = merge.list("media", assets, |asset| asset.id);
    let markers = [base, current, draft].map(|project| project.markers.as_slice());
    out.markers = merge.list("marker", markers, |marker| marker.id);
    out.markers.sort_by_key(|marker| (marker.time, marker.id));
    // The user writes notes on the picture while a draft is made.
    let pins = [base, current, draft].map(|project| project.pins.as_slice());
    out.pins = merge.list("note", pins, |pin| pin.id);
    let stills = [base, current, draft].map(|project| project.stills.as_slice());
    out.stills = merge.list("still", stills, |still| still.id);
    let groups = [base, current, draft].map(|project| project.groups.as_slice());
    out.groups = merge.list("group", groups, |group| group.id);

    let cues = [base, current, draft].map(|project| project.captions.cues.as_slice());
    out.captions.cues = merge.list("caption", cues, |cue| cue.id);
    sort_cues(&mut out.captions.cues);
    let sets = [base, current, draft].map(|project| project.captions.sets.as_slice());
    out.captions.sets = merge.nested(
        sets,
        |set| set.id,
        |merge, [base, current, draft]| {
            let cues = [base, current, draft].map(|set| set.cues.as_slice());
            let mut cues = merge.list("caption", cues, |cue| cue.id);
            sort_cues(&mut cues);
            CaptionSet { id: base.id, cues }
        },
    );

    let lines = [base, current, draft].map(|project| &project.timeline);
    let magnets = lines.map(|timeline| &timeline.magnet);
    out.timeline.magnet = merge.part("magnet", None, magnets[0], magnets[1], magnets[2]);
    // Every cut on it moves what follows, so two sets of cuts never fit together.
    let mains = lines.map(|timeline| &timeline.main);
    out.timeline.main = merge.part("main track", None, mains[0], mains[1], mains[2]);
    let overlays = lines.map(|timeline| timeline.overlay.as_slice());
    out.timeline.overlay = merge.tracks(overlays);
    let audio = lines.map(|timeline| timeline.audio.as_slice());
    out.timeline.audio = merge.tracks(audio);

    // Only as far as the draft's things need it: one that changed nothing changes nothing.
    let last = out.all_ids().into_iter().map(|id| id.0).max();
    out.next_id = current.next_id.max(last.map_or(0, |last| last + 1));
    if merge.conflicts.is_empty() && out.validate().is_err() {
        // For example two clips that lie on top of each other now.
        let what = "what both sides changed does not fit together";
        merge.conflicts.push(Conflict { what, id: None });
    }
    if merge.conflicts.is_empty() {
        return Ok(out);
    }
    merge.conflicts.sort_unstable();
    merge.conflicts.dedup();
    Err(merge.conflicts)
}

#[derive(Default)]
struct Merge {
    conflicts: Vec<Conflict>,
}

impl Merge {
    fn part<T: Clone + PartialEq>(
        &mut self,
        what: &'static str,
        id: Option<Id>,
        base: &T,
        current: &T,
        draft: &T,
    ) -> T {
        if draft == base || draft == current {
            current.clone()
        } else {
            if current != base {
                self.conflicts.push(Conflict { what, id });
            }
            draft.clone()
        }
    }

    /// Each part by itself: the user may set the tone while a draft fills in the audience.
    fn brief(&mut self, [base, current, draft]: [&Brief; 3]) -> Brief {
        let mut part = |what, base: &String, current: &String, draft: &String| {
            self.part(what, None, base, current, draft)
        };
        let purpose = part("purpose", &base.purpose, &current.purpose, &draft.purpose);
        let audience = part(
            "audience",
            &base.audience,
            &current.audience,
            &draft.audience,
        );
        let platform = part(
            "platform",
            &base.platform,
            &current.platform,
            &draft.platform,
        );
        let tone = part("tone", &base.tone, &current.tone, &draft.tone);
        let mut list = |what, base: &Vec<String>, current: &Vec<String>, draft: &Vec<String>| {
            self.part(what, None, base, current, draft)
        };
        let must_include = list(
            "must include",
            &base.must_include,
            &current.must_include,
            &draft.must_include,
        );
        let must_avoid = list(
            "must avoid",
            &base.must_avoid,
            &current.must_avoid,
            &draft.must_avoid,
        );
        let notes = list("notes", &base.notes, &current.notes, &draft.notes);
        Brief {
            purpose,
            audience,
            platform,
            tone,
            length: self.part("length", None, &base.length, &current.length, &draft.length),
            aspect: self.part("aspect", None, &base.aspect, &current.aspect, &draft.aspect),
            must_include,
            must_avoid,
            reference: self.part(
                "reference",
                None,
                &base.reference,
                &current.reference,
                &draft.reference,
            ),
            notes,
            // What the user set stays theirs, wherever they did it.
            by_user: current.by_user.union(&draft.by_user).copied().collect(),
        }
    }

    /// Things that are whole: one that both sides changed is a conflict.
    fn list<T: Clone + PartialEq>(
        &mut self,
        what: &'static str,
        sides: [&[T]; 3],
        id: impl Fn(&T) -> Id,
    ) -> Vec<T> {
        let [base, current, draft] = sides;
        let index = |list: &'_ [T]| -> BTreeMap<Id, T> {
            list.iter().map(|item| (id(item), item.clone())).collect()
        };
        let (old, new) = (index(base), index(draft));
        let mut out = Vec::with_capacity(current.len());
        for item in current {
            let at = Some(id(item));
            let (old, new) = (old.get(&id(item)).cloned(), new.get(&id(item)).cloned());
            out.extend(self.part(what, at, &old, &Some(item.clone()), &new));
        }
        let known = index(current);
        for item in draft.iter().filter(|item| !known.contains_key(&id(item))) {
            let old = old.get(&id(item)).cloned();
            out.extend(self.part(what, Some(id(item)), &old, &None, &Some(item.clone())));
        }
        out
    }

    /// Things that hold others: one that all sides have is merged by `inside`.
    fn nested<T: Clone + PartialEq>(
        &mut self,
        sides: [&[T]; 3],
        id: impl Fn(&T) -> Id,
        inside: impl Fn(&mut Merge, [&T; 3]) -> T,
    ) -> Vec<T> {
        let find = |list: &'_ [T], wanted: Id| list.iter().find(|item| id(item) == wanted).cloned();
        let mut out = self.list_but(&sides, &id);
        for item in &mut out {
            let wanted = id(item);
            let [base, current, draft] = sides.map(|list| find(list, wanted));
            if let (Some(base), Some(current), Some(draft)) = (base, current, draft) {
                *item = inside(self, [&base, &current, &draft]);
            }
        }
        out
    }

    /// Which of the nested things there are. What is in all three is settled by its content later.
    fn list_but<T: Clone + PartialEq>(
        &mut self,
        sides: &[&[T]; 3],
        id: &impl Fn(&T) -> Id,
    ) -> Vec<T> {
        let everywhere = |wanted: Id| {
            sides
                .iter()
                .all(|list| list.iter().any(|item| id(item) == wanted))
        };
        let mut probe = Merge::default();
        let out = probe.list("track", *sides, id);
        let real = probe.conflicts.into_iter();
        self.conflicts
            .extend(real.filter(|conflict| conflict.id.is_none_or(|id| !everywhere(id))));
        out
    }

    fn tracks(&mut self, sides: [&[Track]; 3]) -> Vec<Track> {
        let bare = |track: &Track| Track {
            clips: Vec::new(),
            ..track.clone()
        };
        let mut tracks = self.nested(
            sides,
            |track| track.id,
            |merge, [base, current, draft]| {
                let at = Some(base.id);
                let switches = merge.part("track", at, &bare(base), &bare(current), &bare(draft));
                let clips = [base, current, draft].map(|track| track.clips.as_slice());
                let mut clips = merge.list("clip", clips, |clip| clip.id);
                clips.sort_by_key(|clip| (clip.start, clip.id));
                Track { clips, ..switches }
            },
        );
        // The order of the tracks is what lies over what.
        let order = |tracks: &[Track]| tracks.iter().map(|track| track.id).collect::<Vec<Id>>();
        let [base, current, draft] = sides.map(order);
        let order = self.part("order of tracks", None, &base, &current, &draft);
        let place = |track: &Track| order.iter().position(|id| *id == track.id);
        tracks.sort_by_key(|track| place(track).unwrap_or(usize::MAX));
        tracks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Rgba;
    use crate::project::Marker;
    use crate::time::Ticks;

    fn marker(project: &mut Project, time: i64, label: &str) -> Id {
        let id = project.alloc_id();
        project.markers.push(Marker {
            id,
            time: Ticks(time),
            label: label.to_owned(),
            color: Rgba::WHITE,
            follow: false,
        });
        project
            .markers
            .sort_by_key(|marker| (marker.time, marker.id));
        id
    }

    #[test]
    fn what_only_one_side_changed_is_taken_over() {
        let mut base = Project::untitled();
        let first = marker(&mut base, 5, "a");
        let second = marker(&mut base, 6, "b");
        let (mut current, mut draft) = (base.clone(), base.clone());
        assert!(draft.set_apart(0));
        current.name = "Mine".into();
        current.markers[0].label = "changed".into();
        let mine = marker(&mut current, 9, "mine");
        draft.markers.retain(|marker| marker.id != second);
        let theirs = marker(&mut draft, 1, "theirs");
        assert_ne!(mine, theirs);
        let merged = merge(&base, &current, &draft).unwrap();
        let ids: Vec<Id> = merged.markers.iter().map(|marker| marker.id).collect();
        assert_eq!(ids, [theirs, first, mine]);
        assert_eq!(
            (merged.name.as_str(), merged.markers[1].label.as_str()),
            ("Mine", "changed")
        );
    }

    #[test]
    fn what_both_changed_stops_everything_and_is_named() {
        let mut base = Project::untitled();
        let id = marker(&mut base, 5, "a");
        let (mut current, mut draft) = (base.clone(), base.clone());
        current.markers[0].label = "b".into();
        draft.markers[0].time = Ticks(7);
        current.name = "One".into();
        draft.name = "Two".into();
        let conflicts = merge(&base, &current, &draft).unwrap_err();
        let shown: Vec<String> = conflicts.iter().map(Conflict::to_string).collect();
        assert_eq!(shown, [format!("marker {id}"), "name".to_owned()]);
        // One takes away what the other changed.
        draft.name = "One".into();
        draft.markers.clear();
        assert_eq!(merge(&base, &current, &draft).unwrap_err().len(), 1);
        // Both did the same.
        current.markers.clear();
        assert_eq!(merge(&base, &current, &draft).unwrap(), current);
    }

    #[test]
    fn a_brief_is_merged_by_its_parts() {
        use crate::brief::{BriefChange, BriefField, Who};
        let base = Project::untitled();
        let (mut current, mut draft) = (base.clone(), base.clone());
        let set = |project: &mut Project, who, purpose: Option<&str>, tone: Option<&str>| {
            let change = BriefChange {
                purpose: purpose.map(str::to_owned),
                tone: tone.map(str::to_owned),
                ..BriefChange::default()
            };
            project.brief = project.brief.change(change, who).unwrap();
        };
        set(&mut current, Who::User, Some("Sell towels"), None);
        set(&mut draft, Who::Agent, None, Some("Calm"));
        let brief = merge(&base, &current, &draft).unwrap().brief;
        assert_eq!(
            (brief.purpose.as_str(), brief.tone.as_str()),
            ("Sell towels", "Calm")
        );
        assert!(brief.by_user.contains(&BriefField::Purpose));
        set(&mut current, Who::User, None, Some("Loud"));
        let conflicts = merge(&base, &current, &draft).unwrap_err();
        assert_eq!(conflicts[0].to_string(), "tone");
    }

    #[test]
    fn drafts_never_share_ids_and_run_out_of_numbers_safely() {
        let base = Project::untitled();
        let mut nexts: Vec<u64> = (0..4)
            .map(|number| {
                let mut draft = base.clone();
                assert!(draft.set_apart(number));
                draft.next_id()
            })
            .collect();
        nexts.dedup();
        assert_eq!(nexts.len(), 4);
        assert!(nexts.windows(2).all(|pair| pair[1] - pair[0] == APART));
        let mut draft = base.clone();
        draft.next_id = LARGEST - 10;
        assert!(!draft.set_apart(0));
        assert_eq!(draft.next_id, LARGEST - 10);
    }
}
