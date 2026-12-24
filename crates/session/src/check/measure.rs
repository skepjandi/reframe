//! Numbers about the craft of an edit: how fast it is cut, how long a picture stands, when the first
//! word falls. What is right depends on the video, so they are compared, not judged.

use reframe_core::caption::Word;
use reframe_core::{Clip, Id, TICKS_PER_SECOND, Ticks};
use serde::Serialize;

use super::Bench;
use super::picture::{covering, end};
use super::sound::{Mix, on_time};
use crate::footage::{Known, Sound};

/// Parts the pace is told for, and the shortest of them.
const PARTS: i64 = 10;
const SHORTEST_PART: i64 = 5 * TICKS_PER_SECOND;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Measures {
    pub duration: Ticks,
    /// Changes of the shot, those inside of the footage as well.
    pub cuts: usize,
    pub cuts_per_minute: f64,
    /// Cuts per minute in equal parts of the video, from its beginning to its end.
    pub pace: Vec<f64>,
    pub longest_hold: Option<(Ticks, Ticks)>,
    pub middle_hold: Ticks,
    pub first_cut: Option<Ticks>,
    pub first_words: Option<Ticks>,
    /// The share of time in which somebody speaks.
    pub speech: Option<f64>,
    /// The share of time in which nothing is heard.
    pub silence: Option<f64>,
    /// Over the whole length, in LUFS.
    pub loudness: Option<f64>,
    pub beats_per_minute: Option<f64>,
    /// The share of cuts that fall on a beat.
    pub on_the_beat: Option<f64>,
    /// How many files the picture comes from, and how many of their shots are used.
    pub files: Option<usize>,
    pub shots: Option<usize>,
}

/// Who is on top of the picture from which moment on.
fn layers<'a>(bench: &Bench<'a>) -> Vec<(Ticks, Option<&'a Clip>)> {
    let above = covering(bench.project);
    let main = &bench.project.timeline.main;
    let main: &[Clip] = if main.hidden { &[] } else { &main.clips };
    let all = || main.iter().chain(above.iter().copied());
    let mut times: Vec<Ticks> = all().flat_map(|clip| [clip.start, end(clip)]).collect();
    times.sort();
    times.dedup();
    let top = |time: Ticks| all().rfind(|clip| clip.start <= time && time < end(clip));
    times.into_iter().map(|time| (time, top(time))).collect()
}

/// The moments at which the picture changes to another shot, and the shots that are used.
fn cuts(bench: &Bench) -> (Vec<Ticks>, Vec<(Id, usize)>) {
    let layers = layers(bench);
    let mut cuts = Vec::new();
    let mut used = Vec::new();
    let mut before: Option<&Clip> = None;
    for (index, (time, top)) in layers.iter().enumerate() {
        let until = layers.get(index + 1).map_or(*time, |(next, _)| *next);
        let same = match (before, top) {
            (Some(one), Some(next)) => one.id == next.id || one.goes_on_in(next),
            (None, None) => true,
            _ => false,
        };
        if !same && *time > Ticks::ZERO {
            cuts.push(*time);
        }
        before = *top;
        let Some((clip, media)) = top.and_then(|clip| Some((clip, clip.asset()?))) else {
            continue;
        };
        let picture = bench
            .known
            .get(&media)
            .and_then(|known| known.picture.as_ref());
        let shots = picture
            .iter()
            .flat_map(|picture| &picture.shots)
            .enumerate();
        for (number, shot) in shots {
            let Some((from, to)) = clip.place_source(shot.from, shot.to) else {
                continue;
            };
            if from < until && to > *time && !used.contains(&(media, number)) {
                used.push((media, number));
            }
            if from > *time && from < until {
                cuts.push(from);
            }
        }
    }
    cuts.sort();
    cuts.dedup();
    // The end of the last picture is no cut.
    let duration = bench.project.duration();
    cuts.retain(|cut| *cut < duration);
    (cuts, used)
}

fn share(ticks: i64, of: Ticks) -> f64 {
    ticks as f64 / of.0.max(1) as f64
}

