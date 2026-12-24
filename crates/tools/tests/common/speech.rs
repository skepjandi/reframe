//! Speech without a model. Not part of the bench, which other crates use as well.

use reframe_core::caption::Word;
use reframe_core::{TICKS_PER_SECOND, Ticks};
use reframe_neural::transcribe::{Segment, TranscribeOptions, Transcriber};
use reframe_neural::vad::VoiceActivity;
use reframe_session::error::AppError;
use reframe_session::footage::{Listener, SpeechEngine};

/// Hears one word in every half second that is loud: "one", "two" and so on, from the beginning of
/// each stretch.
pub struct FakeSpeech;

const WORDS: [&str; 6] = ["one", "two", "three", "four", "five", "six"];

impl VoiceActivity for FakeSpeech {
    fn speech_probabilities(&self, mono: &[f32]) -> reframe_neural::Result<Vec<f32>> {
        let loud = |chunk: &[f32]| f32::from(u8::from(chunk.iter().any(|v| v.abs() > 0.1)));
        Ok(mono.chunks(512).map(loud).collect())
    }
}

impl Transcriber for FakeSpeech {
    fn transcribe(
        &self,
        mono: &[f32],
        _: &TranscribeOptions,
    ) -> reframe_neural::Result<Vec<Segment>> {
        let half = TICKS_PER_SECOND / 2;
        let words = WORDS.iter().zip(0..mono.len() as i64 / 8_000);
        let words = words.map(|(text, n)| Word {
            start: Ticks(n * half),
            end: Ticks((n + 1) * half),
            text: (*text).to_owned(),
        });
        let words: Vec<Word> = words.collect();
        let text: Vec<&str> = words.iter().map(|word| word.text.as_str()).collect();
        Ok(vec![Segment {
            start: Ticks::ZERO,
            end: words.last().map_or(Ticks(1), |word| word.end),
            text: text.join(" "),
            words,
        }])
    }

    fn detect_language(&self, _: &[f32]) -> reframe_neural::Result<String> {
        Ok("en".to_owned())
    }
}

impl SpeechEngine for FakeSpeech {
    fn model(&self) -> String {
        "fake".to_owned()
    }

    fn missing(&self) -> Option<AppError> {
        None
    }

    fn open(&self) -> Result<Listener, AppError> {
        Ok(Listener {
            transcriber: Box::new(FakeSpeech),
            voice: Box::new(FakeSpeech),
        })
    }
}
