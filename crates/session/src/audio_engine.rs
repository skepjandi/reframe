//! Playback: the audio device is the master clock. The session hands a mixer over the timeline to
//! a `reframe_audio::Player` and reads the playhead back from the frames the device consumed. The
//! clips' sound is made ahead on the threads of a `reframe_render::SoundCache`; an edit exchanges
//! the mixer while it plays. A project without sound still has a clock because the mix is silence
//! of exactly the timeline's length.
//!
//! Devices are opened through a [`BackendFactory`] so tests use `NullBackend` (the test advances
//! the "device" by hand) and the app uses the real device, falling back to [`ClockBackend`], a
//! silent device that consumes audio in real time, when no device opens.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use reframe_audio::AudioError;
use reframe_audio::mixer::Mixer;
use reframe_audio::playback::backend::{DeviceConfig, OutputBackend, OutputCallback};
use reframe_audio::playback::{Player, PlayerConfig};
use reframe_core::Ticks;

use crate::error::{AppError, Result};

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u16 = 2;
const PUMP_INTERVAL: Duration = Duration::from_millis(10);

pub type BackendFactory =
    Arc<dyn Fn(u32, u16) -> std::result::Result<Box<dyn OutputBackend>, AudioError> + Send + Sync>;

/// A silent output device that pulls audio at the real-time rate. Used when no sound device can
/// be opened (headless machines, CI) so playback and the playhead still work.
pub struct ClockBackend {
    config: DeviceConfig,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl ClockBackend {
    pub fn new(sample_rate: u32, channels: u16) -> ClockBackend {
        ClockBackend {
            config: DeviceConfig {
                sample_rate,
                channels,
                latency_frames: 0,
            },
            stop: Arc::new(AtomicBool::new(false)),
            handle: None,
        }
    }
}

impl OutputBackend for ClockBackend {
    fn config(&self) -> DeviceConfig {
        self.config
    }

