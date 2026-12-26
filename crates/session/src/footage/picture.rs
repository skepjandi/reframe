//! The shots of a video, each with a picture of it and with what is wrong with it.

use std::collections::VecDeque;
use std::path::Path;

use reframe_ai::quality::{Quality, QualityMeter};
use reframe_ai::scene::{Change, SceneConfig, SceneFinder};
use reframe_core::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_media::{CancelToken, DecodeOptions, MediaError, VideoDecoder};
use serde::{Deserialize, Serialize};

use super::store::{Kept, Store};
use crate::error::Result;

/// The longer side of the pictures that are searched and kept.
pub const SIDE: u32 = 256;
/// One picture in so many may become the picture of its shot. A shot has three at least.
const OFFERED: usize = 3;
/// Pictures of the running shot that are held at once.
const HELD: usize = 8;
/// A picture that stands still for less is a pause and no fault.
const FROZEN: i64 = TICKS_PER_SECOND;
/// Anything else that is wrong for less is not kept.
const BRIEF: i64 = TICKS_PER_SECOND / 5;
/// What was found is stored this often, so that a long file does not start over.
const CHECKPOINT: i64 = 5 * 60 * TICKS_PER_SECOND;
/// Shots beyond this many have no stored picture, and beyond the second no entry.
const MAX_PICTURES: usize = 2_000;
const MAX_SHOTS: usize = 50_000;
const MAX_FAULTS: usize = 50_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flaw {
    Black,
    /// Very dark.
    Dark,
    /// The same picture for a second or longer.
    Frozen,
    /// Very blurred.
    Blurred,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shot {
    pub from: Ticks,
    pub to: Ticks,
    /// The moment that its picture shows.
    pub at: Ticks,
    /// What is true for at least half of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flaws: Vec<Flaw>,
}

/// A part of the file with something wrong with every picture of it. It never goes beyond its shot.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fault {
    pub flaw: Flaw,
    pub from: Ticks,
    pub to: Ticks,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    pub shots: Vec<Shot>,
    /// Those of one kind follow each other in time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faults: Vec<Fault>,
    /// All of the file was seen. Otherwise it goes on where the last shot ends.
    pub complete: bool,
}

impl Kept for Picture {
    const NAME: &'static str = "picture-2";

    fn is_sane(&self) -> bool {
        let mut last = Ticks::ZERO;
        self.shots.len() <= MAX_SHOTS
            && self.shots.iter().all(|shot| {
                let fits = shot.from == last && shot.from < shot.to;
                last = shot.to;
                fits && (shot.from..shot.to).contains(&shot.at) && shot.flaws.len() <= 4
            })
            && self.faults.len() <= MAX_FAULTS
            && self.faults.iter().all(|fault| {
                Ticks::ZERO <= fault.from && fault.from < fault.to && fault.to <= self.end()
            })
    }
}

impl Picture {
    fn end(&self) -> Ticks {
        self.shots.last().map_or(Ticks::ZERO, |shot| shot.to)
    }
}

/// A picture that was looked at, until it is known which shot it belongs to.
struct Seen {
    time: Ticks,
    quality: Quality,
    picture: Option<Frame>,
}

/// The shot that is running.
struct Open {
    from: Ticks,
    pictures: usize,
    black: usize,
    dark: usize,
    blurred: usize,
    still: usize,
    /// When the picture before this one was new.
    new_at: Ticks,
    /// Since when each flaw lasts.
    lasting: Vec<(Flaw, Ticks)>,
    faults: Vec<Fault>,
    /// Every `stride`-th picture that was offered, `HELD` at most.
    held: Vec<(Ticks, Frame)>,
    offered: usize,
    stride: usize,
}

impl Open {
    fn at(from: Ticks) -> Open {
        Open {
            from,
            pictures: 0,
            black: 0,
            dark: 0,
            blurred: 0,
            still: 0,
            new_at: from,
            lasting: Vec::new(),
            faults: Vec::new(),
            held: Vec::new(),
            offered: 0,
            stride: 1,
        }
    }

    fn take(&mut self, seen: Seen) {
        // The first picture of a shot differs from the last one of the shot before.
        let still = seen.quality.is_still() && self.pictures > 0;
        self.pictures += 1;
        self.black += usize::from(seen.quality.is_black());
        self.dark += usize::from(seen.quality.is_dark());
        self.blurred += usize::from(seen.quality.is_blurred());
        self.still += usize::from(still);
        let quality = &seen.quality;
        let black = quality.is_black();
        self.mark(Flaw::Black, black, seen.time, seen.time);
        self.mark(
            Flaw::Dark,
            !black && quality.is_dark(),
            seen.time,
            seen.time,
        );
        self.mark(
            Flaw::Blurred,
            !black && quality.is_blurred(),
            seen.time,
            seen.time,
        );
        self.mark(Flaw::Frozen, !black && still, self.new_at, seen.time);
        if !still {
            self.new_at = seen.time;
        }
        if let Some(picture) = seen.picture {
            if self.offered.is_multiple_of(self.stride) {
                self.held.push((seen.time, picture));
            }
            self.offered += 1;
            if self.held.len() > HELD {
                let mut index = 0;
                self.held.retain(|_| {
                    index += 1;
                    index % 2 == 1
                });
                self.stride *= 2;
            }
        }
    }

