//! Biquad filters from the RBJ audio-EQ cookbook, with analytic frequency response.

use super::Processor;
use crate::error::{Result, check_channels, check_range, check_rate, invalid};
use crate::units::sane;
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterKind {
    LowPass,
    HighPass,
    /// Constant 0 dB peak gain band-pass.
    BandPass,
    Notch,
    AllPass,
    /// Peaking EQ; uses `gain_db`.
    Peaking,
    /// Low shelf; uses `gain_db`.
    LowShelf,
    /// High shelf; uses `gain_db`.
    HighShelf,
}

/// Normalized (`a0 = 1`) biquad coefficients: `y = b0 x + b1 x1 + b2 x2 - a1 y1 - a2 y2`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiquadCoeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl BiquadCoeffs {
    pub const IDENTITY: BiquadCoeffs = BiquadCoeffs {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    /// Design a filter. `freq` must be in `(0, rate/2)`, `q` in `(0.01, 100]`, `gain_db` within
    /// +-60 (only used by peaking and shelving kinds).
    pub fn design(
        kind: FilterKind,
        sample_rate: u32,
        freq: f32,
        q: f32,
        gain_db: f32,
    ) -> Result<BiquadCoeffs> {
        check_rate(sample_rate)?;
        let nyq = sample_rate as f32 / 2.0;
        if !(freq.is_finite() && freq > 0.0 && freq < nyq) {
            return Err(invalid("freq", "must be above 0 and below Nyquist"));
        }
        check_range("q", q, 0.01, 100.0)?;
        check_range("gain_db", gain_db, -60.0, 60.0)?;
        let w0 = 2.0 * PI * f64::from(freq) / f64::from(sample_rate);
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * f64::from(q));
        let a = 10f64.powf(f64::from(gain_db) / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::LowPass => (
                (1.0 - cos) / 2.0,
                1.0 - cos,
                (1.0 - cos) / 2.0,
                1.0 + alpha,
                -2.0 * cos,
                1.0 - alpha,
            ),
            FilterKind::HighPass => (
                (1.0 + cos) / 2.0,
                -(1.0 + cos),
                (1.0 + cos) / 2.0,
                1.0 + alpha,
                -2.0 * cos,
                1.0 - alpha,
            ),
            FilterKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            FilterKind::Notch => (1.0, -2.0 * cos, 1.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            FilterKind::AllPass => (
                1.0 - alpha,
                -2.0 * cos,
                1.0 + alpha,
                1.0 + alpha,
                -2.0 * cos,
                1.0 - alpha,
            ),
            FilterKind::Peaking => (
                1.0 + alpha * a,
                -2.0 * cos,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos,
                1.0 - alpha / a,
            ),
            FilterKind::LowShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos + s),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - s),
                    (a + 1.0) + (a - 1.0) * cos + s,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - s,
                )
            }
            FilterKind::HighShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos + s),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - s),
                    (a + 1.0) - (a - 1.0) * cos + s,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - s,
                )
            }
        };
        Ok(BiquadCoeffs {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        })
    }

    /// Complex response `H(e^{jw})` at `freq` Hz as `(re, im)`.
    pub fn response(&self, freq: f64, sample_rate: u32) -> (f64, f64) {
        let w = 2.0 * PI * freq / f64::from(sample_rate);
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let num = (
            self.b0 + self.b1 * c1 + self.b2 * c2,
            -(self.b1 * s1 + self.b2 * s2),
        );
        let den = (
            1.0 + self.a1 * c1 + self.a2 * c2,
            -(self.a1 * s1 + self.a2 * s2),
        );
        let d = den.0 * den.0 + den.1 * den.1;
        (
            (num.0 * den.0 + num.1 * den.1) / d,
            (num.1 * den.0 - num.0 * den.1) / d,
        )
    }

    /// Magnitude response in dB at `freq` Hz.
    pub fn magnitude_db(&self, freq: f64, sample_rate: u32) -> f64 {
        let (re, im) = self.response(freq, sample_rate);
        20.0 * re.hypot(im).max(1e-300).log10()
    }

    /// True when both poles are strictly inside the unit circle.
    pub fn is_stable(&self) -> bool {
        self.a2.abs() < 1.0 && self.a1.abs() < 1.0 + self.a2
    }
}

/// A multichannel biquad filter (transposed direct form II, double-precision state).
#[derive(Debug, Clone)]
pub struct Biquad {
    coeffs: BiquadCoeffs,
    channels: usize,
    z: Vec<[f64; 2]>,
}

impl Biquad {
    pub fn new(coeffs: BiquadCoeffs, channels: u16) -> Result<Biquad> {
        check_channels(channels)?;
        Ok(Biquad {
            coeffs,
            channels: usize::from(channels),
            z: vec![[0.0; 2]; usize::from(channels)],
        })
    }

