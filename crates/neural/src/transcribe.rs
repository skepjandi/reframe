//! Speech-to-text: the [`Transcriber`] trait, VAD gating, timestamp mapping to [`Ticks`] and the
//! conversion of segments to project [`Cue`]s. The whisper.cpp implementation is in
//! [`crate::whisper`].

use reframe_core::TICKS_PER_SECOND;
use reframe_core::Ticks;
use reframe_core::caption::{CaptionStyle, Cue, MAX_CUE_CHARS, MAX_WORDS_PER_CUE, Word};
use reframe_frame::Audio;

use crate::error::{NeuralError, Result};
use crate::resample::{MODEL_RATE, to_mono_16k};
use crate::vad::{SpeechSpan, VadConfig, VoiceActivity};

/// Ticks in one centisecond, the unit whisper.cpp reports timestamps in.
pub const TICKS_PER_CENTISECOND: i64 = TICKS_PER_SECOND / 100;

/// A transcribed stretch of speech.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub start: Ticks,
    pub end: Ticks,
    pub text: String,
    pub words: Vec<Word>,
}

/// Options for one transcription call.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscribeOptions {
    /// ISO 639-1 code (`en`); `None` detects the language per call.
    pub language: Option<String>,
    /// Fill [`Segment::words`] (approximate timings).
    pub word_timestamps: bool,
    pub threads: usize,
}

impl Default for TranscribeOptions {
    fn default() -> TranscribeOptions {
        TranscribeOptions {
            language: None,
            word_timestamps: true,
            threads: 4,
        }
    }
}

/// A speech-to-text engine. Input is mono 16 kHz `f32` in `-1..=1`; times are relative to its start.
pub trait Transcriber {
    fn transcribe(&self, mono_16k: &[f32], opts: &TranscribeOptions) -> Result<Vec<Segment>>;
    /// ISO 639-1 code of the most likely spoken language.
    fn detect_language(&self, mono_16k: &[f32]) -> Result<String>;
}

/// Centiseconds to ticks; negative input clamps to zero and overflow saturates.
pub fn centis_to_ticks(cs: i64) -> Ticks {
    Ticks(cs.clamp(0, i64::MAX / TICKS_PER_CENTISECOND) * TICKS_PER_CENTISECOND)
}

/// Text that Whisper emits for silence or noise rather than speech.
pub fn is_non_speech(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return true;
    }
    let bracketed = (t.starts_with('[') && t.ends_with(']'))
        || (t.starts_with('(') && t.ends_with(')'))
        || (t.starts_with('*') && t.ends_with('*'));
    bracketed && t.chars().count() <= 40
}

/// One sub-word token with whisper's centisecond timing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawToken {
    pub text: String,
    pub t0: i64,
    pub t1: i64,
}

/// Groups sub-word tokens into words (a token starting with a space begins a word) and maps
/// them to ticks inside `[seg_start, seg_end]`, with non-decreasing starts and `end >= start`.
pub fn words_from_tokens(tokens: &[RawToken], seg_start: Ticks, seg_end: Ticks) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut previous = seg_start;
    for (i, tok) in tokens.iter().enumerate() {
        let begins = i == 0 || tok.text.starts_with(' ');
        let start = centis_to_ticks(tok.t0).clamp(previous, seg_end.max(previous));
        let end = centis_to_ticks(tok.t1).clamp(start, seg_end.max(start));
        if begins || words.is_empty() {
            let text = tok.text.trim().to_owned();
            if text.is_empty() {
                continue;
            }
            words.push(Word { start, end, text });
            previous = start;
        } else if let Some(word) = words.last_mut() {
            word.text.push_str(&tok.text);
            word.end = word.end.max(end);
        }
    }
    words
}

/// Moves every time in `segments` by `offset`.
pub fn offset_segments(segments: &mut [Segment], offset: Ticks) {
    for seg in segments {
        seg.start = Ticks(seg.start.0.saturating_add(offset.0));
        seg.end = Ticks(seg.end.0.saturating_add(offset.0));
        for w in &mut seg.words {
            w.start = Ticks(w.start.0.saturating_add(offset.0));
            w.end = Ticks(w.end.0.saturating_add(offset.0));
        }
    }
}

