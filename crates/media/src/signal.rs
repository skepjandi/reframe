//! Pictures as the signal of a file with more than 8 bits.

use rayon::prelude::*;
use reframe_frame::hdr::{HDR_WHITE_NITS, hlg_from_light, pq_from_light};
use reframe_frame::{Bright, HdrFrame, Picture, Raster, Sample};

use crate::error::{MediaError, Result};
use crate::ffi::{RawFrame, sys};

/// How the colours of a video file are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VideoColors {
    /// 8 bits, BT.709. Plays everywhere.
    #[default]
    Normal,
    /// 10 bits or more, BT.709.
    Deep,
    /// HDR as phones and broadcasters use it. A normal screen shows it acceptably too.
    Hlg,
    /// HDR with absolute brightness (HDR10).
    Pq,
}

impl VideoColors {
    pub const ALL: [VideoColors; 4] = [
        VideoColors::Normal,
        VideoColors::Deep,
        VideoColors::Hlg,
        VideoColors::Pq,
    ];

    pub fn name(self) -> &'static str {
        match self {
            VideoColors::Normal => "normal",
            VideoColors::Deep => "deep",
            VideoColors::Hlg => "hlg",
            VideoColors::Pq => "pq",
        }
    }

    pub fn parse(name: &str) -> Option<VideoColors> {
        VideoColors::ALL.into_iter().find(|c| c.name() == name)
    }

    pub fn is_hdr(self) -> bool {
        matches!(self, VideoColors::Hlg | VideoColors::Pq)
    }
}

/// The brightness data of HDR10 (CTA-861.3), over all pictures so far.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Brightness {
    /// Of the brightest channel of the brightest pixel, in nits.
    pub peak: f32,
    /// Of the picture whose average is the highest, in nits.
    pub average: f32,
}

impl Brightness {
    pub(crate) fn include(&mut self, other: Brightness) {
        self.peak = self.peak.max(other.peak);
        self.average = self.average.max(other.average);
    }
}

/// The picture as `RGB48LE`, in the signal of `colors`, with the brightness it has as PQ.
pub(crate) fn raw_signal(picture: &Picture, colors: VideoColors) -> Result<(RawFrame, Brightness)> {
    fn stored<S: Sample>([r, g, b, _]: [S; 4]) -> ([f32; 3], f32) {
        ([r.unit(), g.unit(), b.unit()], 0.0)
    }
    if !colors.is_hdr() {
        return match picture {
            Picture::Normal(picture) => fill(picture, stored),
            Picture::Deep(picture) => fill(picture, stored),
            Picture::Hdr(picture) => fill(&picture.to_normal()?, stored),
        };
    }
    let light = |[r, g, b, _]: [Bright; 4]| [r.to_linear(), g.to_linear(), b.to_linear()];
    let encode = |picture: &HdrFrame| match colors {
        VideoColors::Pq => fill(picture, |pixel| {
            let light = light(pixel);
            let brightest = light[0].max(light[1]).max(light[2]);
            (pq_from_light(light), brightest * HDR_WHITE_NITS)
        }),
        _ => fill(picture, |pixel| (hlg_from_light(light(pixel)), 0.0)),
    };
    match picture {
        Picture::Hdr(picture) => encode(picture),
        Picture::Normal(picture) => encode(&picture.to_hdr()?),
        Picture::Deep(picture) => encode(&picture.to_hdr()?),
    }
}

const RGB48_PIXEL: usize = 6;

fn fill<S: Sample>(
    picture: &Raster<S>,
    signal: impl Fn([S; 4]) -> ([f32; 3], f32) + Sync,
) -> Result<(RawFrame, Brightness)> {
    let (width, height) = (picture.width(), picture.height());
    let mut raw = RawFrame::video(sys::AV_PIX_FMT_RGB48LE, width, height)?;
    let stride = raw.linesize(0);
    let row = width as usize * RGB48_PIXEL;
    if stride < row {
        return Err(MediaError::InvalidArgument(
            "RGB48 row too short".to_owned(),
        ));
    }
    let (peak, sum) = raw
        .plane0_mut()
        .par_chunks_mut(stride)
        .zip(picture.data().par_chunks(picture.row_len()))
        .map(|(out, pixels)| {
            let out = out[..row].as_chunks_mut::<RGB48_PIXEL>().0.iter_mut();
            let (mut peak, mut sum) = (0f32, 0f64);
            for (out, pixel) in out.zip(pixels.as_chunks::<4>().0) {
                let (rgb, nits) = signal(*pixel);
                for (out, value) in out.as_chunks_mut::<2>().0.iter_mut().zip(rgb) {
                    *out = ((value.clamp(0.0, 1.0) * 65_535.0 + 0.5) as u16).to_le_bytes();
                }
                peak = peak.max(nits);
                sum += f64::from(nits);
            }
            (peak, sum)
        })
        .reduce(|| (0.0, 0.0), |a, b| (a.0.max(b.0), a.1 + b.1));
    let average = (sum / (f64::from(width) * f64::from(height))) as f32;
    Ok((raw, Brightness { peak, average }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_frame::Frame;
    use std::sync::Arc;

    fn codes(raw: &RawFrame, x: usize) -> [u16; 3] {
        let at = x * RGB48_PIXEL;
        std::array::from_fn(|c| {
            let bytes = &raw.plane0()[at + 2 * c..];
            u16::from_le_bytes([bytes[0], bytes[1]])
        })
    }

    #[test]
    fn white_and_black_have_the_codes_of_the_standards() {
        let mut frame = Frame::filled(4, 2, [0, 0, 0, 255]).unwrap();
        frame.data_mut()[..4].copy_from_slice(&[255; 4]);
        let picture = Picture::Normal(Arc::new(frame));
        for (colors, white) in [
            (VideoColors::Deep, 1.0),
            (VideoColors::Hlg, 0.75),
            (VideoColors::Pq, 0.58),
        ] {
            let (raw, brightness) = raw_signal(&picture, colors).unwrap();
            let [r, g, b] = codes(&raw, 0).map(|code| f64::from(code) / 65_535.0);
            assert!((r - white).abs() < 0.002, "{colors:?}: {r}");
            assert!((r - g).abs() < 0.001 && (r - b).abs() < 0.001);
            assert_eq!(codes(&raw, 1), [0; 3]);
            if colors == VideoColors::Pq {
                assert!((brightness.peak - 203.0).abs() < 1.0, "{brightness:?}");
                assert!((brightness.average - 203.0 / 8.0).abs() < 0.2);
            } else {
                assert_eq!(brightness, Brightness::default());
            }
        }
    }

    #[test]
    fn names_are_read_back() {
        for colors in VideoColors::ALL {
            assert_eq!(VideoColors::parse(colors.name()), Some(colors));
        }
        assert_eq!(VideoColors::parse("dolby"), None);
    }
}
