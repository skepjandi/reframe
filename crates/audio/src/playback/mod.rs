//! Playback and capture. The audio device is the master clock: [`Player`] counts the frames the
//! device actually consumed and derives the timeline position from them. Rendering happens off the
//! device thread and reaches it through a lock-free ring.
//!
//! * [`backend`]: the device traits, plus [`NullBackend`] / [`NullInput`] for hardware-free tests.
//! * [`Player`]: play / pause / seek / loop over a [`crate::mixer::Mixer`].
//! * [`Recorder`]: voice-over capture into an [`reframe_frame::Audio`].
//! * [`clock`]: video-frame-for-audio-clock helpers and drift monitoring.
//! * `device` (feature `device`): the real `cpal` backends.

#[cfg(any(feature = "device", test))]
mod adapt;
pub mod backend;
pub mod clock;
#[cfg(feature = "device")]
pub mod device;
mod player;
mod recorder;
pub(crate) mod ring;

pub use backend::{DeviceConfig, InputBackend, NullBackend, NullInput, OutputBackend};
pub use clock::{DriftMonitor, DriftReport, video_frame_for_audio_clock};
pub use player::{PlaybackStats, Player, PlayerConfig};
pub use recorder::{Recorder, RecorderConfig, RecorderStats};
