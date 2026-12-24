//! Voice-over recording wraps the audio recorder. The app opens cpal input when
//! built with `audio-device`; tests inject `NullInput`. macOS asks for the microphone itself (the
//! bundle says why); the phone builds carry no such request yet, so recording is refused there.
//!
//! A finished take is written as a WAV into the project's media folder, imported as
//! an asset and placed where the playhead was when the recording started, so the project can play
//! along while the voice is recorded.

use std::sync::Arc;

use reframe_audio::playback::{InputBackend, Recorder, RecorderConfig};
use reframe_frame::Audio;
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
        #[cfg(any(target_os = "ios", target_os = "android"))]
        return Err(
            "recording is not available on this device yet; record in another app and import the file"
                .to_owned(),
        );
        #[cfg(all(
            feature = "audio-device",
            not(any(target_os = "ios", target_os = "android"))
        ))]
        {
            reframe_audio::playback::device::CpalInput::open_default(48_000, 1)
                .map(|input| Box::new(input) as Box<dyn InputBackend>)
                .map_err(|e| e.to_string())
        }
        #[cfg(all(
            not(feature = "audio-device"),
            not(any(target_os = "ios", target_os = "android"))
        ))]
        Err("voice-over recording requires the audio-device feature".to_owned())
    })
}

/// A voice is one channel. Interfaces deliver every input they have, usually with the microphone on
/// one of them, so the channels that carry sound are averaged and silent ones do not count.
pub(crate) fn one_voice(audio: Audio) -> Result<Audio> {
    const SILENT: f32 = 0.001;
    let channels = usize::from(audio.channels());
    if channels == 1 {
        return Ok(audio);
    }
    let mut peaks = vec![0.0f32; channels];
    for frame in audio.samples().chunks_exact(channels) {
        for (peak, sample) in peaks.iter_mut().zip(frame) {
            *peak = peak.max(sample.abs());
        }
    }
    let loudest = peaks.iter().copied().fold(0.0, f32::max);
    let live: Vec<bool> = peaks.iter().map(|p| *p > loudest * SILENT).collect();
    let count = live.iter().filter(|l| **l).count().max(1) as f32;
    let mono = audio
        .samples()
        .chunks_exact(channels)
        .map(|frame| {
            let sum: f32 = frame
                .iter()
                .zip(&live)
                .filter(|(_, l)| **l)
                .map(|(s, _)| s)
                .sum();
            sum / count
        })
        .collect();
    Audio::from_interleaved(audio.sample_rate(), 1, mono)
        .map_err(|e| AppError::state(e.to_string()))
}

impl EditorState {
    /// Starts a voice-over take. Recording pauses playback; the take lands in the
    /// project folder when [`EditorState::stop_voiceover`] runs, so the project must
    /// already be saved to a folder.
    pub fn start_voiceover(&mut self) -> Result<Outcome> {
        if self.recorder.is_some() {
            return Err(AppError::state("a voice-over is already recording"));
        }
        if self.dictation.is_listening() {
            return Err(AppError::state("the microphone is in use already"));
        }
        if self.folder().is_none() {
            return Err(AppError::state(
                "save the project before recording a voice-over",
            ));
        }
        self.pause();
        let backend = (self.input_factory)().map_err(AppError::state)?;
        let recorder = Recorder::start(
            backend,
            RecorderConfig {
                // Ten seconds of slack, so a busy moment on this thread drops nothing.
                ring_frames: 480_000,
                ..RecorderConfig::default()
            },
        )?;
        self.recorder = Some(recorder);
        self.recording_from = self.playhead();
        self.changed.recording = true;
        if !self.project().teleprompter.script.is_empty() {
            self.run_teleprompter(Some(true), Some(reframe_core::Ticks::ZERO), None);
        }
        Ok(Outcome::none())
    }

    /// Stops the take, writes it as `media/voiceover-N.wav`, imports it and adds an
    /// audio clip where the take started. The import and the clip are ordinary undoable
    /// edits.
    pub fn stop_voiceover(&mut self) -> Result<Outcome> {
        let mut recorder = self
            .recorder
            .take()
            .ok_or_else(|| AppError::state("no voice-over is recording"))?;
        self.run_teleprompter(Some(false), None, None);
        self.changed.recording = true;
        recorder.poll();
        let stats = recorder.stats();
        let audio = one_voice(recorder.finish()?)?;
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

        let placed = self.add_to_timeline(asset, None, Some(self.recording_from))?;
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
        self.run_teleprompter(Some(false), None, None);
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
