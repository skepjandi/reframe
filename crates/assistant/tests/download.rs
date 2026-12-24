#![allow(clippy::unwrap_used, clippy::panic)]
//! A download over the real network. Everything else about downloads is tested without one in
//! `crates/session/tests/downloads.rs`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use reframe_assistant::Web;
use reframe_session::audio_engine::silent_factory;
use reframe_session::models::VAD_MODEL;
use reframe_session::state::EditorState;

#[test]
#[ignore = "downloads the voice detection model, 885 KB, from huggingface.co; run by hand"]
fn a_model_arrives_from_its_server() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(dir.path().to_path_buf()));
    state.set_transport(Arc::new(Web));
    let offer = state.model_offer(&[VAD_MODEL]).unwrap().unwrap();
    state.download_models(&offer.agreed()).unwrap();
    let limit = Instant::now() + Duration::from_secs(120);
    while state.is_downloading() {
        assert!(Instant::now() < limit, "it never ends");
        std::thread::sleep(Duration::from_millis(20));
        state.poll();
    }
    assert_eq!(state.download_failure(VAD_MODEL), None);
    assert!(state.model_installed(VAD_MODEL).unwrap());
}
