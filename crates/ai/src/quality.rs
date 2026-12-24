//! What is wrong with a picture, as far as it can be measured: black, very dark, blurred, or the same
//! as the one before. The limits are cautious. A picture that is only dim, soft or calm passes.

use reframe_frame::Frame;

use crate::gray::Gray;

/// Brighter than this, a picture is not black. Out of 255, so that noise in the shadows passes.
const BLACK_PEAK: f32 = 32.0;
const DARK_PEAK: f32 = 90.0;
const DARK_MEAN: f32 = 28.0;
/// Nothing can be told about sharpness when there is nothing to see.
const CONTRAST: f32 = 12.0;
/// How strong the finest detail is, compared with the contrast of the picture.
const BLURRED: f32 = 0.05;
/// What rounding to whole numbers alone adds to the square of the Laplacian: 20 times 1/12.
const ROUNDING: f64 = 20.0 / 12.0;
/// Encoders change a still picture a little.
const STILL: f32 = 0.35;

/// What was measured in one picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quality {
    /// 0 to 255.
    pub mean: f32,
    /// Brighter than 99 of 100 pixels.
    pub peak: f32,
    /// Standard deviation of the brightness.
    pub contrast: f32,
    /// Strength of the finest detail, as a share of the contrast.
    pub detail: f32,
    /// How much an average pixel differs from the picture before; `None` for the first.
    pub change: Option<f32>,
}

impl Quality {
    pub fn is_black(&self) -> bool {
        self.peak < BLACK_PEAK
    }

    pub fn is_dark(&self) -> bool {
        !self.is_black() && self.peak < DARK_PEAK && self.mean < DARK_MEAN
    }

    pub fn is_blurred(&self) -> bool {
        self.contrast >= CONTRAST && self.detail < BLURRED
    }

    /// The same picture as before.
    pub fn is_still(&self) -> bool {
        self.change.is_some_and(|change| change < STILL)
    }
}

/// Measures the pictures of a video in their order. Give it pictures of about 256 pixels: smaller
/// ones hide blur, larger ones only cost time.
#[derive(Default)]
pub struct QualityMeter {
    before: Option<Gray>,
}

impl QualityMeter {
    pub fn new() -> QualityMeter {
        QualityMeter::default()
    }

    pub fn measure(&mut self, frame: &Frame) -> Quality {
        let gray = Gray::from_frame(frame);
        let data = gray.data();
        let count = data.len() as f32;
        let mean = gray.mean();
        let spread = data.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / count;
        let contrast = spread.sqrt();
        let same_size =
            |before: &&Gray| (before.width(), before.height()) == (gray.width(), gray.height());
        let change = self.before.as_ref().filter(same_size).map(|before| {
            let differences = data.iter().zip(before.data()).map(|(a, b)| (a - b).abs());
            differences.sum::<f32>() / count
        });
        let quality = Quality {
            mean,
            peak: peak(data),
            contrast,
            detail: fine_detail(&gray) / contrast.max(1.0),
            change,
        };
        self.before = Some(gray);
        quality
    }
}

fn peak(data: &[f32]) -> f32 {
    let mut counts = [0usize; 256];
    for value in data {
        counts[value.clamp(0.0, 255.0) as usize] += 1;
    }
    let mut above = data.len() / 100;
    for (value, count) in counts.iter().enumerate().rev() {
        if *count > above {
            return value as f32;
        }
        above -= count;
    }
    0.0
}

/// The root mean square of the Laplacian, without what comes from rounding.
fn fine_detail(gray: &Gray) -> f32 {
    let (width, height) = (gray.width(), gray.height());
    if width < 3 || height < 3 {
        return 0.0;
    }
    let data = gray.data();
    let mut sum = 0.0f64;
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let at = y * width + x;
            let around = data[at - 1] + data[at + 1] + data[at - width] + data[at + width];
            sum += f64::from(around - 4.0 * data[at]).powi(2);
        }
    }
    let count = (width - 2) * (height - 2);
    (sum / count as f64 - ROUNDING).max(0.0).sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{gray_to_frame, texture};

    fn of(frame: &Frame) -> Quality {
        QualityMeter::new().measure(frame)
    }

    #[test]
    fn black_and_dark_pictures_are_told_apart() {
        let flat = |shade: u8| of(&Frame::filled(64, 36, [shade, shade, shade, 255]).unwrap());
        assert!(flat(0).is_black() && flat(16).is_black());
        assert!(!flat(0).is_dark());
        assert!(!flat(120).is_black() && !flat(120).is_dark());
        let mut dim = texture(256, 144, 3, 1.5);
        dim.data_mut().iter_mut().for_each(|v| *v *= 0.18);
        let dim = of(&gray_to_frame(&dim));
        assert!(dim.is_dark() && !dim.is_black(), "{dim:?}");
        // One lit window in the night is no black picture.
        let mut night = Frame::filled(100, 100, [0, 0, 0, 255]).unwrap();
        for at in 0..400 {
            night.set_pixel(at % 20, at / 20, [250, 250, 200, 255]);
        }
        assert!(!of(&night).is_black());
    }

    #[test]
    fn only_a_really_blurred_picture_counts_as_blurred() {
        let sharp = texture(256, 144, 5, 1.0);
        assert!(!of(&gray_to_frame(&sharp)).is_blurred());
        let soft = texture(256, 144, 5, 2.5);
        assert!(!of(&gray_to_frame(&soft)).is_blurred());
        let blurred = texture(256, 144, 5, 9.0);
        let blurred = of(&gray_to_frame(&blurred));
        assert!(blurred.is_blurred(), "{blurred:?}");
        // Nothing is on it, so nothing is blurred.
        assert!(!of(&Frame::filled(256, 144, [200, 200, 200, 255]).unwrap()).is_blurred());
    }

    #[test]
    fn a_picture_is_still_when_it_repeats() {
        let one = gray_to_frame(&texture(96, 54, 1, 1.5));
        let other = gray_to_frame(&texture(96, 54, 2, 1.5));
        let mut meter = QualityMeter::new();
        assert!(!meter.measure(&one).is_still(), "nothing came before");
        assert!(meter.measure(&one).is_still());
        assert!(!meter.measure(&other).is_still());
        let small = Frame::filled(2, 2, [9, 9, 9, 255]).unwrap();
        assert_eq!(meter.measure(&small).change, None);
    }
}
