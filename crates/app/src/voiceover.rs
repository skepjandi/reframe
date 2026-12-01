//! Voice-over recording wraps the audio recorder. The app opens cpal input when
//! built with `audio-device`; tests inject `NullInput`. Platform microphone-permission
//! prompts are out of scope.
//!
//! A finished take is written as a WAV into the project's media folder, imported as
//! an asset and placed at the playhead as an audio clip.

use std::sync::Arc;

use reframe_audio::playback::{InputBackend, Recorder, RecorderConfig};
use reframe_media::{AudioFileSettings, AudioFormat, export_audio};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;
use serde_json::json;

/// Opens a capture device. Tests install their own.
pub type InputFactory =
    Arc<dyn Fn() -> std::result::Result<Box<dyn InputBackend>, String> + Send + Sync>;

/// Opens a real capture device, or returns an error without the `audio-device` feature.
pub fn default_input_factory() -> InputFactory {
    Arc::new(|| {
        #[cfg(feature = "audio-device")]
        {
            reframe_audio::playback::device::CpalInput::open_default(48_000, 1)
                .map(|input| Box::new(input) as Box<dyn InputBackend>)
                .map_err(|e| e.to_string())
        }
        #[cfg(not(feature = "audio-device"))]
        Err("voice-over recording requires the audio-device feature".to_owned())
    })
}

impl EditorState {
    /// Starts a voice-over take. Recording pauses playback; the take lands in the
    /// project folder when [`EditorState::stop_voiceover`] runs, so the project must
    /// already be saved to a folder.
    pub fn start_voiceover(&mut self) -> Result<Outcome> {
        if self.recorder.is_some() {
            return Err(AppError::state("a voice-over is already recording"));
        }
        if self.folder().is_none() {
            return Err(AppError::state(
                "save the project before recording a voice-over",
            ));
        }
        self.pause();
        let backend = (self.input_factory)().map_err(AppError::state)?;
        let recorder = Recorder::start(backend, RecorderConfig::default())?;
        self.recorder = Some(recorder);
        self.changed.recording = true;
        Ok(Outcome::none())
    }

    /// Stops the take, writes it as `media/voiceover-N.wav`, imports it and adds an
    /// audio clip at the playhead. The import and the clip are ordinary undoable
    /// edits.
    pub fn stop_voiceover(&mut self) -> Result<Outcome> {
        let mut recorder = self
            .recorder
            .take()
            .ok_or_else(|| AppError::state("no voice-over is recording"))?;
        self.changed.recording = true;
        recorder.poll();
        let stats = recorder.stats();
        let audio = recorder.finish()?;
        if stats.frames == 0 {
            return Err(AppError::state("the voice-over was empty"));
        }

        let root = self.root();
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache)
            .map_err(|e| AppError::io(cache.display().to_string(), e))?;
        let index = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let temp = cache.join(format!("voiceover-{index}.wav"));
        export_audio(
            &temp,
            &audio,
            &AudioFileSettings::new(AudioFormat::Wav, audio.sample_rate(), audio.channels()),
        )?;
        let report = self.import_media(std::slice::from_ref(&temp))?;
        let _ = std::fs::remove_file(&temp);
        let asset = report
            .imported
            .first()
            .copied()
            .ok_or_else(|| AppError::state("the voice-over could not be imported"))?;

        let placed = self.add_to_timeline(asset, None, Some(self.playhead))?;
        let mut outcome = Outcome {
            created: placed.created,
            data: json!({
                "asset": asset.0,
                "frames": stats.frames,
                "secs": stats.frames as f64 / f64::from(audio.sample_rate()),
                "truncated": stats.truncated,
            }),
        };
        outcome.created.insert(0, asset.0);
        Ok(outcome)
    }

    /// Stops and discards the in-progress take.
    pub fn cancel_voiceover(&mut self) -> Result<Outcome> {
        let mut recorder = self
            .recorder
            .take()
            .ok_or_else(|| AppError::state("no voice-over is recording"))?;
        recorder.poll();
        recorder.finish()?;
        self.changed.recording = true;
        Ok(Outcome::none())
    }

    /// True while a take is open.
    pub fn is_recording(&self) -> bool {
        self.recorder.is_some()
    }
}

#[cfg(all(test, not(feature = "audio-device")))]
mod tests {
    use super::*;

    #[cfg(not(feature = "audio-device"))]
    #[test]
    fn the_default_factory_explains_when_device_support_is_not_built() {
        let error = match default_input_factory()() {
            Ok(_) => panic!("the app build has no audio device feature"),
            Err(error) => error,
        };
        assert!(error.contains("audio-device"));
    }
}
