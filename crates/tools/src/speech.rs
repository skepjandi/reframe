//! What is said: on the timeline as it is cut, or in one file. The words come from the index of the
//! session, which writes them down when they are first asked for.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use reframe_core::caption::{Cue, Word};
use reframe_core::placed::HeardWord;
use reframe_core::{Id, Project, TICKS_PER_SECOND, Ticks};
use reframe_media::CancelToken;
use reframe_session::footage::{FootageIndex, Part, Transcript};
use reframe_session::state::EditorState;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Started;
use crate::edit::Ref;
use crate::error::{Code, Result, ToolError};
use crate::read::{answer, id, span};
use crate::reply::Reply;
use crate::time::{Time, show};

/// A line ends at a pause this long, ...
const PAUSE: i64 = TICKS_PER_SECOND * 7 / 10;
/// ... behind a sentence that has so many words, or when it gets this long.
const SENTENCE: usize = 6;
const LONGEST: usize = 24;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetTranscript {
    /// What is said in this file, in its own time. Without it, what is heard on the timeline
    pub media: Option<Ref>,
    pub from: Option<Time>,
    pub to: Option<Time>,
    /// The time of every single word
    pub words: Option<bool>,
    /// The captions on the picture with their numbers, instead of what is said
    pub captions: Option<bool>,
    pub skip: Option<usize>,
}

/// The cues that were made for `media`, in the time of the file.
pub fn cues_of(project: &Project, media: Id) -> Vec<&Cue> {
    let clips = project
        .timeline
        .tracks()
        .flat_map(|(track, _)| &track.clips);
    let mut sets: Vec<Id> = clips
        .filter(|clip| clip.asset() == Some(media))
        .filter_map(|clip| clip.captions)
        .collect();
    sets.sort();
    sets.dedup();
    let sets = project
        .captions
        .sets
        .iter()
        .filter(|set| sets.contains(&set.id));
    let mut cues: Vec<_> = sets
        .flat_map(|set| &set.cues)
        .filter(|c| c.lane == 0)
        .collect();
    cues.sort_by_key(|cue| cue.start);
    cues
}

fn timed(words: &[Word]) -> Value {
    let words = words.iter();
    words
        .map(|w| json!([show(w.start), show(w.end), w.text]))
        .collect()
}

/// A caption, or a line of a transcript.
fn line(cue: &Cue, with_words: bool) -> Value {
    let mut entry = json!({ "from": show(cue.start), "to": show(cue.end), "text": cue.text });
    if cue.id != Id(0) {
        entry["caption"] = cue.id.0.into();
    }
    if with_words && !cue.words.is_empty() {
        entry["words"] = timed(&cue.words);
    }
    if cue.lane > 0 {
        entry["lane"] = cue.lane.into();
    }
    if let Some(speaker) = &cue.speaker {
        entry["speaker"] = speaker.as_str().into();
    }
    entry
}

/// Everything a request needs once the session goes on.
struct Asked {
    project: Arc<Project>,
    revision: u64,
    span: std::ops::Range<Ticks>,
    args: GetTranscript,
    media: Option<Id>,
}

impl Asked {
    fn shows(&self, start: Ticks, end: Ticks) -> bool {
        start < self.span.end && end > self.span.start
    }

    fn reply(&self, lines: Vec<Value>, mut about: Value) -> Result<Reply> {
        about["revision"] = self.revision.into();
        answer("lines", lines, self.args.skip, about).map(Reply::from_others)
    }

    /// The captions that are shown, or that belong to the file.
    fn captions(&self) -> Result<Reply> {
        let with_words = self.args.words == Some(true);
        let lines = match self.media {
            Some(media) => {
                let cues = cues_of(&self.project, media).into_iter();
                let cues = cues.filter(|cue| self.shows(cue.start, cue.end));
                cues.map(|cue| line(cue, with_words)).collect()
            }
            None => {
                let placed = self.project.placed_cues().into_iter();
                let placed = placed.filter(|placed| self.shows(placed.cue.start, placed.cue.end));
                let lines = placed.map(|placed| {
                    let mut line = line(&placed.cue, with_words);
                    if let Some(language) = &placed.cue.language {
                        line["language"] = language.as_str().into();
                    }
                    if let Some(clip) = placed.clip {
                        line["clip"] = clip.0.into();
                    }
                    line
                });
                lines.collect()
            }
        };
        self.reply(lines, json!({ "of": "captions" }))
    }

