#![allow(dead_code, clippy::unwrap_used, clippy::panic)]
//! A stored project with a video that has sound, and calls as a model writes them.

use std::path::Path;
use std::time::{Duration, Instant};

use reframe_core::{FrameRate, Id};
use reframe_frame::{Audio, Frame};
use reframe_media::{
    AudioCodec, AudioExport, CancelToken, Container, Encoder, ExportSettings as EncodeSettings,
    HwPolicy, RateControl, VideoCodec,
};
use reframe_session::audio_engine::silent_factory;
use reframe_session::state::EditorState;
use reframe_tools::policy::{Decision, Mode, Policy, Step};
use reframe_tools::{Part, Reply, Result, Started, ToolError};
use serde_json::{Value, json};
use tempfile::TempDir;

pub struct Bench {
    pub state: EditorState,
    pub turn: String,
    pub policy: Policy,
    pub video: Id,
    pub folder: TempDir,
}

/// Ten seconds: a tone from 2 to 4 and from 6 to 8, and a picture that gets brighter.
pub fn write_video(path: &Path) {
    let mut settings =
        EncodeSettings::new(64, 36, FrameRate::FPS_30, VideoCodec::H264, Container::Mp4);
    settings.audio = Some(AudioExport::new(AudioCodec::Aac, 48_000, 1));
    settings.hardware = HwPolicy::Off;
    settings.rate_control = RateControl::Crf(10);
    let mut encoder = Encoder::create(path, &settings).unwrap();
    let sound = (0..480_000_u32).map(|n| {
        let second = n / 48_000;
        let on = (2..4).contains(&second) || (6..8).contains(&second);
        let phase = f64::from(n) * 440.0 * std::f64::consts::TAU / 48_000.0;
        if on { (phase.sin() * 0.5) as f32 } else { 0.0 }
    });
    let sound = Audio::from_interleaved(48_000, 1, sound.collect()).unwrap();
    encoder.push_audio(&sound).unwrap();
    for index in 0..300 {
        let shade = (index * 250 / 300) as u8;
        let frame = Frame::filled(64, 36, [shade, shade, shade, 255]).unwrap();
        encoder.push_video(&frame, i64::from(index)).unwrap();
    }
    encoder.finish().unwrap();
}

impl Bench {
    /// The video is imported and not placed.
    pub fn new() -> Bench {
        let folder = TempDir::new().unwrap();
        let file = folder.path().join("beach.mp4");
        write_video(&file);
        let mut state = EditorState::with_audio(silent_factory());
        let project = folder.path().join("project");
        state
            .new_project("P", 64, 36, FrameRate::FPS_30, Some(&project), false)
            .unwrap();
        let video = state.import_media(&[file]).unwrap().imported[0];
        let turn = state.begin_turn("Reframe", "Test");
        Bench {
            state,
            turn,
            policy: Policy::new(Mode::Edit),
            video,
            folder,
        }
    }

    pub fn call(&mut self, name: &str, arguments: Value) -> Result<Reply> {
        let started = self.start(name, &arguments)?;
        self.finish(name, started)
    }

    /// Allows whatever is asked.
    pub fn start(&mut self, name: &str, arguments: &Value) -> Result<Started> {
        let (state, turn) = (&mut self.state, &self.turn);
        match self.policy.start(state, turn, name, arguments)? {
            Step::Started(started) => Ok(started),
            Step::Ask(approval) => self.policy.decide(approval.id, Decision::Once, state, turn),
        }
    }

    pub fn finish(&mut self, name: &str, started: Started) -> Result<Reply> {
        match started {
            Started::Done(reply) => Ok(reply),
            Started::Work(work) => work(&CancelToken::new()),
            Started::Job(job) => {
                let limit = Instant::now() + Duration::from_secs(60);
                loop {
                    self.state.poll();
                    if let Ok(result) = job.result(&self.state) {
                        return result;
                    }
                    assert!(Instant::now() < limit, "{name} never ends");
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            Started::Ask(question) => Ok(Reply::text(question.question)),
        }
    }

    /// The answer as JSON.
    pub fn ok(&mut self, name: &str, arguments: Value) -> Value {
        match self.call(name, arguments) {
            Ok(reply) => match &reply.parts[0] {
                Part::Text(text) => {
                    serde_json::from_str(text).unwrap_or_else(|_| text.clone().into())
                }
                Part::Jpeg(_) | Part::Mp4(_) => panic!("text comes first"),
            },
            Err(error) => panic!("{name}: {error:?}"),
        }
    }

    pub fn fails(&mut self, name: &str, arguments: Value) -> ToolError {
        match self.call(name, arguments) {
            Err(error) => error,
            Ok(reply) => panic!("{name} should fail: {reply:?}"),
        }
    }

    fn batch(&self, edits: Value) -> Value {
        json!({ "label": "Test", "base_revision": self.state.revision(), "edits": edits })
    }

    pub fn edit(&mut self, edits: Value) -> Value {
        let batch = self.batch(edits);
        self.ok("apply_edits", batch)
    }

    pub fn edit_fails(&mut self, edits: Value) -> ToolError {
        let batch = self.batch(edits);
        let before = self.state.project().clone();
        let error = self.fails("apply_edits", batch);
        assert_eq!(
            self.state.project(),
            &before,
            "a refused batch changes nothing"
        );
        error
    }

    /// `[from, to]` of every clip on a track, in seconds.
    pub fn spans(&self, track: usize) -> Vec<(f64, f64)> {
        let tracks = self.state.project().timeline.tracks();
        let (track, _) = tracks.into_iter().nth(track).unwrap();
        let span = |clip: &reframe_core::Clip| {
            let from = clip.start.as_secs_f64();
            (from, from + clip.duration.as_secs_f64())
        };
        track.clips.iter().map(span).collect()
    }
}
