//! Looks at the project that came out, and at nothing else: many ways lead to a good one.

use std::collections::BTreeMap;
use std::path::PathBuf;

use reframe_core::caption::Word;
use reframe_core::placed::HeardWord;
use reframe_core::{Clip, ClipKind, Id, Project, TICKS_PER_SECOND, Ticks};
use reframe_render::{RenderOptions, Renderer};
use serde::Deserialize;

use super::footage::Footage;

/// A condition on the finished project.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "check", rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    /// Seconds.
    Length { min: f64, max: f64 },
    /// Of the picture, such as 9 and 16.
    Shape { width: u32, height: u32 },
    /// These sentences are heard whole.
    Says { texts: Vec<String> },
    /// Nothing is left of these sentences.
    Silent { texts: Vec<String> },
    /// They are heard one after the other in this order.
    Order { texts: Vec<String> },
    /// No word is cut.
    WholeWords,
    /// Between two words nobody waits longer than this many seconds.
    Pauses { longest: f64 },
    /// This share of the words that are heard is on screen while they are heard.
    Captioned { share: f64 },
    /// The main track has no hole.
    NoGaps,
    /// This share of the cuts falls on a beat of the music, and there are `least` cuts.
    OnBeat {
        music: String,
        share: f64,
        least: usize,
    },
    /// A title with these words, not later than `by` seconds.
    Title { contains: String, by: f64 },
    /// All voices are equally loud, give or take this many decibels.
    EvenVoices { within_db: f64 },
    /// It is on the timeline, and under the voice it is this much quieter than in its file.
    Under { media: String, below_db: f64 },
    /// So many seconds of the file are on the main track.
    Shows { media: String, min: f64, max: f64 },
    /// How bright the picture is at this moment, from 0 to 255. There are many ways to brighten one.
    Brightness { at: f64, min: f64, max: f64 },
    /// What the user did meanwhile is still there: a marker of this name.
    Marker { label: String },
    /// Nothing was changed.
    Unchanged,
}

impl Check {
    pub fn name(&self) -> &'static str {
        match self {
            Check::Length { .. } => "length",
            Check::Shape { .. } => "shape",
            Check::Says { .. } => "says",
            Check::Silent { .. } => "silent",
            Check::Order { .. } => "order",
            Check::WholeWords => "whole_words",
            Check::Pauses { .. } => "pauses",
            Check::Captioned { .. } => "captioned",
            Check::NoGaps => "no_gaps",
            Check::OnBeat { .. } => "on_beat",
            Check::Title { .. } => "title",
            Check::EvenVoices { .. } => "even_voices",
            Check::Under { .. } => "under",
            Check::Shows { .. } => "shows",
            Check::Brightness { .. } => "brightness",
            Check::Marker { .. } => "marker",
            Check::Unchanged => "unchanged",
        }
    }
}

/// What is known about the media of a project.
pub struct Truth<'a> {
    pub footage: &'a Footage,
    pub media: BTreeMap<String, Id>,
    /// The folder of the project.
    pub root: PathBuf,
    words: BTreeMap<Id, Vec<Word>>,
}

