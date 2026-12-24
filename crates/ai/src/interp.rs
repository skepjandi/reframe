//! Flow-based frame interpolation for smooth slow motion.
//!
//! For a pair `(a, b)` the forward flow `F` (a to b) and backward flow `G` (b to a) are
//! forward-splatted to the intermediate time `t`, nearest-surface-first (the larger motion wins a
//! contested pixel, which is the foreground of a typical occlusion). Each output pixel is then
//! sampled from both frames along the splatted flows and blended by temporal distance and by a
//! forward-backward consistency weight, so pixels that are only visible in one frame (disoccluded
//! or leaving the picture) are taken from that frame alone.

use crate::error::{AiError, check_range};
use crate::flow::{FlowConfig, FlowField, dense_flow};
use crate::gray::{analysis_gray, sample_rgba};
use reframe_frame::{Frame, Raster, Sample};

#[derive(Debug, Clone, PartialEq)]
pub struct InterpConfig {
    pub flow: FlowConfig,
    /// Forward-backward error (pixels) at which a source's weight has fallen to 1/e.
    pub consistency_px: f32,
    /// Longest side (pixels) the flow is solved at; larger frames are analysed at a halved size
    /// and the flow is scaled back up. Cost grows with the pixel count, so full-resolution flow
    /// makes slow motion on HD and 4K clips take minutes per second of video.
    pub analysis_side: usize,
}

impl Default for InterpConfig {
    fn default() -> InterpConfig {
        InterpConfig {
            flow: FlowConfig::default(),
            consistency_px: 1.5,
            analysis_side: 960,
        }
    }
}

impl InterpConfig {
    fn validate(&self) -> Result<(), AiError> {
        check_range("consistency_px", f64::from(self.consistency_px), 1e-3, 1e3)?;
        check_range("analysis_side", self.analysis_side as f64, 16.0, 16384.0)
    }
}

/// Both flows of a frame pair; reusable for any number of intermediate times.
#[derive(Debug, Clone, PartialEq)]
pub struct PairFlow {
    pub forward: FlowField,
    pub backward: FlowField,
}

/// Computes the flows of `a -> b` and `b -> a`, in the frames' own pixel units.
pub fn pair_flow(a: &Frame, b: &Frame, cfg: &InterpConfig) -> Result<PairFlow, AiError> {
    cfg.validate()?;
    check_pair(a, b)?;
    let (ga, gb) = (
        analysis_gray(a, cfg.analysis_side),
        analysis_gray(b, cfg.analysis_side),
    );
    let mut forward = dense_flow(&ga, &gb, &cfg.flow)?;
    let mut backward = dense_flow(&gb, &ga, &cfg.flow)?;
    let (w, h) = (a.width() as usize, a.height() as usize);
    if ga.width() != w || ga.height() != h {
        forward = forward.resized(w, h)?;
        backward = backward.resized(w, h)?;
    }
    Ok(PairFlow { forward, backward })
}

fn check_pair<S: Sample>(a: &Raster<S>, b: &Raster<S>) -> Result<(), AiError> {
    if a.width() != b.width() || a.height() != b.height() {
        return Err(AiError::SizeMismatch {
            index: 1,
            want_w: a.width(),
            want_h: a.height(),
            got_w: b.width(),
            got_h: b.height(),
        });
    }
    Ok(())
}

/// Forward-splats `flow` (displacement of each source pixel over the whole interval) to the
/// time `s` in 0..1, returning the displacement field living on the intermediate grid. Holes are
/// filled by iterated neighbour averaging.
fn splat(flow: &FlowField, s: f32) -> FlowField {
    let (w, h) = (flow.width(), flow.height());
    let mut u = vec![0.0f32; w * h];
    let mut v = vec![0.0f32; w * h];
    let mut mag = vec![-1.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let (fu, fv) = flow.at(x as isize, y as isize);
            let px = (x as f32 + s * fu).round();
            let py = (y as f32 + s * fv).round();
            if px < 0.0 || py < 0.0 || px >= w as f32 || py >= h as f32 {
                continue;
            }
            let i = py as usize * w + px as usize;
            let m = fu * fu + fv * fv;
            if m > mag[i] {
                mag[i] = m;
                u[i] = fu;
                v[i] = fv;
            }
        }
    }
    fill_holes(&mut u, &mut v, &mut mag, w, h);
    FlowField::from_parts(w, h, u, v).unwrap_or_else(|_| flow.clone())
}

