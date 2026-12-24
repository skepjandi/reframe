//! What animations do to the picture of a clip, beyond where it is and how strongly it shows.

use std::sync::Arc;

use reframe_core::motion::{Motion, Side, Wipe};
use reframe_core::visual::CropRect;
use reframe_engine::{BlendMode, BlurKind, blur, composite};
use reframe_frame::Frame;

use crate::error::Result;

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
pub(crate) fn wipe(frame: &Frame, wipe: Wipe, crop: &CropRect) -> Frame {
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
            px[3] = (f64::from(px[3]) * part).round() as u8;
        }
    }
    out
}

/// Blur and glow of a clip that lies on the canvas already.
pub(crate) fn soften(layer: Arc<Frame>, motion: &Motion) -> Result<Arc<Frame>> {
    let side = f64::from(layer.width().min(layer.height()));
    let sigma = |part: f64| (part * side).min(1000.0) as f32;
    let mut layer = layer;
    if motion.blur > 0.0 {
        layer = Arc::new(blur(&layer, sigma(motion.blur), BlurKind::Gaussian)?);
    }
    if motion.glow > 0.0 {
        let light = blur(&layer, sigma(GLOW), BlurKind::Gaussian)?;
        let mut bright = (*layer).clone();
        composite(
            &mut bright,
            &light,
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
    use super::*;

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
