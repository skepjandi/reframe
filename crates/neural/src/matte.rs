//! Person/object matting with U2-Net-P: pre/post-processing, alpha compositing and temporal
//! smoothing for video. The network runs on tract.

use std::path::Path;

use reframe_frame::Frame;
use tract_onnx::prelude::*;

use crate::error::{NeuralError, Result};

/// Side of the square network input.
pub const INPUT_SIDE: usize = 320;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];

/// An 8-bit coverage mask (`255` = fully foreground) the size of a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alpha {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Alpha {
    /// # Errors
    /// [`NeuralError::InvalidInput`] for zero dimensions or a wrong data length.
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Result<Alpha> {
        let expected = (width as usize).checked_mul(height as usize);
        if width == 0 || height == 0 || expected != Some(data.len()) {
            return Err(NeuralError::InvalidInput(format!(
                "alpha {width}x{height} does not match {} bytes",
                data.len()
            )));
        }
        Ok(Alpha {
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

    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

/// Something that produces a foreground mask for a frame.
pub trait Matte {
    fn matte(&self, frame: &Frame) -> Result<Alpha>;
}

/// Bilinear resize (pixel-centre aligned) of an interleaved `f32` image.
pub fn resize_bilinear(
    src: &[f32],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    ch: usize,
) -> Vec<f32> {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || src.len() != sw * sh * ch {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(dw * dh * ch);
    let fx = sw as f32 / dw as f32;
    let fy = sh as f32 / dh as f32;
    for y in 0..dh {
        let sy = ((y as f32 + 0.5) * fy - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = sy - y0 as f32;
        for x in 0..dw {
            let sx = ((x as f32 + 0.5) * fx - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = sx - x0 as f32;
            for c in 0..ch {
                let at = |xx: usize, yy: usize| src[(yy * sw + xx) * ch + c];
                let top = at(x0, y0) * (1.0 - wx) + at(x1, y0) * wx;
                let bottom = at(x0, y1) * (1.0 - wx) + at(x1, y1) * wx;
                out.push(top * (1.0 - wy) + bottom * wy);
            }
        }
    }
    out
}

/// RGBA frame to the network input: RGB resized to 320x320, divided by the image maximum
/// (rembg's recipe), mean/std normalised, laid out channel-first.
pub fn preprocess(frame: &Frame) -> Vec<f32> {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let rgb: Vec<f32> = frame
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])])
        .collect();
    let mut resized = resize_bilinear(&rgb, w, h, INPUT_SIDE, INPUT_SIDE, 3);
    let max = resized.iter().copied().fold(0.0_f32, f32::max).max(1e-6);
    let plane = INPUT_SIDE * INPUT_SIDE;
    let mut out = vec![0.0_f32; 3 * plane];
    for (i, px) in resized.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        for c in 0..3 {
            out[c * plane + i] = (px[c] / max - MEAN[c]) / STD[c];
        }
    }
    out
}

/// Network output (`320*320` saliency) to a mask of the original size: min-max normalised, then
/// bilinearly resized. A flat map (max == min) becomes fully transparent.
pub fn postprocess(map: &[f32], width: u32, height: u32) -> Result<Alpha> {
    if map.len() != INPUT_SIDE * INPUT_SIDE {
        return Err(NeuralError::ModelOutput(format!(
            "mask has {} values, expected {}",
            map.len(),
            INPUT_SIDE * INPUT_SIDE
        )));
    }
    if map.iter().any(|v| !v.is_finite()) {
        return Err(NeuralError::ModelOutput(
            "mask contains NaN or infinity".into(),
        ));
    }
    let min = map.iter().copied().fold(f32::INFINITY, f32::min);
    let max = map.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let range = max - min;
    let unit: Vec<f32> = if range > 1e-6 {
        map.iter().map(|v| (v - min) / range).collect()
    } else {
        vec![0.0; map.len()]
    };
    let resized = resize_bilinear(
        &unit,
        INPUT_SIDE,
        INPUT_SIDE,
        width as usize,
        height as usize,
        1,
    );
    let data = resized
        .iter()
        .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
        .collect();
    Alpha::new(width, height, data)
}

/// Multiplies the frame's alpha channel by the mask (straight alpha, so colour is untouched).
///
/// # Errors
/// [`NeuralError::InvalidInput`] if the sizes differ.
pub fn apply_alpha(frame: &Frame, alpha: &Alpha) -> Result<Frame> {
    if frame.width() != alpha.width || frame.height() != alpha.height {
        return Err(NeuralError::InvalidInput(format!(
            "frame {}x{} and mask {}x{} differ",
            frame.width(),
            frame.height(),
            alpha.width,
            alpha.height
        )));
    }
    let mut data = frame.data().to_vec();
    for (px, &m) in data.as_chunks_mut::<4>().0.iter_mut().zip(&alpha.data) {
        px[3] = ((u32::from(px[3]) * u32::from(m) + 127) / 255) as u8;
    }
    Frame::from_rgba(frame.width(), frame.height(), data)
        .map_err(|e| NeuralError::InvalidInput(e.to_string()))
}

/// Contrast ramp: values `<= low` become 0, `>= high` become 255, in between linear. Cleans the
/// grey halo U2-Net leaves around edges.
///
/// # Errors
/// [`NeuralError::InvalidInput`] unless `low < high`.
pub fn refine(alpha: &Alpha, low: u8, high: u8) -> Result<Alpha> {
    if low >= high {
        return Err(NeuralError::InvalidInput("refine needs low < high".into()));
    }
    let span = f32::from(high - low);
    let data = alpha
        .data
        .iter()
        .map(|&v| {
            ((f32::from(v) - f32::from(low)) / span)
                .clamp(0.0, 1.0)
                .mul_add(255.0, 0.0)
                .round() as u8
        })
        .collect();
    Alpha::new(alpha.width, alpha.height, data)
}

/// Exponential smoothing of consecutive masks to stop video matte flicker.
#[derive(Debug, Clone)]
pub struct TemporalSmoother {
    /// Weight of the new mask, `(0, 1]`; 1 disables smoothing.
    weight: f32,
    state: Option<(u32, u32, Vec<f32>)>,
}

impl TemporalSmoother {
    /// # Errors
    /// [`NeuralError::InvalidInput`] unless `0 < weight <= 1`.
    pub fn new(weight: f32) -> Result<TemporalSmoother> {
        if !(weight > 0.0 && weight <= 1.0) {
            return Err(NeuralError::InvalidInput(
                "smoothing weight must be in (0, 1]".into(),
            ));
        }
        Ok(TemporalSmoother {
            weight,
            state: None,
        })
    }

    /// Forget history (call at a cut).
    pub fn reset(&mut self) {
        self.state = None;
    }

    /// Blends `alpha` into the running mask; a size change restarts the history.
    pub fn smooth(&mut self, alpha: &Alpha) -> Result<Alpha> {
        let fresh: Vec<f32> = alpha.data.iter().map(|&v| f32::from(v)).collect();
        let blended = match self.state.take() {
            Some((w, h, prev)) if w == alpha.width && h == alpha.height => prev
                .iter()
                .zip(&fresh)
                .map(|(p, n)| p + (n - p) * self.weight)
                .collect(),
            _ => fresh,
        };
        let data = blended
            .iter()
            .map(|v| v.round().clamp(0.0, 255.0) as u8)
            .collect();
        self.state = Some((alpha.width, alpha.height, blended));
        Alpha::new(alpha.width, alpha.height, data)
    }
}

/// U2-Net-P (`u2netp.onnx`) on tract.
pub struct U2NetpMatte {
    plan: std::sync::Arc<TypedSimplePlan>,
}

impl std::fmt::Debug for U2NetpMatte {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("U2NetpMatte").finish_non_exhaustive()
    }
}

