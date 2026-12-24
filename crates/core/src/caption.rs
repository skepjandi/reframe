//! Captions: a typed list of timed cues with optional word timings, style, speaker and language.
//! Subtitle file formats live in [`crate::caption_format`].

use serde::{Deserialize, Serialize};

use crate::brand::TypeRole;
use crate::color::Rgba;
use crate::project::Id;
use crate::text::Align;
use crate::time::Ticks;
use crate::visual::{FieldResult, check, in_range};

pub const MAX_CUES: usize = 100_000;
pub const MAX_CUE_CHARS: usize = 2_000;
pub const MAX_WORDS_PER_CUE: usize = 500;
/// Caption lanes run 0 (the primary, bottom lane) to `MAX_LANES - 1`; higher lanes stack above it
/// (a second language, a speaker label). Cues may overlap across lanes.
pub const MAX_LANES: u8 = 4;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Word {
    pub start: Ticks,
    pub end: Ticks,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct CaptionStyle {
    pub font_family: String,
    /// Takes font and boldness from the brand kit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<TypeRole>,
    pub size: f64,
    pub color: Rgba,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_color: Option<Rgba>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight_color: Option<Rgba>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub highlight_words: Vec<String>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub align: Align,
}

impl Default for CaptionStyle {
    fn default() -> Self {
        CaptionStyle {
            font_family: "sans-serif".to_owned(),
            role: None,
            size: 48.0,
            color: Rgba::WHITE,
            outline_color: None,
            highlight_color: None,
            highlight_words: Vec::new(),
            bold: false,
            italic: false,
            underline: false,
            align: Align::Center,
        }
    }
}

impl CaptionStyle {
    pub fn validate(&self) -> FieldResult {
        let family = self.font_family.chars().count();
        check(
            (1..=100).contains(&family) && !self.font_family.contains('\0'),
            "caption.font_family",
        )?;
        check(in_range(self.size, 1.0, 4000.0), "caption.size")?;
        check(
            self.highlight_words.len() <= MAX_WORDS_PER_CUE,
            "caption.highlight_words",
        )?;
        check(
            self.highlight_words
                .iter()
                .all(|word| !word.is_empty() && word.chars().count() <= 200),
            "caption.highlight_words",
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Cue {
    /// Assigned by the project; ignored on input to `SetCaptions` and `AddCue`.
    #[serde(default = "no_id")]
    pub id: Id,
    pub start: Ticks,
    pub end: Ticks,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Word>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<CaptionStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Stacked lane: 0 is the bottom (primary) lane; 1.. stack above it.
    #[serde(default, skip_serializing_if = "is_primary_lane")]
    pub lane: u8,
}

fn is_primary_lane(lane: &u8) -> bool {
    *lane == 0
}

fn no_id() -> Id {
    Id(0)
}

impl Cue {
    pub fn new(start: Ticks, end: Ticks, text: &str) -> Cue {
        Cue {
            id: Id(0),
            start,
            end,
            text: text.to_owned(),
            words: Vec::new(),
            style: None,
            speaker: None,
            language: None,
            lane: 0,
        }
    }

    /// Changes the text and keeps the word times where they still fit: with as many words as before,
    /// each new word takes the time of the one it replaces. Otherwise the times say nothing about the
    /// new text and go.
    pub fn set_text(&mut self, text: &str) {
        let words = text.split_whitespace();
        if words.clone().count() == self.words.len() {
            for (timed, word) in self.words.iter_mut().zip(words) {
                word.clone_into(&mut timed.text);
            }
        } else {
            self.words.clear();
        }
        text.clone_into(&mut self.text);
    }

    /// Changes when the cue shows. Word times are held to the new range.
    pub fn set_times(&mut self, start: Ticks, end: Ticks) {
        (self.start, self.end) = (start, end);
        for word in &mut self.words {
            word.start = word.start.max(start).min(end);
            word.end = word.end.max(start).min(end);
        }
    }

    pub fn validate(&self) -> FieldResult {
        check(
            self.start >= Ticks::ZERO && self.end > self.start,
            "cue.time",
        )?;
        check(
            !self.text.is_empty() && self.text.chars().count() <= MAX_CUE_CHARS,
            "cue.text",
        )?;
        check(self.words.len() <= MAX_WORDS_PER_CUE, "cue.words")?;
        check(self.lane < MAX_LANES, "cue.lane")?;
        let mut previous = self.start;
        for word in &self.words {
            let ok = word.start >= previous && word.end >= word.start && word.end <= self.end;
            check(ok, "cue.words")?;
            check(word.text.chars().count() <= 200, "cue.words")?;
            previous = word.start;
        }
        if let Some(style) = &self.style {
            style.validate()?;
        }
        if let Some(speaker) = &self.speaker {
            check(
                !speaker.is_empty() && speaker.chars().count() <= 100,
                "cue.speaker",
            )?;
        }
        if let Some(language) = &self.language {
            let ok = (1..=35).contains(&language.len())
                && language
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-');
            check(ok, "cue.language")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Captions {
    /// Cues fixed to the timeline. Sorted by `(start, id)`; cues may overlap (bilingual or speaker
    /// tracks).
    #[serde(default)]
    pub cues: Vec<Cue>,
    /// Cues that belong to clips.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<CaptionSet>,
}

/// Cues timed in the source of the clips that name the set in `captions`. Clips cut from one
/// recording share a set, and each shows the words it plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CaptionSet {
    pub id: Id,
    pub cues: Vec<Cue>,
}

impl From<Vec<Cue>> for Captions {
    fn from(cues: Vec<Cue>) -> Captions {
        Captions {
            cues,
            sets: Vec::new(),
        }
    }
}

/// The order cues are kept in.
pub(crate) fn sort_cues(cues: &mut [Cue]) {
    cues.sort_by_key(|cue| (cue.start, cue.id));
}

fn validate_cues(cues: &[Cue]) -> FieldResult {
    for cue in cues {
        cue.validate()?;
    }
    check(
        cues.windows(2)
            .all(|w| (w[0].start, w[0].id) <= (w[1].start, w[1].id)),
        "captions.order",
    )
}

impl Captions {
    pub fn is_empty(&self) -> bool {
        self.cues.is_empty() && self.sets.is_empty()
    }

    pub fn set(&self, id: Id) -> Option<&CaptionSet> {
        self.sets.iter().find(|set| set.id == id)
    }

    /// The cue `id` as it is stored: in timeline time, or in the source time of its clips.
    pub fn cue(&self, id: Id) -> Option<&Cue> {
        let sets = self.sets.iter().flat_map(|set| &set.cues);
        self.cues.iter().chain(sets).find(|cue| cue.id == id)
    }

    /// The list that holds the cue `id`.
    pub(crate) fn list_mut(&mut self, id: Id) -> Option<&mut Vec<Cue>> {
        let sets = self.sets.iter_mut().map(|set| &mut set.cues);
        std::iter::once(&mut self.cues)
            .chain(sets)
            .find(|cues| cues.iter().any(|cue| cue.id == id))
    }

    pub fn sort(&mut self) {
        sort_cues(&mut self.cues);
    }

    pub fn validate(&self) -> FieldResult {
        let in_sets: usize = self.sets.iter().map(|set| set.cues.len()).sum();
        check(self.cues.len() + in_sets <= MAX_CUES, "captions")?;
        validate_cues(&self.cues)?;
        self.sets
            .iter()
            .try_for_each(|set| validate_cues(&set.cues))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: i64, end: i64) -> Cue {
        Cue::new(Ticks(start), Ticks(end), "hi")
    }

    #[test]
    fn cue_validation() {
        assert_eq!(cue(0, 10).validate(), Ok(()));
        assert_eq!(cue(-1, 10).validate(), Err("cue.time"));
        assert_eq!(cue(10, 10).validate(), Err("cue.time"));
        let mut c = cue(0, 10);
        c.text = String::new();
        assert_eq!(c.validate(), Err("cue.text"));
        c.text = "é".repeat(MAX_CUE_CHARS + 1);
        assert_eq!(c.validate(), Err("cue.text"));
        let mut c = cue(0, 100);
        let word = |s, e| Word {
            start: Ticks(s),
            end: Ticks(e),
            text: "w".into(),
        };
        c.words = vec![word(0, 10), word(10, 20), word(20, 100)];
        assert_eq!(c.validate(), Ok(()));
        c.words = vec![word(10, 20), word(5, 8)];
        assert_eq!(c.validate(), Err("cue.words"));
        c.words = vec![word(10, 5)];
        assert_eq!(c.validate(), Err("cue.words"));
        c.words = vec![word(10, 101)];
        assert_eq!(c.validate(), Err("cue.words"));
        c.words = (0..=MAX_WORDS_PER_CUE).map(|_| word(0, 1)).collect();
        assert_eq!(c.validate(), Err("cue.words"));
        c.words = vec![Word {
            start: Ticks(0),
            end: Ticks(1),
            text: "w".repeat(201),
        }];
        assert_eq!(c.validate(), Err("cue.words"));
        let mut c = cue(0, 10);
        c.speaker = Some(String::new());
        assert_eq!(c.validate(), Err("cue.speaker"));
        c.speaker = Some("Ann".into());
        c.language = Some("en-US".into());
        assert_eq!(c.validate(), Ok(()));
        c.language = Some("en US".into());
        assert_eq!(c.validate(), Err("cue.language"));
        c.language = Some(String::new());
        assert_eq!(c.validate(), Err("cue.language"));
        c.language = None;
        c.style = Some(CaptionStyle {
            size: 0.0,
            ..CaptionStyle::default()
        });
        assert_eq!(c.validate(), Err("caption.size"));
        c.style = Some(CaptionStyle {
            font_family: String::new(),
            ..CaptionStyle::default()
        });
        assert_eq!(c.validate(), Err("caption.font_family"));
        c.style = Some(CaptionStyle::default());
        assert_eq!(c.validate(), Ok(()));
    }

    #[test]
    fn captions_validation_and_order() {
        let mut captions = Captions::default();
        assert!(captions.is_empty());
        assert_eq!(captions.validate(), Ok(()));
        let mut a = cue(50, 60);
        a.id = Id(2);
        let mut b = cue(10, 20);
        b.id = Id(3);
        captions.cues = vec![a, b];
        assert_eq!(captions.validate(), Err("captions.order"));
        captions.sort();
        assert_eq!(captions.validate(), Ok(()));
        captions.cues.push(cue(0, 0));
        assert_eq!(captions.validate(), Err("cue.time"));
    }

    #[test]
    fn serde_defaults() {
        let c: Cue = serde_json::from_str(r#"{"start":0,"end":5,"text":"x"}"#).unwrap();
        assert_eq!(c.id, Id(0));
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains("words") && !json.contains("style"));
        assert!(serde_json::from_str::<Cue>(r#"{"start":0,"end":5,"text":"x","zzz":1}"#).is_err());
    }

    #[test]
    fn style_highlight_fields_default_and_validate() {
        let old: CaptionStyle = serde_json::from_str("{}").unwrap();
        assert!(old.highlight_words.is_empty() && old.highlight_color.is_none());
        let bad = CaptionStyle {
            highlight_words: vec![String::new()],
            ..CaptionStyle::default()
        };
        assert_eq!(bad.validate(), Err("caption.highlight_words"));
    }

    #[test]
    fn lane_defaults_are_skipped_and_second_lanes_round_trip() {
        let plain: Cue = serde_json::from_str(r#"{"start":0,"end":5,"text":"x"}"#).unwrap();
        assert_eq!(plain.lane, 0);
        let json = serde_json::to_string(&plain).unwrap();
        assert!(!json.contains("lane"));
        let second: Cue =
            serde_json::from_str(r#"{"start":0,"end":5,"text":"x","lane":1}"#).unwrap();
        assert_eq!(second.lane, 1);
        let json = serde_json::to_string(&second).unwrap();
        assert!(json.contains(r#""lane":1"#));
        assert_eq!(serde_json::from_str::<Cue>(&json).unwrap(), second);
        // lanes are bounded
        let mut over = plain.clone();
        over.lane = MAX_LANES;
        assert_eq!(over.validate(), Err("cue.lane"));
        over.lane = MAX_LANES - 1;
        assert_eq!(over.validate(), Ok(()));
        // cues may overlap across lanes, and the overlap stays valid
        let captions = Captions::from(vec![plain, second]);
        assert_eq!(captions.validate(), Ok(()));
    }
}
