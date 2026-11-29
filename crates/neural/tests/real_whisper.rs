#![cfg(feature = "whisper")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Whisper and Silero model-in-the-loop tests (`SKIPPED` and pass when files are absent).

mod common;

use common::{audio16, model, noise, say};
use reframe_core::Ticks;
use reframe_neural::transcribe::{
    GateConfig, TranscribeOptions, Transcriber, to_captions, transcribe_audio,
};
use reframe_neural::vad::{VadConfig, VoiceActivity};
use reframe_neural::whisper::SileroVad;

#[test]
fn silero_separates_speech_from_silence_and_noise() {
    let (Some(path), Some(speech)) = (
        model("ggml-silero-v6.2.0.bin"),
        say("Hello there. This is a test of voice detection."),
    ) else {
        return;
    };
    let vad = SileroVad::load(path).expect("load silero");
    // 1 s silence + speech + 1 s silence.
    let mut samples = vec![0.0_f32; 16_000];
    let speech_len = speech.len();
    samples.extend(speech);
    samples.extend(vec![0.0_f32; 16_000]);
    let spans = vad
        .detect(&audio16(samples), &VadConfig::default())
        .expect("detect");
    assert!(!spans.is_empty(), "speech not found");
    let first = spans[0];
    assert!(
        first.start.as_secs_f64() > 0.7,
        "starts inside the leading silence: {first:?}"
    );
    let last = spans[spans.len() - 1];
    let expected_end = 1.0 + speech_len as f64 / 16_000.0;
    assert!(
        last.end.as_secs_f64() < expected_end + 0.6,
        "ends well after speech: {last:?}"
    );
    // Pure silence and low white noise are not speech.
    let silent = vad
        .detect(&audio16(vec![0.0; 32_000]), &VadConfig::default())
        .expect("silence");
    assert!(silent.is_empty());
    let hiss = vad
        .detect(&audio16(noise(32_000, 0.01)), &VadConfig::default())
        .expect("noise");
    assert!(hiss.is_empty(), "noise flagged as speech: {hiss:?}");
}

#[test]
fn whisper_transcribes_synthesised_speech_with_vad_gating() {
    let (Some(wm), Some(vm), Some(speech)) = (
        model("ggml-tiny-q5_1.bin"),
        model("ggml-silero-v6.2.0.bin"),
        say("The quick brown fox jumps over the lazy dog."),
    ) else {
        return;
    };
    let whisper = reframe_neural::whisper::WhisperTranscriber::load(wm).expect("load whisper");
    let vad = SileroVad::load(vm).expect("load vad");
    let mut samples = vec![0.0_f32; 24_000];
    samples.extend(speech);
    samples.extend(vec![0.0_f32; 24_000]);
    let audio = audio16(samples);
    let opts = TranscribeOptions {
        language: Some("en".into()),
        ..TranscribeOptions::default()
    };
    let segments = transcribe_audio(&whisper, Some(&vad), &audio, &opts, &GateConfig::default())
        .expect("transcribe");
    let text: String = segments
        .iter()
        .map(|s| s.text.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    for word in ["quick", "brown", "fox", "lazy", "dog"] {
        assert!(text.contains(word), "missing `{word}` in `{text}`");
    }
    assert!(segments[0].start >= Ticks::ZERO);
    assert!(
        segments[0].start.as_secs_f64() > 1.0,
        "timestamps are on the clip timeline: {segments:?}"
    );
    let cues = to_captions(&segments, Some("en"), None);
    assert!(!cues.is_empty());
    for cue in &cues {
        assert_eq!(cue.validate(), Ok(()));
    }
    // Language detection agrees.
    let mono: Vec<f32> = audio.samples().to_vec();
    assert_eq!(whisper.detect_language(&mono).expect("lang"), "en");
}

#[test]
fn whisper_stays_silent_on_silence_when_gated() {
    let (Some(wm), Some(vm)) = (model("ggml-tiny-q5_1.bin"), model("ggml-silero-v6.2.0.bin"))
    else {
        return;
    };
    let whisper = reframe_neural::whisper::WhisperTranscriber::load(wm).expect("load whisper");
    let vad = SileroVad::load(vm).expect("load vad");
    let audio = audio16(vec![0.0; 16_000 * 5]);
    let out = transcribe_audio(
        &whisper,
        Some(&vad),
        &audio,
        &TranscribeOptions::default(),
        &GateConfig::default(),
    )
    .expect("transcribe");
    assert!(out.is_empty(), "hallucinated on silence: {out:?}");
}
