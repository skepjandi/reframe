//! Deterministic generators shared by unit tests.

use crate::gray::Gray;
use crate::motion::Similarity;
use reframe_frame::{Audio, Frame};

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `[0, 1)`.
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniform in `[-1, 1)`.
    pub fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

/// Smooth, high-contrast random texture in 0..255 (blurred noise, stretched to full range).
pub fn texture(w: usize, h: usize, seed: u64, sigma: f32) -> Gray {
    let mut rng = Rng::new(seed);
    let noise: Vec<f32> = (0..w * h).map(|_| rng.unit()).collect();
    let g = Gray::from_vec(w, h, noise).unwrap().blur(sigma);
    let lo = g.data().iter().copied().fold(f32::MAX, f32::min);
    let hi = g.data().iter().copied().fold(f32::MIN, f32::max);
    let data = g
        .data()
        .iter()
        .map(|v| (v - lo) / (hi - lo).max(1e-9) * 255.0)
        .collect();
    Gray::from_vec(w, h, data).unwrap()
}

pub fn gray_to_frame(g: &Gray) -> Frame {
    let mut data = Vec::with_capacity(g.width() * g.height() * 4);
    for &v in g.data() {
        let b = v.round().clamp(0.0, 255.0) as u8;
        data.extend_from_slice(&[b, b, b, 255]);
    }
    Frame::from_rgba(g.width() as u32, g.height() as u32, data).unwrap()
}

/// The `w` x `h` window of `big` whose top-left is at the (sub-pixel) offset `(ox, oy)`.
pub fn view(big: &Gray, ox: f32, oy: f32, w: usize, h: usize) -> Gray {
    let mut data = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            data.push(big.sample(x as f32 + ox, y as f32 + oy));
        }
    }
    Gray::from_vec(w, h, data).unwrap()
}

pub fn psnr(a: &Gray, b: &Gray) -> f64 {
    let mse: f64 = a
        .data()
        .iter()
        .zip(b.data())
        .map(|(x, y)| f64::from(x - y).powi(2))
        .sum::<f64>()
        / a.data().len() as f64;
    if mse < 1e-12 {
        return 200.0;
    }
    10.0 * (255.0f64 * 255.0 / mse).log10()
}

pub fn mono(sample_rate: u32, samples: Vec<f32>) -> Audio {
    Audio::from_interleaved(sample_rate, 1, samples).unwrap()
}

/// Root-mean-square of a slice.
pub fn rms(x: &[f32]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

/// Signal-to-error ratio in dB of `x` against `clean`.
pub fn snr_db(clean: &[f32], x: &[f32]) -> f64 {
    let sig: f64 = clean.iter().map(|&v| f64::from(v).powi(2)).sum();
    let err: f64 = clean
        .iter()
        .zip(x)
        .map(|(&c, &v)| f64::from(c - v).powi(2))
        .sum();
    10.0 * (sig / err.max(1e-30)).log10()
}

/// Samples `big` through `pose` (output coordinates to `big` coordinates) into a `w` x `h` frame.
pub fn render(big: &Gray, pose: Similarity, w: usize, h: usize) -> Frame {
    let mut data = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = pose.apply(x as f64, y as f64);
            data.push(big.sample(sx as f32, sy as f32));
        }
    }
    gray_to_frame(&Gray::from_vec(w, h, data).unwrap())
}
