//! Pixel and audio buffers shared by `media`, `engine`, `fx`, `audio`, `ai` and the app.
//!
//! These are plain owned buffers with validated shapes. They carry no time: the caller knows
//! which timeline instant a buffer belongs to.
//!
//! * [`Frame`]: 8-bit RGBA, **straight (non-premultiplied) alpha**, sRGB-encoded, row-major with
//!   no row padding (`stride == width * 4`), origin at the top-left.
//! * [`DeepFrame`]: the same picture in half floats, for 10-bit video and strong grading.
//! * [`HdrFrame`]: half floats with BT.2020 primaries, on the same curve continued above 1.0. White of
//!   text and graphics is 1.0; brighter values are highlights.
//! * [`Audio`]: 32-bit float samples, **interleaved** by channel, nominal range -1.0 to 1.0.
//!
//! The sample type carries range and colours, so pictures of different kinds cannot be mixed by
//! mistake. Code that works on all of them is generic over [`Sample`].

pub mod hdr;
mod picture;
mod sample;
mod transfer;

pub use half::f16;
pub use picture::{Picture, PictureKind, PictureSample};
pub use sample::{Bright, Fine, HalfSample, MAX_SIGNAL, Sample};
pub use transfer::{Light, linear_to_srgb, srgb_to_linear};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    #[error("{width}x{height} frame needs {expected} samples, got {got}")]
    BadFrameLength {
        width: u32,
        height: u32,
        expected: usize,
        got: usize,
    },
    #[error("frame dimensions {0}x{1} are not allowed (1 to 16384 per side)")]
    BadDimensions(u32, u32),
    #[error("audio needs sample rate > 0 and 1 to 8 channels")]
    BadAudioShape,
    #[error("{got} samples is not a whole number of {channels}-channel frames")]
    BadAudioLength { channels: u16, got: usize },
}

pub const MAX_DIMENSION: u32 = 16384;

/// A picture with four samples per pixel. Use it through [`Frame`], [`DeepFrame`] or
/// [`HdrFrame`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raster<S> {
    width: u32,
    height: u32,
    data: Vec<S>,
}

/// The 8-bit picture of normal projects.
pub type Frame = Raster<u8>;

/// The high-precision picture of normal projects.
pub type DeepFrame = Raster<Fine>;

/// The picture of HDR projects.
pub type HdrFrame = Raster<Bright>;

impl<S: Sample> Raster<S> {
    /// A fully transparent frame.
    pub fn new(width: u32, height: u32) -> Result<Raster<S>, FrameError> {
        Raster::filled(width, height, [S::default(); 4])
    }

    pub fn filled(width: u32, height: u32, rgba: [S; 4]) -> Result<Raster<S>, FrameError> {
        check_dimensions(width, height)?;
        let pixels = width as usize * height as usize;
        let mut data = Vec::with_capacity(pixels * 4);
        for _ in 0..pixels {
            data.extend_from_slice(&rgba);
        }
        Ok(Raster {
            width,
            height,
            data,
        })
    }

    pub fn from_rgba(width: u32, height: u32, data: Vec<S>) -> Result<Raster<S>, FrameError> {
        check_dimensions(width, height)?;
        let expected = width as usize * height as usize * 4;
        if data.len() != expected {
            return Err(FrameError::BadFrameLength {
                width,
                height,
                expected,
                got: data.len(),
            });
        }
        Ok(Raster {
            width,
            height,
            data,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn data(&self) -> &[S] {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut [S] {
        &mut self.data
    }

    pub fn into_data(self) -> Vec<S> {
        self.data
    }

    /// Samples in one row: four per pixel.
    pub fn row_len(&self) -> usize {
        self.width as usize * 4
    }

    /// The pixel at `(x, y)`, or `None` outside the frame.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[S; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        Some([
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ])
    }

    /// Sets the pixel at `(x, y)`; returns false (and does nothing) outside the frame.
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [S; 4]) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.data[i..i + 4].copy_from_slice(&rgba);
        true
    }
}

