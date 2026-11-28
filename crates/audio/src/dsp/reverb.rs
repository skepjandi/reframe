//! Schroeder/Moorer-style reverb (Freeverb topology): parallel damped combs into series allpasses.

use super::Processor;
use crate::error::{Result, check_channels, check_range, check_rate};
use crate::units::sane;

/// Comb and allpass lengths in samples at 44.1 kHz (the classic Freeverb tunings).
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
/// Right-channel offset, in samples at 44.1 kHz, for stereo decorrelation.
const SPREAD: usize = 23;
/// Input gain keeping eight summed combs from clipping.
const FIXED_GAIN: f32 = 0.015;

#[derive(Debug, Clone)]
struct Comb {
    buf: Vec<f32>,
    pos: usize,
    store: f32,
}

impl Comb {
    fn new(len: usize) -> Comb {
        Comb {
            buf: vec![0.0; len.max(1)],
            pos: 0,
            store: 0.0,
        }
    }

    #[inline]
    fn tick(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf[self.pos];
        self.store = out * (1.0 - damp) + self.store * damp;
        self.buf[self.pos] = x + self.store * feedback;
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
}

#[derive(Debug, Clone)]
struct AllPass {
    buf: Vec<f32>,
    pos: usize,
}

impl AllPass {
    fn new(len: usize) -> AllPass {
        AllPass {
            buf: vec![0.0; len.max(1)],
            pos: 0,
        }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let delayed = self.buf[self.pos];
        self.buf[self.pos] = x + delayed * 0.5;
        self.pos = (self.pos + 1) % self.buf.len();
        delayed - x
    }
}

#[derive(Debug, Clone)]
struct Lane {
    combs: Vec<Comb>,
    allpasses: Vec<AllPass>,
}

/// Reverb parameters, all in `0..=1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbParams {
    /// Larger = longer tail.
    pub room_size: f32,
    /// High-frequency absorption in the tail.
    pub damping: f32,
    pub wet: f32,
    pub dry: f32,
    /// Stereo width of the wet signal (ignored for non-stereo).
    pub width: f32,
}