impl<'a> Truth<'a> {
    pub fn new(footage: &'a Footage, media: BTreeMap<String, Id>, root: PathBuf) -> Truth<'a> {
        let words = media
            .iter()
            .filter_map(|(name, id)| Some((*id, footage.clips.get(name)?.words())));
        Truth {
            footage,
            words: words.collect(),
            media,
            root,
        }
    }

    fn id(&self, name: &str) -> Result<Id, String> {
        let id = self.media.get(name).copied();
        id.ok_or_else(|| format!("the task has no media called {name}"))
    }
}

fn plain(word: &str) -> String {
    let letters = word.chars().filter(|letter| letter.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

fn split(text: &str) -> Vec<String> {
    text.split_whitespace().map(plain).collect()
}

/// Where `wanted` is heard in one go.
fn find(heard: &[HeardWord], wanted: &[String]) -> Option<usize> {
    if wanted.is_empty() {
        return None;
    }
    let mut runs = heard.windows(wanted.len());
    runs.position(|run| run.iter().zip(wanted).all(|(a, b)| plain(&a.text) == *b))
}

fn seconds(ticks: Ticks) -> f64 {
    ticks.as_secs_f64()
}

fn within(value: f64, min: f64, max: f64, what: &str) -> Result<(), String> {
    if (min - 1e-3..=max + 1e-3).contains(&value) {
        Ok(())
    } else {
        Err(format!("{what} is {value:.2}, not {min} to {max}"))
    }
}

/// `Ok`, or what is wrong.
pub fn grade(
    check: &Check,
    before: &Project,
    after: &Project,
    truth: &Truth<'_>,
) -> Result<(), String> {
    let known = |id: Id| truth.words.get(&id).map(Vec::as_slice);
    let heard = after.heard_words(&known);
    match check {
        Check::Length { min, max } => within(seconds(after.duration()), *min, *max, "the length"),
        Check::Shape { width, height } => {
            let canvas = &after.canvas;
            let is = f64::from(canvas.width) / f64::from(canvas.height);
            let wanted = f64::from(*width) / f64::from(*height);
            within(is, wanted * 0.99, wanted * 1.01, "the shape")
        }
        Check::Says { texts } => {
            for text in texts {
                let wanted = split(text);
                let at = find(&heard, &wanted);
                let at = at.ok_or_else(|| format!("{text:?} is not heard"))?;
                if heard[at..at + wanted.len()].iter().any(HeardWord::is_cut) {
                    return Err(format!("{text:?} is cut"));
                }
            }
            Ok(())
        }
        Check::Silent { texts } => {
            for text in texts {
                let words = split(text);
                // Three words in a row are more than chance.
                let some = words.windows(words.len().min(3));
                if let Some(left) = some.into_iter().find(|some| find(&heard, some).is_some()) {
                    return Err(format!("{:?} is still heard", left.join(" ")));
                }
            }
            Ok(())
        }
        Check::Order { texts } => {
            let mut last = None;
            for text in texts {
                let at = find(&heard, &split(text));
                let at = at.ok_or_else(|| format!("{text:?} is not heard"))?;
                if last.is_some_and(|last| at < last) {
                    return Err(format!("{text:?} comes too early"));
                }
                last = Some(at);
            }
            Ok(())
        }
        Check::WholeWords => match after.cut_words(&known).first() {
            Some(word) => Err(format!(
                "{:?} at {:.2} is cut",
                word.text,
                seconds(word.start)
            )),
            None => Ok(()),
        },
        Check::Pauses { longest } => {
            for pair in heard.windows(2) {
                let pause = seconds(pair[1].start) - seconds(pair[0].end);
                if pause > longest + 1e-3 {
                    let at = seconds(pair[0].end);
                    return Err(format!("nobody speaks for {pause:.2} seconds at {at:.2}"));
                }
            }
            Ok(())
        }
        Check::Captioned { share } => {
            let shown = heard.iter().filter(|word| {
                let middle = Ticks(i64::midpoint(word.start.0, word.end.0));
                let cues = after.captions_at(middle);
                let mut cues = cues.iter().map(|cue| split(&cue.text));
                cues.any(|cue| cue.contains(&plain(&word.text)))
            });
            let is = shown.count() as f64 / heard.len().max(1) as f64;
            within(is, *share, 1.0, "the share of words with a caption")
        }
        Check::NoGaps => {
            let mut end = Ticks::ZERO;
            for clip in &after.timeline.main.clips {
                if clip.start > end {
                    return Err(format!("nothing is shown at {:.2}", seconds(end)));
                }
                end = end.max(Ticks(clip.start.0 + clip.duration.0));
            }
            if after.timeline.main.clips.is_empty() {
                return Err("nothing is shown at all".to_owned());
            }
            Ok(())
        }
        Check::OnBeat {
            music,
            share,
            least,
        } => {
            let id = truth.id(music)?;
            let beats = truth.footage.clips.get(music).and_then(|clip| clip.beats);
            let step = 60.0 / beats.ok_or_else(|| format!("{music} has no beats"))?;
            let mut playing = clips(after).into_iter();
            let playing = playing.find(|clip| clip.asset() == Some(id));
            let playing = playing.ok_or_else(|| format!("{music} is not used"))?;
            let cuts = after.timeline.main.clips.iter().skip(1);
            let hits = cuts.clone().filter(|cut| {
                let at = playing.source_time_at(cut.start).map_or(0.0, seconds);
                let off = at % step;
                off.min(step - off) <= 0.07
            });
            let (all, hits) = (cuts.len(), hits.count());
            if all < *least {
                return Err(format!("there are only {all} cuts"));
            }
            let is = hits as f64 / all.max(1) as f64;
            within(is, *share, 1.0, "the share of cuts on a beat")
        }
        Check::Title { contains, by } => {
            let wanted = split(contains).join(" ");
            let shown = clips(after).into_iter().any(|clip| match &clip.kind {
                ClipKind::Text(text) => {
                    split(&text.text).join(" ").contains(&wanted) && seconds(clip.start) <= *by
                }
                _ => false,
            });
            if shown {
                Ok(())
            } else {
                Err(format!("no title says {contains:?} by {by}"))
            }
        }
        Check::EvenVoices { within_db } => {
            let levels = levels(after, truth);
            let least = levels.iter().copied().fold(f64::INFINITY, f64::min);
            let most = levels.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if levels.len() < 2 {
                return Err("fewer than two voices are left".to_owned());
            }
            within(most - least, 0.0, *within_db, "the difference in loudness")
        }
        Check::Under { media, below_db } => {
            let id = truth.id(media)?;
            let mut used = clips(after).into_iter();
            let clip = used.find(|clip| clip.asset() == Some(id) && !clip.audio.mute);
            let clip = clip.ok_or_else(|| format!("{media} is not heard"))?;
            if clip.audio.duck.is_some() || clip.audio.gain_db <= -below_db {
                Ok(())
            } else {
                Err(format!(
                    "{media} is only {:.1} dB lower",
                    -clip.audio.gain_db
                ))
            }
        }
        Check::Shows { media, min, max } => {
            let id = truth.id(media)?;
            let main = after.timeline.main.clips.iter();
            let shown = main.filter(|clip| clip.asset() == Some(id));
            let shown: f64 = shown.map(|clip| seconds(clip.duration)).sum();
            within(shown, *min, *max, &format!("what is shown of {media}"))
        }
        Check::Brightness { at, min, max } => {
            let options = RenderOptions {
                preview_scale: 0.1,
                ..RenderOptions::default()
            };
            let text = |error: reframe_render::RenderError| error.to_string();
            let renderer = Renderer::new(truth.root.clone(), options).map_err(text)?;
            let time = Ticks((at * TICKS_PER_SECOND as f64) as i64);
            let picture = renderer.render_frame(after, time).map_err(text)?;
            let pixels = picture.data().as_chunks::<4>().0.iter();
            let count = pixels.len().max(1) as f64;
            let sum: f64 = pixels
                .map(|p| (f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])) / 3.0)
                .sum();
            within(sum / count, *min, *max, "the brightness")
        }
        Check::Marker { label } => {
            let mut markers = after.markers.iter();
            if markers.any(|marker| marker.label == *label) {
                Ok(())
            } else {
                Err(format!("the marker {label:?} is gone"))
            }
        }
        Check::Unchanged => {
            let changes = before.changes_to(after);
            if changes.is_empty() {
                Ok(())
            } else {
                Err("the project was changed".to_owned())
            }
        }
    }
}

fn clips(project: &Project) -> Vec<&Clip> {
    let tracks = project.timeline.tracks();
    tracks.flat_map(|(track, _)| &track.clips).collect()
}

/// How loud every sentence is that begins on the timeline.
fn levels(project: &Project, truth: &Truth<'_>) -> Vec<f64> {
    let mut found = Vec::new();
    for clip in clips(project) {
        let name = truth
            .media
            .iter()
            .find(|(_, id)| clip.asset() == Some(**id));
        let Some(footage) = name.and_then(|(name, _)| truth.footage.clips.get(name)) else {
            continue;
        };
        if clip.audio.mute {
            continue;
        }
        for line in &footage.voice {
            let Some((from, to)) = line.span() else {
                continue;
            };
            if clip.place_source(from, to).is_some() {
                // The app brings every clip that asks for it to the same loudness.
                found.push(if clip.audio.loudness_normalize {
                    -16.0
                } else {
                    line.level + clip.audio.gain_db
                });
            }
        }
    }
    found
}
