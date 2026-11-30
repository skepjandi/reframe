//! A small in-house radix-2 FFT. It exists because the usual FFT crate fails the project's
//! 12-month release rule; everything here is double precision and allocation-free per call.

use crate::error::{Result, invalid};
use std::f64::consts::PI;

/// Largest transform size accepted (2^24 points).
pub const MAX_FFT: usize = 1 << 24;

#[derive(Debug, Clone)]
pub struct Fft {
    n: usize,
    cos: Vec<f64>,
    sin: Vec<f64>,
    rev: Vec<u32>,
}

impl Fft {
    pub fn new(n: usize) -> Result<Fft> {
        if n == 0 || !n.is_power_of_two() || n > MAX_FFT {
            return Err(invalid("fft_size", "must be a power of two, 1 to 2^24"));
        }
        let bits = n.trailing_zeros();
        let rev = (0..n)
            .map(|i| {
                if bits == 0 {
                    0
                } else {
                    (i as u32).reverse_bits() >> (32 - bits)
                }
            })
            .collect();
        let cos = (0..n / 2)
            .map(|k| (2.0 * PI * k as f64 / n as f64).cos())
            .collect();
        let sin = (0..n / 2)
            .map(|k| (2.0 * PI * k as f64 / n as f64).sin())
            .collect();
        Ok(Fft { n, cos, sin, rev })
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    fn run(&self, re: &mut [f64], im: &mut [f64], inverse: bool) -> Result<()> {
        if re.len() != self.n || im.len() != self.n {
            return Err(invalid("buffer", "length must equal the FFT size"));
        }
        for (i, &rev) in self.rev.iter().enumerate() {
            let j = rev as usize;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sign = if inverse { 1.0 } else { -1.0 };
        let mut len = 2;
        while len <= self.n {
            let half = len / 2;
            let step = self.n / len;
            for start in (0..self.n).step_by(len) {
                for k in 0..half {
                    let wr = self.cos[k * step];
                    let wi = sign * self.sin[k * step];
                    let a = start + k;
                    let b = a + half;
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len <<= 1;
        }
        Ok(())
    }

    /// In-place forward transform (`e^{-i...}`), unnormalized.
    pub fn forward(&self, re: &mut [f64], im: &mut [f64]) -> Result<()> {
        self.run(re, im, false)
    }

    /// In-place inverse transform, scaled by `1/n` so `inverse(forward(x)) == x`.
    pub fn inverse(&self, re: &mut [f64], im: &mut [f64]) -> Result<()> {
        self.run(re, im, true)?;
        let s = 1.0 / self.n as f64;
        re.iter_mut().for_each(|v| *v *= s);
        im.iter_mut().for_each(|v| *v *= s);
        Ok(())
    }
}

/// Periodic Hann window of length `n`.
pub fn hann(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())
        .collect()
}

/// Frequency (Hz) of the strongest spectral peak of `samples` (mono), found with a Hann-windowed
/// FFT and parabolic interpolation. Used by the tests to measure pitch and by callers that need a
/// quick tuner. `None` for fewer than 4 samples, a silent signal or a non-positive rate.
pub fn dominant_frequency(samples: &[f32], sample_rate: u32) -> Option<f64> {
    if samples.len() < 4 || sample_rate == 0 {
        return None;
    }
    let n = samples.len().next_power_of_two().min(MAX_FFT);
    let n = if n > samples.len() { n / 2 } else { n }.max(4);
    let fft = Fft::new(n).ok()?;
    let w = hann(n);
    let mut re: Vec<f64> = samples[..n]
        .iter()
        .zip(&w)
        .map(|(&s, &w)| f64::from(if s.is_finite() { s } else { 0.0 }) * w)
        .collect();
    let mut im = vec![0.0; n];
    fft.forward(&mut re, &mut im).ok()?;
    let mag: Vec<f64> = (0..=n / 2).map(|k| re[k].hypot(im[k])).collect();
    let (peak, &max) = mag
        .iter()
        .enumerate()
        .skip(1)
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    if max <= 1e-12 {
        return None;
    }
    let delta = if peak > 0 && peak + 1 < mag.len() {
        let (a, b, c) = (
            mag[peak - 1].max(1e-30).ln(),
            mag[peak].max(1e-30).ln(),
            mag[peak + 1].max(1e-30).ln(),
        );
        let denom = a - 2.0 * b + c;
        if denom.abs() < 1e-12 {
            0.0
        } else {
            0.5 * (a - c) / denom
        }
    } else {
        0.0
    };
    Some((peak as f64 + delta) * f64::from(sample_rate) / n as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_sizes() {
        assert!(Fft::new(0).is_err());
        assert!(Fft::new(3).is_err());
        assert!(Fft::new(MAX_FFT * 2).is_err());
        assert_eq!(Fft::new(1).unwrap().len(), 1);
        assert!(!Fft::new(2).unwrap().is_empty());
    }

    #[test]
    fn rejects_wrong_buffer_length() {
        let f = Fft::new(8).unwrap();
        assert!(f.forward(&mut [0.0; 4], &mut [0.0; 8]).is_err());
        assert!(f.inverse(&mut [0.0; 8], &mut [0.0; 4]).is_err());
    }

    #[test]
    fn impulse_has_flat_spectrum_and_dc_is_a_bin() {
        let f = Fft::new(16).unwrap();
        let mut re = vec![0.0; 16];
        let mut im = vec![0.0; 16];
        re[0] = 1.0;
        f.forward(&mut re, &mut im).unwrap();
        assert!(re.iter().all(|v| (v - 1.0).abs() < 1e-12));
        assert!(im.iter().all(|v| v.abs() < 1e-12));
        let mut re = vec![1.0; 16];
        let mut im = vec![0.0; 16];
        f.forward(&mut re, &mut im).unwrap();
        assert!((re[0] - 16.0).abs() < 1e-12);
        assert!(re[1..].iter().all(|v| v.abs() < 1e-12));
    }

    #[test]
    fn matches_naive_dft() {
        let n = 32;
        let x: Vec<f64> = (0..n).map(|i| ((i * 7 % 11) as f64) - 5.0).collect();
        let f = Fft::new(n).unwrap();
        let mut re = x.clone();
        let mut im = vec![0.0; n];
        f.forward(&mut re, &mut im).unwrap();
        for k in 0..n {
            let (mut sr, mut si) = (0.0, 0.0);
            for (t, v) in x.iter().enumerate() {
                let a = -2.0 * PI * (k * t) as f64 / n as f64;
                sr += v * a.cos();
                si += v * a.sin();
            }
            assert!((re[k] - sr).abs() < 1e-9 && (im[k] - si).abs() < 1e-9);
        }
    }

    #[test]
    fn inverse_round_trips() {
        let f = Fft::new(64).unwrap();
        let x: Vec<f64> = (0..64).map(|i| (i as f64 * 0.37).sin()).collect();
        let mut re = x.clone();
        let mut im = vec![0.0; 64];
        f.forward(&mut re, &mut im).unwrap();
        f.inverse(&mut re, &mut im).unwrap();
        for (a, b) in re.iter().zip(&x) {
            assert!((a - b).abs() < 1e-12);
        }
    }

    #[test]
    fn dominant_frequency_finds_sine() {
        let rate = 48_000;
        let s: Vec<f32> = (0..8192)
            .map(|i| {
                (2.0 * std::f64::consts::PI * 1234.5 * i as f64 / f64::from(rate)).sin() as f32
            })
            .collect();
        let f = dominant_frequency(&s, rate).unwrap();
        assert!((f - 1234.5).abs() < 1.0, "{f}");
    }

    #[test]
    fn dominant_frequency_edge_cases() {
        assert_eq!(dominant_frequency(&[0.0; 3], 48_000), None);
        assert_eq!(dominant_frequency(&[0.0; 1024], 48_000), None);
        assert_eq!(dominant_frequency(&[1.0; 64], 0), None);
        assert_eq!(dominant_frequency(&[f32::NAN; 64], 48_000), None);
        // A non power-of-two length uses the largest power of two that fits.
        let s: Vec<f32> = (0..1500).map(|i| (i as f32 * 0.2).sin()).collect();
        assert!(dominant_frequency(&s, 48_000).is_some());
        // Peak in the very first non-DC bin has no left/right neighbour to interpolate with.
        assert!(dominant_frequency(&[1.0, -1.0, 1.0, -1.0], 48_000).is_some());
    }

    #[test]
    fn hann_is_periodic() {
        let w = hann(8);
        assert_eq!(w[0], 0.0);
        assert!((w[4] - 1.0).abs() < 1e-12);
        assert!((w[1] - w[7]).abs() < 1e-12);
    }
}
