#![allow(clippy::unwrap_used, clippy::panic)]
//! Speaking instead of typing, with a microphone and a speech model that are played.

#[path = "../../tools/tests/common/speech.rs"]
mod speech;

use std::sync::Arc;
use std::time::{Duration, Instant};

use reframe_audio::playback::{InputBackend, NullInput};
use reframe_session::audio_engine::silent_factory;
use reframe_session::error::AppError;
use reframe_session::state::EditorState;
use serde_json::{Value, json};
use speech::FakeSpeech;

fn shown(state: &EditorState) -> Value {
    serde_json::from_str(&state.dictation_json()).unwrap()
}

fn session() -> (EditorState, NullInput) {
    let mut state = EditorState::with_audio(silent_factory());
    let microphone = NullInput::new(48_000, 1).unwrap();
    let theirs = microphone.clone();
    state.set_input_factory(Arc::new(move || {
        Ok(Box::new(theirs.clone()) as Box<dyn InputBackend>)
    }));
    (state, microphone)
}

fn written(state: &mut EditorState) -> Value {
    let limit = Instant::now() + Duration::from_secs(30);
    while shown(state)["state"] == "writing" {
        assert!(Instant::now() < limit, "it is never written down");
        std::thread::sleep(Duration::from_millis(5));
        state.poll();
    }
    shown(state)
}

#[test]
fn what_is_said_becomes_text_and_leaves_no_trace() {
    let (mut state, microphone) = session();
    state.set_speech_engine(Arc::new(FakeSpeech));
    let before = state.revision();
    state.start_dictation().unwrap();
    assert_eq!(shown(&state)["state"], "listening");
    assert!(state.start_dictation().is_err() && state.start_voiceover().is_err());
    // Longer than the ring of the device, so it has to be collected meanwhile.
    for _ in 0..12 {
        assert!(microphone.feed(&vec![0.5; 48_000]));
        state.poll();
    }
    state.stop_dictation().unwrap();
    let told = written(&mut state);
    assert_eq!(told["state"], "finished", "{told}");
    let text = told["text"].as_str().unwrap();
    assert!(text.starts_with("one two three"), "{text}");
    assert_eq!(state.revision(), before);
    assert!(state.project().assets.is_empty());
    state.close_dictation();
    assert_eq!(shown(&state), json!({ "state": "idle" }));
}

#[test]
fn silence_says_nothing_and_a_dictation_can_be_given_up() {
    let (mut state, microphone) = session();
    state.set_speech_engine(Arc::new(FakeSpeech));
    state.start_dictation().unwrap();
    assert!(microphone.feed(&vec![0.0; 48_000]));
    state.stop_dictation().unwrap();
    assert_eq!(written(&mut state)["text"], "");

    state.start_dictation().unwrap();
    state.close_dictation();
    assert!(state.stop_dictation().is_err());
    // The microphone is free again.
    state.start_dictation().unwrap();
}

#[test]
fn without_a_speech_model_the_microphone_stays_off() {
    let (mut state, _) = session();
    let dir = tempfile::tempdir().unwrap();
    state.set_config_dir(Some(dir.path().to_path_buf()));
    let missing = state.start_dictation().unwrap_err();
    assert!(matches!(missing, AppError::ModelMissing { .. }));
    assert_eq!(shown(&state)["state"], "idle");
}