    fn has_captions(&self) -> bool {
        match self.media {
            Some(media) => !cues_of(&self.project, media).is_empty(),
            None => !self.project.placed_cues().is_empty(),
        }
    }

    fn of_file(&self, said: &Transcript) -> Result<Reply> {
        let with_words = self.args.words == Some(true);
        let lines = said.lines.iter();
        let lines = lines.filter(|cue| self.shows(cue.start, cue.end));
        let lines = lines.map(|cue| line(cue, with_words)).collect();
        self.reply(lines, json!({ "of": "speech", "language": said.language }))
    }

    fn of_timeline(&self, said: &HashMap<Id, Arc<Transcript>>, unheard: &[Id]) -> Result<Reply> {
        let words: HashMap<Id, Vec<Word>> =
            said.iter().map(|(id, said)| (*id, said.words())).collect();
        let heard = self
            .project
            .heard_words(&|media| words.get(&media).map(Vec::as_slice));
        let heard = heard.into_iter();
        let heard = heard.filter(|word| self.shows(word.start, word.end));
        let mut about = json!({ "of": "speech" });
        if !unheard.is_empty() {
            let unheard: Vec<u64> = unheard.iter().map(|id| id.0).collect();
            about["not_written_down"] = json!(unheard);
        }
        self.reply(self.lines(heard.collect()), about)
    }

    fn lines(&self, heard: Vec<HeardWord>) -> Vec<Value> {
        // Two people on two tracks may speak at once.
        let mut clips: BTreeMap<(Id, Id), Vec<HeardWord>> = BTreeMap::new();
        for word in heard {
            clips.entry((word.clip, word.media)).or_default().push(word);
        }
        let mut lines: Vec<(Ticks, Value)> = Vec::new();
        for ((clip, _), words) in clips {
            for words in sentences(words) {
                let (Some(first), Some(last)) = (words.first(), words.last()) else {
                    continue;
                };
                let text = joined(words.iter().map(|word| word.text.as_str()));
                let (from, to) = (show(first.start), show(last.end));
                let mut line = json!({ "from": from, "to": to, "text": text, "clip": clip.0 });
                let named = |word: &HeardWord| {
                    json!([show(word.start), show(word.end), word.text.as_str()])
                };
                if self.args.words == Some(true) {
                    line["words"] = words.iter().map(named).collect();
                }
                let cut = words.iter().filter(|word| word.is_cut());
                let cut: Vec<Value> = cut.map(named).collect();
                if !cut.is_empty() {
                    line["words_cut_off"] = cut.into();
                }
                lines.push((first.start, line));
            }
        }
        lines.sort_by_key(|(start, _)| *start);
        lines.into_iter().map(|(_, line)| line).collect()
    }
}

/// Cuts what a clip says into lines that can be read.
fn sentences(words: Vec<HeardWord>) -> Vec<Vec<HeardWord>> {
    let mut lines: Vec<Vec<HeardWord>> = Vec::new();
    for word in words {
        let goes_on = lines
            .last()
            .and_then(|line| Some((line.len(), line.last()?)));
        let goes_on = goes_on.is_some_and(|(length, last)| {
            let ended = last.text.ends_with(['.', '!', '?', '。', '！', '？']);
            word.start.0 - last.end.0 < PAUSE && length < LONGEST && !(ended && length >= SENTENCE)
        });
        match lines.last_mut().filter(|_| goes_on) {
            Some(line) => line.push(word),
            None => lines.push(vec![word]),
        }
    }
    lines
}

/// Words as a text. Chinese, Japanese and Thai are written without spaces.
pub fn joined<'a>(words: impl Iterator<Item = &'a str>) -> String {
    let unspaced = |letter: char| matches!(letter, '\u{0e00}'..='\u{0eff}' | '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}');
    let mut text = String::new();
    for word in words {
        let (before, after) = (text.chars().next_back(), word.chars().next());
        if let (Some(before), Some(after)) = (before, after)
            && !(unspaced(before) && unspaced(after))
        {
            text.push(' ');
        }
        text.push_str(word);
    }
    text
}

