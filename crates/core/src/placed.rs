//! Where captions appear. A cue that belongs to a clip is timed in the clip's source, like the
//! clip's own trim. Its place on the timeline is computed from the clip each time it is needed, so
//! no edit of the timeline has to move a caption.

use crate::caption::{Captions, Cue, Word};
use crate::clip::{Clip, ClipKind};
use crate::project::{Id, Project, Timeline, Track, TrackKind};
use crate::speed::TimeMap;
use crate::time::{TICKS_PER_SECOND, Ticks};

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

    /// When the part of the source between `from` and `to` is on the timeline, as far as the clip
    /// plays it.
    pub fn place_source(&self, from: Ticks, to: Ticks) -> Option<(Ticks, Ticks)> {
        let window = Window::of(self)?;
        let (start, end) = window.span(from, to)?;
        (from < window.to && to > window.from && start < end).then_some((start, end))
    }

    /// Whether `next` goes on playing exactly where this clip ends, so that nobody notices the cut.
    pub fn goes_on_in(&self, next: &Clip) -> bool {
        goes_on(self, next)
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

/// A spoken word as the timeline plays it.
#[derive(Debug, Clone, PartialEq)]
pub struct HeardWord {
    /// The clip of the timeline that plays it; the compound around it, if there is one.
    pub clip: Id,
    pub media: Id,
    /// In timeline time.
    pub start: Ticks,
    pub end: Ticks,
    pub text: String,
    /// How much of the recorded word a cut takes away. Where the next clip goes on with the same
    /// recording, nothing is lost.
    pub lost: Ticks,
}

/// Less than this, nobody hears. Speech models are not more exact either.
const HEARABLE: Ticks = Ticks(TICKS_PER_SECOND * 6 / 100);

impl HeardWord {
    /// Whether one hears that something is missing.
    pub fn is_cut(&self) -> bool {
        self.lost >= HEARABLE
    }
}

impl Project {
    /// What is said on the timeline, in the order it is heard. `words` knows what is said in a
    /// media file, in the time of the file. Muted tracks and clips say nothing.
    ///
    /// A word that a cut goes through belongs to the clip that plays its middle.
    pub fn heard_words<'a>(&self, words: &dyn Fn(Id) -> Option<&'a [Word]>) -> Vec<HeardWord> {
        let mut heard = Vec::new();
        words_of(&self.timeline, words, &mut |word, middle| {
            if middle {
                heard.push(word);
            }
        });
        heard.sort_by_key(|word| (word.start, word.clip));
        heard
    }

    /// The words that a cut goes through so that one hears it: those of [`Project::heard_words`],
    /// and the scraps of words that were cut away for the most part.
    pub fn cut_words<'a>(&self, words: &dyn Fn(Id) -> Option<&'a [Word]>) -> Vec<HeardWord> {
        let mut cut = Vec::new();
        words_of(&self.timeline, words, &mut |word, middle| {
            if word.is_cut() && (middle || word.end.0 - word.start.0 >= HEARABLE.0) {
                cut.push(word);
            }
        });
        cut.sort_by_key(|word| (word.start, word.clip));
        cut
    }

    /// The media files that make a sound on the timeline, each once.
    pub fn heard_media(&self) -> Vec<Id> {
        fn visit(timeline: &Timeline, found: &mut Vec<Id>) {
            let clips = audible(timeline).flat_map(|track| &track.clips);
            for clip in clips.filter(|clip| !clip.audio.mute) {
                match &clip.kind {
                    ClipKind::Media { asset } if !found.contains(asset) => found.push(*asset),
                    ClipKind::Compound { timeline } => visit(timeline, found),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        visit(&self.timeline, &mut found);
        found
    }
}

/// The tracks whose sound is in the mix.
fn audible(timeline: &Timeline) -> impl Iterator<Item = &Track> {
    let solo = timeline.audio.iter().any(|track| track.solo);
    let tracks = timeline.tracks().filter(move |(track, kind)| {
        !track.muted && (*kind != TrackKind::Audio || !solo || track.solo)
    });
    tracks.map(|(track, _)| track)
}

/// Whether `next` goes on playing exactly where `clip` ends, so that nobody hears the cut.
fn goes_on(clip: &Clip, next: &Clip) -> bool {
    let same = matches!(
        (&clip.kind, &next.kind),
        (ClipKind::Media { asset: a }, ClipKind::Media { asset: b }) if a == b
    );
    let steady = |clip: &Clip| !clip.speed.reverse && clip.speed.curve.is_none();
    let sounds = |clip: &Clip| !clip.audio.mute;
    let joined = same && steady(clip) && steady(next) && sounds(clip) && sounds(next);
    joined
        && clip.speed.rate == next.speed.rate
        && clip.end().is_ok_and(|end| end == next.start)
        && clip
            .source_range()
            .is_ok_and(|(_, end)| end == next.trim_in)
}

/// Calls `each` with every word of which something is heard, and whether its middle is.
fn words_of<'a>(
    timeline: &Timeline,
    words: &dyn Fn(Id) -> Option<&'a [Word]>,
    each: &mut dyn FnMut(HeardWord, bool),
) {
    for track in audible(timeline) {
        for (index, clip) in track.clips.iter().enumerate() {
            let Some(window) = Window::of(clip).filter(|_| !clip.audio.mute) else {
                continue;
            };
            let before = index
                .checked_sub(1)
                .and_then(|index| track.clips.get(index));
            let begins = !before.is_some_and(|before| goes_on(before, clip));
            let after = track.clips.get(index + 1);
            let ends = !after.is_some_and(|after| goes_on(clip, after));
            let mut place = |media: Id, text: &str, span: (Ticks, Ticks), lost: Ticks, middle| {
                // A word without length is heard all the same.
                let (start, end) = (span.0, span.1.max(Ticks(span.0.0.saturating_add(1))));
                if end <= window.from || start >= window.to {
                    return;
                }
                let before = if begins { window.from.0 - start.0 } else { 0 };
                let after = if ends { end.0 - window.to.0 } else { 0 };
                if let Some((from, to)) = window.span(start, end) {
                    let word = HeardWord {
                        clip: clip.id,
                        media,
                        start: from,
                        end: to,
                        text: text.to_owned(),
                        lost: Ticks(lost.0 + before.max(0) + after.max(0)),
                    };
                    each(word, middle && window.plays(start, end));
                }
            };
            match &clip.kind {
                ClipKind::Media { asset } => {
                    let said = words(*asset).unwrap_or_default().iter();
                    for word in said.take_while(|word| word.start < window.to) {
                        let span = (word.start, word.end);
                        place(*asset, &word.text, span, Ticks::ZERO, true);
                    }
                }
                ClipKind::Compound { timeline } => {
                    words_of(timeline, words, &mut |word, middle| {
                        let span = (word.start, word.end);
                        place(word.media, &word.text, span, word.lost, middle);
                    });
                }
                _ => {}
            }
        }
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