/// How speech spans become Whisper windows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateConfig {
    pub vad: VadConfig,
    /// Context kept around each span so the first/last word is not clipped.
    pub pad_ms: u32,
    /// Spans closer than this are transcribed together.
    pub merge_gap_ms: u32,
}

impl Default for GateConfig {
    fn default() -> GateConfig {
        GateConfig {
            vad: VadConfig::default(),
            pad_ms: 200,
            merge_gap_ms: 600,
        }
    }
}

fn ms_ticks(ms: u32) -> i64 {
    i64::from(ms) * TICKS_PER_SECOND / 1000
}

/// Pads and merges speech spans into non-overlapping windows inside `0..total`.
pub fn plan_windows(spans: &[SpeechSpan], total: Ticks, cfg: &GateConfig) -> Vec<(Ticks, Ticks)> {
    let pad = ms_ticks(cfg.pad_ms);
    let gap = ms_ticks(cfg.merge_gap_ms);
    let mut windows: Vec<(Ticks, Ticks)> = Vec::new();
    for span in spans {
        let start = Ticks(span.start.0.saturating_sub(pad).max(0));
        let end = Ticks((span.end.0.saturating_add(pad)).min(total.0));
        if end <= start {
            continue;
        }
        match windows.last_mut() {
            Some(last) if start.0.saturating_sub(last.1.0) <= gap => last.1 = last.1.max(end),
            _ => windows.push((start, end)),
        }
    }
    windows
}

fn ticks_to_sample(t: Ticks, len: usize) -> usize {
    let s = i128::from(t.0) * i128::from(MODEL_RATE) / i128::from(TICKS_PER_SECOND);
    (s.max(0) as usize).min(len)
}

/// Transcribes `audio`, optionally gated by a VAD.
///
/// With a VAD only the windows around speech reach the transcriber (silence is where Whisper
/// hallucinates) and timestamps are mapped back to the audio's timeline; without one the whole
/// clip is transcribed. Non-speech markers such as `[BLANK_AUDIO]` are dropped either way.
pub fn transcribe_audio(
    transcriber: &dyn Transcriber,
    vad: Option<&dyn VoiceActivity>,
    audio: &Audio,
    opts: &TranscribeOptions,
    gate: &GateConfig,
) -> Result<Vec<Segment>> {
    let mono = to_mono_16k(audio)?;
    let mut out = Vec::new();
    match vad {
        None => out = transcriber.transcribe(&mono, opts)?,
        Some(vad) => {
            let probs = vad.speech_probabilities(&mono)?;
            let spans = crate::vad::spans_from_probabilities(&probs, mono.len(), &gate.vad)?;
            let total = Ticks::from_samples(MODEL_RATE, mono.len() as i64)
                .map_err(|e| NeuralError::InvalidInput(e.to_string()))?;
            for (start, end) in plan_windows(&spans, total, gate) {
                let a = ticks_to_sample(start, mono.len());
                let b = ticks_to_sample(end, mono.len());
                if b <= a {
                    continue;
                }
                let mut part = transcriber.transcribe(&mono[a..b], opts)?;
                offset_segments(&mut part, start);
                out.append(&mut part);
            }
        }
    }
    out.retain(|s| !is_non_speech(&s.text));
    Ok(out)
}

/// Converts segments to cues, optionally emphasizing words matching `keywords` without regard to
/// case. Text is trimmed, empty/non-speech dropped, zero-length segments widened, and words clamped.
pub fn to_captions(
    segments: &[Segment],
    language: Option<&str>,
    keywords: Option<&[&str]>,
) -> Vec<Cue> {
    let min_duration = Ticks(TICKS_PER_SECOND / 10);
    let mut cues: Vec<Cue> = Vec::new();
    for seg in segments {
        let text: String = seg.text.trim().chars().take(MAX_CUE_CHARS).collect();
        if is_non_speech(&text)
            || seg.start < Ticks::ZERO
            || seg.start.0 > i64::MAX - min_duration.0
        {
            continue;
        }
        let end = if seg.end > seg.start {
            seg.end
        } else {
            Ticks(seg.start.0.saturating_add(min_duration.0))
        };
        let mut cue = Cue::new(seg.start, end, &text);
        let mut previous = seg.start;
        for w in seg.words.iter().take(MAX_WORDS_PER_CUE) {
            let word_text: String = w.text.chars().take(200).collect();
            if word_text.is_empty() {
                continue;
            }
            let start = w.start.clamp(previous, end);
            cue.words.push(Word {
                start,
                end: w.end.clamp(start, end),
                text: word_text,
            });
            previous = start;
        }
        if let Some(keywords) = keywords {
            let highlighted: Vec<String> = if cue.words.is_empty() {
                text.split_whitespace()
                    .filter(|word| matches_keyword(word, keywords))
                    .map(str::to_owned)
                    .collect()
            } else {
                cue.words
                    .iter()
                    .filter(|word| matches_keyword(&word.text, keywords))
                    .map(|word| word.text.clone())
                    .collect()
            };
            if !highlighted.is_empty() {
                cue.style = Some(CaptionStyle {
                    highlight_words: highlighted,
                    ..CaptionStyle::default()
                });
            }
        }
        cue.language = language.filter(|l| valid_language(l)).map(str::to_owned);
        cues.push(cue);
    }
    cues.sort_by_key(|c| c.start);
    cues
}

