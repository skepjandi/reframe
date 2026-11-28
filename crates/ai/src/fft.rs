//! In-house radix-2 FFT and short-time spectra.
//!
//! `rustfft` 6.4.1 (MIT/Apache-2.0, 12.6M downloads in 90 days) was evaluated and rejected
//! because its last release is 2025-09-18, outside the 12-month freshness rule. Every size used
//! here is a power of two, so a table-driven radix-2 transform is all that is needed.

use crate::error::AiError;
use rayon::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Complex {
    pub re: f64,
    pub im: f64,
}

impl Complex {
    pub fn new(re: f64, im: f64) -> Complex {
        Complex { re, im }
    }

    pub fn norm(self) -> f64 {
        self.re.hypot(self.im)
    }

    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }

    fn mul(self, o: Complex) -> Complex {
        Complex::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
}

#[derive(Debug, Clone)]
pub struct Fft {
    n: usize,
    twiddles: Vec<Complex>,
    reversed: Vec<usize>,
}

impl Fft {
    pub fn new(n: usize) -> Result<Fft, AiError> {
        if n < 2 || !n.is_power_of_two() {
            return Err(AiError::BadFftSize(n));
        }
        let bits = n.trailing_zeros();
        let reversed = (0..n)
            .map(|i| i.reverse_bits() >> (usize::BITS - bits))
            .collect();
        let twiddles = (0..n / 2)
            .map(|k| {
                let a = -2.0 * std::f64::consts::PI * k as f64 / n as f64;
                Complex::new(a.cos(), a.sin())
            })
            .collect();
        Ok(Fft {
            n,
            twiddles,
            reversed,
        })
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn forward(&self, buf: &mut [Complex]) -> Result<(), AiError> {
        self.run(buf, false)
    }

    /// Inverse transform including the `1/n` scale.
    pub fn inverse(&self, buf: &mut [Complex]) -> Result<(), AiError> {
        self.run(buf, true)?;
        let s = 1.0 / self.n as f64;
        buf.iter_mut().for_each(|c| {
            c.re *= s;
            c.im *= s;
        });
        Ok(())
    }

    fn run(&self, buf: &mut [Complex], inverse: bool) -> Result<(), AiError> {
        if buf.len() != self.n {
            return Err(AiError::BadFftSize(buf.len()));
        }
        for i in 0..self.n {
            let j = self.reversed[i];
            if j > i {
                buf.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= self.n {
            let step = self.n / len;
            for start in (0..self.n).step_by(len) {
                for k in 0..len / 2 {
                    let mut w = self.twiddles[k * step];
                    if inverse {
                        w.im = -w.im;
                    }
                    let a = buf[start + k];
                    let b = buf[start + k + len / 2].mul(w);
                    buf[start + k] = Complex::new(a.re + b.re, a.im + b.im);
                    buf[start + k + len / 2] = Complex::new(a.re - b.re, a.im - b.im);
                }
            }
            len <<= 1;
        }
        Ok(())
    }
}

/// In-place 2-D transform of a row-major `w` x `h` array (both powers of two).
pub fn fft2d(data: &mut [Complex], w: usize, h: usize, inverse: bool) -> Result<(), AiError> {
    if data.len() != w * h {
        return Err(AiError::BadBuffer {
            w,
            h,
            got: data.len(),
        });
    }
    let row = Fft::new(w)?;
    let col = Fft::new(h)?;
    for r in 0..h {
        let slice = &mut data[r * w..(r + 1) * w];
        if inverse {
            row.inverse(slice)?;
        } else {
            row.forward(slice)?;
        }
    }
    let mut column = vec![Complex::default(); h];
    for c in 0..w {
        for r in 0..h {
            column[r] = data[r * w + c];
        }
        if inverse {
            col.inverse(&mut column)?;
        } else {
            col.forward(&mut column)?;
        }
        for r in 0..h {
            data[r * w + c] = column[r];
        }
    }
    Ok(())
}

pub fn hann(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos())
        .collect()
}

/// Short-time Fourier transform with frames centred on `i * hop` (zero padded at both ends).
#[derive(Debug, Clone)]
pub struct Stft {
    fft: Fft,
    window: Vec<f64>,
    hop: usize,
}

impl Stft {
    pub fn new(size: usize, hop: usize, window: Vec<f64>) -> Result<Stft, AiError> {
        if hop == 0 || hop > size || window.len() != size {
            return Err(AiError::InvalidParameter("hop"));
        }
        Ok(Stft {
            fft: Fft::new(size)?,
            window,
            hop,
        })
    }

    pub fn hann(size: usize, hop: usize) -> Result<Stft, AiError> {
        Stft::new(size, hop, hann(size))
    }

    pub fn size(&self) -> usize {
        self.fft.len()
    }

    pub fn hop(&self) -> usize {
        self.hop
    }

    pub fn window(&self) -> &[f64] {
        &self.window
    }

    pub fn frame_count(&self, len: usize) -> usize {
        1 + len / self.hop
    }

    /// The full complex spectrum (`size` bins) of every frame.
    pub fn analyze(&self, x: &[f32]) -> Vec<Vec<Complex>> {
        let n = self.size();
        (0..self.frame_count(x.len()))
            .into_par_iter()
            .map(|f| {
                let centre = (f * self.hop) as isize;
                let start = centre - (n / 2) as isize;
                let mut buf: Vec<Complex> = (0..n)
                    .map(|i| {
                        let idx = start + i as isize;
                        let v = if idx >= 0 && (idx as usize) < x.len() {
                            f64::from(x[idx as usize])
                        } else {
                            0.0
                        };
                        Complex::new(v * self.window[i], 0.0)
                    })
                    .collect();
                // The length equals `n` by construction, so the transform cannot fail.
                let _ = self.fft.forward(&mut buf);
                buf
            })
            .collect()
    }

    /// Magnitudes of bins `0..=size/2` for every frame.
    pub fn magnitudes(&self, x: &[f32]) -> Vec<Vec<f32>> {
        let half = self.size() / 2;
        self.analyze(x)
            .into_iter()
            .map(|s| s[..=half].iter().map(|c| c.norm() as f32).collect())
            .collect()
    }

    /// Weighted overlap-add resynthesis of `len` samples from (possibly modified) spectra.
    pub fn synthesize(&self, frames: &[Vec<Complex>], len: usize) -> Vec<f32> {
        let n = self.size();
        let mut out = vec![0.0f64; len];
        let mut norm = vec![0.0f64; len];
        for (f, spec) in frames.iter().enumerate() {
            let mut buf = spec.clone();
            if self.fft.inverse(&mut buf).is_err() {
                continue;
            }
            let start = (f * self.hop) as isize - (n / 2) as isize;
            for i in 0..n {
                let idx = start + i as isize;
                if idx >= 0 && (idx as usize) < len {
                    out[idx as usize] += buf[i].re * self.window[i];
                    norm[idx as usize] += self.window[i] * self.window[i];
                }
            }
        }
        out.iter()
            .zip(&norm)
            .map(|(&o, &w)| if w > 1e-9 { (o / w) as f32 } else { 0.0 })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_sizes() {
        assert!(Fft::new(0).is_err());
        assert!(Fft::new(1).is_err());
        assert!(Fft::new(12).is_err());
        let f = Fft::new(8).unwrap();
        assert_eq!(f.len(), 8);
        assert!(!f.is_empty());
        assert!(f.forward(&mut [Complex::default(); 4]).is_err());
    }

    #[test]
    fn matches_naive_dft() {
        let n = 16;
        let x: Vec<Complex> = (0..n)
            .map(|i| {
                Complex::new(
                    (i as f64 * 0.7).sin() + 0.1 * i as f64,
                    (i as f64 * 0.3).cos(),
                )
            })
            .collect();
        let mut y = x.clone();
        Fft::new(n).unwrap().forward(&mut y).unwrap();
        for k in 0..n {
            let mut acc = Complex::default();
            for (t, v) in x.iter().enumerate() {
                let a = -2.0 * std::f64::consts::PI * (k * t) as f64 / n as f64;
                let p = v.mul(Complex::new(a.cos(), a.sin()));
                acc = Complex::new(acc.re + p.re, acc.im + p.im);
            }
            assert!((acc.re - y[k].re).abs() < 1e-9 && (acc.im - y[k].im).abs() < 1e-9);
        }
    }

    #[test]
    fn round_trip_and_sine_peak() {
        let n = 64;
        let mut x: Vec<Complex> = (0..n)
            .map(|i| {
                Complex::new(
                    (2.0 * std::f64::consts::PI * 5.0 * i as f64 / n as f64).sin(),
                    0.0,
                )
            })
            .collect();
        let orig = x.clone();
        let f = Fft::new(n).unwrap();
        f.forward(&mut x).unwrap();
        let peak = (0..n / 2)
            .max_by(|&a, &b| x[a].norm().total_cmp(&x[b].norm()))
            .unwrap();
        assert_eq!(peak, 5);
        assert!((x[5].norm() - n as f64 / 2.0).abs() < 1e-9);
        assert!((x[5].arg() + std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        f.inverse(&mut x).unwrap();
        for (a, b) in x.iter().zip(&orig) {
            assert!((a.re - b.re).abs() < 1e-12 && a.im.abs() < 1e-12);
        }
    }

    #[test]
    fn fft2d_round_trip_and_errors() {
        let (w, h) = (8, 4);
        let orig: Vec<Complex> = (0..w * h)
            .map(|i| Complex::new((i * i % 7) as f64, 0.0))
            .collect();
        let mut d = orig.clone();
        fft2d(&mut d, w, h, false).unwrap();
        assert!((d[0].re - orig.iter().map(|c| c.re).sum::<f64>()).abs() < 1e-9);
        fft2d(&mut d, w, h, true).unwrap();
        for (a, b) in d.iter().zip(&orig) {
            assert!((a.re - b.re).abs() < 1e-9);
        }
        assert!(fft2d(&mut d, w, 3, false).is_err());
        assert!(fft2d(&mut d[..5], 5, 1, false).is_err());
    }

    #[test]
    fn stft_validation_and_frames() {
        assert!(Stft::hann(8, 0).is_err());
        assert!(Stft::hann(8, 16).is_err());
        assert!(Stft::new(8, 4, vec![1.0; 4]).is_err());
        assert!(Stft::hann(7, 4).is_err());
        let s = Stft::hann(8, 4).unwrap();
        assert_eq!((s.size(), s.hop(), s.window().len()), (8, 4, 8));
        assert_eq!(s.frame_count(0), 1);
        assert_eq!(s.frame_count(10), 3);
        assert_eq!(s.magnitudes(&[]).len(), 1);
    }

    #[test]
    fn stft_peak_bin_and_reconstruction() {
        let sr = 8000.0;
        let x: Vec<f32> = (0..4096)
            .map(|i| (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / sr).sin() as f32)
            .collect();
        let s = Stft::hann(256, 64).unwrap();
        let mags = s.magnitudes(&x);
        let mid = &mags[mags.len() / 2];
        let peak = (0..mid.len())
            .max_by(|&a, &b| mid[a].total_cmp(&mid[b]))
            .unwrap();
        assert_eq!(peak, 32);
        let y = s.synthesize(&s.analyze(&x), x.len());
        let err = x
            .iter()
            .zip(&y)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-4, "reconstruction error {err}");
    }
}