fn fill_holes(u: &mut [f32], v: &mut [f32], mag: &mut [f32], w: usize, h: usize) {
    for _ in 0..(w + h) {
        if mag.iter().all(|&m| m >= 0.0) {
            return;
        }
        let (pu, pv, pm) = (u.to_vec(), v.to_vec(), mag.to_vec());
        let mut any = false;
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if pm[i] >= 0.0 {
                    continue;
                }
                let (mut su, mut sv, mut n) = (0.0, 0.0, 0.0);
                for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x as isize + dx, y as isize + dy);
                    if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if pm[j] >= 0.0 {
                        su += pu[j];
                        sv += pv[j];
                        n += 1.0;
                    }
                }
                if n > 0.0 {
                    u[i] = su / n;
                    v[i] = sv / n;
                    mag[i] = 0.0;
                    any = true;
                }
            }
        }
        if !any {
            return;
        }
    }
}

/// The frame at fraction `t` (0 = `a`, 1 = `b`) between `a` and `b`.
pub fn interpolate_with<S: Sample>(
    a: &Raster<S>,
    b: &Raster<S>,
    flows: &PairFlow,
    t: f32,
    cfg: &InterpConfig,
) -> Result<Raster<S>, AiError> {
    cfg.validate()?;
    check_pair(a, b)?;
    check_range("t", f64::from(t), 0.0, 1.0)?;
    let (w, h) = (a.width() as usize, a.height() as usize);
    if flows.forward.width() != w
        || flows.forward.height() != h
        || flows.backward.width() != w
        || flows.backward.height() != h
    {
        return Err(AiError::BadBuffer {
            w,
            h,
            got: flows.forward.u().len(),
        });
    }
    let ft = splat(&flows.forward, t);
    let gt = splat(&flows.backward, 1.0 - t);
    let inv_sigma2 = 1.0 / (cfg.consistency_px * cfg.consistency_px);
    let mut data = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let (xf, yf) = (x as f32, y as f32);
            let (fu, fv) = ft.at(x as isize, y as isize);
            let (gu, gv) = gt.at(x as isize, y as isize);
            // Where this pixel came from in `a` and `b`.
            let (ax, ay) = (xf - t * fu, yf - t * fv);
            let (bx, by) = (xf - (1.0 - t) * gu, yf - (1.0 - t) * gv);
            // Forward-backward consistency: following the flow out and back should return home.
            let (gb_u, gb_v) = flows.backward.sample(ax + fu, ay + fv);
            let ea = (fu + gb_u).hypot(fv + gb_v);
            let (fa_u, fa_v) = flows.forward.sample(bx + gu, by + gv);
            let eb = (gu + fa_u).hypot(gv + fa_v);
            let wa = (1.0 - t) * (-ea * ea * inv_sigma2).exp().max(1e-3);
            let wb = t * (-eb * eb * inv_sigma2).exp().max(1e-3);
            let (pa, pb) = (sample_rgba(a, ax, ay), sample_rgba(b, bx, by));
            let norm = wa + wb;
            let mixed = |c: usize| (pa[c] * wa + pb[c] * wb) / norm;
            data.extend([0, 1, 2].map(|c| S::from_level(mixed(c))));
            data.push(S::alpha_from_level(mixed(3)));
        }
    }
    Ok(Raster::from_rgba(a.width(), a.height(), data)?)
}

/// One-shot interpolation (computes the flows itself).
pub fn interpolate_frame(
    a: &Frame,
    b: &Frame,
    t: f32,
    cfg: &InterpConfig,
) -> Result<Frame, AiError> {
    let flows = pair_flow(a, b, cfg)?;
    interpolate_with(a, b, &flows, t, cfg)
}

