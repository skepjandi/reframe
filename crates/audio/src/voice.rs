//! Voice-changer presets: pitch shifts, ring modulation, band-limiting and echoes built from the
//! crate's own DSP blocks. Each preset renders offline and returns audio of the input's length
//! and format.

use crate::dsp::biquad::{Biquad, FilterKind};
use crate::dsp::delay::Delay;
use crate::dsp::reverb::{Reverb, ReverbParams};
use crate::dsp::{Chain, Processor, process_audio};
use crate::error::Result;
use crate::resample::Quality;
use crate::stretch::pitch_shift;
use crate::units::sane;
use reframe_frame::Audio;
use std::f64::consts::TAU;

/// The built-in voice effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VoicePreset {
    /// Up seven semitones.
    Chipmunk,
    /// Down five semitones.
    Deep,
    /// 50 Hz ring modulation plus a short comb: a classic robot.
    Robot,
    /// 300 ms feedback echo.
    Echo,
    /// 300-3400 Hz band-limit with mild saturation.
    Telephone,
    /// 500-3000 Hz band-limit with hard saturation.
    Megaphone,
    /// Large, dark reverb.
    Cave,
}

impl VoicePreset {
    pub const ALL: [VoicePreset; 7] = [
        VoicePreset::Chipmunk,
        VoicePreset::Deep,
        VoicePreset::Robot,
        VoicePreset::Echo,
        VoicePreset::Telephone,
        VoicePreset::Megaphone,
        VoicePreset::Cave,
    ];
}

/// Multiplies the signal by a sine (ring modulation).
struct RingMod {
    channels: usize,
    phase: f64,
    step: f64,
}

impl Processor for RingMod {
    fn process_interleaved(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(self.channels) {
            let m = self.phase.sin() as f32;
            self.phase = (self.phase + self.step) % TAU;
            frame.iter_mut().for_each(|s| *s = sane(*s) * m);
        }
    }
    fn reset(&mut self) {
        self.phase = 0.0;
    }
}

/// `tanh(drive * x) / tanh(drive)`: unity at full scale, soft saturation below.
struct Saturate {
    drive: f32,
    norm: f32,
}

impl Saturate {
    fn new(drive: f32) -> Saturate {
        Saturate {
            drive,
            norm: 1.0 / drive.tanh(),
        }
    }
}

impl Processor for Saturate {
    fn process_interleaved(&mut self, buf: &mut [f32]) {
        buf.iter_mut()
            .for_each(|s| *s = (sane(*s) * self.drive).tanh() * self.norm);
    }
    fn reset(&mut self) {}
}

fn filter(kind: FilterKind, rate: u32, ch: u16, freq: f32) -> Result<Box<dyn Processor>> {
    Ok(Box::new(Biquad::design(
        kind,
        rate,
        ch,
        freq,
        std::f32::consts::FRAC_1_SQRT_2,
        0.0,
    )?))
}

