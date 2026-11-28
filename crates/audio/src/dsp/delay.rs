//! Delay / echo with feedback.

use super::Processor;
use crate::error::{Result, check_channels, check_range, check_rate, invalid};
use crate::units::sane;

/// Longest delay line, in seconds.
pub const MAX_DELAY_SECS: f32 = 10.0;

#[derive(Debug, Clone)]
pub struct Delay {
    channels: usize,
    delay_frames: usize,
    feedback: f32,
    mix: f32,
    /// `delay_frames x channels` interleaved circular buffer.
    line: Vec<f32>,
    pos: usize,
}

impl Delay {
    /// `time_ms` in `(0, 10000]`, `feedback` in `0..=0.95` (stable), `mix` in `0..=1` (wet level;
    /// the dry signal always passes at unity).
    pub fn new(
        sample_rate: u32,
        channels: u16,
        time_ms: f32,
        feedback: f32,
        mix: f32,
    ) -> Result<Delay> {
        check_rate(sample_rate)?;
        check_channels(channels)?;
        check_range("time_ms", time_ms, 0.0, MAX_DELAY_SECS * 1000.0)?;
        check_range("feedback", feedback, 0.0, 0.95)?;
        check_range("mix", mix, 0.0, 1.0)?;
        let delay_frames = (time_ms * 0.001 * sample_rate as f32).round() as usize;
        if delay_frames == 0 {
            return Err(invalid("time_ms", "rounds to zero samples"));
        }
        Ok(Delay {
            channels: usize::from(channels),
            delay_frames,
            feedback,
            mix,
            line: vec![0.0; delay_frames * usize::from(channels)],
            pos: 0,
        })
    }

    pub fn delay_frames(&self) -> usize {
        self.delay_frames
    }
}

impl Processor for Delay {
    fn process_interleaved(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(self.channels) {
            let base = self.pos * self.channels;
            for (c, s) in frame.iter_mut().enumerate() {
                let x = sane(*s);
                let echoed = self.line[base + c];
                self.line[base + c] = x + echoed * self.feedback;
                *s = x + echoed * self.mix;
            }
            self.pos = (self.pos + 1) % self.delay_frames;
        }
    }

    fn reset(&mut self) {
        self.line.fill(0.0);
        self.pos = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impulse_echoes_at_exact_offsets_with_geometric_decay() {
        let mut d = Delay::new(1000, 1, 10.0, 0.5, 1.0).unwrap();
        assert_eq!(d.delay_frames(), 10);
        let mut x = vec![0.0; 50];
        x[0] = 1.0;
        d.process_interleaved(&mut x);
        for (i, v) in x.iter().enumerate() {
            let want = match i {
                0 => 1.0,
                10 => 1.0,
                20 => 0.5,
                30 => 0.25,
                40 => 0.125,
                _ => 0.0,
            };
            assert!((v - want).abs() < 1e-7, "{i}: {v}");
        }
    }

    #[test]
    fn stereo_channels_are_independent_and_mix_scales_wet() {
        let mut d = Delay::new(1000, 2, 5.0, 0.0, 0.5).unwrap();
        let mut x = vec![0.0; 40];
        x[0] = 1.0;
        d.process_interleaved(&mut x);
        assert_eq!(x[10], 0.5);
        assert_eq!(x[11], 0.0);
        d.reset();
        let mut y = vec![0.0; 40];
        d.process_interleaved(&mut y);
        assert!(y.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn validation_and_hostile_input() {
        assert!(Delay::new(0, 1, 10.0, 0.5, 0.5).is_err());
        assert!(Delay::new(48_000, 0, 10.0, 0.5, 0.5).is_err());
        assert!(Delay::new(48_000, 1, f32::NAN, 0.5, 0.5).is_err());
        assert!(Delay::new(48_000, 1, 20_000.0, 0.5, 0.5).is_err());
        assert!(Delay::new(48_000, 1, 10.0, 0.96, 0.5).is_err());
        assert!(Delay::new(48_000, 1, 10.0, 0.5, 1.5).is_err());
        assert!(Delay::new(48_000, 1, 0.0, 0.5, 0.5).is_err());
        let mut d = Delay::new(1000, 1, 3.0, 0.9, 1.0).unwrap();
        let mut x = vec![f32::NAN, f32::INFINITY, 1.0, 0.0];
        x.extend(vec![0.0; 100]);
        d.process_interleaved(&mut x);
        assert!(x.iter().all(|v| v.is_finite()));
    }
}