/// Slow motion by an integer factor: every source frame followed by `factor - 1` in-betweens
/// (the last frame is kept as is), so `n` frames become `(n - 1) * factor + 1`.
pub fn slow_motion(
    frames: &[Frame],
    factor: u32,
    cfg: &InterpConfig,
) -> Result<Vec<Frame>, AiError> {
    cfg.validate()?;
    if frames.is_empty() {
        return Err(AiError::Empty("frame sequence"));
    }
    if factor == 0 || factor > 64 {
        return Err(AiError::InvalidParameter("factor"));
    }
    let mut out = Vec::with_capacity((frames.len() - 1) * factor as usize + 1);
    for pair in frames.windows(2) {
        let flows = pair_flow(&pair[0], &pair[1], cfg)?;
        out.push(pair[0].clone());
        for k in 1..factor {
            out.push(interpolate_with(
                &pair[0],
                &pair[1],
                &flows,
                k as f32 / factor as f32,
                cfg,
            )?);
        }
    }
    out.push(frames[frames.len() - 1].clone());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gray::Gray;
    use crate::motion::Similarity;
    use crate::testutil::{gray_to_frame, psnr, render, texture, view};

    fn cfg() -> InterpConfig {
        InterpConfig::default()
    }

    /// Luma with a 12 px border removed: content entering from outside cannot be recovered.
    fn luma(f: &Frame) -> Gray {
        let g = Gray::from_frame(f);
        view(
            &g,
            12.0,
            12.0,
            g.width().saturating_sub(24).max(1),
            g.height().saturating_sub(24).max(1),
        )
    }

    fn blend(a: &Frame, b: &Frame, t: f32) -> Gray {
        let (ga, gb) = (luma(a), luma(b));
        let d = ga
            .data()
            .iter()
            .zip(gb.data())
            .map(|(x, y)| x * (1.0 - t) + y * t)
            .collect();
        Gray::from_vec(ga.width(), ga.height(), d).unwrap()
    }

    #[test]
    fn translation_beats_blend_and_hits_psnr_floor() {
        let big = texture(170, 130, 5, 2.5);
        let at = |d: f32| gray_to_frame(&view(&big, 20.0 + d, 20.0 + 0.5 * d, 96, 80));
        let (a, b, truth) = (at(0.0), at(8.0), at(4.0));
        let mid = interpolate_frame(&a, &b, 0.5, &cfg()).unwrap();
        let p = psnr(&luma(&mid), &luma(&truth));
        let p_blend = psnr(&blend(&a, &b, 0.5), &luma(&truth));
        assert!(p > 28.0, "psnr {p}");
        assert!(p > p_blend + 8.0, "psnr {p} vs blend {p_blend}");
    }

    #[test]
    fn quarter_positions() {
        let big = texture(170, 130, 6, 2.5);
        let at = |d: f32| gray_to_frame(&view(&big, 20.0 + d, 20.0, 96, 80));
        let (a, b) = (at(0.0), at(8.0));
        let flows = pair_flow(&a, &b, &cfg()).unwrap();
        for t in [0.25f32, 0.75] {
            let mid = interpolate_with(&a, &b, &flows, t, &cfg()).unwrap();
            let p = psnr(&luma(&mid), &luma(&at(8.0 * t)));
            assert!(p > 30.0, "t {t}: psnr {p}");
        }
    }

    #[test]
    fn rotation_beats_blend() {
        let big = texture(220, 220, 7, 2.5);
        let pose = |deg: f64| {
            Similarity::about(
                48.0 + 60.0,
                40.0 + 60.0,
                60.0 - 48.0,
                60.0 - 40.0,
                deg.to_radians(),
                1.0,
            )
        };
        let at = |deg: f64| render(&big, pose(deg), 96, 80);
        let (a, b, truth) = (at(0.0), at(4.0), at(2.0));
        let mid = interpolate_frame(&a, &b, 0.5, &cfg()).unwrap();
        let p = psnr(&luma(&mid), &luma(&truth));
        let p_blend = psnr(&blend(&a, &b, 0.5), &luma(&truth));
        assert!(p > p_blend + 3.0, "psnr {p} vs blend {p_blend}");
        assert!(p > 28.0, "psnr {p}");
    }

    #[test]
    fn endpoints_reproduce_inputs() {
        let big = texture(120, 100, 9, 2.5);
        let a = gray_to_frame(&view(&big, 10.0, 10.0, 64, 64));
        let b = gray_to_frame(&view(&big, 15.0, 10.0, 64, 64));
        let at0 = interpolate_frame(&a, &b, 0.0, &cfg()).unwrap();
        let at1 = interpolate_frame(&a, &b, 1.0, &cfg()).unwrap();
        assert!(psnr(&luma(&at0), &luma(&a)) > 40.0);
        assert!(psnr(&luma(&at1), &luma(&b)) > 40.0);
    }

    #[test]
    fn disocclusion_takes_the_visible_frame() {
        // A bright square moves right over a textured background; behind it the background
        // appears. The in-between must not ghost: every pixel is close to the truth.
        let bg = texture(96, 80, 11, 2.0);
        let draw = |x0: usize| {
            let mut g = bg.clone();
            for y in 25..55 {
                for x in x0..x0 + 24 {
                    g.data_mut()[y * 96 + x] = 235.0;
                }
            }
            gray_to_frame(&g)
        };
        let (a, b, truth) = (draw(20), draw(40), draw(30));
        let mid = interpolate_frame(&a, &b, 0.5, &cfg()).unwrap();
        let p = psnr(&luma(&mid), &luma(&truth));
        let p_blend = psnr(&blend(&a, &b, 0.5), &luma(&truth));
        assert!(p > p_blend + 2.0, "psnr {p} vs blend {p_blend}");
    }

    #[test]
    fn slow_motion_counts_and_endpoints() {
        let big = texture(120, 100, 2, 2.5);
        let frames: Vec<Frame> = (0..3)
            .map(|i| gray_to_frame(&view(&big, 10.0 + 4.0 * i as f32, 10.0, 48, 48)))
            .collect();
        let out = slow_motion(&frames, 4, &cfg()).unwrap();
        assert_eq!(out.len(), 9);
        assert_eq!(out[0], frames[0]);
        assert_eq!(out[4], frames[1]);
        assert_eq!(out[8], frames[2]);
        let truth = gray_to_frame(&view(&big, 12.0, 10.0, 48, 48));
        assert!(psnr(&luma(&out[2]), &luma(&truth)) > 30.0);
        assert_eq!(
            slow_motion(&frames[..1], 3, &cfg()).unwrap(),
            frames[..1].to_vec()
        );
        assert_eq!(slow_motion(&frames, 1, &cfg()).unwrap(), frames);
    }

    #[test]
    fn capped_analysis_size_keeps_full_resolution_flow() {
        let big = texture(220, 160, 2, 2.5);
        let a = gray_to_frame(&view(&big, 10.0, 10.0, 160, 120));
        let b = gray_to_frame(&view(&big, 18.0, 10.0, 160, 120));
        let capped = InterpConfig {
            analysis_side: 80,
            ..cfg()
        };
        let flows = pair_flow(&a, &b, &capped).unwrap();
        assert_eq!((flows.forward.width(), flows.forward.height()), (160, 120));
        let (u, _) = flows.forward.mean();
        assert!(
            (u.abs() - 8.0).abs() < 1.5,
            "mean flow {u} should be about 8 px"
        );
        let bad = InterpConfig {
            analysis_side: 4,
            ..cfg()
        };
        assert!(matches!(
            pair_flow(&a, &b, &bad),
            Err(AiError::InvalidParameter(_))
        ));
    }

    #[test]
    fn errors() {
        let a = Frame::filled(8, 8, [1, 2, 3, 255]).unwrap();
        let b = Frame::filled(9, 8, [1, 2, 3, 255]).unwrap();
        assert!(matches!(
            interpolate_frame(&a, &b, 0.5, &cfg()),
            Err(AiError::SizeMismatch { .. })
        ));
        assert!(matches!(
            pair_flow(&a, &b, &cfg()),
            Err(AiError::SizeMismatch { .. })
        ));
        for t in [-0.1f32, 1.1, f32::NAN] {
            assert!(matches!(
                interpolate_frame(&a, &a, t, &cfg()),
                Err(AiError::InvalidParameter("t"))
            ));
        }
        let bad = InterpConfig {
            consistency_px: 0.0,
            ..cfg()
        };
        assert!(matches!(
            interpolate_frame(&a, &a, 0.5, &bad),
            Err(AiError::InvalidParameter(_))
        ));
        assert!(matches!(
            slow_motion(&[], 2, &cfg()),
            Err(AiError::Empty(_))
        ));
        assert!(matches!(
            slow_motion(std::slice::from_ref(&a), 0, &cfg()),
            Err(AiError::InvalidParameter("factor"))
        ));
        assert!(matches!(
            slow_motion(std::slice::from_ref(&a), 65, &cfg()),
            Err(AiError::InvalidParameter("factor"))
        ));
        let flows = pair_flow(&a, &a, &cfg()).unwrap();
        let other = Frame::filled(16, 16, [0, 0, 0, 255]).unwrap();
        assert!(matches!(
            interpolate_with(&other, &other, &flows, 0.5, &cfg()),
            Err(AiError::BadBuffer { .. })
        ));
    }

    #[test]
    fn degenerate_frames_do_not_panic() {
        let one = Frame::filled(1, 1, [9, 9, 9, 255]).unwrap();
        let out = interpolate_frame(&one, &one, 0.5, &cfg()).unwrap();
        assert_eq!(out.data(), one.data());
        let flat = Frame::filled(20, 20, [100, 50, 25, 200]).unwrap();
        assert_eq!(interpolate_frame(&flat, &flat, 0.3, &cfg()).unwrap(), flat);
    }

    #[test]
    fn splat_fills_holes_and_clips() {
        let f = FlowField::from_parts(4, 1, vec![10.0, 0.0, 0.0, 0.0], vec![0.0; 4]).unwrap();
        let s = splat(&f, 1.0);
        assert!(s.u().iter().all(|v| v.is_finite()));
        let moved = FlowField::from_parts(4, 1, vec![1.0; 4], vec![0.0; 4]).unwrap();
        let s = splat(&moved, 1.0);
        assert_eq!(s.at(0, 0), (1.0, 0.0)); // hole at x=0 filled from neighbour
    }

    #[test]
    fn deterministic() {
        let big = texture(100, 90, 4, 2.0);
        let a = gray_to_frame(&view(&big, 5.0, 5.0, 48, 48));
        let b = gray_to_frame(&view(&big, 9.0, 5.0, 48, 48));
        assert_eq!(
            interpolate_frame(&a, &b, 0.5, &cfg()).unwrap(),
            interpolate_frame(&a, &b, 0.5, &cfg()).unwrap()
        );
    }
}
