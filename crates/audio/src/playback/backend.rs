//! Audio-device abstraction. [`OutputBackend`] / [`InputBackend`] are the only places hardware is
//! touched; [`NullBackend`] and [`NullInput`] are deterministic stand-ins so every piece of
//! playback and capture logic is testable without a sound card.

use crate::error::{AudioError, Result, check_channels, check_rate};
use std::sync::{Arc, Mutex, MutexGuard};

/// What a device was opened with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceConfig {
    pub sample_rate: u32,
    pub channels: u16,
    /// Frames between handing a frame to the device and it becoming audible (0 if unknown).
    pub latency_frames: u32,
}

/// Called on the device's real-time thread to fill `out` (interleaved, whole frames).
pub type OutputCallback = Box<dyn FnMut(&mut [f32]) + Send>;
/// Called on the device's real-time thread with captured interleaved frames.
pub type InputCallback = Box<dyn FnMut(&[f32]) + Send>;

/// A sound output. The device pulls audio through the callback given to [`start`](Self::start).
pub trait OutputBackend {
    fn config(&self) -> DeviceConfig;
    fn start(&mut self, callback: OutputCallback) -> Result<()>;
    fn stop(&mut self);
}

/// A sound input (microphone).
pub trait InputBackend {
    fn config(&self) -> DeviceConfig;
    fn start(&mut self, callback: InputCallback) -> Result<()>;
    fn stop(&mut self);
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct NullState {
    callback: Option<OutputCallback>,
    callbacks: u64,
}

/// A fake output "device" that only advances when the test calls [`NullBackend::run`]. Clones
/// share one device, so a test keeps a handle after moving the backend into a `Player`.
#[derive(Clone)]
pub struct NullBackend {
    config: DeviceConfig,
    fail_start: bool,
    state: Arc<Mutex<NullState>>,
}

impl NullBackend {
    pub fn new(sample_rate: u32, channels: u16) -> Result<NullBackend> {
        NullBackend::with_latency(sample_rate, channels, 0)
    }

    pub fn with_latency(
        sample_rate: u32,
        channels: u16,
        latency_frames: u32,
    ) -> Result<NullBackend> {
        Ok(NullBackend {
            config: DeviceConfig {
                sample_rate: check_rate(sample_rate)?,
                channels: check_channels(channels)?,
                latency_frames,
            },
            fail_start: false,
            state: Arc::default(),
        })
    }

    /// A device that refuses to start, to exercise error paths.
    pub fn failing(sample_rate: u32, channels: u16) -> Result<NullBackend> {
        let mut b = NullBackend::new(sample_rate, channels)?;
        b.fail_start = true;
        Ok(b)
    }

    /// Simulate one device callback for `frames` frames and return what it "played". Empty when
    /// the stream is not running.
    pub fn run(&self, frames: usize) -> Vec<f32> {
        let mut st = lock(&self.state);
        let n = frames * usize::from(self.config.channels);
        match st.callback.as_mut() {
            Some(cb) => {
                let mut out = vec![0.0; n];
                cb(&mut out);
                st.callbacks += 1;
                out
            }
            None => Vec::new(),
        }
    }

    pub fn is_running(&self) -> bool {
        lock(&self.state).callback.is_some()
    }

    pub fn callback_count(&self) -> u64 {
        lock(&self.state).callbacks
    }
}

impl OutputBackend for NullBackend {
    fn config(&self) -> DeviceConfig {
        self.config
    }

    fn start(&mut self, callback: OutputCallback) -> Result<()> {
        if self.fail_start {
            return Err(AudioError::Device("null backend configured to fail".into()));
        }
        lock(&self.state).callback = Some(callback);
        Ok(())
    }

    fn stop(&mut self) {
        lock(&self.state).callback = None;
    }
}

#[derive(Default)]
struct NullInputState {
    callback: Option<InputCallback>,
}

/// A fake microphone: [`NullInput::feed`] plays the part of the device delivering captured audio.
#[derive(Clone)]
pub struct NullInput {
    config: DeviceConfig,
    fail_start: bool,
    state: Arc<Mutex<NullInputState>>,
}

impl NullInput {
    pub fn new(sample_rate: u32, channels: u16) -> Result<NullInput> {
        Ok(NullInput {
            config: DeviceConfig {
                sample_rate: check_rate(sample_rate)?,
                channels: check_channels(channels)?,
                latency_frames: 0,
            },
            fail_start: false,
            state: Arc::default(),
        })
    }

    pub fn failing(sample_rate: u32, channels: u16) -> Result<NullInput> {
        let mut b = NullInput::new(sample_rate, channels)?;
        b.fail_start = true;
        Ok(b)
    }

    /// Deliver captured samples; returns false (and drops them) when not recording.
    pub fn feed(&self, samples: &[f32]) -> bool {
        match lock(&self.state).callback.as_mut() {
            Some(cb) => {
                cb(samples);
                true
            }
            None => false,
        }
    }

    pub fn is_running(&self) -> bool {
        lock(&self.state).callback.is_some()
    }
}

impl InputBackend for NullInput {
    fn config(&self) -> DeviceConfig {
        self.config
    }

    fn start(&mut self, callback: InputCallback) -> Result<()> {
        if self.fail_start {
            return Err(AudioError::Device("null input configured to fail".into()));
        }
        lock(&self.state).callback = Some(callback);
        Ok(())
    }

    fn stop(&mut self) {
        lock(&self.state).callback = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_output_runs_callback_only_when_started() {
        let mut b = NullBackend::with_latency(48_000, 2, 128).unwrap();
        assert_eq!(
            b.config(),
            DeviceConfig {
                sample_rate: 48_000,
                channels: 2,
                latency_frames: 128
            }
        );
        assert!(b.run(4).is_empty() && !b.is_running());
        b.start(Box::new(|out| out.fill(0.5))).unwrap();
        assert!(b.is_running());
        let clone = b.clone();
        assert_eq!(clone.run(3), vec![0.5; 6]);
        assert_eq!(b.callback_count(), 1);
        b.stop();
        assert!(!clone.is_running() && clone.run(1).is_empty());
    }

    #[test]
    fn null_backends_validate_and_can_fail() {
        assert!(NullBackend::new(0, 2).is_err());
        assert!(NullBackend::new(48_000, 0).is_err());
        assert!(NullInput::new(0, 1).is_err());
        assert!(NullInput::new(8000, 9).is_err());
        let mut b = NullBackend::failing(48_000, 1).unwrap();
        assert!(matches!(
            b.start(Box::new(|_| {})),
            Err(AudioError::Device(_))
        ));
        let mut i = NullInput::failing(48_000, 1).unwrap();
        assert!(matches!(
            i.start(Box::new(|_| {})),
            Err(AudioError::Device(_))
        ));
    }

    #[test]
    fn null_input_delivers_samples() {
        let mut i = NullInput::new(16_000, 1).unwrap();
        assert_eq!(i.config().channels, 1);
        assert!(!i.feed(&[1.0]));
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = Arc::clone(&got);
        i.start(Box::new(move |s| lock(&g).extend_from_slice(s)))
            .unwrap();
        assert!(i.is_running() && i.feed(&[1.0, 2.0]));
        assert_eq!(*lock(&got), vec![1.0, 2.0]);
        i.stop();
        assert!(!i.is_running() && !i.feed(&[3.0]));
    }
}
