//! Still and animated images (PNG, APNG, JPEG, GIF, WebP, BMP, TIFF, HEIC) behind one
//! [`ImageSource`]. Photos with a colour profile are converted to sRGB.

use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::Path;
use std::sync::Arc;

use image::codecs::bmp::BmpDecoder;
use image::codecs::gif::GifDecoder;
use image::codecs::jpeg::JpegDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::tiff::TiffDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use reframe_core::time::Ticks;
use reframe_frame::{Frame, MAX_DIMENSION};

use crate::error::{MediaError, Result};
use crate::heif;
use crate::icc::Profile;

/// Decoded pixels of every animated frame together may not exceed this many bytes.
const MAX_BYTES: u64 = 1 << 30;
/// Ticks per millisecond (705,600,000 / 1000).
const TICKS_PER_MS: i64 = 705_600;
/// GIFs with a zero or tiny delay play at this delay everywhere (browsers, FFmpeg).
const MIN_DELAY_MS: i64 = 20;
const FALLBACK_DELAY_MS: i64 = 100;

#[derive(Debug, Clone, PartialEq)]
pub struct ImageFrame {
    pub frame: Arc<Frame>,
    /// How long the frame shows; zero for a still image.
    pub delay: Ticks,
}

/// A decoded image: one frame for stills, several for GIF/APNG/animated WebP.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageSource {
    frames: Vec<ImageFrame>,
    total: Ticks,
}

impl ImageSource {
    /// Decodes the image at `path`, turned the way the camera was held.
    pub fn open(path: impl AsRef<Path>) -> Result<ImageSource> {
        let path = path.as_ref();
        let fail = |message: String| MediaError::Image(path.to_path_buf(), message);
        if heif::is_heif(path) {
            return ImageSource::from_frames(vec![ImageFrame {
                frame: Arc::new(heif::decode(path)?),
                delay: Ticks::ZERO,
            }]);
        }
        let file = File::open(path).map_err(|e| MediaError::io(path, e))?;
        let reader = ImageReader::new(BufReader::new(file))
            .with_guessed_format()
            .map_err(|e| MediaError::io(path, e))?;
        let format = reader
            .format()
            .ok_or_else(|| fail("unrecognised image format".to_owned()))?;
        let inner = reader.into_inner();
        let frames = decode(format, inner, MAX_BYTES).map_err(|e| match e {
            ImageFailure::Media(media) => media,
            ImageFailure::Image(error) => fail(error.to_string()),
        })?;
        ImageSource::from_frames(frames)
    }

    /// Decodes an in-memory image (same formats as [`ImageSource::open`]).
    pub fn from_bytes(bytes: &[u8]) -> Result<ImageSource> {
        let fail = |message: String| MediaError::Image("<memory>".into(), message);
        let reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| fail(e.to_string()))?;
        let format = reader
            .format()
            .ok_or_else(|| fail("unrecognised image format".to_owned()))?;
        let frames = decode(format, reader.into_inner(), MAX_BYTES).map_err(|e| match e {
            ImageFailure::Media(media) => media,
            ImageFailure::Image(error) => fail(error.to_string()),
        })?;
        ImageSource::from_frames(frames)
    }

    fn from_frames(frames: Vec<ImageFrame>) -> Result<ImageSource> {
        let total = frames
            .iter()
            .try_fold(Ticks::ZERO, |sum, f| sum.checked_add(f.delay))?;
        Ok(ImageSource { frames, total })
    }

    pub fn width(&self) -> u32 {
        self.frames[0].frame.width()
    }

    pub fn height(&self) -> u32 {
        self.frames[0].frame.height()
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    /// Length of one loop of the animation; zero for stills.
    pub fn duration(&self) -> Ticks {
        self.total
    }

    pub fn frames(&self) -> &[ImageFrame] {
        &self.frames
    }

    /// The frame shown `t` into the animation, which loops forever. Stills and negative times
    /// give the first frame.
    pub fn frame_at(&self, t: Ticks) -> &Arc<Frame> {
        if self.frames.len() == 1 || self.total.0 <= 0 || t.0 < 0 {
            return &self.frames[0].frame;
        }
        let mut offset = t.0 % self.total.0;
        for entry in &self.frames {
            if offset < entry.delay.0 {
                return &entry.frame;
            }
            offset -= entry.delay.0;
        }
        &self.frames[self.frames.len() - 1].frame
    }
}