    pub fn design(
        kind: FilterKind,
        sample_rate: u32,
        channels: u16,
        freq: f32,
        q: f32,
        gain_db: f32,
    ) -> Result<Biquad> {
        Biquad::new(
            BiquadCoeffs::design(kind, sample_rate, freq, q, gain_db)?,
            channels,
        )
    }

    pub fn coeffs(&self) -> BiquadCoeffs {
        self.coeffs
    }

    pub fn set_coeffs(&mut self, coeffs: BiquadCoeffs) {
        self.coeffs = coeffs;
    }

    #[inline]
    fn tick(c: &BiquadCoeffs, z: &mut [f64; 2], x: f64) -> f64 {
        let y = c.b0 * x + z[0];
        z[0] = c.b1 * x - c.a1 * y + z[1];
        z[1] = c.b2 * x - c.a2 * y;
        y
    }

    /// Double-precision tick for measurement code (K-weighting) that must not round to `f32`.
    #[inline]
    pub(crate) fn tick_f64(&mut self, ch: usize, x: f64) -> f64 {
        Self::tick(&self.coeffs, &mut self.z[ch], x)
    }

    /// Filter one mono sample on channel `ch` (callers keep `ch < channels`).
    #[inline]
    pub(crate) fn tick_channel(&mut self, ch: usize, x: f32) -> f32 {
        Self::tick(&self.coeffs, &mut self.z[ch], f64::from(sane(x))) as f32
    }
}

impl Processor for Biquad {
    fn process_interleaved(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(self.channels) {
            for (s, z) in frame.iter_mut().zip(self.z.iter_mut()) {
                *s = Self::tick(&self.coeffs, z, f64::from(sane(*s))) as f32;
            }
        }
    }

