//! What animations do to the picture of a clip, beyond where it is and how strongly it shows.

use std::sync::Arc;

use reframe_core::motion::{Motion, Side, Wipe};
use reframe_core::visual::CropRect;
use reframe_engine::{BlendMode, BlurKind, blur, composite_in};
use reframe_frame::{Light, Raster, Sample};

use crate::error::{RenderError, Result};
use crate::kind::Draw;

/// How far a glow reaches, as a standard deviation in parts of the shorter side.
pub(crate) const GLOW: f64 = 0.02;

/// The part of a thing that is shown. What has no outline to draw appears from the left.
pub(crate) fn wiped(motion: &Motion) -> Option<Wipe> {
    let drawn = (motion.drawn < 1.0).then_some(Wipe {
        from: Side::Left,
        shown: motion.drawn,
    });
    motion.wipe.or(drawn)
}

/// Hides what lies past the shown part of the cropped picture.
pub(crate) fn wipe<S: Sample>(frame: &Raster<S>, wipe: Wipe, crop: &CropRect) -> Raster<S> {
    let mut out = frame.clone();
    let (w, h) = (f64::from(frame.width()), f64::from(frame.height()));
    let (left, right) = (w * crop.left, w * (1.0 - crop.right));
    let (top, bottom) = (h * crop.top, h * (1.0 - crop.bottom));
    let (line, sign) = match wipe.from {
        Side::Left => (left + (right - left) * wipe.shown, 1.0),
        Side::Right => (right - (right - left) * wipe.shown, -1.0),
        Side::Top => (top + (bottom - top) * wipe.shown, 1.0),
        Side::Bottom => (bottom - (bottom - top) * wipe.shown, -1.0),
    };
    let across = matches!(wipe.from, Side::Left | Side::Right);
    let part = |at: usize| ((line - at as f64 - 0.5) * sign + 0.5).clamp(0.0, 1.0);
    let columns: Vec<f64> = match across {
        true => (0..frame.width() as usize).map(part).collect(),
        false => Vec::new(),
    };
    let width = frame.width() as usize;
    for (y, row) in out.data_mut().chunks_exact_mut(width * 4).enumerate() {
        let whole = if across { 1.0 } else { part(y) };
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let part = columns.get(x).copied().unwrap_or(whole);
            px[3] = S::alpha_from_unit(px[3].unit() * part as f32);
        }
    }
    out
}

/// Whether [`soften`] changes anything.
pub(crate) fn softens(motion: &Motion) -> bool {
    motion.blur > 0.0 || motion.glow > 0.0
}

/// Blur and glow of a clip that lies on the canvas already, mixed in the light of the project.
pub(crate) fn soften<S: Draw>(
    layer: Arc<Raster<S>>,
    motion: &Motion,
    light: Light,
) -> Result<Arc<Raster<S>>> {
    let side = f64::from(layer.width().min(layer.height()));
    let sigma = |part: f64| (part * side).min(1000.0) as f32;
    let blurred = |layer: &Raster<S>, sigma: f32| {
        S::in_light(light, &[layer], |pictures| {
            Ok::<_, RenderError>(blur(pictures[0], sigma, BlurKind::Gaussian)?)
        })
    };
    let mut layer = layer;
    if motion.blur > 0.0 {
        layer = Arc::new(blurred(&layer, sigma(motion.blur))?);
    }
    if motion.glow > 0.0 {
        let glow = blurred(&layer, sigma(GLOW))?;
        let mut bright = (*layer).clone();
        composite_in(
            light,
            &mut bright,
            &glow,
            BlendMode::Screen,
            motion.glow as f32,
            None,
        )?;
        layer = Arc::new(bright);
    }
    Ok(layer)
}

#[cfg(test)]
mod tests {
    use reframe_frame::{Bright, Frame, HdrFrame};

    use super::*;

    #[test]
    fn highlights_of_an_hdr_picture_stay_when_it_is_softened() {
        let highlight = Bright::from_linear(4.0);
        let picture = [highlight, highlight, highlight, Bright::FULL];
        let picture = Arc::new(HdrFrame::filled(40, 40, picture).unwrap());
        let motion = Motion {
            blur: 0.05,
            ..Motion::REST
        };
        for light in [Light::Encoded, Light::Linear] {
            let soft = soften(Arc::clone(&picture), &motion, light).unwrap();
            let shown = soft.pixel(20, 20).unwrap()[0].to_linear();
            assert!((shown - 4.0).abs() < 0.05, "{light:?}: {shown}");
        }
    }

    #[test]
    fn a_wipe_shows_one_side_of_what_the_crop_leaves() {
        let frame = Frame::from_rgba(10, 2, vec![255; 80]).unwrap();
        let crop = CropRect {
            left: 0.2,
            ..CropRect::default()
        };
        let half = |from| wipe(&frame, Wipe { from, shown: 0.5 }, &crop);
        let row =
            |frame: &Frame| -> Vec<u8> { (0..10).map(|x| frame.pixel(x, 0).unwrap()[3]).collect() };
        let left = half(Side::Left);
        assert_eq!(row(&left), [255, 255, 255, 255, 255, 255, 0, 0, 0, 0]);
        let right = half(Side::Right);
        assert_eq!(row(&right), [0, 0, 0, 0, 0, 0, 255, 255, 255, 255]);
        let top = half(Side::Top);
        assert_eq!(top.pixel(3, 0).unwrap()[3], 255);
        assert_eq!(top.pixel(3, 1).unwrap()[3], 0);
    }
}