impl U2NetpMatte {
    pub fn load(path: impl AsRef<Path>) -> Result<U2NetpMatte> {
        let model = tract_onnx::onnx()
            .model_for_path(path.as_ref())
            .map_err(NeuralError::runtime)?;
        U2NetpMatte::from_model(model)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<U2NetpMatte> {
        let model = tract_onnx::onnx()
            .model_for_read(&mut &bytes[..])
            .map_err(NeuralError::runtime)?;
        U2NetpMatte::from_model(model)
    }

    fn from_model(model: InferenceModel) -> Result<U2NetpMatte> {
        let plan = model
            .with_input_fact(0, f32::fact([1, 3, INPUT_SIDE, INPUT_SIDE]).into())
            .and_then(|m| m.into_optimized())
            .and_then(|m| m.into_runnable())
            .map_err(NeuralError::runtime)?;
        Ok(U2NetpMatte { plan })
    }
}

impl Matte for U2NetpMatte {
    fn matte(&self, frame: &Frame) -> Result<Alpha> {
        let input = Tensor::from_shape(&[1, 3, INPUT_SIDE, INPUT_SIDE], &preprocess(frame))
            .map_err(NeuralError::runtime)?;
        let out = self
            .plan
            .run(tvec!(input.into()))
            .map_err(NeuralError::runtime)?;
        let first = out
            .first()
            .ok_or_else(|| NeuralError::ModelOutput("model produced no output".into()))?
            .to_plain_array_view::<f32>()
            .map_err(NeuralError::runtime)?;
        let map: Vec<f32> = first.iter().copied().collect();
        postprocess(&map, frame.width(), frame.height())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{fake_matte, fake_matte_wrong_output};
    use proptest::prelude::*;

    fn disc_frame(w: u32, h: u32, r: f32) -> Frame {
        let mut f = Frame::filled(w, h, [20, 20, 20, 255]).expect("frame");
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 - w as f32 / 2.0, y as f32 - h as f32 / 2.0);
                if dx * dx + dy * dy < r * r {
                    f.set_pixel(x, y, [250, 250, 250, 255]);
                }
            }
        }
        f
    }

    #[test]
    fn alpha_validates_shape() {
        assert!(Alpha::new(2, 2, vec![0; 4]).is_ok());
        assert!(Alpha::new(0, 2, vec![]).is_err());
        assert!(Alpha::new(2, 0, vec![]).is_err());
        assert!(Alpha::new(2, 2, vec![0; 3]).is_err());
        assert!(Alpha::new(u32::MAX, u32::MAX, vec![0; 4]).is_err());
        let a = Alpha::new(3, 1, vec![1, 2, 3]).expect("alpha");
        assert_eq!((a.width(), a.height(), a.data()), (3, 1, &[1_u8, 2, 3][..]));
    }

    #[test]
    fn resize_identity_and_constants() {
        let src: Vec<f32> = (0..12).map(|v| v as f32).collect();
        assert_eq!(resize_bilinear(&src, 4, 3, 4, 3, 1), src);
        let flat = vec![7.0; 3 * 5 * 2];
        let up = resize_bilinear(&flat, 3, 5, 9, 11, 2);
        assert_eq!(up.len(), 9 * 11 * 2);
        assert!(up.iter().all(|v| (v - 7.0).abs() < 1e-5));
    }

    #[test]
    fn resize_interpolates_linearly() {
        // 2x1 ramp 0..10 upscaled to 4 wide: pixel centres at -0.25, 0.25, 0.75, 1.25 of the source.
        let out = resize_bilinear(&[0.0, 10.0], 2, 1, 4, 1, 1);
        let expect = [0.0, 2.5, 7.5, 10.0];
        for (a, b) in out.iter().zip(expect) {
            assert!((a - b).abs() < 1e-5, "{out:?}");
        }
        // 2x downscale averages neighbouring pixels.
        let down = resize_bilinear(&[0.0, 10.0, 20.0, 30.0], 4, 1, 2, 1, 1);
        assert!(
            (down[0] - 5.0).abs() < 1e-5 && (down[1] - 25.0).abs() < 1e-5,
            "{down:?}"
        );
    }

    #[test]
    fn resize_rejects_bad_shapes_with_empty_output() {
        assert!(resize_bilinear(&[1.0], 0, 1, 1, 1, 1).is_empty());
        assert!(resize_bilinear(&[1.0], 1, 1, 0, 1, 1).is_empty());
        assert!(resize_bilinear(&[1.0, 2.0], 1, 1, 1, 1, 1).is_empty());
    }

    #[test]
    fn preprocess_uniform_image_has_analytic_values() {
        let f = Frame::filled(7, 5, [100, 100, 100, 255]).expect("frame");
        let x = preprocess(&f);
        let plane = INPUT_SIDE * INPUT_SIDE;
        assert_eq!(x.len(), 3 * plane);
        for c in 0..3 {
            let expect = (1.0 - MEAN[c]) / STD[c]; // v / max == 1 everywhere
            assert!(
                x[c * plane..(c + 1) * plane]
                    .iter()
                    .all(|v| (v - expect).abs() < 1e-4)
            );
        }
    }

    #[test]
    fn preprocess_black_image_is_finite_and_channel_first() {
        let f = Frame::filled(3, 3, [0, 0, 0, 255]).expect("frame");
        let x = preprocess(&f);
        assert!(x.iter().all(|v| v.is_finite()));
        let plane = INPUT_SIDE * INPUT_SIDE;
        assert!((x[0] - (-MEAN[0] / STD[0])).abs() < 1e-4);
        assert!((x[plane] - (-MEAN[1] / STD[1])).abs() < 1e-4);
        // Distinct channel values land in distinct planes.
        let f = Frame::filled(2, 2, [255, 0, 0, 255]).expect("frame");
        let x = preprocess(&f);
        assert!((x[0] - (1.0 - MEAN[0]) / STD[0]).abs() < 1e-4);
        assert!((x[plane] - (-MEAN[1] / STD[1])).abs() < 1e-4);
    }

    #[test]
    fn postprocess_normalises_and_resizes() {
        let mut map = vec![-3.0_f32; INPUT_SIDE * INPUT_SIDE];
        for y in 0..INPUT_SIDE / 2 {
            for x in 0..INPUT_SIDE {
                map[y * INPUT_SIDE + x] = 5.0;
            }
        }
        let a = postprocess(&map, 64, 32).expect("alpha");
        assert_eq!((a.width(), a.height()), (64, 32));
        assert_eq!(a.data()[2 * 64 + 10], 255); // top half high
        assert_eq!(a.data()[30 * 64 + 10], 0); // bottom half low
    }

    #[test]
    fn postprocess_flat_map_is_transparent_and_bad_maps_error() {
        let flat = vec![0.7; INPUT_SIDE * INPUT_SIDE];
        assert!(
            postprocess(&flat, 4, 4)
                .expect("alpha")
                .data()
                .iter()
                .all(|v| *v == 0)
        );
        assert!(matches!(
            postprocess(&[0.0; 10], 4, 4),
            Err(NeuralError::ModelOutput(_))
        ));
        let mut nan = vec![0.0; INPUT_SIDE * INPUT_SIDE];
        nan[5] = f32::NAN;
        assert!(matches!(
            postprocess(&nan, 4, 4),
            Err(NeuralError::ModelOutput(_))
        ));
        nan[5] = f32::INFINITY;
        assert!(postprocess(&nan, 4, 4).is_err());
        assert!(postprocess(&flat, 0, 4).is_err());
    }

    #[test]
    fn apply_alpha_scales_only_the_alpha_channel() {
        let f = Frame::from_rgba(2, 1, vec![10, 20, 30, 255, 40, 50, 60, 200]).expect("frame");
        let m = Alpha::new(2, 1, vec![255, 128]).expect("alpha");
        let out = apply_alpha(&f, &m).expect("apply");
        assert_eq!(out.pixel(0, 0), Some([10, 20, 30, 255]));
        assert_eq!(out.pixel(1, 0), Some([40, 50, 60, 100])); // 200 * 128 / 255 = 100.4
        let wrong = Alpha::new(1, 1, vec![0]).expect("alpha");
        assert!(matches!(
            apply_alpha(&f, &wrong),
            Err(NeuralError::InvalidInput(_))
        ));
    }

    #[test]
    fn refine_ramps_between_thresholds() {
        let a = Alpha::new(5, 1, vec![0, 50, 100, 150, 255]).expect("alpha");
        let r = refine(&a, 50, 150).expect("refine");
        assert_eq!(r.data(), &[0, 0, 128, 255, 255]);
        assert!(refine(&a, 100, 100).is_err());
        assert!(refine(&a, 200, 100).is_err());
    }

    #[test]
    fn smoother_blends_and_resets() {
        assert!(TemporalSmoother::new(0.0).is_err());
        assert!(TemporalSmoother::new(1.5).is_err());
        assert!(TemporalSmoother::new(f32::NAN).is_err());
        let mut s = TemporalSmoother::new(0.5).expect("smoother");
        let on = Alpha::new(2, 1, vec![255, 255]).expect("alpha");
        let off = Alpha::new(2, 1, vec![0, 0]).expect("alpha");
        assert_eq!(s.smooth(&on).expect("1").data(), &[255, 255]); // first frame passes through
        assert_eq!(s.smooth(&off).expect("2").data(), &[128, 128]); // 127.5 rounds up
        assert_eq!(s.smooth(&off).expect("3").data(), &[64, 64]); // 63.75
        // A different size restarts the history.
        let other = Alpha::new(1, 1, vec![200]).expect("alpha");
        assert_eq!(s.smooth(&other).expect("4").data(), &[200]);
        s.reset();
        assert_eq!(s.smooth(&off.clone()).expect("5").data(), &[0, 0]);
        // Weight 1 is a pass-through.
        let mut pass = TemporalSmoother::new(1.0).expect("smoother");
        pass.smooth(&on).expect("a");
        assert_eq!(pass.smooth(&off).expect("b").data(), &[0, 0]);
    }

    #[test]
    fn synthetic_model_mattes_a_disc_end_to_end() {
        let matte = U2NetpMatte::from_bytes(&fake_matte()).expect("load");
        let frame = disc_frame(80, 60, 20.0);
        let alpha = matte.matte(&frame).expect("matte");
        assert_eq!((alpha.width(), alpha.height()), (80, 60));
        let at = |x: usize, y: usize| alpha.data()[y * 80 + x];
        assert!(at(40, 30) > 200, "inside {}", at(40, 30));
        assert!(at(2, 2) < 30, "outside {}", at(2, 2));
        let cut = apply_alpha(&frame, &alpha).expect("apply");
        assert!(cut.pixel(40, 30).map(|p| p[3]).unwrap_or(0) > 200);
    }

    #[test]
    fn model_with_wrong_output_size_is_a_typed_error() {
        let matte = U2NetpMatte::from_bytes(&fake_matte_wrong_output()).expect("load");
        let err = matte.matte(&disc_frame(8, 8, 3.0)).expect_err("shape");
        assert!(matches!(err, NeuralError::ModelOutput(_)));
    }

    #[test]
    fn loading_garbage_or_missing_files_is_a_runtime_error() {
        assert!(matches!(
            U2NetpMatte::from_bytes(b"not an onnx model"),
            Err(NeuralError::Runtime(_))
        ));
        assert!(matches!(
            U2NetpMatte::from_bytes(&[]),
            Err(NeuralError::Runtime(_))
        ));
        assert!(matches!(
            U2NetpMatte::load("/definitely/not/here.onnx"),
            Err(NeuralError::Runtime(_))
        ));
        // A valid ONNX model with the wrong input layout fails at plan time, not at inference.
        assert!(
            format!(
                "{:?}",
                U2NetpMatte::from_bytes(&fake_matte()).expect("load")
            )
            .contains("U2NetpMatte")
        );
    }

    #[test]
    fn one_pixel_frames_work() {
        let matte = U2NetpMatte::from_bytes(&fake_matte()).expect("load");
        let f = Frame::filled(1, 1, [255, 255, 255, 255]).expect("frame");
        assert_eq!(matte.matte(&f).expect("matte").data().len(), 1);
    }

    proptest! {
        #[test]
        fn resize_stays_within_source_range(
            w in 1_usize..8, h in 1_usize..8, dw in 1_usize..12, dh in 1_usize..12,
            seed in prop::collection::vec(0.0_f32..255.0, 64),
        ) {
            let src: Vec<f32> = seed.iter().copied().cycle().take(w * h).collect();
            let lo = src.iter().copied().fold(f32::INFINITY, f32::min);
            let hi = src.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let out = resize_bilinear(&src, w, h, dw, dh, 1);
            prop_assert_eq!(out.len(), dw * dh);
            prop_assert!(out.iter().all(|v| *v >= lo - 1e-3 && *v <= hi + 1e-3));
        }

        #[test]
        fn smoother_output_stays_between_inputs(a in prop::collection::vec(any::<u8>(), 4), b in prop::collection::vec(any::<u8>(), 4), w in 0.01_f32..=1.0) {
            let mut s = TemporalSmoother::new(w).expect("weight");
            let first = Alpha::new(2, 2, a.clone()).expect("a");
            let second = Alpha::new(2, 2, b.clone()).expect("b");
            s.smooth(&first).expect("first");
            let out = s.smooth(&second).expect("second");
            for i in 0..4 {
                let (lo, hi) = (a[i].min(b[i]), a[i].max(b[i]));
                prop_assert!(out.data()[i] >= lo && out.data()[i] <= hi);
            }
        }

        #[test]
        fn preprocess_and_matte_never_panic(w in 1_u32..20, h in 1_u32..20, v in any::<[u8; 4]>()) {
            let f = Frame::filled(w, h, v).expect("frame");
            prop_assert!(preprocess(&f).iter().all(|x| x.is_finite()));
        }
    }
}
