//! Finding media files by their name, their kind or what is said in them.

use reframe_core::caption::Word;
use reframe_core::{AssetKind, Ticks};
use reframe_media::CancelToken;
use reframe_session::footage::{FootageIndex, Transcript};
use reframe_session::media::AssetInfo;
use reframe_session::state::EditorState;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::Started;
use crate::error::Result;
use crate::read::{answer, short};
use crate::reply::Reply;
use crate::speech::{cues_of, joined};
use crate::time::show;

/// Places named for each file.
const PLACES: usize = 10;
/// Words shown around what was found.
const AROUND: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum MediaKind {
    Video,
    Image,
    Audio,
    Lut,
    Font,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindMedia {
    /// Words in the file name or spoken in it, in this order
    pub query: Option<String>,
    pub kind: Option<MediaKind>,
    pub skip: Option<usize>,
}

struct File {
    kind: MediaKind,
    info: AssetInfo,
    used: usize,
    generated: bool,
    /// Captions made for it: start, end, text.
    captions: Vec<(Ticks, Ticks, String)>,
}

fn files(state: &EditorState, args: &FindMedia) -> Vec<File> {
    let project = state.project();
    let found = project.assets.iter().filter_map(|asset| {
        let kind = match asset.kind {
            AssetKind::Video => MediaKind::Video,
            AssetKind::Image => MediaKind::Image,
            AssetKind::Audio => MediaKind::Audio,
            AssetKind::Lut => MediaKind::Lut,
            AssetKind::Font => MediaKind::Font,
        };
        if args.kind.is_some_and(|wanted| wanted != kind) {
            return None;
        }
        let clips = project
            .timeline
            .tracks()
            .flat_map(|(track, _)| &track.clips);
        let cues = cues_of(project, asset.id).into_iter();
        Some(File {
            kind,
            info: state.asset_info(asset.id)?.clone(),
            generated: asset.made.is_some(),
            used: clips.filter(|clip| clip.asset() == Some(asset.id)).count(),
            captions: cues
                .map(|cue| (cue.start, cue.end, cue.text.clone()))
                .collect(),
        })
    });
    found.collect()
}

pub fn media(state: &EditorState, args: &FindMedia) -> Result<Started> {
    let files = files(state, args);
    let (args, index) = (args.clone(), state.footage());
    let at_once = index.is_read();
    let work = move |cancel: &CancelToken| {
        index.read_all(cancel)?;
        list(&files, &args, &index)
    };
    if at_once {
        return work(&CancelToken::new()).map(Started::Done);
    }
    Ok(Started::Work(Box::new(work)))
}

fn list(files: &[File], args: &FindMedia, index: &FootageIndex) -> Result<Reply> {
    let query = args
        .query
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let mut found = Vec::new();
    let mut unsearched: Vec<u64> = Vec::new();
    for file in files {
        let info = &file.info;
        let known = index.known(info.id);
        let said = match &known.speech {
            _ if query.is_empty() => Vec::new(),
            Some(speech) => spoken(speech, &query),
            None => written(&file.captions, &query),
        };
        let named = info.name.to_lowercase().contains(&query);
        let silent = known.speech.is_none() && file.captions.is_empty();
        if !query.is_empty() && silent && info.has_audio {
            unsearched.push(info.id.0);
        }
        if said.is_empty() && !named {
            continue;
        }
        let mut entry = json!({
            "media": info.id.0,
            "kind": format!("{:?}", file.kind).to_lowercase(),
            "name": short(&info.name),
            "used": file.used,
        });
        if matches!(file.kind, MediaKind::Video | MediaKind::Audio) {
            entry["duration"] = show(info.duration).into();
            entry["has_sound"] = (info.has_audio || file.kind == MediaKind::Audio).into();
            entry["has_transcript"] = (!silent).into();
        }
        if file.generated {
            entry["generated"] = true.into();
        }
        if let Some(picture) = &known.picture {
            entry["shots"] = picture.shots.len().into();
        }
        if info.width > 0 {
            entry["size"] = json!([info.width, info.height]);
        }
        if info.missing || info.error.is_some() {
            entry["unreadable"] = true.into();
        }
        if said.len() > PLACES {
            entry["said_more_often"] = (said.len() - PLACES).into();
        }
        if !said.is_empty() {
            let places = said.into_iter().take(PLACES);
            let places = places.map(|(from, to, text)| {
                json!({ "from": show(from), "to": show(to), "text": short(&text) })
            });
            entry["said"] = places.collect();
        }
        found.push(entry);
    }
    let mut about = json!({});
    if !unsearched.is_empty() {
        about["speech_not_searched"] = json!(unsearched);
        about["hint"] = json!("get_transcript with such a file writes down what is said in it");
    }
    answer("media", found, args.skip, about).map(Reply::from_others)
}

fn written(captions: &[(Ticks, Ticks, String)], query: &str) -> Vec<(Ticks, Ticks, String)> {
    let fits = captions.iter();
    let fits = fits.filter(|(_, _, text)| text.to_lowercase().contains(query));
    fits.cloned().collect()
}

/// Letters and digits only, as they compare.
fn plain(word: &str) -> String {
    let letters = word.chars().filter(|letter| letter.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

/// Where the words of `query` are spoken one after the other: exactly from the first to the last,
/// with some words around them to tell the places apart.
fn spoken(speech: &Transcript, query: &str) -> Vec<(Ticks, Ticks, String)> {
    let words: Vec<(Word, String)> = speech
        .words()
        .into_iter()
        .map(|word| {
            let plain = plain(&word.text);
            (word, plain)
        })
        .filter(|(_, plain)| !plain.is_empty())
        .collect();
    let wanted: Vec<String> = query.split_whitespace().map(plain).collect();
    let wanted: Vec<String> = wanted.into_iter().filter(|word| !word.is_empty()).collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (index, run) in words.windows(wanted.len()).enumerate() {
        // The end of the last word may differ: "camera" also finds "cameras".
        let last = wanted.len() - 1;
        let fits = run
            .iter()
            .zip(&wanted)
            .enumerate()
            .all(|(n, ((_, said), wanted))| {
                if n == last {
                    said.starts_with(wanted.as_str())
                } else {
                    said == wanted
                }
            });
        if let (true, Some(first), Some(end)) = (fits, run.first(), run.last()) {
            let around =
                index.saturating_sub(AROUND)..(index + wanted.len() + AROUND).min(words.len());
            let around = words[around].iter().map(|(word, _)| word.text.as_str());
            found.push((first.0.start, end.0.end, joined(around)));
        }
    }
    if found.is_empty() {
        // Languages without spaces: a word of the query is no word of the transcript.
        let query: String = wanted.concat();
        let lines = speech
            .lines
            .iter()
            .filter(|line| plain(&line.text).contains(&query));
        found.extend(lines.map(|line| (line.start, line.end, line.text.clone())));
    }
    found
}

#[cfg(test)]
mod tests {
    use reframe_core::caption::Cue;

    use super::*;

    fn said(lines: &[&str]) -> Transcript {
        let mut at = 0;
        let mut word = |text: &str| {
            at += 10;
            Word {
                start: Ticks(at),
                end: Ticks(at + 5),
                text: text.to_owned(),
            }
        };
        let lines = lines.iter().map(|text| {
            let words: Vec<Word> = text.split(' ').map(&mut word).collect();
            let mut cue = Cue::new(words[0].start, words[words.len() - 1].end, text);
            cue.words = words;
            cue
        });
        Transcript {
            lines: lines.collect(),
            ..Transcript::default()
        }
    }

    #[test]
    fn a_phrase_is_found_across_lines_and_signs() {
        let speech = said(&["Look at the", "Red car, and the red cars."]);
        let at = |query: &str| -> Vec<(i64, i64)> {
            let found = spoken(&speech, query).into_iter();
            found.map(|(from, to, _)| (from.0, to.0)).collect()
        };
        assert_eq!(at("the red car"), [(30, 55), (70, 95)]);
        assert_eq!(at("look"), [(10, 15)]);
        assert_eq!(at("car red"), []);
        assert_eq!(at("?!"), []);
    }

    #[test]
    fn languages_without_spaces_are_searched_by_line() {
        let speech = said(&["今日は いい 天気 です"]);
        assert_eq!(spoken(&speech, "は いい天").len(), 1);
        assert!(spoken(&speech, "雨").is_empty());
    }
}