fn about(duration: Ticks, cuts: &[Ticks], sound: Option<&Sound>, words: Option<Ticks>) -> Measures {
    let edges = [Ticks::ZERO].into_iter().chain(cuts.iter().copied());
    let next = cuts.iter().copied().chain([duration]);
    let holds: Vec<(Ticks, Ticks)> = edges.zip(next).collect();
    let mut lengths: Vec<i64> = holds.iter().map(|(from, to)| to.0 - from.0).collect();
    lengths.sort_unstable();
    let parts = (duration.0 / SHORTEST_PART).clamp(1, PARTS);
    let mut pace = vec![0.0; parts as usize];
    let minute = (60 * TICKS_PER_SECOND) as f64;
    for cut in cuts {
        let part = i128::from(cut.0) * i128::from(parts) / i128::from(duration.0.max(1));
        if let Some(count) = usize::try_from(part)
            .ok()
            .and_then(|part| pace.get_mut(part))
        {
            *count += minute * parts as f64 / duration.0 as f64;
        }
    }
    let beats = sound
        .map(|sound| sound.beats.as_slice())
        .unwrap_or_default();
    let on_beat = |cut: &&Ticks| {
        let next = beats.partition_point(|beat| beat < *cut);
        let around = beats[next.saturating_sub(1)..].iter().take(2);
        around
            .map(|beat| (beat.0 - cut.0).abs())
            .min()
            .is_some_and(|away| away <= on_time().0)
    };
    let hits = cuts.iter().filter(on_beat).count();
    let spoken = |sound: &Sound| sound.speech.iter().map(|(from, to)| to.0 - from.0).sum();
    let heard = sound
        .and_then(|sound| sound.speech.first())
        .map(|(from, _)| *from);
    Measures {
        duration,
        cuts: cuts.len(),
        cuts_per_minute: cuts.len() as f64 * minute / duration.0.max(1) as f64,
        pace,
        longest_hold: holds
            .iter()
            .copied()
            .max_by_key(|(from, to)| (to.0 - from.0, -from.0)),
        middle_hold: Ticks(lengths.get(lengths.len() / 2).copied().unwrap_or(0)),
        first_cut: cuts.first().copied(),
        first_words: words.or(heard),
        speech: sound.map(|sound| share(spoken(sound), duration)),
        silence: None,
        loudness: sound.and_then(|sound| sound.loudness_lufs),
        beats_per_minute: sound.and_then(|sound| sound.beats_per_minute),
        on_the_beat: (!beats.is_empty() && !cuts.is_empty())
            .then(|| hits as f64 / cuts.len() as f64),
        files: None,
        shots: None,
    }
}

pub fn of_timeline(bench: &Bench, mix: Option<&Mix>) -> Measures {
    let (cuts, used) = cuts(bench);
    let words = bench.project.heard_words(&|media| bench.said(media));
    let first = words.first().map(|word| word.start);
    let sound = mix.map(|mix| &mix.sound);
    let mut files: Vec<Id> = used.iter().map(|(media, _)| *media).collect();
    files.sort();
    files.dedup();
    Measures {
        silence: mix.map(|mix| mix.silence),
        files: Some(files.len()),
        shots: Some(used.len()),
        ..about(bench.project.duration(), &cuts, sound, first)
    }
}

/// The same for one file as it is.
pub fn of_file(known: &Known, words: Option<&[Word]>) -> Measures {
    let shots = known.picture.iter().flat_map(|picture| &picture.shots);
    let cuts: Vec<Ticks> = shots.clone().skip(1).map(|shot| shot.from).collect();
    let duration = shots.last().map(|shot| shot.to);
    let sound = known.sound.as_deref();
    let duration = duration
        .or(sound.map(|sound| sound.duration))
        .unwrap_or_default();
    let first = words.and_then(|words| words.first()).map(|word| word.start);
    about(duration, &cuts, sound, first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: f64) -> Ticks {
        super::super::from_seconds(seconds)
    }

    #[test]
    fn the_numbers_are_those_worked_out_by_hand() {
        let sound = Sound {
            duration: at(20.0),
            speech: vec![(at(2.0), at(4.0)), (at(10.0), at(13.0))],
            beats: [0.0, 1.0, 2.0, 3.0, 4.0, 5.0].map(at).to_vec(),
            beats_per_minute: Some(60.0),
            ..Sound::default()
        };
        // On a beat, close to one, between two, and long after the last.
        let cuts = [1.0, 2.05, 3.5, 12.0].map(at);
        let found = about(at(20.0), &cuts, Some(&sound), None);
        assert_eq!((found.cuts, found.cuts_per_minute), (4, 12.0));
        assert_eq!(found.pace, [36.0, 0.0, 12.0, 0.0]);
        assert_eq!(found.longest_hold, Some((at(3.5), at(12.0))));
        // 1, 1.05, 1.45, 8, 8.5
        assert_eq!(found.middle_hold, Ticks(at(3.5).0 - at(2.05).0));
        assert_eq!(found.first_cut, Some(at(1.0)));
        assert_eq!(found.first_words, Some(at(2.0)));
        assert_eq!(found.speech, Some(0.25));
        assert_eq!(found.on_the_beat, Some(0.5));
        let still = about(at(3.0), &[], None, Some(at(1.0)));
        assert_eq!((still.cuts, still.pace.len()), (0, 1));
        assert_eq!(still.longest_hold, Some((at(0.0), at(3.0))));
        assert_eq!(
            (still.on_the_beat, still.first_words),
            (None, Some(at(1.0)))
        );
    }
}
