//! Looks at the project that came out, and at nothing else: many ways lead to a good one.

use std::collections::BTreeMap;
use std::path::PathBuf;

use reframe_core::caption::Word;
use reframe_core::graphic::hand::{MarkShape, Weather};
use reframe_core::motion::AnimationSlot;
use reframe_core::placed::HeardWord;
use reframe_core::{Clip, ClipKind, Id, Project, Rgba, TICKS_PER_SECOND, Ticks};
use reframe_render::{RenderOptions, Renderer};
use serde::Deserialize;

use super::design;
use super::footage::Footage;
use super::graphics::{self, Part};

/// A condition on the finished project.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "check", rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    /// Seconds.
    Length {
        min: f64,
        max: f64,
    },
    /// Of the picture, such as 9 and 16.
    Shape {
        width: u32,
        height: u32,
    },
    /// These sentences are heard whole.
    Says {
        texts: Vec<String>,
    },
    /// Nothing is left of these sentences.
    Silent {
        texts: Vec<String>,
    },
    /// They are heard one after the other in this order.
    Order {
        texts: Vec<String>,
    },
    /// No word is cut.
    WholeWords,
    /// Between two words nobody waits longer than this many seconds.
    Pauses {
        longest: f64,
    },
    /// This share of the words that are heard is on screen while they are heard.
    Captioned {
        share: f64,
    },
    /// The main track has no hole.
    NoGaps,
    /// This share of the cuts falls on a beat of the music, and there are `least` cuts.
    OnBeat {
        music: String,
        share: f64,
        least: usize,
    },
    /// A title with these words, not later than `by` seconds.
    Title {
        contains: String,
        by: f64,
    },
    /// All voices are equally loud, give or take this many decibels.
    EvenVoices {
        within_db: f64,
    },
    /// It is on the timeline, and under the voice it is this much quieter than in its file.
    Under {
        media: String,
        below_db: f64,
    },
    /// So many seconds of the file are on the main track.
    Shows {
        media: String,
        min: f64,
        max: f64,
    },
    /// How bright the picture is at this moment, from 0 to 255. There are many ways to brighten one.
    Brightness {
        at: f64,
        min: f64,
        max: f64,
    },
    /// What the user did meanwhile is still there: a marker of this name.
    Marker {
        label: String,
    },
    /// Nothing was changed.
    Unchanged,
    /// These words are drawn, and begin to appear not later than `by` and not before `from`.
    Graphic {
        says: Vec<String>,
        by: f64,
        #[serde(default)]
        from: f64,
    },
    /// It rests inside of this part of the picture: left, top, right, bottom, from 0 to 1.
    Place {
        part: Option<String>,
        text: Option<String>,
        within: [f64; 4],
    },
    /// Its letters are at least this high, as a share of the shorter side of the picture.
    Size {
        part: Option<String>,
        text: Option<String>,
        least: f64,
    },
    /// It has a movement of this kind.
    Moves {
        part: Option<String>,
        text: Option<String>,
        when: AnimationSlot,
        preset: Option<String>,
    },
    /// That movement is this long.
    Takes {
        part: Option<String>,
        text: Option<String>,
        when: AnimationSlot,
        min: f64,
        max: f64,
    },
    /// They begin to appear in this order, so many seconds apart at least.
    InTurn {
        of: Vec<Part>,
        apart: f64,
    },
    /// These words are drawn nowhere any more.
    Gone {
        texts: Vec<String>,
    },
    /// These parts are still there.
    Kept {
        parts: Vec<String>,
    },
    /// About this colour.
    Color {
        part: Option<String>,
        text: Option<String>,
        near: Rgba,
    },
    /// Somebody put one of these marks on the word, and not on the whole text.
    Marked {
        word: String,
        r#as: Vec<MarkShape>,
    },
    Falls {
        look: Weather,
    },
    /// `check_edit` finds nothing wrong with what is drawn.
    WellMade,
    /// All words of a design as real text, each of these in one go, and no others.
    Words {
        texts: Vec<String>,
    },
    /// The user's file is as it was and in the design: not stretched, cut or coloured.
    Given {
        media: String,
    },
    /// Named layers, at least so many, over a background that is whole. Not one flat picture.
    Layers {
        least: usize,
    },
    /// Only these layers were changed, made or removed; all others are the same to the byte.
    Only {
        parts: Vec<String>,
    },
    /// These layers are as the user left them meanwhile.
    ByHand {
        parts: Vec<String>,
    },
    /// These words stand one below the other.
    InOrder {
        texts: Vec<String>,
    },
    /// The layer shows another picture than before.
    Replaced {
        part: String,
    },
    /// So many of the pictures in the design are generated.
    Pictures {
        min: usize,
        max: usize,
    },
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
            Check::Graphic { .. } => "graphic",
            Check::Place { .. } => "place",
            Check::Size { .. } => "size",
            Check::Moves { .. } => "moves",
            Check::Takes { .. } => "takes",
            Check::InTurn { .. } => "in_turn",
            Check::Gone { .. } => "gone",
            Check::Kept { .. } => "kept",
            Check::Color { .. } => "color",
            Check::Marked { .. } => "marked",
            Check::Falls { .. } => "falls",
            Check::WellMade => "well_made",
            Check::Words { .. } => "words",
            Check::Given { .. } => "given",
            Check::Layers { .. } => "layers",
            Check::Only { .. } => "only",
            Check::ByHand { .. } => "by_hand",
            Check::InOrder { .. } => "in_order",
            Check::Replaced { .. } => "replaced",
            Check::Pictures { .. } => "pictures",
        }
    }
}

