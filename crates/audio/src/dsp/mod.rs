//! Real-time-safe DSP building blocks. Every processor allocates in its constructor only;
//! `process_interleaved` never allocates and sanitizes NaN/inf input to silence.

pub mod biquad;
pub mod delay;
pub mod dynamics;
pub mod eq;
pub mod reverb;

use crate::error::{AudioError, Result};
use reframe_frame::Audio;

/// An in-place effect over interleaved `f32` frames.
pub trait Processor: Send {
    /// Process `buf` (a whole number of frames) in place.
    fn process_interleaved(&mut self, buf: &mut [f32]);
    /// Clear all internal state (filter memories, envelopes, delay lines).
    fn reset(&mut self);
    /// Delay in frames between input and output (lookahead); 0 for zero-latency effects.
    fn latency_frames(&self) -> usize {
        0
    }
}

/// Run `processor` over a whole clip, compensating its latency so the result is aligned with
/// the input and has exactly the same length.
pub fn process_audio(processor: &mut dyn Processor, audio: &Audio) -> Result<Audio> {
    let ch = usize::from(audio.channels());
    let latency = processor.latency_frames();
    let mut samples = Vec::with_capacity((audio.frames() + latency) * ch);
    samples.extend_from_slice(audio.samples());
    samples.resize((audio.frames() + latency) * ch, 0.0);
    processor.process_interleaved(&mut samples);
    samples.drain(..latency * ch);
    Audio::from_interleaved(audio.sample_rate(), audio.channels(), samples)
        .map_err(AudioError::from)
}

/// Several processors applied in order.
pub struct Chain {
    stages: Vec<Box<dyn Processor>>,
}

impl Chain {
    pub fn new(stages: Vec<Box<dyn Processor>>) -> Chain {
        Chain { stages }
    }

    pub fn len(&self) -> usize {
        self.stages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stages.is_empty()
    }
}

impl Processor for Chain {
    fn process_interleaved(&mut self, buf: &mut [f32]) {
        for s in &mut self.stages {
            s.process_interleaved(buf);
        }
    }

    fn reset(&mut self) {
        self.stages.iter_mut().for_each(|s| s.reset());
    }

    fn latency_frames(&self) -> usize {
        self.stages.iter().map(|s| s.latency_frames()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Gain(f32);
    impl Processor for Gain {
        fn process_interleaved(&mut self, buf: &mut [f32]) {
            buf.iter_mut().for_each(|s| *s *= self.0);
        }
        fn reset(&mut self) {}
    }

    struct Delay1(Vec<f32>);
    impl Processor for Delay1 {
        fn process_interleaved(&mut self, buf: &mut [f32]) {
            for s in buf.iter_mut() {
                std::mem::swap(&mut self.0[0], s);
            }
        }
        fn reset(&mut self) {
            self.0[0] = 0.0;
        }
        fn latency_frames(&self) -> usize {
            1
        }
    }

    #[test]
    fn chain_runs_stages_in_order_and_sums_latency() {
        let mut c = Chain::new(vec![Box::new(Gain(2.0)), Box::new(Gain(0.25))]);
        let mut b = [1.0, 2.0];
        c.process_interleaved(&mut b);
        assert_eq!(b, [0.5, 1.0]);
        assert_eq!(c.len(), 2);
        assert!(!c.is_empty());
        assert_eq!(c.latency_frames(), 0);
        c.reset();
        let c2 = Chain::new(vec![
            Box::new(Delay1(vec![0.0])),
            Box::new(Delay1(vec![0.0])),
        ]);
        assert_eq!(c2.latency_frames(), 2);
        assert!(Chain::new(vec![]).is_empty());
    }

    #[test]
    fn process_audio_compensates_latency() {
        let a = Audio::from_interleaved(48_000, 1, vec![1.0, 2.0, 3.0, 4.0]).unwrap();
        let out = process_audio(&mut Delay1(vec![0.0]), &a).unwrap();
        assert_eq!(out.samples(), a.samples());
        let out = process_audio(&mut Gain(2.0), &a).unwrap();
        assert_eq!(out.samples(), &[2.0, 4.0, 6.0, 8.0]);
    }
}