impl Default for ReverbParams {
    fn default() -> Self {
        ReverbParams {
            room_size: 0.5,
            damping: 0.5,
            wet: 0.3,
            dry: 0.7,
            width: 1.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Reverb {
    channels: usize,
    lanes: Vec<Lane>,
    feedback: f32,
    damp: f32,
    wet1: f32,
    wet2: f32,
    dry: f32,
}

impl Reverb {
    pub fn new(sample_rate: u32, channels: u16, params: ReverbParams) -> Result<Reverb> {
        check_rate(sample_rate)?;
        check_channels(channels)?;
        for (name, v) in [
            ("room_size", params.room_size),
            ("damping", params.damping),
            ("wet", params.wet),
            ("dry", params.dry),
            ("width", params.width),
        ] {
            check_range(name, v, 0.0, 1.0)?;
        }
        let scale = |n: usize, extra: usize| {
            ((n + extra) as f64 * f64::from(sample_rate) / 44_100.0).round() as usize
        };
        let lanes = (0..usize::from(channels))
            .map(|c| {
                let extra = if c % 2 == 1 { SPREAD } else { 0 } + (c / 2) * 7;
                Lane {
                    combs: COMBS.iter().map(|&n| Comb::new(scale(n, extra))).collect(),
                    allpasses: ALLPASSES
                        .iter()
                        .map(|&n| AllPass::new(scale(n, extra)))
                        .collect(),
                }
            })
            .collect();
        let wet = params.wet * 3.0;
        Ok(Reverb {
            channels: usize::from(channels),
            lanes,
            feedback: params.room_size * 0.28 + 0.7,
            damp: params.damping * 0.4,
            wet1: wet * (params.width / 2.0 + 0.5),
            wet2: wet * ((1.0 - params.width) / 2.0),
            dry: params.dry,
        })
    }
}

impl Processor for Reverb {
    fn process_interleaved(&mut self, buf: &mut [f32]) {
        let n = self.channels;
        let mut wet = [0.0f32; 8];
        for frame in buf.chunks_exact_mut(n) {
            let input: f32 = frame.iter().map(|&s| sane(s)).sum::<f32>() / n as f32 * FIXED_GAIN;
            for (c, lane) in self.lanes.iter_mut().enumerate() {
                let mut acc = 0.0;
                for comb in &mut lane.combs {
                    acc += comb.tick(input, self.feedback, self.damp);
                }
                for ap in &mut lane.allpasses {
                    acc = ap.tick(acc);
                }
                wet[c] = acc;
            }
            for (c, s) in frame.iter_mut().enumerate() {
                let w = if n == 2 {
                    wet[c] * self.wet1 + wet[1 - c] * self.wet2
                } else {
                    wet[c] * self.wet1
                };
                *s = sane(*s) * self.dry + w;
            }
        }
    }

    fn reset(&mut self) {
        for lane in &mut self.lanes {
            for c in &mut lane.combs {
                c.buf.fill(0.0);
                c.store = 0.0;
                c.pos = 0;
            }
            for a in &mut lane.allpasses {
                a.buf.fill(0.0);
                a.pos = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_response(p: ReverbParams, frames: usize) -> Vec<f32> {
        let mut r = Reverb::new(44_100, 1, p).unwrap();
        let mut x = vec![0.0; frames];
        x[0] = 1.0;
        r.process_interleaved(&mut x);
        x
    }

    fn energy(x: &[f32]) -> f64 {
        x.iter().map(|&v| f64::from(v).powi(2)).sum()
    }

    #[test]
    fn dry_only_is_identity_and_wet_only_is_silent_at_first() {
        let p = ReverbParams {
            wet: 0.0,
            dry: 1.0,
            ..Default::default()
        };
        let ir = impulse_response(p, 100);
        assert_eq!(ir[0], 1.0);
        assert!(ir[1..].iter().all(|&v| v == 0.0));
        let p = ReverbParams {
            wet: 1.0,
            dry: 0.0,
            ..Default::default()
        };
        let ir = impulse_response(p, 600);
        // The shortest comb is 1116 samples long, so nothing but the allpass chain's own 0 yet.
        assert!(ir[..225].iter().all(|&v| v == 0.0));
    }

    #[test]
    fn tail_decays_and_grows_with_room_size() {
        let small = ReverbParams {
            room_size: 0.1,
            dry: 0.0,
            wet: 1.0,
            ..Default::default()
        };
        let big = ReverbParams {
            room_size: 0.95,
            dry: 0.0,
            wet: 1.0,
            ..Default::default()
        };
        let (a, b) = (
            impulse_response(small, 100_000),
            impulse_response(big, 100_000),
        );
        let late = |x: &[f32]| energy(&x[60_000..]);
        assert!(late(&b) > late(&a) * 10.0);
        // Both tails are bounded and decaying: late energy is far below early energy.
        assert!(energy(&b[..30_000]) > energy(&b[60_000..]) * 2.0);
        assert!(a.iter().chain(&b).all(|v| v.is_finite()));
        assert!(b.iter().all(|v| v.abs() < 1.0));
    }

    #[test]
    fn damping_removes_high_frequencies() {
        let bright = ReverbParams {
            damping: 0.0,
            dry: 0.0,
            wet: 1.0,
            ..Default::default()
        };
        let dull = ReverbParams {
            damping: 1.0,
            dry: 0.0,
            wet: 1.0,
            ..Default::default()
        };
        let hf = |x: &[f32]| {
            x.windows(2)
                .map(|w| f64::from(w[1] - w[0]).powi(2))
                .sum::<f64>()
                / energy(x)
        };
        assert!(hf(&impulse_response(dull, 20_000)) < hf(&impulse_response(bright, 20_000)));
    }

    #[test]
    fn stereo_width_and_reset() {
        let mut r = Reverb::new(
            48_000,
            2,
            ReverbParams {
                width: 0.0,
                dry: 0.0,
                wet: 1.0,
                ..Default::default()
            },
        )
        .unwrap();
        let mut x = vec![0.0; 2 * 8000];
        x[0] = 1.0;
        x[1] = 1.0;
        r.process_interleaved(&mut x);
        // Zero width collapses the wet signal to mono.
        assert!(x.chunks(2).all(|f| (f[0] - f[1]).abs() < 1e-6));
        let mut w = Reverb::new(
            48_000,
            2,
            ReverbParams {
                width: 1.0,
                dry: 0.0,
                wet: 1.0,
                ..Default::default()
            },
        )
        .unwrap();
        let mut y = vec![0.0; 2 * 8000];
        y[0] = 1.0;
        y[1] = 1.0;
        w.process_interleaved(&mut y);
        assert!(y.chunks(2).any(|f| (f[0] - f[1]).abs() > 1e-6));
        w.reset();
        let mut z = vec![0.0; 100];
        w.process_interleaved(&mut z);
        assert!(z.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn multichannel_and_hostile_input() {
        let mut r = Reverb::new(48_000, 6, ReverbParams::default()).unwrap();
        let mut x = vec![f32::NAN; 60];
        x[5] = f32::INFINITY;
        x.extend(vec![0.5; 6000]);
        r.process_interleaved(&mut x);
        assert!(x.iter().all(|v| v.is_finite()));
        assert!(Reverb::new(0, 2, ReverbParams::default()).is_err());
        assert!(Reverb::new(48_000, 0, ReverbParams::default()).is_err());
        let bad = ReverbParams {
            room_size: 1.5,
            ..Default::default()
        };
        assert!(Reverb::new(48_000, 2, bad).is_err());
        let bad = ReverbParams {
            wet: f32::NAN,
            ..Default::default()
        };
        assert!(Reverb::new(48_000, 2, bad).is_err());
    }
}