/// What is known about the media of a project.
pub struct Truth<'a> {
    pub footage: &'a Footage,
    pub media: BTreeMap<String, Id>,
    /// The folder of the project.
    pub root: PathBuf,
    /// What `check_edit` finds wrong with what is drawn, when a task asks for that.
    pub flaws: Vec<String>,
    /// Where the files of the user were made.
    pub files: PathBuf,
    /// As the user left it, when they did something meanwhile.
    pub by_hand: Option<Project>,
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
            flaws: Vec::new(),
            files: PathBuf::new(),
            by_hand: None,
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
        Check::WellMade => match truth.flaws.is_empty() {
            true => Ok(()),
            false => Err(truth.flaws.join("; ")),
        },
        Check::Words { texts } => design::words(after, texts),
        Check::Given { media } => {
            let clip = truth.footage.clips.get(media);
            let clip = clip.ok_or_else(|| format!("the task has no media called {media}"))?;
            let file = truth.files.join(clip.file_name(media));
            design::given(after, truth.id(media)?, &file, &truth.root)
        }
        Check::Layers { least } => design::layers(after, *least),
        Check::Only { parts } => design::only(before, after, parts),
        Check::ByHand { parts } => {
            let left = truth.by_hand.as_ref().unwrap_or(before);
            design::kept(left, after, parts)
        }
        Check::Replaced { part } => design::replaced(before, after, part),
        Check::Pictures { min, max } => {
            let count = design::generated(after);
            within(
                count as f64,
                *min as f64,
                *max as f64,
                "the number of generated pictures",
            )
        }
        _ => drawn(check, after),
    }
}

/// The conditions on what is drawn.
fn drawn(check: &Check, after: &Project) -> Result<(), String> {
    let after = graphics::drawn(after);
    let all = graphics::all(&after);
    let one = |part: &Option<String>, text: &Option<String>| {
        let part = Part {
            part: part.clone(),
            text: text.clone(),
        };
        graphics::find(&all, &part)
    };
    match check {
        Check::Graphic { says, by, from } => {
            for text in says {
                let found = one(&None, &Some(text.clone()))?;
                within(
                    found.begins(),
                    *from,
                    *by,
                    &format!("the start of {text:?}"),
                )?;
            }
            Ok(())
        }
        Check::Place { part, text, within } => {
            let ([left, top, right, bottom], _) = one(part, text)?
                .place(&after)
                .ok_or("it is not seen where it rests")?;
            let spare = 0.005;
            let fits = left >= within[0] - spare
                && top >= within[1] - spare
                && right <= within[2] + spare
                && bottom <= within[3] + spare;
            match fits {
                true => Ok(()),
                false => Err(format!(
                    "it is at {left:.2} {top:.2} {right:.2} {bottom:.2}, not inside of {within:?}"
                )),
            }
        }
        Check::InOrder { texts } => {
            let mut last = f64::NEG_INFINITY;
            for text in texts {
                let place = one(&None, &Some(text.clone()))?.place(&after);
                let ([_, top, ..], _) = place.ok_or("it is not seen where it rests")?;
                if top <= last {
                    return Err(format!("{text:?} stands too high"));
                }
                last = top;
            }
            Ok(())
        }
        Check::Size { part, text, least } => {
            let place = one(part, text)?.place(&after);
            let (_, size) = place.ok_or("it is not seen where it rests")?;
            within(size, *least, 1.0, "the size")
        }
        Check::Moves {
            part,
            text,
            when,
            preset,
        } => {
            let movement = one(part, text)?.movement(*when);
            let (is, _) = movement.ok_or_else(|| format!("nothing moves it ({when:?})"))?;
            match preset.as_deref().is_none_or(|wanted| wanted == is) {
                true => Ok(()),
                false => Err(format!("it moves by {is:?}")),
            }
        }
        Check::Takes {
            part,
            text,
            when,
            min,
            max,
        } => {
            let movement = one(part, text)?.movement(*when);
            let (_, long) = movement.ok_or_else(|| format!("nothing moves it ({when:?})"))?;
            within(long, *min, *max, "the length of the movement")
        }
        Check::InTurn { of, apart } => {
            let starts = of
                .iter()
                .map(|part| Ok(graphics::find(&all, part)?.begins()));
            let starts: Vec<f64> = starts.collect::<Result<_, String>>()?;
            // Floating point: a frame is 0.033 s.
            let late = |pair: &[f64]| pair[1] - pair[0] >= apart - 0.005;
            match starts.windows(2).all(late) {
                true => Ok(()),
                false => Err(format!("they begin at {starts:.2?}")),
            }
        }
        Check::Gone { texts } => {
            let left = texts
                .iter()
                .find(|text| one(&None, &Some((*text).clone())).is_ok());
            left.map_or(Ok(()), |text| Err(format!("{text:?} is still drawn")))
        }
        Check::Kept { parts } => {
            let lost = parts
                .iter()
                .find(|part| one(&Some((*part).clone()), &None).is_err());
            lost.map_or(Ok(()), |part| Err(format!("{part:?} is gone")))
        }
        Check::Color { part, text, near } => {
            let is = one(part, text)?.color().ok_or("it has no plain colour")?;
            let off = [(is.r, near.r), (is.g, near.g), (is.b, near.b)];
            let off = off.map(|(a, b)| f64::from(a.abs_diff(b)).powi(2));
            within(
                off.iter().sum::<f64>().sqrt(),
                0.0,
                100.0,
                "the distance to the colour",
            )
        }
        Check::Marked { word, r#as } => match graphics::marked(&all, word, r#as) {
            true => Ok(()),
            false => Err(format!("no such mark lies on {word:?}")),
        },
        Check::Falls { look } => match graphics::falls(&all, *look) {
            true => Ok(()),
            false => Err(format!("there is no {look:?}")),
        },
        // All others were looked at before.
        _ => Ok(()),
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