    /// Whether the picture at `now` has the flaw, which then began at `since` or earlier.
    fn mark(&mut self, flaw: Flaw, has: bool, since: Ticks, now: Ticks) {
        let known = self.lasting.iter().position(|(other, _)| *other == flaw);
        match (known, has) {
            (None, true) => self.lasting.push((flaw, since)),
            (Some(index), false) => {
                let (_, from) = self.lasting.swap_remove(index);
                self.keep(flaw, from, now);
            }
            _ => {}
        }
    }

    fn keep(&mut self, flaw: Flaw, from: Ticks, to: Ticks) {
        let least = if flaw == Flaw::Frozen { FROZEN } else { BRIEF };
        if to.0 - from.0 >= least {
            self.faults.push(Fault { flaw, from, to });
        }
    }

    fn close(mut self, to: Ticks) -> (Shot, Vec<Fault>, Option<Frame>) {
        for (flaw, from) in std::mem::take(&mut self.lasting) {
            self.keep(flaw, from, to);
        }
        let frozen = self.faults.iter().any(|fault| fault.flaw == Flaw::Frozen);
        let half = |count: usize| count * 2 >= self.pictures.max(1);
        let mut flaws = Vec::new();
        if half(self.black) {
            flaws.push(Flaw::Black);
        } else {
            let found = [
                (half(self.dark), Flaw::Dark),
                (half(self.still) && frozen, Flaw::Frozen),
                (half(self.blurred), Flaw::Blurred),
            ];
            flaws.extend(
                found
                    .into_iter()
                    .filter(|(is, _)| *is)
                    .map(|(_, flaw)| flaw),
            );
        }
        let middle = self.from.0 + (to.0 - self.from.0) / 2;
        let within = self
            .held
            .into_iter()
            .filter(|(time, _)| (self.from..to).contains(time));
        let closest = within.min_by_key(|(time, _)| (time.0 - middle).abs());
        let (at, picture) = closest.map_or((self.from, None), |(at, frame)| (at, Some(frame)));
        let from = self.from;
        (
            Shot {
                from,
                to,
                at,
                flaws,
            },
            self.faults,
            picture,
        )
    }
}

struct Scan<'a> {
    found: Picture,
    store: &'a Store,
    open: Open,
    seen: VecDeque<Seen>,
    /// The number of the first picture in `seen`.
    first: usize,
    stored: Ticks,
}

impl Scan<'_> {
    /// Sorts the pictures before `settled` into shots. `changes` lie among them.
    fn settle(&mut self, changes: &[Change], settled: usize) {
        let mut changes = changes.iter().map(|change| change.frame).peekable();
        while self.first < settled {
            let Some(seen) = self.seen.pop_front() else {
                return;
            };
            if changes.next_if_eq(&self.first).is_some() {
                self.cut(seen.time);
            }
            self.open.take(seen);
            self.first += 1;
        }
    }

    fn cut(&mut self, at: Ticks) {
        if at <= self.open.from || self.found.shots.len() + 1 >= MAX_SHOTS {
            return;
        }
        let open = std::mem::replace(&mut self.open, Open::at(at));
        self.add(open, at);
        if at.0 - self.stored.0 >= CHECKPOINT {
            self.store.save("", &self.found);
            self.stored = at;
        }
    }

    fn add(&mut self, open: Open, to: Ticks) {
        let (shot, faults, picture) = open.close(to);
        let number = self.found.shots.len();
        if let Some(picture) = picture.filter(|_| number < MAX_PICTURES) {
            self.store.save_shot(number, &picture);
        }
        self.found.shots.push(shot);
        let room = MAX_FAULTS - self.found.faults.len();
        self.found.faults.extend(faults.into_iter().take(room));
    }
}

/// Finds the shots of a video, going on where an earlier search stopped.
pub(super) fn measure(
    file: &Path,
    duration: Ticks,
    store: &Store,
    cancel: &CancelToken,
    progress: &dyn Fn(i64, i64),
) -> Result<Picture> {
    let found = store.load::<Picture>("").unwrap_or_default();
    let from = found.end();
    let mut scan = Scan {
        found,
        store,
        open: Open::at(from),
        seen: VecDeque::new(),
        first: 0,
        stored: from,
    };
    if from < duration {
        let options = DecodeOptions {
            max_dimension: Some(SIDE),
            ..DecodeOptions::default()
        };
        let mut decoder = VideoDecoder::open(file, options)?;
        let mut finder = SceneFinder::new(SceneConfig::default())?;
        let mut meter = QualityMeter::new();
        for (index, timed) in decoder.frames(from..duration)?.enumerate() {
            if cancel.is_cancelled() {
                store.save("", &scan.found);
                return Err(MediaError::Cancelled.into());
            }
            let timed = timed?;
            let changes = finder.push(&timed.frame)?;
            scan.seen.push_back(Seen {
                time: timed.time.max(from),
                quality: meter.measure(&timed.frame),
                picture: index.is_multiple_of(OFFERED).then_some(timed.frame),
            });
            scan.settle(&changes, finder.settled());
            progress(timed.time.0, duration.0);
        }
        scan.settle(&finder.finish(), usize::MAX);
        let last = std::mem::replace(&mut scan.open, Open::at(duration));
        if last.from < duration {
            scan.add(last, duration);
        }
    }
    scan.found.complete = true;
    store.save("", &scan.found);
    Ok(scan.found)
}
