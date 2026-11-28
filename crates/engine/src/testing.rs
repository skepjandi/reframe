//! Frame comparison metrics for golden tests, used by every crate that renders pixels.

use reframe_frame::Frame;

use crate::error::EngineError;
use crate::util::same_size;

/// Largest per-channel absolute difference between two same-sized frames.
pub fn max_abs_diff(a: &Frame, b: &Frame) -> Result<u8, EngineError> {
    same_size(a, b)?;
    Ok(a.data()
        .iter()
        .zip(b.data())
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0))
}

/// Mean per-channel absolute difference, in 0..=255 units.
pub fn mean_abs_error(a: &Frame, b: &Frame) -> Result<f64, EngineError> {
    same_size(a, b)?;
    let sum: u64 = a
        .data()
        .iter()
        .zip(b.data())
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    Ok(sum as f64 / a.data().len() as f64)
}

/// Peak signal-to-noise ratio in dB over all four channels (peak 255). Identical frames give
/// `f64::INFINITY`.
pub fn psnr(a: &Frame, b: &Frame) -> Result<f64, EngineError> {
    same_size(a, b)?;
    let sq: u64 = a
        .data()
        .iter()
        .zip(b.data())
        .map(|(x, y)| {
            let d = u64::from(x.abs_diff(*y));
            d * d
        })
        .sum();
    if sq == 0 {
        return Ok(f64::INFINITY);
    }
    let mse = sq as f64 / a.data().len() as f64;
    Ok(10.0 * (255.0 * 255.0 / mse).log10())
}

/// Asserts two frames are the same size and differ by at most `tolerance` in every channel of
/// every pixel. On failure the message names the first offending pixel.
pub fn assert_frames_close(actual: &Frame, expected: &Frame, tolerance: u8) {
    assert_eq!(
        (actual.width(), actual.height()),
        (expected.width(), expected.height()),
        "frame sizes differ"
    );
    let w = actual.width() as usize;
    for (i, (x, y)) in actual.data().iter().zip(expected.data()).enumerate() {
        let diff = x.abs_diff(*y);
        assert!(
            diff <= tolerance,
            "pixel ({}, {}) channel {}: actual {} vs expected {} (tolerance {})",
            (i / 4) % w,
            (i / 4) / w,
            i % 4,
            x,
            y,
            tolerance
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(data: Vec<u8>) -> Frame {
        Frame::from_rgba(2, 1, data).unwrap()
    }

    #[test]
    fn identical_frames() {
        let a = f(vec![1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(max_abs_diff(&a, &a).unwrap(), 0);
        assert_eq!(mean_abs_error(&a, &a).unwrap(), 0.0);
        assert_eq!(psnr(&a, &a).unwrap(), f64::INFINITY);
        assert_frames_close(&a, &a, 0);
    }

    #[test]
    fn known_differences() {
        let a = f(vec![0; 8]);
        let b = f(vec![8, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(max_abs_diff(&a, &b).unwrap(), 8);
        assert_eq!(mean_abs_error(&a, &b).unwrap(), 1.0);
        // mse = 64 / 8 = 8
        let expected = 10.0 * (255.0f64 * 255.0 / 8.0).log10();
        assert!((psnr(&a, &b).unwrap() - expected).abs() < 1e-9);
        assert_frames_close(&a, &b, 8);
    }

    #[test]
    fn size_mismatch_is_an_error() {
        let a = f(vec![0; 8]);
        let b = Frame::new(1, 1).unwrap();
        assert!(matches!(
            max_abs_diff(&a, &b),
            Err(EngineError::SizeMismatch { .. })
        ));
        assert!(mean_abs_error(&a, &b).is_err());
        assert!(psnr(&a, &b).is_err());
    }

    #[test]
    #[should_panic(expected = "pixel (1, 0) channel 0")]
    fn assert_reports_first_bad_pixel() {
        let a = f(vec![0; 8]);
        let b = f(vec![0, 0, 0, 0, 9, 0, 0, 0]);
        assert_frames_close(&a, &b, 8);
    }

    #[test]
    #[should_panic(expected = "frame sizes differ")]
    fn assert_rejects_size_mismatch() {
        assert_frames_close(&f(vec![0; 8]), &Frame::new(1, 1).unwrap(), 0);
    }
}