enum ImageFailure {
    Media(MediaError),
    Image(image::ImageError),
}

impl From<image::ImageError> for ImageFailure {
    fn from(error: image::ImageError) -> ImageFailure {
        ImageFailure::Image(error)
    }
}

impl From<MediaError> for ImageFailure {
    fn from(error: MediaError) -> ImageFailure {
        ImageFailure::Media(error)
    }
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_BYTES / 2);
    limits
}

pub(crate) fn check_size(width: u32, height: u32) -> std::result::Result<(), MediaError> {
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(MediaError::TooLarge(u64::from(width), u64::from(height)));
    }
    Ok(())
}

fn decode<R: std::io::BufRead + std::io::Seek>(
    format: ImageFormat,
    reader: R,
    budget: u64,
) -> std::result::Result<Vec<ImageFrame>, ImageFailure> {
    match format {
        ImageFormat::Png => {
            let decoder = PngDecoder::new(reader)?;
            if decoder.is_apng()? {
                animated(decoder.apng()?, budget)
            } else {
                still(decoder)
            }
        }
        ImageFormat::Jpeg => still(JpegDecoder::new(reader)?),
        ImageFormat::Bmp => still(BmpDecoder::new(reader)?),
        ImageFormat::Tiff => still(TiffDecoder::new(reader)?),
        ImageFormat::Gif => animated(GifDecoder::new(reader)?, budget),
        ImageFormat::WebP => {
            let decoder = WebPDecoder::new(reader)?;
            if decoder.has_animation() {
                animated(decoder, budget)
            } else {
                still(decoder)
            }
        }
        other => Err(MediaError::Image(
            "<image>".into(),
            format!("{other:?} images are not supported"),
        )
        .into()),
    }
}

fn still<D: ImageDecoder>(mut decoder: D) -> std::result::Result<Vec<ImageFrame>, ImageFailure> {
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    decoder.set_limits(limits())?;
    let orientation = decoder.orientation()?;
    let profile = decoder.icc_profile()?;
    let profile = profile.and_then(|icc| Profile::parse(&icc));
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    let mut frame = Frame::from_rgba(width, height, rgba.into_raw()).map_err(MediaError::from)?;
    if let Some(profile) = profile {
        frame = profile.apply(frame)?;
    }
    Ok(vec![ImageFrame {
        frame: Arc::new(frame),
        delay: Ticks::ZERO,
    }])
}

fn animated<'a, D: AnimationDecoder<'a>>(
    decoder: D,
    budget: u64,
) -> std::result::Result<Vec<ImageFrame>, ImageFailure> {
    let mut frames = Vec::new();
    let mut bytes = 0u64;
    for decoded in decoder.into_frames() {
        let decoded = decoded?;
        let (numer, denom) = decoded.delay().numer_denom_ms();
        let delay_ms = if denom == 0 {
            0
        } else {
            i64::from(numer) / i64::from(denom)
        };
        let delay_ms = if delay_ms < MIN_DELAY_MS {
            FALLBACK_DELAY_MS
        } else {
            delay_ms
        };
        let rgba = decoded.into_buffer();
        let (width, height) = rgba.dimensions();
        check_size(width, height)?;
        bytes += u64::from(width) * u64::from(height) * 4;
        if bytes > budget {
            return Err(MediaError::TooLarge(u64::from(width), u64::from(height)).into());
        }
        let frame = Frame::from_rgba(width, height, rgba.into_raw()).map_err(MediaError::from)?;
        frames.push(ImageFrame {
            frame: Arc::new(frame),
            delay: Ticks(delay_ms * TICKS_PER_MS),
        });
    }
    if frames.is_empty() {
        return Err(
            MediaError::Image("<image>".into(), "the animation has no frames".to_owned()).into(),
        );
    }
    Ok(frames)
}

