//! Speech from English text, with Kokoro-82M by hexgrad.

mod layers;
mod model;
mod phonemes;
mod sound;
mod text;

use std::fs;
use std::path::Path;

use crate::error::{GenerateError, Result};
use crate::{Progress, step};
use model::Kokoro;
use text::{Token, tokens};

/// Samples per second of what is spoken.
pub const RATE: u32 = 24_000;
/// A voice file has a row for each length of a text.
const ROWS: usize = 510;
const ROW: usize = 256;
/// Signs that are spoken at once. The model does best with one or two hundred.
const GOOD: usize = 200;
const MOST: usize = 400;

/// The model, ready to speak.
pub struct Speaker(Kokoro);

impl Speaker {
    /// Reads the whole model.
    ///
    /// # Errors
    /// [`GenerateError::Model`] for a file that is not this model.
    pub fn load(model: &Path) -> Result<Speaker> {
        Kokoro::load(model).map(Speaker)
    }

    /// `voice` is a voice file, `speed` 0.5 to 2. Mono samples from -1 to 1. The same words sound the
    /// same again.
    ///
    /// # Errors
    /// See [`check`]; and [`GenerateError::Stopped`] when `progress` says so.
    pub fn say(
        &self,
        text: &str,
        voice: &Path,
        speed: f32,
        progress: &mut Progress<'_>,
    ) -> Result<Vec<f32>> {
        check(text)?;
        if !(0.5..=2.0).contains(&speed) {
            return Err(GenerateError::Request("the speed is 0.5 to 2".to_owned()));
        }
        let voice = read_voice(voice)?;
        let pieces = pieces(&sentences(text));
        let mut samples = Vec::new();
        #[expect(clippy::cast_precision_loss)]
        for (number, piece) in pieces.iter().enumerate() {
            let part = |done: f32| (number as f32 + done) / pieces.len() as f32;
            step(progress, part(0.0))?;
            let mut signs: Vec<u32> = piece.chars().filter_map(phonemes::symbol).collect();
            let row = signs.len().clamp(1, ROWS) - 1;
            // An empty sign stands at both ends.
            signs.insert(0, 0);
            signs.push(0);
            let voice = &voice[row * ROW..(row + 1) * ROW];
            let sound = self
                .0
                .say(signs, voice, speed, &mut |done| progress(part(done)))?;
            samples.extend(sound);
        }
        let loudest = samples
            .iter()
            .fold(0.0_f32, |most, sample| most.max(sample.abs()));
        // Not a number is no size either.
        if !samples.iter().all(|sample| sample.is_finite()) || loudest < 1e-3 {
            return Err(GenerateError::Unusable);
        }
        samples
            .iter_mut()
            .for_each(|sample| *sample = sample.clamp(-1.0, 1.0));
        step(progress, 1.0)?;
        Ok(samples)
    }
}

/// Whether `text` can be spoken.
///
/// # Errors
/// [`GenerateError::Request`] with the reason.
pub fn check(text: &str) -> Result<()> {
    let letters = || text.chars().filter(|c| c.is_alphabetic());
    // Latin letters, also those with marks.
    let latin = letters().filter(|c| *c < '\u{250}').count();
    let wrong = if letters().count() > 2 * latin {
        "this voice speaks English only"
    } else if !text.chars().any(|c| c.is_ascii_alphanumeric()) {
        "there is nothing to say"
    } else {
        return Ok(());
    };
    Err(GenerateError::Request(wrong.to_owned()))
}

fn read_voice(file: &Path) -> Result<Vec<f32>> {
    let bytes = fs::read(file).map_err(|error| GenerateError::model(file, error))?;
    let (numbers, rest) = bytes.as_chunks::<4>();
    let numbers: Vec<f32> = numbers.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let good = rest.is_empty() && numbers.len() == ROWS * ROW;
    match good && numbers.iter().all(|number| number.is_finite()) {
        true => Ok(numbers),
        false => Err(GenerateError::model(file, "it is no voice")),
    }
}

/// The sounds of each sentence, words apart by spaces.
fn sentences(text: &str) -> Vec<String> {
    let tokens = tokens(text);
    let mut sounds: Vec<String> = Vec::with_capacity(tokens.len());
    // From the end, because small words follow the next one.
    for token in tokens.iter().rev() {
        let next = sounds.last().filter(|next| phonemes::is_word(next));
        let sound = phonemes::word(token, next.map(String::as_str));
        sounds.push(sound);
    }
    let mut all = vec![String::new()];
    for (token, sound) in tokens.iter().zip(sounds.iter().rev()) {
        let Some(sentence) = all.last_mut() else {
            continue;
        };
        if !matches!(token, Token::Sign(_)) && !sentence.is_empty() {
            sentence.push(' ');
        }
        sentence.push_str(sound);
        if matches!(token, Token::Sign('.' | '!' | '?' | '…')) {
            all.push(String::new());
        }
    }
    all.retain(|sentence| !sentence.is_empty());
    all
}

/// Puts short sentences together and takes long ones apart.
fn pieces(sentences: &[String]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for sentence in sentences {
        let length = sentence.chars().count();
        if let Some(last) = all.last_mut()
            && last.chars().count() + length < GOOD
        {
            last.push(' ');
            last.push_str(sentence);
            continue;
        }
        let mut rest = sentence.as_str();
        while let Some((end, _)) = rest.char_indices().nth(MOST) {
            let start = &rest[..end];
            let clause = start
                .rfind([',', ';', ':', '—'])
                .map(|at| at + start[at..].chars().next().map_or(1, char::len_utf8));
            // Not after a few words, and never inside of one.
            let at = clause
                .filter(|at| *at > end / 4)
                .or_else(|| start.rfind(' '));
            let (first, more) = rest.split_at(at.unwrap_or(end));
            all.push(first.trim().to_owned());
            rest = more.trim_start();
        }
        all.push(rest.to_owned());
    }
    all.retain(|piece| !piece.is_empty());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_taken_apart_and_nothing_is_lost() {
        let long = "word ".repeat(300) + "and, " + &"thing ".repeat(200) + "end.";
        let texts = [
            "One. Two! Three? Four.".to_owned(),
            long,
            "a".repeat(3000),
            "A sentence of some length that says a thing or two about lakes. ".repeat(9),
        ];
        for text in texts {
            let sentences = sentences(&text);
            let pieces = pieces(&sentences);
            assert!(pieces.iter().all(|piece| piece.chars().count() <= MOST));
            let bare = |parts: &[String]| parts.concat().replace(' ', "");
            assert_eq!(bare(&pieces), bare(&sentences));
        }
        assert_eq!(pieces(&sentences("One. Two! Three? Four.")).len(), 1);
    }

    #[test]
    fn what_cannot_be_spoken_is_said_before() {
        for text in ["", "…", "你好世界", "Привет, мир"] {
            assert!(check(text).is_err(), "{text}");
        }
        for text in ["Hi", "42", "Café in Zürich", "Say 你好"] {
            check(text).unwrap();
        }
    }

    #[test]
    fn a_file_that_is_no_voice_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("voice.bin");
        for bytes in [vec![0; 100], [f32::NAN.to_le_bytes(); ROWS * ROW].concat()] {
            fs::write(&file, bytes).unwrap();
            assert!(matches!(
                read_voice(&file),
                Err(GenerateError::Model { .. })
            ));
        }
    }
}
