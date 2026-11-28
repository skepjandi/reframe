//! Parametric equalizer: a cascade of biquad bands, plus presets.

use super::Processor;
use super::biquad::{Biquad, BiquadCoeffs, FilterKind};
use crate::error::Result;

/// One EQ band.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub kind: FilterKind,
    pub freq: f32,
    pub q: f32,
    pub gain_db: f32,
}

impl Band {
    pub const fn new(kind: FilterKind, freq: f32, q: f32, gain_db: f32) -> Band {
        Band {
            kind,
            freq,
            q,
            gain_db,
        }
    }
}

/// Ready-made band sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EqPreset {
    Flat,
    /// High-pass at 80 Hz, a little low-mid cut and presence lift for speech.
    VoiceClarity,
    BassBoost,
    TrebleBoost,
    /// "Smile" curve: lifted lows and highs.
    Smile,
    /// Warm: gentle low shelf up, highs rolled off.
    Warm,
}

impl EqPreset {
    pub fn bands(self) -> Vec<Band> {
        use FilterKind::*;
        match self {
            EqPreset::Flat => vec![],
            EqPreset::VoiceClarity => vec![
                Band::new(HighPass, 80.0, std::f32::consts::FRAC_1_SQRT_2, 0.0),
                Band::new(Peaking, 300.0, 1.0, -2.0),
                Band::new(Peaking, 3500.0, 1.0, 3.0),
                Band::new(HighShelf, 9000.0, std::f32::consts::FRAC_1_SQRT_2, 1.5),
            ],
            EqPreset::BassBoost => vec![Band::new(
                LowShelf,
                120.0,
                std::f32::consts::FRAC_1_SQRT_2,
                6.0,
            )],
            EqPreset::TrebleBoost => vec![Band::new(
                HighShelf,
                6000.0,
                std::f32::consts::FRAC_1_SQRT_2,
                6.0,
            )],
            EqPreset::Smile => vec![
                Band::new(LowShelf, 100.0, std::f32::consts::FRAC_1_SQRT_2, 4.0),
                Band::new(HighShelf, 8000.0, std::f32::consts::FRAC_1_SQRT_2, 4.0),
            ],
            EqPreset::Warm => vec![
                Band::new(LowShelf, 200.0, std::f32::consts::FRAC_1_SQRT_2, 3.0),
                Band::new(HighShelf, 7000.0, std::f32::consts::FRAC_1_SQRT_2, -4.0),
            ],
        }
    }
}

/// Cascade of bands at one sample rate.
#[derive(Debug, Clone)]
pub struct Eq {
    sample_rate: u32,
    bands: Vec<Biquad>,
}

impl Eq {
    pub fn new(sample_rate: u32, channels: u16, bands: &[Band]) -> Result<Eq> {
        let bands = bands
            .iter()
            .map(|b| Biquad::design(b.kind, sample_rate, channels, b.freq, b.q, b.gain_db))
            .collect::<Result<Vec<_>>>()?;
        Ok(Eq { sample_rate, bands })
    }

    pub fn preset(sample_rate: u32, channels: u16, preset: EqPreset) -> Result<Eq> {
        Eq::new(sample_rate, channels, &preset.bands())
    }

    /// Combined magnitude response in dB at `freq` Hz (sum of the band responses in dB).
    pub fn response_db(&self, freq: f64) -> f64 {
        self.bands
            .iter()
            .map(|b| BiquadCoeffs::magnitude_db(&b.coeffs(), freq, self.sample_rate))
            .sum()
    }
}

impl Processor for Eq {
    fn process_interleaved(&mut self, buf: &mut [f32]) {
        for b in &mut self.bands {
            b.process_interleaved(buf);
        }
    }

    fn reset(&mut self) {
        self.bands.iter_mut().for_each(|b| b.reset());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: u32 = 48_000;

    #[test]
    fn flat_is_identity() {
        let mut e = Eq::preset(R, 2, EqPreset::Flat).unwrap();
        let mut x = [0.1, 0.2, 0.3, 0.4];
        e.process_interleaved(&mut x);
        assert_eq!(x, [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(e.response_db(1000.0), 0.0);
    }

    #[test]
    fn presets_have_expected_shape() {
        let bass = Eq::preset(R, 1, EqPreset::BassBoost).unwrap();
        assert!((bass.response_db(20.0) - 6.0).abs() < 0.3);
        assert!(bass.response_db(10_000.0).abs() < 0.1);
        let treble = Eq::preset(R, 1, EqPreset::TrebleBoost).unwrap();
        assert!((treble.response_db(20_000.0) - 6.0).abs() < 0.5);
        let voice = Eq::preset(R, 1, EqPreset::VoiceClarity).unwrap();
        assert!(voice.response_db(30.0) < -12.0);
        assert!(voice.response_db(3500.0) > 2.0);
        let smile = Eq::preset(R, 1, EqPreset::Smile).unwrap();
        assert!(smile.response_db(30.0) > 3.0 && smile.response_db(15_000.0) > 3.0);
        assert!(smile.response_db(1000.0).abs() < 0.5);
        let warm = Eq::preset(R, 1, EqPreset::Warm).unwrap();
        assert!(warm.response_db(50.0) > 2.0 && warm.response_db(15_000.0) < -3.0);
    }

    #[test]
    fn bad_band_is_an_error() {
        let bad = Band::new(FilterKind::Peaking, 0.0, 1.0, 0.0);
        assert!(Eq::new(R, 1, &[bad]).is_err());
        assert!(Eq::preset(R, 0, EqPreset::BassBoost).is_err());
    }

    #[test]
    fn processing_follows_response_and_resets() {
        let mut e = Eq::new(R, 1, &[Band::new(FilterKind::Peaking, 1000.0, 1.0, 12.0)]).unwrap();
        let mut x: Vec<f32> = (0..20_000)
            .map(|i| (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / 48_000.0).sin() as f32 * 0.1)
            .collect();
        e.process_interleaved(&mut x);
        let peak = x[10_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.1 * 10f32.powf(12.0 / 20.0)).abs() < 0.01);
        e.reset();
        let mut z = [0.0; 8];
        e.process_interleaved(&mut z);
        assert_eq!(z, [0.0; 8]);
    }
}