    fn reset(&mut self) {
        self.z.iter_mut().for_each(|z| *z = [0.0; 2]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fft::dominant_frequency;

    const R: u32 = 48_000;

    fn sine(freq: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * PI * freq * i as f64 / f64::from(R)).sin() as f32)
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    /// Measured steady-state gain in dB of the running filter at `freq`.
    fn measured_db(c: BiquadCoeffs, freq: f64) -> f64 {
        let mut f = Biquad::new(c, 1).unwrap();
        let mut x = sine(freq, 20_000);
        let input = x.clone();
        f.process_interleaved(&mut x);
        20.0 * (rms(&x[10_000..]) / rms(&input[10_000..])).log10()
    }

    #[test]
    fn lowpass_matches_analytic_response() {
        let c = BiquadCoeffs::design(FilterKind::LowPass, R, 1000.0, 0.7071, 0.0).unwrap();
        assert!(c.magnitude_db(10.0, R).abs() < 0.01);
        assert!((c.magnitude_db(1000.0, R) + 3.01).abs() < 0.05);
        // Butterworth: -12 dB/octave beyond the corner (bilinear warping keeps it close).
        assert!((c.magnitude_db(8000.0, R) + 36.0).abs() < 4.0);
        for f in [100.0, 1000.0, 5000.0] {
            assert!(
                (measured_db(c, f) - c.magnitude_db(f, R)).abs() < 0.02,
                "{f}"
            );
        }
    }

    #[test]
    fn highpass_notch_bandpass_allpass() {
        let hp = BiquadCoeffs::design(FilterKind::HighPass, R, 1000.0, 0.7071, 0.0).unwrap();
        assert!(hp.magnitude_db(20_000.0, R).abs() < 0.2);
        assert!((hp.magnitude_db(1000.0, R) + 3.01).abs() < 0.05);
        assert!(hp.magnitude_db(50.0, R) < -50.0);
        let n = BiquadCoeffs::design(FilterKind::Notch, R, 1000.0, 5.0, 0.0).unwrap();
        assert!(n.magnitude_db(1000.0, R) < -100.0);
        assert!(n.magnitude_db(100.0, R).abs() < 0.1);
        let bp = BiquadCoeffs::design(FilterKind::BandPass, R, 1000.0, 2.0, 0.0).unwrap();
        assert!(bp.magnitude_db(1000.0, R).abs() < 1e-9);
        assert!(bp.magnitude_db(100.0, R) < -15.0);
        let ap = BiquadCoeffs::design(FilterKind::AllPass, R, 1000.0, 1.0, 0.0).unwrap();
        for f in [50.0, 1000.0, 9000.0] {
            assert!(ap.magnitude_db(f, R).abs() < 1e-9);
        }
        for f in [50.0, 1000.0, 9000.0] {
            assert!((measured_db(ap, f)).abs() < 0.01);
        }
    }

    #[test]
    fn peaking_and_shelves_hit_requested_gain() {
        let p = BiquadCoeffs::design(FilterKind::Peaking, R, 2000.0, 1.0, 9.0).unwrap();
        assert!((p.magnitude_db(2000.0, R) - 9.0).abs() < 1e-6);
        assert!(p.magnitude_db(60.0, R).abs() < 0.2);
        let cut = BiquadCoeffs::design(FilterKind::Peaking, R, 2000.0, 1.0, -9.0).unwrap();
        assert!((cut.magnitude_db(2000.0, R) + 9.0).abs() < 1e-6);
        let ls = BiquadCoeffs::design(FilterKind::LowShelf, R, 200.0, 0.7071, 6.0).unwrap();
        assert!((ls.magnitude_db(10.0, R) - 6.0).abs() < 0.05);
        assert!(ls.magnitude_db(10_000.0, R).abs() < 0.05);
        assert!((ls.magnitude_db(200.0, R) - 3.0).abs() < 0.1);
        let hs = BiquadCoeffs::design(FilterKind::HighShelf, R, 4000.0, 0.7071, -6.0).unwrap();
        assert!((hs.magnitude_db(20_000.0, R) + 6.0).abs() < 0.3);
        assert!(hs.magnitude_db(50.0, R).abs() < 0.05);
        assert!((measured_db(p, 2000.0) - 9.0).abs() < 0.02);
    }

    #[test]
    fn designs_are_stable_and_reject_bad_input() {
        for kind in [
            FilterKind::LowPass,
            FilterKind::HighPass,
            FilterKind::BandPass,
            FilterKind::Notch,
            FilterKind::AllPass,
            FilterKind::Peaking,
            FilterKind::LowShelf,
            FilterKind::HighShelf,
        ] {
            for f in [20.0, 440.0, 10_000.0, 23_900.0] {
                for q in [0.1, 0.7071, 10.0] {
                    assert!(
                        BiquadCoeffs::design(kind, R, f, q, 6.0)
                            .unwrap()
                            .is_stable()
                    );
                }
            }
        }
        let d =
            |f: f32, q: f32, g: f32, r: u32| BiquadCoeffs::design(FilterKind::Peaking, r, f, q, g);
        assert!(d(0.0, 1.0, 0.0, R).is_err());
        assert!(d(24_000.0, 1.0, 0.0, R).is_err());
        assert!(d(f32::NAN, 1.0, 0.0, R).is_err());
        assert!(d(100.0, 0.0, 0.0, R).is_err());
        assert!(d(100.0, f32::INFINITY, 0.0, R).is_err());
        assert!(d(100.0, 1.0, 100.0, R).is_err());
        assert!(d(100.0, 1.0, 0.0, 0).is_err());
        assert!(
            !BiquadCoeffs {
                a2: 1.0,
                ..BiquadCoeffs::IDENTITY
            }
            .is_stable()
        );
    }

    #[test]
    fn processing_is_per_channel_and_resettable() {
        let c = BiquadCoeffs::design(FilterKind::LowPass, R, 500.0, 0.7071, 0.0).unwrap();
        let mut f = Biquad::new(c, 2).unwrap();
        let mut buf: Vec<f32> = (0..200)
            .flat_map(|i| [if i == 0 { 1.0 } else { 0.0 }, 0.0])
            .collect();
        f.process_interleaved(&mut buf);
        assert!(buf[0] > 0.0 && buf.iter().skip(1).step_by(2).all(|&v| v == 0.0));
        f.reset();
        let mut silent = vec![0.0; 20];
        f.process_interleaved(&mut silent);
        assert!(silent.iter().all(|&v| v == 0.0));
        assert_eq!(f.coeffs(), c);
        f.set_coeffs(BiquadCoeffs::IDENTITY);
        let mut x = [0.25, -0.5];
        f.process_interleaved(&mut x);
        assert_eq!(x, [0.25, -0.5]);
        assert_eq!(f.tick_channel(0, 0.5), 0.5);
    }

    #[test]
    fn nan_input_does_not_poison_state() {
        let c = BiquadCoeffs::design(FilterKind::LowPass, R, 500.0, 0.7071, 0.0).unwrap();
        let mut f = Biquad::new(c, 1).unwrap();
        let mut x = [f32::NAN, f32::INFINITY, 1.0, 0.0, 0.0];
        f.process_interleaved(&mut x);
        assert!(x.iter().all(|v| v.is_finite()));
        assert!(Biquad::new(c, 0).is_err());
        assert!(Biquad::design(FilterKind::LowPass, R, 9, 100.0, 1.0, 0.0).is_err());
        assert!(Biquad::design(FilterKind::LowPass, R, 8, 100.0, 1.0, 0.0).is_ok());
    }

    #[test]
    fn filter_does_not_shift_pitch() {
        let mut f = Biquad::design(FilterKind::LowPass, R, 1, 5000.0, 0.7071, 0.0).unwrap();
        let mut x = sine(440.0, 16_384);
        f.process_interleaved(&mut x);
        let hz = dominant_frequency(&x[2000..2000 + 8192], R).unwrap();
        assert!((hz - 440.0).abs() < 2.0);
    }
}
