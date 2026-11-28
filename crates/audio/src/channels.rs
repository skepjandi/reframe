//! Channel layout conversion between mono, stereo and 5.1.
//!
//! 5.1 channel order is the ITU/SMPTE one: L, R, C, LFE, Ls, Rs.

use crate::error::{AudioError, Result};
use reframe_frame::Audio;

const SQRT_HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Row-major `out x in` mixing matrix, or `None` when no standard conversion exists.
///
/// * mono -> stereo: duplicate at unity; mono -> 5.1: centre only.
/// * stereo -> mono: `(L+R)/2`; stereo -> 5.1: front L/R only.
/// * 5.1 -> stereo: ITU-R BS.775 downmix `L' = L + 0.707 C + 0.707 Ls` (LFE dropped).
/// * 5.1 -> mono: the stereo downmix averaged.
/// * equal channel counts: identity.
pub fn channel_matrix(from: u16, to: u16) -> Option<Vec<f32>> {
    let (i, o) = (usize::from(from), usize::from(to));
    let mut m = vec![0.0f32; i * o];
    if from == to {
        (0..i).for_each(|k| m[k * i + k] = 1.0);
        return (1..=8).contains(&from).then_some(m);
    }
    let mut set = |row: usize, col: usize, v: f32| m[row * i + col] = v;
    match (from, to) {
        (1, 2) => {
            set(0, 0, 1.0);
            set(1, 0, 1.0);
        }
        (1, 6) => set(2, 0, 1.0),
        (2, 1) => {
            set(0, 0, 0.5);
            set(0, 1, 0.5);
        }
        (2, 6) => {
            set(0, 0, 1.0);
            set(1, 1, 1.0);
        }
        (6, 2) => {
            set(0, 0, 1.0);
            set(0, 2, SQRT_HALF);
            set(0, 4, SQRT_HALF);
            set(1, 1, 1.0);
            set(1, 2, SQRT_HALF);
            set(1, 5, SQRT_HALF);
        }
        (6, 1) => {
            set(0, 0, 0.5);
            set(0, 1, 0.5);
            set(0, 2, SQRT_HALF);
            set(0, 4, SQRT_HALF * 0.5);
            set(0, 5, SQRT_HALF * 0.5);
        }
        _ => return None,
    }
    Some(m)
}

/// Convert `audio` to `channels` channels.
pub fn convert_channels(audio: &Audio, channels: u16) -> Result<Audio> {
    let from = audio.channels();
    let m = channel_matrix(from, channels)
        .ok_or(AudioError::UnsupportedChannels { from, to: channels })?;
    let (i, o) = (usize::from(from), usize::from(channels));
    let mut out = Vec::with_capacity(audio.frames() * o);
    for frame in audio.samples().chunks_exact(i) {
        for row in m.chunks_exact(i) {
            out.push(row.iter().zip(frame).map(|(a, b)| a * b).sum());
        }
    }
    Ok(Audio::from_interleaved(audio.sample_rate(), channels, out)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(ch: u16, s: Vec<f32>) -> Audio {
        Audio::from_interleaved(48_000, ch, s).unwrap()
    }

    #[test]
    fn identity_and_unsupported() {
        let x = a(3, vec![1.0, 2.0, 3.0]);
        assert_eq!(convert_channels(&x, 3).unwrap(), x);
        assert_eq!(
            convert_channels(&x, 2),
            Err(AudioError::UnsupportedChannels { from: 3, to: 2 })
        );
        assert!(channel_matrix(0, 0).is_none());
        assert!(channel_matrix(9, 9).is_none());
        assert!(channel_matrix(1, 3).is_none());
    }

    #[test]
    fn mono_up() {
        let m = a(1, vec![0.5, -0.25]);
        assert_eq!(
            convert_channels(&m, 2).unwrap().samples(),
            &[0.5, 0.5, -0.25, -0.25]
        );
        assert_eq!(
            convert_channels(&m, 6).unwrap().samples(),
            &[0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, -0.25, 0.0, 0.0, 0.0]
        );
    }

    #[test]
    fn stereo_down_and_up() {
        let s = a(2, vec![1.0, 0.0, 0.5, 0.5]);
        assert_eq!(convert_channels(&s, 1).unwrap().samples(), &[0.5, 0.5]);
        assert_eq!(
            convert_channels(&s, 6).unwrap().samples(),
            &[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0]
        );
    }

    #[test]
    fn surround_downmix_follows_itu() {
        let x = a(6, vec![1.0, 0.0, 1.0, 1.0, 1.0, 0.0]);
        let st = convert_channels(&x, 2).unwrap();
        let k = SQRT_HALF;
        assert!((st.samples()[0] - (1.0 + k + k)).abs() < 1e-6);
        assert!((st.samples()[1] - k).abs() < 1e-6);
        let mono = convert_channels(&x, 1).unwrap();
        let expect = 0.5 * (st.samples()[0] + st.samples()[1]);
        assert!((mono.samples()[0] - expect).abs() < 1e-6);
    }
}
