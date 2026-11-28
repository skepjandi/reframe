//! Small numeric helpers shared by the DSP modules.

/// Decibels to a linear amplitude factor. `-inf` dB is exactly silence.
pub fn db_to_lin(db: f32) -> f32 {
    if db == f32::NEG_INFINITY {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// Linear amplitude to decibels; zero and negative magnitudes map to `-inf`.
pub fn lin_to_db(lin: f32) -> f32 {
    if lin <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * lin.log10()
    }
}

/// Semitones to a frequency ratio (`2^(st/12)`).
pub fn semitones_to_ratio(semitones: f64) -> f64 {
    (semitones / 12.0).exp2()
}

/// One-pole smoothing coefficient for a time constant in milliseconds (`0` means instant).
pub(crate) fn time_coeff(ms: f32, sample_rate: u32) -> f32 {
    if ms <= 0.0 {
        0.0
    } else {
        (-1.0 / (ms * 0.001 * sample_rate as f32)).exp()
    }
}

/// Replace NaN/inf with silence so a hostile sample cannot poison filter state.
#[inline]
pub(crate) fn sane(x: f32) -> f32 {
    if x.is_finite() { x } else { 0.0 }
}

pub(crate) fn ms_to_frames(ms: f32, sample_rate: u32) -> usize {
    (ms.max(0.0) * 0.001 * sample_rate as f32).round() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decibel_conversions() {
        assert_eq!(db_to_lin(f32::NEG_INFINITY), 0.0);
        assert!((db_to_lin(0.0) - 1.0).abs() < 1e-7);
        assert!((db_to_lin(-6.0206) - 0.5).abs() < 1e-4);
        assert_eq!(lin_to_db(0.0), f32::NEG_INFINITY);
        assert_eq!(lin_to_db(-1.0), f32::NEG_INFINITY);
        assert!((lin_to_db(2.0) - 6.0206).abs() < 1e-3);
        for db in [-60.0f32, -12.0, 0.0, 9.5] {
            assert!((lin_to_db(db_to_lin(db)) - db).abs() < 1e-3);
        }
    }

    #[test]
    fn semitone_ratios() {
        assert_eq!(semitones_to_ratio(0.0), 1.0);
        assert!((semitones_to_ratio(12.0) - 2.0).abs() < 1e-12);
        assert!((semitones_to_ratio(-12.0) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn smoothing_and_frame_helpers() {
        assert_eq!(time_coeff(0.0, 48_000), 0.0);
        assert_eq!(time_coeff(-3.0, 48_000), 0.0);
        let c = time_coeff(10.0, 48_000);
        assert!(c > 0.0 && c < 1.0);
        // After one time constant the smoother has covered 1 - 1/e of a step.
        assert!(((1.0 - c.powi(480)) - (1.0 - (-1.0f32).exp())).abs() < 1e-3);
        assert_eq!(sane(f32::NAN), 0.0);
        assert_eq!(sane(f32::NEG_INFINITY), 0.0);
        assert_eq!(sane(0.25), 0.25);
        assert_eq!(ms_to_frames(10.0, 48_000), 480);
        assert_eq!(ms_to_frames(-5.0, 48_000), 0);
        assert_eq!(ms_to_frames(f32::NAN, 48_000), 0);
    }
}
