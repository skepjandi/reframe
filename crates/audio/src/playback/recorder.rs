use super::backend::InputBackend;
use super::ring::Ring;
use crate::error::{AudioError, Result, invalid};
use reframe_frame::Audio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Limits for a [`Recorder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecorderConfig {
    /// Frames the capture ring can hold between two [`Recorder::poll`] calls.
    pub ring_frames: usize,
    /// Recording stops accepting audio after this many frames (guards memory).
    pub max_frames: usize,
}

impl Default for RecorderConfig {
    fn default() -> Self {
        RecorderConfig {
            ring_frames: 1 << 16,
            max_frames: 48_000 * 3600,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecorderStats {
    /// Frames stored so far.
    pub frames: usize,
    /// Captured frames dropped because the ring was full (poll more often or enlarge the ring).
    pub overrun_frames: u64,
    /// True once `max_frames` was reached and further audio was discarded.
    pub truncated: bool,
}

struct Shared {
    ring: Ring,
    overruns: AtomicU64,
    peak_bits: AtomicU32,
    stopped: AtomicBool,
}

/// Captures a voice-over from an [`InputBackend`] into an [`Audio`] buffer. The device callback
/// only pushes into a lock-free ring; [`Recorder::poll`] (call it every few milliseconds) moves
/// the samples into memory.
pub struct Recorder {
    shared: Arc<Shared>,
    backend: Box<dyn InputBackend>,
    sample_rate: u32,
    channels: u16,
    max_samples: usize,
    samples: Vec<f32>,
    truncated: bool,
    scratch: Vec<f32>,
}

impl Recorder {
    pub fn start(mut backend: Box<dyn InputBackend>, config: RecorderConfig) -> Result<Recorder> {
        if config.ring_frames == 0 || config.ring_frames > 1 << 24 {
            return Err(invalid("ring_frames", "must be within 1 to 16777216"));
        }
        if config.max_frames == 0 || config.max_frames > 1 << 30 {
            return Err(invalid("max_frames", "must be within 1 to 2^30"));
        }
        let dc = backend.config();
        let ch = usize::from(dc.channels);
        let shared = Arc::new(Shared {
            ring: Ring::new(config.ring_frames * ch),
            overruns: AtomicU64::new(0),
            peak_bits: AtomicU32::new(0),
            stopped: AtomicBool::new(false),
        });
        let cb = Arc::clone(&shared);
        backend.start(Box::new(move |input| {
            if cb.stopped.load(Ordering::Acquire) {
                return;
            }
            let whole = input.len() / ch * ch;
            let input = &input[..whole];
            let mut peak = 0.0f32;
            for &s in input {
                if s.is_finite() {
                    peak = peak.max(s.abs());
                }
            }
            cb.peak_bits.fetch_max(peak.to_bits(), Ordering::Relaxed);
            let taken = cb.ring.push(input) / ch * ch;
            if taken < whole {
                cb.overruns
                    .fetch_add(((whole - taken) / ch) as u64, Ordering::Relaxed);
            }
        }))?;
        Ok(Recorder {
            shared,
            backend,
            sample_rate: dc.sample_rate,
            channels: dc.channels,
            max_samples: config.max_frames * ch,
            samples: Vec::new(),
            truncated: false,
            scratch: vec![0.0; 4096 * ch],
        })
    }

    /// Move captured samples from the ring into memory; returns the frames added. NaN/inf from a
    /// misbehaving driver are stored as silence.
    pub fn poll(&mut self) -> usize {
        let ch = usize::from(self.channels);
        let before = self.samples.len();
        loop {
            let n = self.shared.ring.pop(&mut self.scratch);
            if n == 0 {
                break;
            }
            let room = self.max_samples - self.samples.len();
            let keep = n.min(room);
            self.samples.extend(
                self.scratch[..keep]
                    .iter()
                    .map(|&s| if s.is_finite() { s } else { 0.0 }),
            );
            if keep < n {
                self.truncated = true;
                self.shared.stopped.store(true, Ordering::Release);
            }
        }
        (self.samples.len() - before) / ch
    }

    /// Highest absolute sample since the previous call, for a level meter.
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.shared.peak_bits.swap(0, Ordering::Relaxed))
    }

    pub fn stats(&self) -> RecorderStats {
        RecorderStats {
            frames: self.samples.len() / usize::from(self.channels),
            overrun_frames: self.shared.overruns.load(Ordering::Relaxed),
            truncated: self.truncated,
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Stop the device, collect the remaining audio and return the recording.
    pub fn finish(mut self) -> Result<Audio> {
        self.backend.stop();
        self.poll();
        Audio::from_interleaved(
            self.sample_rate,
            self.channels,
            std::mem::take(&mut self.samples),
        )
        .map_err(AudioError::from)
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.backend.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::NullInput;

    fn rec(ch: u16, ring: usize, max: usize) -> (Recorder, NullInput) {
        let dev = NullInput::new(16_000, ch).unwrap();
        let r = Recorder::start(
            Box::new(dev.clone()),
            RecorderConfig {
                ring_frames: ring,
                max_frames: max,
            },
        )
        .unwrap();
        (r, dev)
    }

    #[test]
    fn records_what_the_device_delivers() {
        let (mut r, dev) = rec(1, 1024, 100_000);
        assert_eq!((r.sample_rate(), r.channels()), (16_000, 1));
        dev.feed(&[0.1, 0.2, 0.3]);
        assert_eq!(r.poll(), 3);
        dev.feed(&[0.4]);
        dev.feed(&[]);
        assert_eq!(
            r.stats(),
            RecorderStats {
                frames: 3,
                overrun_frames: 0,
                truncated: false
            }
        );
        let a = r.finish().unwrap();
        assert_eq!((a.sample_rate(), a.channels()), (16_000, 1));
        assert_eq!(a.samples(), &[0.1, 0.2, 0.3, 0.4]);
        assert!(!dev.is_running());
    }

    #[test]
    fn stereo_keeps_whole_frames_only() {
        let (mut r, dev) = rec(2, 64, 1000);
        dev.feed(&[1.0, 2.0, 3.0, 4.0, 5.0]); // trailing half frame is dropped
        assert_eq!(r.poll(), 2);
        assert_eq!(r.finish().unwrap().samples(), &[1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn overruns_are_counted_not_blocked() {
        let (mut r, dev) = rec(1, 8, 1000);
        dev.feed(&[1.0; 20]);
        assert_eq!(r.stats().overrun_frames, 12);
        assert_eq!(r.poll(), 8);
        dev.feed(&[2.0; 4]);
        assert_eq!(r.poll(), 4);
        assert_eq!(r.stats().frames, 12);
    }

    #[test]
    fn max_frames_truncates() {
        let (mut r, dev) = rec(1, 64, 10);
        dev.feed(&[0.5; 30]);
        assert_eq!(r.poll(), 10);
        assert!(r.stats().truncated);
        dev.feed(&[0.5; 5]); // callback now ignores input
        assert_eq!(r.poll(), 0);
        assert_eq!(r.finish().unwrap().frames(), 10);
    }

    #[test]
    fn hostile_samples_and_peak_meter() {
        let (mut r, dev) = rec(1, 64, 100);
        dev.feed(&[f32::NAN, 0.25, f32::INFINITY, -0.75]);
        assert_eq!(r.take_peak(), 0.75);
        assert_eq!(r.take_peak(), 0.0);
        r.poll();
        assert_eq!(r.finish().unwrap().samples(), &[0.0, 0.25, 0.0, -0.75]);
    }

    #[test]
    fn config_and_device_errors() {
        let mk = |c| Recorder::start(Box::new(NullInput::new(8000, 1).unwrap()), c);
        assert!(
            mk(RecorderConfig {
                ring_frames: 0,
                max_frames: 1
            })
            .is_err()
        );
        assert!(
            mk(RecorderConfig {
                ring_frames: 1 << 25,
                max_frames: 1
            })
            .is_err()
        );
        assert!(
            mk(RecorderConfig {
                ring_frames: 1,
                max_frames: 0
            })
            .is_err()
        );
        assert!(
            mk(RecorderConfig {
                ring_frames: 1,
                max_frames: (1 << 30) + 1
            })
            .is_err()
        );
        assert!(mk(RecorderConfig::default()).is_ok());
        let failing = NullInput::failing(8000, 1).unwrap();
        assert!(matches!(
            Recorder::start(Box::new(failing), RecorderConfig::default()),
            Err(AudioError::Device(_))
        ));
    }

    #[test]
    fn drop_stops_the_device() {
        let (r, dev) = rec(1, 8, 8);
        assert!(dev.is_running());
        drop(r);
        assert!(!dev.is_running());
    }
}
