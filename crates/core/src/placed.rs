//! Where captions appear. A cue that belongs to a clip is timed in the clip's source, like the
//! clip's own trim. Its place on the timeline is computed from the clip each time it is needed, so
//! no edit of the timeline has to move a caption.

use crate::caption::{Captions, Cue, Word};
use crate::clip::{Clip, ClipKind};
use crate::project::{Id, Project, Timeline};
use crate::speed::TimeMap;
use crate::time::Ticks;

/// A caption as the timeline shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedCue {
    /// The clip of the timeline that the caption moves with: the one that owns it, or the compound
    /// around that one. `None` for a cue fixed to the timeline.
    pub clip: Option<Id>,
    /// In timeline time, with the id of the stored cue. Two clips that play the same words give two
    /// placed cues of one id.
    pub cue: Cue,
}

impl Project {
    /// Every caption as it is shown, sorted like [`Captions::cues`].
    pub fn placed_cues(&self) -> Vec<PlacedCue> {
        let own = self.captions.cues.iter().cloned();
        let mut placed: Vec<PlacedCue> = own.map(|cue| PlacedCue { clip: None, cue }).collect();
        if !self.captions.sets.is_empty() {
            of_timeline(&self.captions, &self.timeline, None, &mut |clip, cue| {
                let clip = Some(clip.id);
                placed.push(PlacedCue { clip, cue });
            });
            placed.sort_by_key(|placed| (placed.cue.start, placed.cue.id));
        }
        placed
    }

    /// [`Project::placed_cues`] as plain captions, for writing a subtitle file.
    pub fn placed_captions(&self) -> Captions {
        let cues = self.placed_cues().into_iter().map(|placed| placed.cue);
        cues.collect::<Vec<Cue>>().into()
    }

    /// The captions on screen at `time`, in the order of [`Project::placed_cues`].
    pub fn captions_at(&self, time: Ticks) -> Vec<Cue> {
        let shows = |cue: &Cue| cue.start <= time && time < cue.end;
        let own = self.captions.cues.iter().filter(|cue| shows(cue));
        let mut found: Vec<Cue> = own.cloned().collect();
        if !self.captions.sets.is_empty() {
            of_timeline(&self.captions, &self.timeline, Some(time), &mut |_, cue| {
                if shows(&cue) {
                    found.push(cue);
                }
            });
            found.sort_by_key(|cue| (cue.start, cue.id));
        }
        found
    }
}

impl Clip {
    /// The moment of the source that is heard at the timeline time `time`, held to what the clip
    /// plays. The inverse of where a cue is placed.
    pub fn source_time_at(&self, time: Ticks) -> Option<Ticks> {
        let rel = Ticks(
            time.0
                .saturating_sub(self.start.0)
                .clamp(0, self.duration.0),
        );
        self.time_map().ok()?.source_time(rel).ok()
    }

    /// `cue`, timed in this clip's source, as the timeline shows it; `None` when the clip does not
    /// play it.
    ///
    /// A word, or a cue without word times, belongs to the clip that plays its middle. A cut inside
    /// it therefore leaves it to exactly one of the halves.
    pub fn place_cue(&self, cue: &Cue) -> Option<Cue> {
        Window::of(self)?.place(cue)
    }
}

/// Calls `each` with every cue that the clips of `timeline` place, in its time. With `at`, clips
/// that do not play then are passed over.
fn of_timeline(
    captions: &Captions,
    timeline: &Timeline,
    at: Option<Ticks>,
    each: &mut dyn FnMut(&Clip, Cue),
) {
    for (track, _) in timeline.tracks() {
        if track.hidden {
            continue;
        }
        for clip in &track.clips {
            let end = clip.start.0.saturating_add(clip.duration.0);
            if at.is_some_and(|at| at < clip.start || at.0 >= end) {
                continue;
            }
            match &clip.kind {
                ClipKind::Media { .. } => {
                    let set = clip.captions.and_then(|id| captions.set(id));
                    if let (Some(set), Some(window)) = (set, Window::of(clip)) {
                        let before = |cue: &&Cue| cue.start < window.to;
                        for cue in set.cues.iter().take_while(before) {
                            if let Some(placed) = window.place(cue) {
                                each(clip, placed);
                            }
                        }
                    }
                }
                ClipKind::Compound { timeline } => {
                    let Some(window) = Window::of(clip) else {
                        continue;
                    };
                    of_timeline(captions, timeline, None, &mut |_, cue| {
                        if let Some(placed) = window.place(&cue) {
                            each(clip, placed);
                        }
                    });
                }
                _ => {}
            }
        }
    }
}