/// The picture at another size. What is see-through keeps clean edges.
pub fn resized(frame: &Frame, width: u32, height: u32) -> Result<Frame> {
    use image::imageops::{FilterType, resize};
    if (width, height) == (frame.width(), frame.height()) {
        return Ok(frame.clone());
    }
    check_size(width, height)?;
    let mut data = frame.data().to_vec();
    let solid = data.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    if !solid {
        for [r, g, b, a] in data.as_chunks_mut::<4>().0 {
            for value in [r, g, b] {
                *value = (u16::from(*value) * u16::from(*a)).div_ceil(255) as u8;
            }
        }
    }
    let failed = || MediaError::Image("<image>".into(), "its size is wrong".to_owned());
    let own = image::RgbaImage::from_raw(frame.width(), frame.height(), data).ok_or_else(failed)?;
    let mut out = resize(&own, width, height, FilterType::CatmullRom).into_raw();
    if !solid {
        for [r, g, b, a] in out.as_chunks_mut::<4>().0 {
            for value in [r, g, b] {
                let whole = u16::from(*value) * 255 / u16::from(*a).max(1);
                *value = whole.min(255) as u8;
            }
        }
    }
    let frame = Frame::from_rgba(width, height, out).map_err(MediaError::from)?;
    Ok(frame)
}