fn check_dimensions(width: u32, height: u32) -> Result<(), FrameError> {
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(FrameError::BadDimensions(width, height));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    sample_rate: u32,
    channels: u16,
    samples: Vec<f32>,
}

impl Audio {
    pub fn silence(sample_rate: u32, channels: u16, frames: usize) -> Result<Audio, FrameError> {
        check_audio_shape(sample_rate, channels)?;
        Ok(Audio {
            sample_rate,
            channels,
            samples: vec![0.0; frames * usize::from(channels)],
        })
    }

    pub fn from_interleaved(
        sample_rate: u32,
        channels: u16,
        samples: Vec<f32>,
    ) -> Result<Audio, FrameError> {
        check_audio_shape(sample_rate, channels)?;
        if !samples.len().is_multiple_of(usize::from(channels)) {
            return Err(FrameError::BadAudioLength {
                channels,
                got: samples.len(),
            });
        }
        Ok(Audio {
            sample_rate,
            channels,
            samples,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Number of sample frames (one sample per channel each).
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels)
    }

    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    pub fn samples_mut(&mut self) -> &mut [f32] {
        &mut self.samples
    }

    pub fn into_samples(self) -> Vec<f32> {
        self.samples
    }

    pub fn duration_secs(&self) -> f64 {
        self.frames() as f64 / f64::from(self.sample_rate)
    }
}

fn check_audio_shape(sample_rate: u32, channels: u16) -> Result<(), FrameError> {
    if sample_rate == 0 || channels == 0 || channels > 8 {
        return Err(FrameError::BadAudioShape);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_validate_shape_and_index_pixels() {
        let mut frame = Frame::filled(3, 2, [10, 20, 30, 255]).unwrap();
        assert_eq!(frame.data().len(), 24);
        assert_eq!(frame.row_len(), 12);
        assert_eq!(frame.pixel(2, 1), Some([10, 20, 30, 255]));
        assert_eq!(frame.pixel(3, 0), None);
        assert!(frame.set_pixel(0, 0, [1, 2, 3, 4]));
        assert!(!frame.set_pixel(0, 2, [1, 2, 3, 4]));
        assert_eq!(frame.pixel(0, 0), Some([1, 2, 3, 4]));
        assert_eq!(Frame::new(2, 2).unwrap().pixel(1, 1), Some([0, 0, 0, 0]));
    }

    #[test]
    fn bad_frames_are_refused() {
        assert_eq!(Frame::new(0, 4), Err(FrameError::BadDimensions(0, 4)));
        assert_eq!(
            Frame::new(MAX_DIMENSION + 1, 1),
            Err(FrameError::BadDimensions(MAX_DIMENSION + 1, 1))
        );
        assert_eq!(
            Frame::from_rgba(2, 2, vec![0; 15]),
            Err(FrameError::BadFrameLength {
                width: 2,
                height: 2,
                expected: 16,
                got: 15
            })
        );
        assert!(Frame::from_rgba(2, 2, vec![0; 16]).is_ok());
    }

    #[test]
    fn audio_validates_shape() {
        let audio = Audio::from_interleaved(48_000, 2, vec![0.0; 96_000]).unwrap();
        assert_eq!(audio.frames(), 48_000);
        assert_eq!(audio.duration_secs(), 1.0);
        assert_eq!(
            Audio::from_interleaved(48_000, 2, vec![0.0; 3]),
            Err(FrameError::BadAudioLength {
                channels: 2,
                got: 3
            })
        );
        assert_eq!(Audio::silence(0, 2, 10), Err(FrameError::BadAudioShape));
        assert_eq!(
            Audio::silence(48_000, 9, 10),
            Err(FrameError::BadAudioShape)
        );
        assert_eq!(Audio::silence(44_100, 1, 5).unwrap().samples().len(), 5);
    }
}