/// Apply `preset` to `audio`. Pitch presets use `Quality::Medium`.
pub fn apply_voice(audio: &Audio, preset: VoicePreset) -> Result<Audio> {
    let (rate, ch) = (audio.sample_rate(), audio.channels());
    let chain = |stages: Vec<Box<dyn Processor>>| process_audio(&mut Chain::new(stages), audio);
    match preset {
        VoicePreset::Chipmunk => pitch_shift(audio, 7.0, Quality::Medium),
        VoicePreset::Deep => pitch_shift(audio, -5.0, Quality::Medium),
        VoicePreset::Robot => chain(vec![
            Box::new(RingMod {
                channels: usize::from(ch),
                phase: 0.0,
                step: TAU * 50.0 / f64::from(rate),
            }),
            Box::new(Delay::new(rate, ch, 6.0, 0.5, 0.7)?),
        ]),
        VoicePreset::Echo => chain(vec![Box::new(Delay::new(rate, ch, 300.0, 0.4, 0.5)?)]),
        VoicePreset::Telephone => chain(vec![
            filter(FilterKind::HighPass, rate, ch, 300.0)?,
            filter(FilterKind::LowPass, rate, ch, 3400.0)?,
            Box::new(Saturate::new(2.0)),
        ]),
        VoicePreset::Megaphone => chain(vec![
            filter(FilterKind::HighPass, rate, ch, 500.0)?,
            filter(FilterKind::LowPass, rate, ch, 3000.0)?,
            Box::new(Saturate::new(6.0)),
        ]),
        VoicePreset::Cave => chain(vec![Box::new(Reverb::new(
            rate,
            ch,
            ReverbParams {
                room_size: 0.95,
                damping: 0.7,
                wet: 0.5,
                dry: 0.5,
                width: 1.0,
            },
        )?)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fft::dominant_frequency;
    use std::f64::consts::PI;

    fn sine(freq: f64, secs: f64, ch: u16) -> Audio {
        let n = (secs * 48_000.0) as usize;
        let mut s = Vec::new();
        for i in 0..n {
            let v = (0.5 * (2.0 * PI * freq * i as f64 / 48_000.0).sin()) as f32;
            (0..ch).for_each(|_| s.push(v));
        }
        Audio::from_interleaved(48_000, ch, s).unwrap()
    }

    fn rms(a: &Audio) -> f64 {
        let s = a.samples();
        (s.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / s.len() as f64).sqrt()
    }

    #[test]
    fn every_preset_keeps_format_and_stays_finite() {
        for ch in [1u16, 2] {
            let a = sine(440.0, 1.0, ch);
            for p in VoicePreset::ALL {
                let out = apply_voice(&a, p).unwrap();
                assert_eq!(
                    (out.sample_rate(), out.channels(), out.frames()),
                    (48_000, ch, a.frames()),
                    "{p:?}"
                );
                assert!(out.samples().iter().all(|v| v.is_finite()), "{p:?}");
                assert!(rms(&out) > 0.01, "{p:?} is silent");
            }
        }
    }

    #[test]
    fn pitch_presets_move_the_pitch() {
        let a = sine(440.0, 2.0, 1);
        let mid = |o: &Audio| o.samples()[24_000..72_000].to_vec();
        let up = dominant_frequency(
            &mid(&apply_voice(&a, VoicePreset::Chipmunk).unwrap()),
            48_000,
        )
        .unwrap();
        assert!((up - 440.0 * 2f64.powf(7.0 / 12.0)).abs() < 8.0, "{up}");
        let down =
            dominant_frequency(&mid(&apply_voice(&a, VoicePreset::Deep).unwrap()), 48_000).unwrap();
        assert!(
            (down - 440.0 * 2f64.powf(-5.0 / 12.0)).abs() < 8.0,
            "{down}"
        );
    }

    #[test]
    fn telephone_and_megaphone_cut_out_of_band_tones() {
        let low = sine(60.0, 1.0, 1);
        let mid = sine(1000.0, 1.0, 1);
        for p in [VoicePreset::Telephone, VoicePreset::Megaphone] {
            assert!(
                rms(&apply_voice(&low, p).unwrap()) < 0.3 * rms(&apply_voice(&mid, p).unwrap()),
                "{p:?}"
            );
        }
    }

    #[test]
    fn robot_modulates_and_echo_repeats() {
        let a = sine(1000.0, 1.0, 1);
        let robot = apply_voice(&a, VoicePreset::Robot).unwrap();
        // 1 kHz x 50 Hz ring mod puts energy at 950 / 1050 Hz, not 1000 Hz.
        let f = dominant_frequency(&robot.samples()[4000..36_000], 48_000).unwrap();
        assert!(
            (f - 1000.0).abs() > 20.0 && (f - 1000.0).abs() < 80.0,
            "{f}"
        );
        // A click is repeated 300 ms later at 0.5 of its level.
        let mut s = vec![0.0f32; 48_000];
        s[100] = 1.0;
        let click = Audio::from_interleaved(48_000, 1, s).unwrap();
        let echo = apply_voice(&click, VoicePreset::Echo).unwrap();
        assert!((echo.samples()[100] - 1.0).abs() < 1e-6);
        assert!((echo.samples()[100 + 14_400] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn cave_has_a_long_tail() {
        let mut s = vec![0.0f32; 96_000];
        s[0] = 1.0;
        let out = apply_voice(
            &Audio::from_interleaved(48_000, 1, s).unwrap(),
            VoicePreset::Cave,
        )
        .unwrap();
        let tail: f64 = out.samples()[48_000..]
            .iter()
            .map(|&v| f64::from(v).abs())
            .sum();
        assert!(tail > 0.01, "{tail}");
    }

    #[test]
    fn empty_and_hostile_input() {
        let empty = Audio::silence(48_000, 1, 0).unwrap();
        let junk = Audio::from_interleaved(
            48_000,
            1,
            [f32::NAN, f32::INFINITY, 1e30, -1e30].repeat(300),
        )
        .unwrap();
        for p in VoicePreset::ALL {
            assert_eq!(apply_voice(&empty, p).unwrap().frames(), 0, "{p:?}");
            assert!(
                apply_voice(&junk, p)
                    .unwrap()
                    .samples()
                    .iter()
                    .all(|v| v.is_finite()),
                "{p:?}"
            );
        }
    }
}
