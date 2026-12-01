//! Classical center-channel vocal processing: mid/side extraction, **not** a learned
//! source separator.
//!
//! On a stereo mix the mid channel `M = (L + R) / 2` holds everything panned to the
//! center — on a typical pop or karaoke mix that is the lead vocals — while the side
//! channel `S = (L - R) / 2` holds everything panned off-center. [`isolate_vocals`]
//! keeps the mid, [`remove_vocals`] keeps the side. There is no model: vocals panned
//! off-center survive removal, instruments panned dead center are removed with the
//! vocals, and reverb shared between the channels bleeds into both results.

use crate::error::{AudioError, Result};
use reframe_frame::Audio;

/// Splits a stereo signal into its mid and side channels.
fn mid_side(audio: &Audio) -> Result<(Vec<f32>, Vec<f32>)> {
    if audio.channels() != 2 {
        return Err(AudioError::UnsupportedChannels {
            from: audio.channels(),
            to: audio.channels(),
        });
    }
    let mut mid = Vec::with_capacity(audio.frames());
    let mut side = Vec::with_capacity(audio.frames());
    for f in audio.samples().as_chunks::<2>().0 {
        mid.push((f[0] + f[1]) * 0.5);
        side.push((f[0] - f[1]) * 0.5);
    }
    Ok((mid, side))
}

/// Keeps the center of the stereo image (the vocals, on a typical mix) and drops the
/// sides. A mono input is entirely center-panned and passes through unchanged.
pub fn isolate_vocals(audio: &Audio) -> Result<Audio> {
    match audio.channels() {
        1 => Ok(Audio::from_interleaved(
            audio.sample_rate(),
            1,
            audio.samples().to_vec(),
        )?),
        2 => {
            let (mid, _) = mid_side(audio)?;
            let stereo = mid.iter().flat_map(|&m| [m, m]).collect::<Vec<f32>>();
            Audio::from_interleaved(audio.sample_rate(), 2, stereo).map_err(AudioError::from)
        }
        other => Err(AudioError::UnsupportedChannels {
            from: other,
            to: other,
        }),
    }
}

/// Removes the center of the stereo image and keeps the sides, antiphase between the
/// channels (L = S, R = -S) so they still image where the removed content sat. A mono
/// input is entirely center-panned and becomes silence.
pub fn remove_vocals(audio: &Audio) -> Result<Audio> {
    match audio.channels() {
        1 => Ok(Audio::from_interleaved(
            audio.sample_rate(),
            1,
            vec![0.0; audio.samples().len()],
        )?),
        2 => {
            let (_, side) = mid_side(audio)?;
            let stereo = side.iter().flat_map(|&s| [s, -s]).collect::<Vec<f32>>();
            Audio::from_interleaved(audio.sample_rate(), 2, stereo).map_err(AudioError::from)
        }
        other => Err(AudioError::UnsupportedChannels {
            from: other,
            to: other,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo(l: f32, r: f32, frames: usize) -> Audio {
        let s = (0..frames).flat_map(|_| [l, r]).collect::<Vec<f32>>();
        Audio::from_interleaved(48_000, 2, s).unwrap()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    #[test]
    fn isolate_keeps_only_the_center() {
        // Left 0.8 + right 0.4: the center is 0.6 on both channels.
        let out = isolate_vocals(&stereo(0.8, 0.4, 100)).unwrap();
        assert_eq!((out.sample_rate(), out.channels()), (48_000, 2));
        assert!((peak(&out.samples()[..2]) - 0.6).abs() < 1e-6);
        assert!(
            out.samples()
                .as_chunks::<2>()
                .0
                .iter()
                .all(|f| (f[0] - 0.6).abs() < 1e-6 && (f[1] - 0.6).abs() < 1e-6)
        );
    }

    #[test]
    fn remove_keeps_only_the_sides_in_antiphase() {
        let out = remove_vocals(&stereo(0.8, 0.4, 100)).unwrap();
        assert!(
            out.samples()
                .as_chunks::<2>()
                .0
                .iter()
                .all(|f| (f[0] - 0.2).abs() < 1e-6 && (f[1] + 0.2).abs() < 1e-6),
            "L = (L-R)/2, R = -(L-R)/2"
        );
    }

    #[test]
    fn a_centered_signal_vanishes_in_remove_and_survives_isolate() {
        let centered = stereo(0.5, 0.5, 64);
        assert_eq!(peak(isolate_vocals(&centered).unwrap().samples()), 0.5);
        assert_eq!(peak(remove_vocals(&centered).unwrap().samples()), 0.0);

        // Antiphase content is pure side: kept by remove, dropped by isolate.
        let antiphase = stereo(0.5, -0.5, 64);
        assert_eq!(peak(remove_vocals(&antiphase).unwrap().samples()), 0.5);
        assert_eq!(peak(isolate_vocals(&antiphase).unwrap().samples()), 0.0);
    }

    #[test]
    fn mono_is_all_center_and_six_channel_is_refused() {
        let mono = Audio::from_interleaved(48_000, 1, vec![0.3; 64]).unwrap();
        assert_eq!(peak(isolate_vocals(&mono).unwrap().samples()), 0.3);
        assert_eq!(peak(remove_vocals(&mono).unwrap().samples()), 0.0);

        let six = Audio::from_interleaved(48_000, 6, vec![0.1; 60]).unwrap();
        assert!(matches!(
            remove_vocals(&six),
            Err(AudioError::UnsupportedChannels { from: 6, .. })
        ));
        assert!(isolate_vocals(&six).is_err());
    }

    #[test]
    fn a_music_mix_survives_a_ducked_isolation_chain() {
        // "Vocals" 1 kHz centered at 0.5, "guitar" 250 Hz panned hard left at 0.5.
        let rate = 48_000_u32;
        let mut s = Vec::with_capacity(2 * rate as usize);
        for i in 0..rate as usize {
            let t = i as f32 / rate as f32;
            let vocal = 0.5 * (std::f32::consts::TAU * 1000.0 * t).sin();
            let guitar = 0.5 * (std::f32::consts::TAU * 250.0 * t).sin();
            s.push(vocal + guitar);
            s.push(vocal);
        }
        let mix = Audio::from_interleaved(rate, 2, s).unwrap();
        let removed = remove_vocals(&mix).unwrap();
        // The side signal is the guitar alone, half amplitude on both channels.
        assert!(
            removed
                .samples()
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .skip(4)
                .all(|(i, f)| {
                    let t = i as f32 / rate as f32;
                    let guitar = 0.25 * (std::f32::consts::TAU * 250.0 * t).sin();
                    (f[0] - guitar).abs() < 1e-5 && (f[1] + guitar).abs() < 1e-5
                }),
            "center removed, side kept"
        );
    }
}