/// The part of its source that a clip plays.
struct Window<'a> {
    clip: &'a Clip,
    map: TimeMap,
    from: Ticks,
    to: Ticks,
}

impl Window<'_> {
    fn of(clip: &Clip) -> Option<Window<'_>> {
        let map = clip.time_map().ok()?;
        let from = clip.trim_in;
        let to = from.checked_add(map.source_span()).ok()?;
        Some(Window {
            clip,
            map,
            from,
            to,
        })
    }

    fn plays(&self, start: Ticks, end: Ticks) -> bool {
        let middle = Ticks(start.0 + (end.0 - start.0) / 2);
        self.from <= middle && middle < self.to
    }

    /// When the source between `start` and `end` is heard.
    fn span(&self, start: Ticks, end: Ticks) -> Option<(Ticks, Ticks)> {
        let (start, end) = (
            start.clamp(self.from, self.to),
            end.clamp(self.from, self.to),
        );
        let (first, last) = if self.clip.speed.reverse {
            (self.to.0 - end.0, self.to.0 - start.0)
        } else {
            (start.0 - self.from.0, end.0 - self.from.0)
        };
        let at = |consumed: i64| {
            // Slowed down, the last source tick can last for several timeline ticks.
            let rel = if consumed >= self.map.source_span().0 {
                self.clip.duration
            } else {
                let rel = self.map.timeline_duration(Ticks(consumed)).ok()?;
                rel.min(self.clip.duration)
            };
            self.clip.start.checked_add(rel).ok()
        };
        Some((at(first)?, at(last)?))
    }

    fn place(&self, cue: &Cue) -> Option<Cue> {
        if cue.end <= self.from || cue.start >= self.to {
            return None;
        }
        let heard = |word: &Word| self.plays(word.start, word.end);
        let (first, count) = match cue.words.iter().position(heard) {
            Some(first) => {
                let rest = cue.words.iter().skip(first);
                (first, rest.take_while(|word| heard(word)).count())
            }
            None if cue.words.is_empty() && self.plays(cue.start, cue.end) => (0, 0),
            None => return None,
        };
        let (start, end) = self.span(cue.start, cue.end)?;
        if end <= start {
            return None;
        }
        let words = cue.words.get(first..first + count)?;
        let text = if count == cue.words.len() {
            cue.text.clone()
        } else {
            excerpt(cue, first, count)
        };
        // Played backwards the words come in another order than they are written.
        let words = if self.clip.speed.reverse { &[] } else { words };
        let words = words
            .iter()
            .map(|word| {
                let (start, end) = self.span(word.start, word.end)?;
                Some(Word {
                    start,
                    end,
                    text: word.text.clone(),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Cue {
            start,
            end,
            text,
            words,
            ..cue.clone()
        })
    }
}

/// The part of a cue's text that holds `count` words from the `first` on, with the spaces and signs
/// that the text has between them.
pub(crate) fn excerpt(cue: &Cue, first: usize, count: usize) -> String {
    let mut starts = Vec::with_capacity(cue.words.len());
    let mut from = 0;
    for word in &cue.words {
        let Some(at) = cue.text[from..].find(word.text.trim()) else {
            // The text was changed by hand, so it cannot be cut by its words.
            let words = &cue.words[first..first + count];
            let words: Vec<&str> = words.iter().map(|word| word.text.trim()).collect();
            return words.join(" ");
        };
        starts.push(from + at);
        from += at + word.text.trim().len();
    }
    let end = starts.get(first + count).copied();
    cue.text[starts[first]..end.unwrap_or(cue.text.len())]
        .trim()
        .to_owned()
}