    fn start(&mut self, mut callback: OutputCallback) -> std::result::Result<(), AudioError> {
        self.stop();
        self.stop.store(false, Ordering::Release);
        let stop = Arc::clone(&self.stop);
        let block = (self.config.sample_rate / 100).max(1) as usize;
        let channels = usize::from(self.config.channels);
        let step = Duration::from_millis(10);
        let handle = std::thread::Builder::new()
            .name("reframe-clock".into())
            .spawn(move || {
                let mut buffer = vec![0.0f32; block * channels];
                let mut next = Instant::now();
                while !stop.load(Ordering::Acquire) {
                    callback(&mut buffer);
                    next += step;
                    if let Some(wait) = next.checked_duration_since(Instant::now()) {
                        std::thread::sleep(wait);
                    }
                }
            })
            .map_err(|e| AudioError::Device(format!("clock thread: {e}")))?;
        self.handle = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ClockBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The factory the app uses: the real device when it opens, else the silent clock.
pub fn default_factory() -> BackendFactory {
    Arc::new(|rate, channels| {
        #[cfg(feature = "audio-device")]
        if let Ok(device) =
            reframe_audio::playback::device::CpalOutput::open_default(rate, channels)
        {
            return Ok(Box::new(device) as Box<dyn OutputBackend>);
        }
        Ok(Box::new(ClockBackend::new(rate, channels)) as Box<dyn OutputBackend>)
    })
}

/// A factory that always gives the silent real-time clock (no sound device is touched).
pub fn silent_factory() -> BackendFactory {
    Arc::new(|rate, channels| {
        Ok(Box::new(ClockBackend::new(rate, channels)) as Box<dyn OutputBackend>)
    })
}

pub struct AudioEngine {
    factory: BackendFactory,
    player: Option<Player>,
    /// The project revision the player's mix was made from.
    built_for: Option<u64>,
}

impl AudioEngine {
    pub fn new(factory: BackendFactory) -> AudioEngine {
        AudioEngine {
            factory,
            player: None,
            built_for: None,
        }
    }

    pub fn set_factory(&mut self, factory: BackendFactory) {
        self.factory = factory;
        self.invalidate();
    }

    pub fn is_current(&self, revision: u64) -> bool {
        self.player.is_some() && self.built_for == Some(revision)
    }

    pub fn has_player(&self) -> bool {
        self.player.is_some()
    }

    /// Drops the player (stopping the device); the next build starts from scratch.
    pub fn invalidate(&mut self) {
        self.player = None;
        self.built_for = None;
    }

    /// Opens a device and a player over `mixer` (the whole timeline, silence included), positioned
    /// at `position`.
    pub fn build(
        &mut self,
        revision: u64,
        mixer: Mixer,
        position: Ticks,
        looping: Option<std::ops::Range<Ticks>>,
    ) -> Result<()> {
        self.invalidate();
        let backend = (self.factory)(SAMPLE_RATE, CHANNELS)?;
        let mut player = Player::new(mixer, backend, PlayerConfig::default())?;
        player.seek(position)?;
        if let Some(range) = looping {
            player.set_loop(Some(range))?;
        }
        player.pump()?;
        player.spawn_pump_thread(PUMP_INTERVAL)?;
        self.player = Some(player);
        self.built_for = Some(revision);
        Ok(())
    }

    /// Goes on with the mix of a changed project, without stopping.
    pub fn exchange(
        &mut self,
        revision: u64,
        mixer: Mixer,
        looping: Option<std::ops::Range<Ticks>>,
    ) -> Result<()> {
        let player = self.player()?;
        player.exchange(mixer)?;
        if player.loop_range() != looping {
            player.set_loop(looping)?;
        }
        self.built_for = Some(revision);
        Ok(())
    }

    fn player(&self) -> Result<&Player> {
        self.player
            .as_ref()
            .ok_or_else(|| AppError::state("playback is not set up"))
    }

    pub fn play(&self) -> Result<()> {
        Ok(self.player()?.play()?)
    }

    pub fn pause(&self) {
        if let Some(player) = &self.player {
            player.pause();
        }
    }

    pub fn seek(&self, position: Ticks) -> Result<()> {
        if let Some(player) = &self.player {
            player.seek(position)?;
            player.pump()?;
        }
        Ok(())
    }

    pub fn set_loop(&self, range: Option<std::ops::Range<Ticks>>) -> Result<()> {
        if let Some(player) = &self.player {
            player.set_loop(range)?;
        }
        Ok(())
    }

    /// The audio clock, if a player exists.
    pub fn position(&self) -> Option<Ticks> {
        self.player.as_ref().map(Player::position)
    }

    /// True once a non-looping player played its last frame.
    pub fn finished(&self) -> bool {
        self.player.as_ref().is_some_and(Player::finished)
    }

    pub fn is_playing(&self) -> bool {
        self.player.as_ref().is_some_and(Player::is_playing)
    }

    /// Frames the player rendered, for tests.
    pub fn frames_rendered(&self) -> u64 {
        self.player
            .as_ref()
            .map_or(0, |p| p.stats().frames_rendered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_audio::mixer::{AudioSource, MixConfig};
    use reframe_audio::playback::NullBackend;

    fn null_factory(null: &NullBackend) -> BackendFactory {
        let null = null.clone();
        Arc::new(move |_, _| Ok(Box::new(null.clone()) as Box<dyn OutputBackend>))
    }

    fn silence(secs: f64) -> Mixer {
        let frames = (secs * f64::from(SAMPLE_RATE)) as usize;
        let audio = reframe_frame::Audio::silence(SAMPLE_RATE, CHANNELS, frames).unwrap();
        let sources = vec![AudioSource::from_audio(audio)];
        Mixer::new(MixConfig::new(SAMPLE_RATE, CHANNELS), sources).unwrap()
    }

    #[test]
    fn the_null_device_drives_the_clock() {
        let null = NullBackend::new(SAMPLE_RATE, CHANNELS).unwrap();
        let mut engine = AudioEngine::new(null_factory(&null));
        assert!(!engine.has_player() && engine.position().is_none() && !engine.finished());
        assert!(!engine.is_playing());
        engine.build(1, silence(1.0), Ticks::ZERO, None).unwrap();
        assert!(engine.is_current(1) && !engine.is_current(2));
        engine.play().unwrap();
        assert!(engine.is_playing());
        // The ring holds 16 384 frames and `build` fills it synchronously, so four short
        // runs consume an exact 16 000 frames with no dependence on the pump thread's timing.
        for _ in 0..4 {
            null.run(4_000);
        }
        assert_eq!(
            engine.position(),
            Some(Ticks(reframe_core::TICKS_PER_SECOND / 3))
        );
        engine.pause();
        assert!(!engine.is_playing());
        engine
            .seek(Ticks(reframe_core::TICKS_PER_SECOND / 4))
            .unwrap();
        assert_eq!(
            engine.position(),
            Some(Ticks(reframe_core::TICKS_PER_SECOND / 4))
        );
        assert!(engine.frames_rendered() > 0);
    }

    #[test]
    fn looping_and_finishing() {
        let null = NullBackend::new(SAMPLE_RATE, CHANNELS).unwrap();
        let mut engine = AudioEngine::new(null_factory(&null));
        let second = Ticks(reframe_core::TICKS_PER_SECOND);
        engine
            .build(
                1,
                silence(1.0),
                Ticks::ZERO,
                Some(Ticks::ZERO..Ticks(second.0 / 2)),
            )
            .unwrap();
        engine.play().unwrap();
        // 36 000 frames consumed in short chunks (the ring refills between them) over a
        // 24 000-frame loop wrap the clock to exactly a quarter second.
        for _ in 0..18 {
            null.run(2_000);
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(engine.position(), Some(Ticks(second.0 / 4)));
        engine.set_loop(None).unwrap();
        engine.seek(Ticks(second.0 - 1_000_000)).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        for _ in 0..24 {
            if engine.finished() {
                break;
            }
            null.run(4_000);
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(engine.finished());
    }

    #[test]
    fn errors_are_typed() {
        let failing = NullBackend::failing(SAMPLE_RATE, CHANNELS).unwrap();
        let mut engine = AudioEngine::new(null_factory(&failing));
        assert!(engine.play().is_err());
        engine.pause();
        engine.seek(Ticks::ZERO).unwrap();
        engine.set_loop(None).unwrap();
        assert!(engine.build(1, silence(1.0), Ticks::ZERO, None).is_err());
        assert!(!engine.has_player());
        let null = NullBackend::new(SAMPLE_RATE, CHANNELS).unwrap();
        let mut engine = AudioEngine::new(null_factory(&null));
        // an empty loop range is refused by the player
        assert!(
            engine
                .build(1, silence(1.0), Ticks::ZERO, Some(Ticks(5)..Ticks(5)))
                .is_err()
        );
        // a factory that errors
        engine.set_factory(Arc::new(|_, _| Err(AudioError::Device("none".into()))));
        assert!(engine.build(2, silence(1.0), Ticks::ZERO, None).is_err());
    }

    #[test]
    fn the_clock_backend_runs_in_real_time() {
        let mut engine = AudioEngine::new(silent_factory());
        engine.build(1, silence(2.0), Ticks::ZERO, None).unwrap();
        engine.play().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let position = engine.position().unwrap();
        engine.pause();
        let secs = position.as_secs_f64();
        assert!((0.05..1.5).contains(&secs), "{secs}");
        engine.invalidate();
        assert!(!engine.has_player());
    }

    #[test]
    fn the_default_factory_always_yields_a_device() {
        let factory = default_factory();
        let backend = factory(SAMPLE_RATE, CHANNELS).unwrap();
        assert_eq!(backend.config().sample_rate, SAMPLE_RATE);
    }
}