/// Encodes `frame` as a PNG.
pub fn encode_png(frame: &Frame) -> Result<Vec<u8>> {
    encode_picture(frame, PictureFormat::Png, 100)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureFormat {
    Png,
    Jpeg,
    /// Without loss.
    Webp,
}

/// Encodes a picture as a file. One that nobody can see through gets no alpha channel: Apple and
/// Google refuse it. `quality` is for JPEG only.
pub fn encode_picture(frame: &Frame, format: PictureFormat, quality: u8) -> Result<Vec<u8>> {
    encode_picture_with(frame, format, quality, None)
}

/// Like [`encode_picture`], with an Exif block in it.
pub fn encode_picture_with(
    frame: &Frame,
    format: PictureFormat,
    quality: u8,
    exif: Option<&[u8]>,
) -> Result<Vec<u8>> {
    use image::{ExtendedColorType, ImageEncoder};
    let exif = exif.map(<[u8]>::to_vec);
    if format == PictureFormat::Jpeg {
        return jpeg(frame, quality, exif);
    }
    let (pixels, _) = frame.data().as_chunks::<4>();
    let solid = pixels.iter().all(|p| p[3] == 255);
    let rgb: Vec<u8> = match solid {
        true => pixels.iter().flat_map(|p| [p[0], p[1], p[2]]).collect(),
        false => Vec::new(),
    };
    let (data, color) = match solid {
        true => (rgb.as_slice(), ExtendedColorType::Rgb8),
        false => (frame.data(), ExtendedColorType::Rgba8),
    };
    let mut out = Vec::new();
    let (width, height) = (frame.width(), frame.height());
    let written = match format {
        PictureFormat::Webp => {
            let mut encoder = image::codecs::webp::WebPEncoder::new_lossless(&mut out);
            // All three formats take it.
            let _ = exif.map(|exif| encoder.set_exif_metadata(exif));
            encoder.write_image(data, width, height, color)
        }
        _ => {
            let mut encoder = image::codecs::png::PngEncoder::new(&mut out);
            let _ = exif.map(|exif| encoder.set_exif_metadata(exif));
            encoder.write_image(data, width, height, color)
        }
    };
    written.map_err(|e| MediaError::Image("<memory>".into(), e.to_string()))?;
    Ok(out)
}

/// Encodes `frame` as a JPEG; what is transparent becomes black. `quality` goes from 1 to 100.
pub fn encode_jpeg(frame: &Frame, quality: u8) -> Result<Vec<u8>> {
    jpeg(frame, quality, None)
}

fn jpeg(frame: &Frame, quality: u8, exif: Option<Vec<u8>>) -> Result<Vec<u8>> {
    use image::ImageEncoder;
    let failed = |e: image::ImageError| MediaError::Image("<memory>".into(), e.to_string());
    let shown = |value: u8, alpha: u8| (u16::from(value) * u16::from(alpha) / 255) as u8;
    let (pixels, _) = frame.data().as_chunks::<4>();
    let rgb = pixels
        .iter()
        .flat_map(|p| [shown(p[0], p[3]), shown(p[1], p[3]), shown(p[2], p[3])]);
    let rgb: Vec<u8> = rgb.collect();
    let mut out = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    let _ = exif.map(|exif| encoder.set_exif_metadata(exif));
    let (width, height) = (frame.width(), frame.height());
    encoder
        .encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
        .map_err(failed)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp_and_tiff_stills_decode() {
        for format in [ImageFormat::Bmp, ImageFormat::Tiff] {
            let mut bytes = Cursor::new(Vec::new());
            image::RgbImage::from_fn(4, 2, |x, _| image::Rgb([x as u8 * 60, 10, 200]))
                .write_to(&mut bytes, format)
                .unwrap();
            let picture = ImageSource::from_bytes(bytes.get_ref()).unwrap();
            assert_eq!((picture.width(), picture.height()), (4, 2));
            assert_eq!(
                picture.frames[0].frame.pixel(3, 1),
                Some([180, 10, 200, 255]),
                "{format:?}"
            );
        }
    }

    fn gif_of(frames: usize, side: u16) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = gif::Encoder::new(&mut out, side, side, &[]).unwrap();
            for _ in 0..frames {
                let frame = gif::Frame {
                    width: side,
                    height: side,
                    palette: Some(vec![0, 0, 0, 255, 255, 255]),
                    buffer: Cow::Owned(vec![0u8; usize::from(side) * usize::from(side)]),
                    ..gif::Frame::default()
                };
                encoder.write_frame(&frame).unwrap();
            }
        }
        out
    }

    use std::borrow::Cow;

    #[test]
    fn animations_stop_at_the_memory_budget() {
        let bytes = gif_of(5, 16);
        let frame = 16 * 16 * 4;
        let open = |budget: u64| {
            decode(ImageFormat::Gif, Cursor::new(&bytes), budget).map_err(|e| match e {
                ImageFailure::Media(media) => media,
                ImageFailure::Image(error) => panic!("{error}"),
            })
        };
        assert_eq!(open(5 * frame).unwrap().len(), 5);
        assert!(matches!(
            open(5 * frame - 1),
            Err(MediaError::TooLarge(16, 16))
        ));
        assert!(matches!(open(0), Err(MediaError::TooLarge(..))));
    }

    #[test]
    fn size_checks_cover_zero_and_oversize() {
        assert!(check_size(1, 1).is_ok());
        assert!(check_size(MAX_DIMENSION, MAX_DIMENSION).is_ok());
        assert!(matches!(check_size(0, 5), Err(MediaError::TooLarge(0, 5))));
        assert!(matches!(check_size(5, 0), Err(MediaError::TooLarge(5, 0))));
        assert!(matches!(
            check_size(MAX_DIMENSION + 1, 5),
            Err(MediaError::TooLarge(..))
        ));
        assert!(matches!(
            check_size(5, MAX_DIMENSION + 1),
            Err(MediaError::TooLarge(..))
        ));
    }

    #[test]
    fn loop_lookup_handles_zero_total_and_rounding() {
        let frame = Arc::new(Frame::filled(1, 1, [1, 2, 3, 255]).unwrap());
        let other = Arc::new(Frame::filled(1, 1, [9, 9, 9, 255]).unwrap());
        let animated = ImageSource::from_frames(vec![
            ImageFrame {
                frame: frame.clone(),
                delay: Ticks(0),
            },
            ImageFrame {
                frame: other.clone(),
                delay: Ticks(0),
            },
        ])
        .unwrap();
        assert_eq!(
            animated.frame_at(Ticks(5)),
            &frame,
            "no duration: first frame"
        );
        let timed = ImageSource::from_frames(vec![
            ImageFrame {
                frame: frame.clone(),
                delay: Ticks(10),
            },
            ImageFrame {
                frame: other.clone(),
                delay: Ticks(10),
            },
        ])
        .unwrap();
        assert_eq!(timed.frame_at(Ticks(9)), &frame);
        assert_eq!(timed.frame_at(Ticks(10)), &other);
        assert_eq!(timed.frame_at(Ticks(19)), &other);
        assert_eq!(timed.frame_at(Ticks(20)), &frame);
    }
}