fn valid_language(code: &str) -> bool {
    (1..=35).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}


fn matches_keyword(word: &str, keywords: &[&str]) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    !word.is_empty()
        && keywords.iter().any(|keyword| {
            let keyword = keyword.trim_matches(|c: char| !c.is_alphanumeric());
            !keyword.is_empty() && word.eq_ignore_ascii_case(keyword)
        })
}
#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::cell::RefCell;

    const SEC: i64 = TICKS_PER_SECOND;

    fn seg(start: i64, end: i64, text: &str) -> Segment {
        Segment {
            start: Ticks(start),
            end: Ticks(end),
            text: text.into(),
            words: vec![],
        }
    }

    fn tok(text: &str, t0: i64, t1: i64) -> RawToken {
        RawToken {
            text: text.into(),
            t0,
            t1,
        }
    }

    #[test]
    fn centiseconds_map_exactly_to_ticks() {
        assert_eq!(centis_to_ticks(0), Ticks(0));
        assert_eq!(centis_to_ticks(100), Ticks(SEC));
        assert_eq!(centis_to_ticks(1), Ticks(7_056_000));
        assert_eq!(centis_to_ticks(-5), Ticks(0));
        let huge = centis_to_ticks(i64::MAX);
        assert!(huge.0 > 0);
    }

    #[test]
    fn non_speech_markers_are_detected() {
        for t in [
            "",
            "  ",
            "[BLANK_AUDIO]",
            " (music) ",
            "*cough*",
            "[ Silence ]",
        ] {
            assert!(is_non_speech(t), "{t:?}");
        }
        for t in [
            "Hello",
            "[a] but more text",
            "(really long parenthetical that goes on and on and on and on)",
            "he said *hi* ok",
        ] {
            assert!(!is_non_speech(t), "{t:?}");
        }
    }

    #[test]
    fn tokens_group_into_words() {
        let tokens = [
            tok("Hel", 10, 20),
            tok("lo", 20, 30),
            tok(" world", 40, 60),
            tok("!", 60, 62),
        ];
        let words = words_from_tokens(&tokens, Ticks(10 * 7_056_000), Ticks(SEC));
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].text, "Hello");
        assert_eq!(words[0].start, centis_to_ticks(10));
        assert_eq!(words[0].end, centis_to_ticks(30));
        assert_eq!(words[1].text, "world!");
        assert_eq!(words[1].end, centis_to_ticks(62));
    }

    #[test]
    fn word_times_are_clamped_and_monotonic() {
        // Second token starts before the first (bad model output) and the last runs past the segment.
        let tokens = [tok(" a", 50, 60), tok(" b", 20, 10), tok(" c", 70, 900)];
        let seg_start = centis_to_ticks(40);
        let seg_end = centis_to_ticks(100);
        let words = words_from_tokens(&tokens, seg_start, seg_end);
        let mut prev = seg_start;
        for w in &words {
            assert!(
                w.start >= prev && w.end >= w.start && w.end <= seg_end,
                "{w:?}"
            );
            prev = w.start;
        }
        assert_eq!(words.len(), 3);
        assert_eq!(words[2].end, seg_end);
    }

    #[test]
    fn blank_tokens_and_empty_input_make_no_words() {
        assert!(words_from_tokens(&[], Ticks(0), Ticks(SEC)).is_empty());
        let words = words_from_tokens(&[tok(" ", 0, 1), tok("x", 1, 2)], Ticks(0), Ticks(SEC));
        // The blank opener is skipped; the stray continuation starts a word.
        assert_eq!(words.len(), 1);
        assert_eq!(words[0].text, "x");
    }

    #[test]
    fn offset_moves_segments_and_words() {
        let mut segs = vec![Segment {
            start: Ticks(1),
            end: Ticks(5),
            text: "a".into(),
            words: vec![Word {
                start: Ticks(1),
                end: Ticks(2),
                text: "a".into(),
            }],
        }];
        offset_segments(&mut segs, Ticks(100));
        assert_eq!((segs[0].start, segs[0].end), (Ticks(101), Ticks(105)));
        assert_eq!(
            (segs[0].words[0].start, segs[0].words[0].end),
            (Ticks(101), Ticks(102))
        );
        offset_segments(&mut segs, Ticks(i64::MAX));
        assert_eq!(segs[0].end, Ticks(i64::MAX));
    }

    fn span(a: f64, b: f64) -> SpeechSpan {
        SpeechSpan {
            start: Ticks((a * SEC as f64) as i64),
            end: Ticks((b * SEC as f64) as i64),
        }
    }

    #[test]
    fn windows_are_padded_merged_and_clamped() {
        let cfg = GateConfig::default(); // pad 0.2 s, merge gap 0.6 s
        let total = Ticks(10 * SEC);
        let w = plan_windows(
            &[
                span(0.1, 1.0),
                span(1.5, 2.0),
                span(5.0, 6.0),
                span(9.9, 10.0),
            ],
            total,
            &cfg,
        );
        assert_eq!(w.len(), 3);
        assert_eq!(w[0].0, Ticks(0));
        assert_eq!(w[0].1, Ticks((2.2 * SEC as f64) as i64));
        assert_eq!(w[2].1, total);
        assert!(plan_windows(&[], total, &cfg).is_empty());
        // A degenerate span entirely past the end is dropped.
        assert!(
            plan_windows(&[span(11.0, 12.0)], total, &GateConfig { pad_ms: 0, ..cfg }).is_empty()
        );
    }

    struct Mock {
        calls: RefCell<Vec<usize>>,
        lang: &'static str,
    }

    impl Transcriber for Mock {
        fn transcribe(&self, mono: &[f32], _: &TranscribeOptions) -> Result<Vec<Segment>> {
            self.calls.borrow_mut().push(mono.len());
            Ok(vec![
                seg(0, SEC / 2, " heard "),
                seg(SEC / 2, SEC, "[BLANK_AUDIO]"),
            ])
        }
        fn detect_language(&self, _: &[f32]) -> Result<String> {
            Ok(self.lang.into())
        }
    }

    struct FixedVad(Vec<f32>);
    impl VoiceActivity for FixedVad {
        fn speech_probabilities(&self, _: &[f32]) -> Result<Vec<f32>> {
            Ok(self.0.clone())
        }
    }

    fn clip(secs: usize) -> Audio {
        Audio::from_interleaved(16_000, 1, vec![0.0; 16_000 * secs]).expect("audio")
    }

    #[test]
    fn ungated_transcription_passes_the_whole_clip_and_drops_markers() {
        let mock = Mock {
            calls: RefCell::new(vec![]),
            lang: "en",
        };
        let out = transcribe_audio(
            &mock,
            None,
            &clip(3),
            &TranscribeOptions::default(),
            &GateConfig::default(),
        )
        .expect("ok");
        assert_eq!(*mock.calls.borrow(), vec![48_000]);
        assert_eq!(out.len(), 1);
        assert_eq!(mock.detect_language(&[]).expect("lang"), "en");
    }

    #[test]
    fn gated_transcription_sees_only_speech_windows_and_offsets_times() {
        let mock = Mock {
            calls: RefCell::new(vec![]),
            lang: "en",
        };
        // 10 s clip; speech in chunks 156..~219 (5 s .. 7 s).
        let mut probs = vec![0.0_f32; 313];
        probs[156..219].fill(0.95);
        let vad = FixedVad(probs);
        let out = transcribe_audio(
            &mock,
            Some(&vad),
            &clip(10),
            &TranscribeOptions::default(),
            &GateConfig::default(),
        )
        .expect("ok");
        assert_eq!(mock.calls.borrow().len(), 1);
        let sent = mock.calls.borrow()[0];
        assert!(
            sent < 16_000 * 3,
            "only a window around the speech is transcribed ({sent} samples)"
        );
        assert_eq!(out.len(), 1);
        // The mock reports 0.. in window time; the offset puts it near 4.8 s on the clip.
        let start = out[0].start.as_secs_f64();
        assert!((4.6..5.1).contains(&start), "start {start}");
    }

    #[test]
    fn silence_never_reaches_the_transcriber() {
        let mock = Mock {
            calls: RefCell::new(vec![]),
            lang: "en",
        };
        let vad = FixedVad(vec![0.0; 100]);
        let out = transcribe_audio(
            &mock,
            Some(&vad),
            &clip(3),
            &TranscribeOptions::default(),
            &GateConfig::default(),
        )
        .expect("ok");
        assert!(out.is_empty());
        assert!(mock.calls.borrow().is_empty());
    }

    #[test]
    fn errors_propagate_from_audio_vad_and_transcriber() {
        struct Failing;
        impl Transcriber for Failing {
            fn transcribe(&self, _: &[f32], _: &TranscribeOptions) -> Result<Vec<Segment>> {
                Err(NeuralError::Runtime("boom".into()))
            }
            fn detect_language(&self, _: &[f32]) -> Result<String> {
                Err(NeuralError::Runtime("boom".into()))
            }
        }
        let opts = TranscribeOptions::default();
        let gate = GateConfig::default();
        assert!(transcribe_audio(&Failing, None, &clip(1), &opts, &gate).is_err());
        let bad = Audio::from_interleaved(16_000, 1, vec![f32::NAN; 100]).expect("audio");
        assert!(transcribe_audio(&Failing, None, &bad, &opts, &gate).is_err());
        let mut probs = vec![0.0_f32; 32];
        probs[5..25].fill(1.0);
        assert!(
            transcribe_audio(&Failing, Some(&FixedVad(probs)), &clip(1), &opts, &gate).is_err()
        );
        let bad_cfg = GateConfig {
            vad: VadConfig {
                threshold: 2.0,
                ..VadConfig::default()
            },
            ..gate
        };
        assert!(
            transcribe_audio(
                &Failing,
                Some(&FixedVad(vec![1.0])),
                &clip(1),
                &opts,
                &bad_cfg
            )
            .is_err()
        );
    }

    #[test]
    fn captions_are_trimmed_filtered_and_valid() {
        let segments = vec![
            Segment {
                start: Ticks(SEC),
                end: Ticks(2 * SEC),
                text: "  Hello world  ".into(),
                words: vec![
                    Word {
                        start: Ticks(SEC),
                        end: Ticks(SEC + 5),
                        text: "Hello".into(),
                    },
                    Word {
                        start: Ticks(SEC / 2),
                        end: Ticks(3 * SEC),
                        text: "world".into(),
                    },
                    Word {
                        start: Ticks(SEC),
                        end: Ticks(SEC),
                        text: String::new(),
                    },
                ],
            },
            seg(0, 100, "[MUSIC]"),
            seg(-5, 100, "negative start"),
            seg(3 * SEC, 3 * SEC, "zero length"),
            seg(i64::MAX, i64::MAX, "at the end of time"),
        ];
        let cues = to_captions(&segments, Some("en"), None);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "Hello world");
        assert_eq!(cues[0].language.as_deref(), Some("en"));
        assert_eq!(cues[0].words.len(), 2);
        assert_eq!(cues[0].words[1].start, Ticks(SEC)); // clamped up to the previous word start
        assert_eq!(cues[0].words[1].end, Ticks(2 * SEC)); // clamped into the cue
        assert_eq!(cues[1].end, Ticks(3 * SEC + SEC / 10)); // widened to 100 ms
        for c in &cues {
            assert_eq!(c.validate(), Ok(()));
        }
        assert!(
            to_captions(&segments, Some("not a code!"), None)[0]
                .language
                .is_none()
        );
        assert!(to_captions(&segments, None, None)[0].language.is_none());
        assert!(to_captions(&[], None, None).is_empty());
    }

    #[test]
    fn keywords_mark_matching_words_for_caption_highlight() {
        let mut segment = seg(0, SEC, "Hello, world!");
        segment.words = vec![
            Word {
                start: Ticks(0),
                end: Ticks(SEC / 2),
                text: "Hello,".to_owned(),
            },
            Word {
                start: Ticks(SEC / 2),
                end: Ticks(SEC),
                text: "world!".to_owned(),
            },
        ];
        let cues = to_captions(&[segment], Some("en"), Some(&["WORLD"]));
        assert_eq!(
            cues[0].style.as_ref().unwrap().highlight_words,
            vec!["world!"]
        );
        let unaligned = to_captions(&[seg(0, SEC, "Say WORLD!")], None, Some(&["world"]));
        assert_eq!(
            unaligned[0].style.as_ref().unwrap().highlight_words,
            vec!["WORLD!"]
        );
    }

    #[test]
    fn captions_are_sorted_and_capped() {
        let long = "x".repeat(MAX_CUE_CHARS + 50);
        let many: Vec<Word> = (0..MAX_WORDS_PER_CUE + 20)
            .map(|i| Word {
                start: Ticks(SEC + i as i64),
                end: Ticks(SEC + i as i64 + 1),
                text: "w".into(),
            })
            .collect();
        let segments = vec![
            seg(5 * SEC, 6 * SEC, "second"),
            Segment {
                start: Ticks(SEC),
                end: Ticks(4 * SEC),
                text: long,
                words: many,
            },
        ];
        let cues = to_captions(&segments, None, None);
        assert_eq!(cues[0].start, Ticks(SEC));
        assert_eq!(cues[0].text.chars().count(), MAX_CUE_CHARS);
        assert_eq!(cues[0].words.len(), MAX_WORDS_PER_CUE);
        assert_eq!(cues[1].text, "second");
        assert!(cues.iter().all(|c| c.validate().is_ok()));
    }

    #[test]
    fn default_options_are_sane() {
        let o = TranscribeOptions::default();
        assert!(o.language.is_none() && o.word_timestamps && o.threads > 0);
        assert_eq!(GateConfig::default().pad_ms, 200);
    }

    proptest! {
        #[test]
        fn captions_from_arbitrary_segments_always_validate(
            raw in prop::collection::vec((any::<i64>(), any::<i64>(), ".{0,30}",
                prop::collection::vec((any::<i64>(), any::<i64>(), ".{0,8}"), 0..5)), 0..8)
        ) {
            let segments: Vec<Segment> = raw.into_iter().map(|(s, e, t, w)| Segment {
                start: Ticks(s), end: Ticks(e), text: t,
                words: w.into_iter().map(|(a, b, t)| Word { start: Ticks(a), end: Ticks(b), text: t }).collect(),
            }).collect();
            for cue in to_captions(&segments, Some("en"), None) {
                prop_assert_eq!(cue.validate(), Ok(()));
            }
        }

        #[test]
        fn words_from_tokens_respects_bounds(
            toks in prop::collection::vec((".{0,6}", any::<i64>(), any::<i64>()), 0..12),
            a in 0_i64..10_000_000_000, b in 0_i64..10_000_000_000,
        ) {
            let (start, end) = (Ticks(a.min(b)), Ticks(a.max(b)));
            let tokens: Vec<RawToken> = toks.into_iter().map(|(t, x, y)| RawToken { text: t, t0: x, t1: y }).collect();
            let mut prev = start;
            for w in words_from_tokens(&tokens, start, end) {
                prop_assert!(w.start >= prev && w.end >= w.start);
                prev = w.start;
            }
        }

        #[test]
        fn windows_stay_disjoint_and_inside(
            spans in prop::collection::vec((0_i64..100_000_000_000, 0_i64..100_000_000_000), 0..10),
        ) {
            let mut spans: Vec<SpeechSpan> = spans.into_iter().map(|(a, b)| SpeechSpan { start: Ticks(a.min(b)), end: Ticks(a.max(b)) }).collect();
            spans.sort_by_key(|s| s.start);
            let total = Ticks(100_000_000_000);
            let mut last = Ticks(-1);
            for (a, b) in plan_windows(&spans, total, &GateConfig::default()) {
                prop_assert!(a >= Ticks::ZERO && a < b && b <= total && a > last);
                last = b;
            }
        }
    }
}
