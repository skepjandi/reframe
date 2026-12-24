//! The kind of picture a project is drawn in. The frame graph is written once, for any [`Draw`];
//! this module chooses the kind and brings made pictures (text, graphics, photos) into it.

use std::sync::Arc;

use reframe_core::canvas::{ColorBlending, ColorRange, ColorSettings};
use reframe_engine::{BlendMode, composite_pixel};
use reframe_frame::{Bright, Fine, Frame, FrameError, Light, PictureKind, Raster, Sample};
use reframe_fx::effects::EffectSample;
use reframe_gpu::CardSample;
use reframe_media::DecodeSample;

/// What the pictures of a project with these colours are calculated in.
pub fn kind_of(color: &ColorSettings) -> PictureKind {
    if color.range == ColorRange::Hdr {
        PictureKind::Hdr
    } else if color.is_high_precision() {
        PictureKind::Deep
    } else {
        PictureKind::Normal
    }
}

pub(crate) fn light_of(color: &ColorSettings) -> Light {
    match color.blending {
        ColorBlending::Classic => Light::Encoded,
        ColorBlending::Light => Light::Linear,
    }
}

/// A sample the frame graph can draw in.
pub(crate) trait Draw: DecodeSample + EffectSample + CardSample {
    /// A made picture as this kind. Its white becomes the white of the project.
    fn enter(frame: Arc<Frame>) -> Result<Arc<Raster<Self>>, FrameError>;

    /// The picture for a normal screen, a normal video file and everything that looks at frames.
    fn leave(picture: Raster<Self>) -> Result<Frame, FrameError>;

    /// Lays a pixel of caption text on the canvas.
    fn caption(canvas: [Self; 4], text: [u8; 4]) -> [Self; 4];

    /// `work` on the picture in `light`. The picture is encoded before and after.
    fn in_light<E: From<FrameError>>(
        light: Light,
        pictures: &[&Raster<Self>],
        work: impl FnOnce(&[&Raster<Self>]) -> Result<Raster<Self>, E>,
    ) -> Result<Raster<Self>, E>;
}

impl Draw for u8 {
    fn enter(frame: Arc<Frame>) -> Result<Arc<Frame>, FrameError> {
        Ok(frame)
    }

    fn leave(picture: Frame) -> Result<Frame, FrameError> {
        Ok(picture)
    }

    fn caption(canvas: [u8; 4], text: [u8; 4]) -> [u8; 4] {
        let sa = u32::from(text[3]);
        let da = u32::from(canvas[3]);
        let out_a = sa + (da * (255 - sa) + 127) / 255;
        let mut out = canvas;
        for c in 0..3 {
            let premultiplied =
                u32::from(text[c]) * sa + (u32::from(canvas[c]) * da * (255 - sa) + 127) / 255;
            out[c] = (premultiplied + out_a / 2)
                .checked_div(out_a)
                .map_or(0, |v| v.min(255) as u8);
        }
        out[3] = out_a.min(255) as u8;
        out
    }

    /// Bytes are always calculated encoded: a project that wants light is drawn in half floats.
    fn in_light<E: From<FrameError>>(
        _: Light,
        pictures: &[&Frame],
        work: impl FnOnce(&[&Frame]) -> Result<Frame, E>,
    ) -> Result<Frame, E> {
        work(pictures)
    }
}

macro_rules! draw_half {
    ($sample:ty, $enter:ident) => {
        impl Draw for $sample {
            fn enter(frame: Arc<Frame>) -> Result<Arc<Raster<$sample>>, FrameError> {
                Ok(Arc::new(frame.$enter()?))
            }

            fn leave(picture: Raster<$sample>) -> Result<Frame, FrameError> {
                picture.to_normal()
            }

            fn caption(canvas: [$sample; 4], text: [u8; 4]) -> [$sample; 4] {
                let text = <$sample>::enter_pixel(text);
                composite_pixel(canvas, text, BlendMode::Normal, 1.0)
            }

            fn in_light<E: From<FrameError>>(
                light: Light,
                pictures: &[&Raster<$sample>],
                work: impl FnOnce(&[&Raster<$sample>]) -> Result<Raster<$sample>, E>,
            ) -> Result<Raster<$sample>, E> {
                if light == Light::Encoded {
                    return work(pictures);
                }
                let linear: Vec<_> = pictures.iter().map(|p| (*p).clone().to_linear()).collect();
                Ok(work(&linear.iter().collect::<Vec<_>>())?.to_encoded())
            }
        }
    };
}

draw_half!(Fine, to_deep);
draw_half!(Bright, to_hdr);

trait EnterPixel: Sample {
    fn enter_pixel(pixel: [u8; 4]) -> [Self; 4];
}

impl EnterPixel for Fine {
    fn enter_pixel(pixel: [u8; 4]) -> [Fine; 4] {
        pixel.map(Fine::from_byte)
    }
}

impl EnterPixel for Bright {
    fn enter_pixel(pixel: [u8; 4]) -> [Bright; 4] {
        reframe_frame::hdr::pixel_to_hdr(pixel)
    }
}

/// Runs `$body` with `$sample` as the sample type that fits `$kind`.
macro_rules! with_kind {
    ($kind:expr, $sample:ident => $body:expr) => {
        match $kind {
            reframe_frame::PictureKind::Normal => {
                type $sample = u8;
                $body
            }
            reframe_frame::PictureKind::Deep => {
                type $sample = reframe_frame::Fine;
                $body
            }
            reframe_frame::PictureKind::Hdr => {
                type $sample = reframe_frame::Bright;
                $body
            }
        }
    };
}
pub(crate) use with_kind;