pub fn transcript(state: &EditorState, args: &GetTranscript) -> Result<Started> {
    let project = state.project();
    let media = args.media.as_ref().map(|media| id(media, "media"));
    let media = media.transpose()?;
    let sounds = |id: &Id| {
        let info = state.asset_info(*id);
        info.is_some_and(|info| info.has_audio && !info.missing)
    };
    let files = match media {
        Some(media) if project.asset(media).is_none() => {
            let all = project.assets.iter().map(|asset| asset.id.to_string());
            return Err(ToolError::unknown("media file", &media.to_string(), all).at("media"));
        }
        Some(media) => vec![media],
        None => project.heard_media(),
    };
    let asked = Asked {
        project: Arc::new(project.clone()),
        revision: state.revision(),
        span: span(project, args.from.as_ref(), args.to.as_ref())?,
        args: args.clone(),
        media,
    };
    if args.captions == Some(true) {
        return asked.captions().map(Started::Done);
    }
    let files: Vec<Id> = files.into_iter().filter(sounds).collect();
    if files.is_empty() {
        return match asked.has_captions() {
            true => asked.captions().map(Started::Done),
            false => Err(ToolError::new(Code::Missing, "nothing here makes a sound")),
        };
    }
    let index = state.footage();
    let known = |id: &Id| index.known(*id).speech.is_some();
    let at_once = index.is_read() && (index.speech_missing().is_some() || files.iter().all(known));
    let work = move |cancel: &CancelToken| say(&asked, &files, &index, cancel);
    if at_once {
        return work(&CancelToken::new()).map(Started::Done);
    }
    Ok(Started::Work(Box::new(work)))
}

fn say(asked: &Asked, files: &[Id], index: &FootageIndex, cancel: &CancelToken) -> Result<Reply> {
    index.read_all(cancel)?;
    let mut said = HashMap::new();
    let mut unheard = Vec::new();
    for file in files {
        match index.known(*file).speech {
            Some(speech) => {
                said.insert(*file, speech);
            }
            None => unheard.push(*file),
        }
    }
    if !unheard.is_empty() && index.speech_missing().is_none() {
        // All in the queue at once, so that nothing else comes in between.
        let asks = unheard.drain(..).map(|file| {
            let ask = index.ask(file, Part::Speech, None);
            ask.map(|ask| (file, ask))
        });
        for (file, ask) in asks.collect::<Result<Vec<_>, _>>()? {
            if let Some(speech) = ask.wait(cancel, |_, _| ())?.speech {
                said.insert(file, speech);
            }
        }
    }
    if said.is_empty() {
        if asked.has_captions() {
            return asked.captions();
        }
        return Err(ToolError::new(
            Code::Missing,
            "speech cannot be written down: the speech model is not installed; the user can install it in Settings",
        ));
    }
    match (asked.media, said.values().next()) {
        (Some(_), Some(speech)) => asked.of_file(speech),
        _ => asked.of_timeline(&said, &unheard),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_joined_as_their_language_writes_them() {
        assert_eq!(joined(["Hello", "there."].into_iter()), "Hello there.");
        assert_eq!(joined(["今日", "は", "OK"].into_iter()), "今日は OK");
        assert_eq!(joined(std::iter::empty()), "");
    }

    #[test]
    fn lines_end_at_pauses_and_behind_sentences() {
        let word = |tenths: i64, text: &str| HeardWord {
            clip: Id(1),
            media: Id(2),
            start: Ticks(tenths * TICKS_PER_SECOND / 10),
            end: Ticks((tenths + 2) * TICKS_PER_SECOND / 10),
            text: text.to_owned(),
            lost: Ticks::ZERO,
        };
        let words = ["So", "this", "is", "how", "it", "works.", "Next", "one."];
        let words = words.iter().zip(0..).map(|(text, n)| word(n * 3, text));
        let late = word(60, "Late");
        let lines = sentences(words.chain([late]).collect());
        let lengths: Vec<usize> = lines.iter().map(Vec::len).collect();
        assert_eq!(lengths, [6, 2, 1]);
        let endless = (0..60).map(|n| word(n * 3, "and")).collect();
        assert!(sentences(endless).iter().all(|line| line.len() <= LONGEST));
    }
}
