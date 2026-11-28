//! Auto reframe: a smoothly moving crop window of a target aspect ratio that keeps the subject in.
//!
//! The subject position per frame comes from the region tracker when the user gave a region, and
//! from saliency (spectral residual, colour contrast and motion energy) otherwise; frames where
//! the tracker reports the subject lost reuse the last known position. The crop centre follows
//! the subject along a Gaussian-smoothed path, and a clamp-then-smooth fixed point guarantees
//! the subject stays inside the crop (inside a `margin` fraction of it) while keeping the path
//! free of the kinks a plain clamp would add.

use crate::error::{AiError, check_range};
use crate::gray::{common_size, sample_rgba, to_u8};
use crate::saliency::{SaliencyConfig, saliency_map, weighted_centroid};
use crate::stabilize::gaussian_smooth;
use crate::track::{Rect, TrackStatus, TrackerConfig, track_region};
use reframe_core::{FrameRate, Ticks};
use reframe_frame::Frame;

#[derive(Debug, Clone, PartialEq)]
pub struct ReframeConfig {
    /// Target width / height of the crop.
    pub target_aspect: f64,
    /// 1.0 is the largest window of that aspect; larger values crop tighter.
    pub zoom: f64,
    /// Std-dev, in frames, of the crop path smoothing.
    pub smoothing_sigma_frames: f64,
    /// Fraction of the crop half-size around its centre the subject may use (0..1); the rest is
    /// headroom that keeps the subject off the edge.
    pub safe_fraction: f64,
    /// Exponent applied to saliency before taking the centroid.
    pub saliency_power: f32,
    pub saliency: SaliencyConfig,
    pub tracker: TrackerConfig,
}

impl Default for ReframeConfig {
    fn default() -> ReframeConfig {
        ReframeConfig {
            target_aspect: 9.0 / 16.0,
            zoom: 1.0,
            smoothing_sigma_frames: 8.0,
            safe_fraction: 0.7,
            saliency_power: 4.0,
            saliency: SaliencyConfig::default(),
            tracker: TrackerConfig::default(),
        }
    }
}

impl ReframeConfig {
    fn validate(&self) -> Result<(), AiError> {
        check_range("target_aspect", self.target_aspect, 0.01, 100.0)?;
        check_range("zoom", self.zoom, 1.0, 20.0)?;
        check_range(
            "smoothing_sigma_frames",
            self.smoothing_sigma_frames,
            0.0,
            10_000.0,
        )?;
        check_range("safe_fraction", self.safe_fraction, 0.05, 1.0)?;
        check_range("saliency_power", f64::from(self.saliency_power), 0.1, 32.0)?;
        self.saliency.validate()?;
        self.tracker.validate()
    }
}

/// Crop window in source pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl CropRect {
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 <= self.x + self.w && p.1 >= self.y && p.1 <= self.y + self.h
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropKeyframe {
    pub frame: usize,
    pub time: Ticks,
    pub rect: CropRect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReframePlan {
    pub keyframes: Vec<CropKeyframe>,
    /// The subject position the crop followed, per frame (source pixels).
    pub focus: Vec<(f32, f32)>,
    /// Largest third difference of the crop centre, in pixels per frame cubed.
    pub max_jerk: f64,
}

/// Size of the crop window for a frame size.
pub fn crop_size(fw: u32, fh: u32, aspect: f64, zoom: f64) -> (f32, f32) {
    let (fw, fh) = (f64::from(fw), f64::from(fh));
    let (w, h) = if aspect <= fw / fh {
        (fh * aspect, fh)
    } else {
        (fw, fw / aspect)
    };
    ((w / zoom) as f32, (h / zoom) as f32)
}

/// Subject position per frame.
fn focus_path(
    frames: &[Frame],
    rate: FrameRate,
    subject: Option<(usize, Rect)>,
    cfg: &ReframeConfig,
) -> Result<Vec<(f32, f32)>, AiError> {
    let (fw, fh) = common_size(frames)?;
    let mut focus: Vec<Option<(f32, f32)>> = vec![None; frames.len()];
    if let Some((start, rect)) = subject {
        let track = track_region(frames, rate, start, rect, &cfg.tracker)?;
        // The tracker only covers frames from `start`; earlier frames are tracked backwards on the
        // reversed sequence so the whole clip follows the subject.
        for s in &track.samples {
            if s.status != TrackStatus::Lost {
                focus[s.frame] = Some(s.center);
            }
        }
        if start > 0 {
            let reversed: Vec<Frame> = frames[..=start].iter().rev().cloned().collect();
            let back = track_region(&reversed, rate, 0, rect, &cfg.tracker)?;
            for s in &back.samples {
                if s.status != TrackStatus::Lost {
                    focus[start - s.frame] = Some(s.center);
                }
            }
        }
    } else {
        for (i, f) in frames.iter().enumerate() {
            let prev = if i > 0 { Some(&frames[i - 1]) } else { None };
            let map = saliency_map(f, prev, &cfg.saliency)?;
            let sx = fw as f32 / map.width() as f32;
            let sy = fh as f32 / map.height() as f32;
            focus[i] = weighted_centroid(&map, cfg.saliency_power)
                .map(|(x, y)| ((x + 0.5) * sx, (y + 0.5) * sy));
        }
    }
    let centre = (fw as f32 * 0.5, fh as f32 * 0.5);
    let mut last = focus.iter().flatten().next().copied().unwrap_or(centre);
    Ok(focus
        .iter()
        .map(|f| {
            if let Some(p) = f {
                last = *p;
            }
            last
        })
        .collect())
}

/// Gaussian smoothing whose ends are extended by point reflection about the first and last
/// sample, so a linear trend passes through unchanged instead of being pulled inward.
fn smooth_extended(x: &[f64], sigma: f64) -> Vec<f64> {
    let n = x.len();
    let pad = ((3.0 * sigma).ceil() as usize).min(n.saturating_sub(1));
    if pad == 0 || n < 2 {
        return gaussian_smooth(x, sigma);
    }
    let mut ext = Vec::with_capacity(n + 2 * pad);
    ext.extend((1..=pad).rev().map(|k| 2.0 * x[0] - x[k]));
    ext.extend_from_slice(x);
    ext.extend((1..=pad).map(|k| 2.0 * x[n - 1] - x[n - 1 - k]));
    gaussian_smooth(&ext, sigma)[pad..pad + n].to_vec()
}

/// Smooths `path` while keeping every point within `[lo, hi]` of the matching bounds.
fn constrained_smooth(path: &[f64], lo: &[f64], hi: &[f64], sigma: f64) -> Vec<f64> {
    let clamp = |p: &[f64]| -> Vec<f64> {
        p.iter()
            .zip(lo.iter().zip(hi))
            .map(|(v, (l, h))| v.clamp(*l, *h))
            .collect()
    };
    let mut c = smooth_extended(path, sigma);
    for _ in 0..8 {
        c = smooth_extended(&clamp(&c), sigma * 0.5);
    }
    clamp(&c)
}

fn third_difference_peak(c: &[f64]) -> f64 {
    c.windows(4)
        .map(|w| (w[3] - 3.0 * w[2] + 3.0 * w[1] - w[0]).abs())
        .fold(0.0, f64::max)
}

/// Plans crop keyframes (one per frame) for the clip. `subject` is `(frame, region)` when the user
/// picked something to follow.
pub fn plan_reframe(
    frames: &[Frame],
    rate: FrameRate,
    subject: Option<(usize, Rect)>,
    cfg: &ReframeConfig,
) -> Result<ReframePlan, AiError> {
    cfg.validate()?;
    let (fw, fh) = common_size(frames)?;
    let focus = focus_path(frames, rate, subject, cfg)?;
    let (cw, ch) = crop_size(fw, fh, cfg.target_aspect, cfg.zoom);
    let (half_w, half_h) = (f64::from(cw) * 0.5, f64::from(ch) * 0.5);
    let axis = |select: fn(&(f32, f32)) -> f32, half: f64, frame_len: u32| -> Vec<f64> {
        let raw: Vec<f64> = focus.iter().map(|p| f64::from(select(p))).collect();
        let reach = half * cfg.safe_fraction;
        let (min_c, max_c) = (half, (f64::from(frame_len) - half).max(half));
        let lo: Vec<f64> = raw
            .iter()
            .map(|v| (v - reach).clamp(min_c, max_c))
            .collect();
        let hi: Vec<f64> = raw
            .iter()
            .map(|v| (v + reach).clamp(min_c, max_c))
            .collect();
        constrained_smooth(&raw, &lo, &hi, cfg.smoothing_sigma_frames)
    };
    let cx = axis(|p| p.0, half_w, fw);
    let cy = axis(|p| p.1, half_h, fh);
    let mut keyframes = Vec::with_capacity(frames.len());
    for i in 0..frames.len() {
        keyframes.push(CropKeyframe {
            frame: i,
            time: rate.frame_start(i as i64)?,
            rect: CropRect {
                x: (cx[i] - half_w) as f32,
                y: (cy[i] - half_h) as f32,
                w: cw,
                h: ch,
            },
        });
    }
    let max_jerk = third_difference_peak(&cx).max(third_difference_peak(&cy));
    Ok(ReframePlan {
        keyframes,
        focus,
        max_jerk,
    })
}

/// Drops keyframes whose crop position and size are reproduced within `tolerance_px` by linear
/// interpolation between the kept neighbours (Ramer-Douglas-Peucker over frame index).
pub fn simplify_keyframes(
    keys: &[CropKeyframe],
    tolerance_px: f32,
) -> Result<Vec<CropKeyframe>, AiError> {
    check_range("tolerance_px", f64::from(tolerance_px), 0.0, 1e6)?;
    if keys.len() <= 2 {
        return Ok(keys.to_vec());
    }
    let mut keep = vec![false; keys.len()];
    keep[0] = true;
    keep[keys.len() - 1] = true;
    let mut stack = vec![(0usize, keys.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (mut worst, mut at) = (0.0f32, None);
        for i in a + 1..b {
            let t = (keys[i].frame - keys[a].frame) as f32
                / (keys[b].frame - keys[a].frame).max(1) as f32;
            let lerp = |f: fn(&CropRect) -> f32| {
                f(&keys[a].rect) + (f(&keys[b].rect) - f(&keys[a].rect)) * t
            };
            let err = (lerp(|r| r.x) - keys[i].rect.x)
                .abs()
                .max((lerp(|r| r.y) - keys[i].rect.y).abs())
                .max((lerp(|r| r.w) - keys[i].rect.w).abs())
                .max((lerp(|r| r.h) - keys[i].rect.h).abs());
            if err > worst {
                worst = err;
                at = Some(i);
            }
        }
        if let (Some(i), true) = (at, worst > tolerance_px) {
            keep[i] = true;
            stack.push((a, i));
            stack.push((i, b));
        }
    }
    Ok(keys
        .iter()
        .zip(&keep)
        .filter(|(_, k)| **k)
        .map(|(k, _)| *k)
        .collect())
}

/// Renders `rect` of `frame` at `out_w` x `out_h` (bilinear).
pub fn render_crop(
    frame: &Frame,
    rect: &CropRect,
    out_w: u32,
    out_h: u32,
) -> Result<Frame, AiError> {
    if out_w == 0 || out_h == 0 || u64::from(out_w) * u64::from(out_h) > 1 << 26 {
        return Err(AiError::InvalidParameter("output size"));
    }
    let finite =
        rect.x.is_finite() && rect.y.is_finite() && rect.w.is_finite() && rect.h.is_finite();
    if !finite || rect.w <= 0.0 || rect.h <= 0.0 {
        return Err(AiError::InvalidParameter("rect"));
    }
    let mut data = Vec::with_capacity((out_w * out_h * 4) as usize);
    for y in 0..out_h {
        for x in 0..out_w {
            let sx = rect.x + (x as f32 + 0.5) / out_w as f32 * rect.w - 0.5;
            let sy = rect.y + (y as f32 + 0.5) / out_h as f32 * rect.h - 0.5;
            data.extend(sample_rgba(frame, sx, sy).map(to_u8));
        }
    }
    Ok(Frame::from_rgba(out_w, out_h, data)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gray::Gray;
    use crate::testutil::{gray_to_frame, texture};

    const RATE: FrameRate = FrameRate::FPS_30;

    /// Frames of a textured square moving linearly over a smooth dark background.
    fn moving_scene(
        n: usize,
        w: usize,
        h: usize,
        from: (f32, f32),
        to: (f32, f32),
        side: usize,
    ) -> (Vec<Frame>, Vec<(f32, f32)>) {
        let bg = texture(w, h, 77, 6.0);
        let obj = texture(side, side, 5, 1.2);
        let mut frames = Vec::new();
        let mut centres = Vec::new();
        for i in 0..n {
            let t = i as f32 / (n - 1).max(1) as f32;
            let (cx, cy) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            let (x0, y0) = (
                (cx - side as f32 / 2.0).round() as usize,
                (cy - side as f32 / 2.0).round() as usize,
            );
            let mut g =
                Gray::from_vec(w, h, bg.data().iter().map(|v| 30.0 + v * 0.1).collect()).unwrap();
            for y in 0..side {
                for x in 0..side {
                    g.data_mut()[(y0 + y) * w + x0 + x] = 100.0 + obj.data()[y * side + x] * 0.6;
                }
            }
            frames.push(gray_to_frame(&g));
            centres.push((x0 as f32 + side as f32 / 2.0, y0 as f32 + side as f32 / 2.0));
        }
        (frames, centres)
    }

    fn start_rect(c: (f32, f32), side: f32) -> Rect {
        Rect {
            x: c.0 - side / 2.0,
            y: c.1 - side / 2.0,
            w: side,
            h: side,
        }
    }

    #[test]
    fn crop_size_matches_aspect() {
        let (w, h) = crop_size(1920, 1080, 9.0 / 16.0, 1.0);
        assert!((w - 607.5).abs() < 0.01 && (h - 1080.0).abs() < 0.01);
        let (w, h) = crop_size(1080, 1920, 16.0 / 9.0, 1.0);
        assert!((w - 1080.0).abs() < 0.01 && (h - 607.5).abs() < 0.01);
        let (w, h) = crop_size(100, 100, 1.0, 2.0);
        assert_eq!((w, h), (50.0, 50.0));
    }

    #[test]
    fn tracked_subject_stays_inside_the_crop() {
        let (frames, centres) = moving_scene(40, 160, 90, (30.0, 45.0), (130.0, 45.0), 18);
        let plan = plan_reframe(
            &frames,
            RATE,
            Some((0, start_rect(centres[0], 18.0))),
            &ReframeConfig::default(),
        )
        .unwrap();
        assert_eq!(plan.keyframes.len(), 40);
        for (k, c) in plan.keyframes.iter().zip(&centres) {
            assert!(
                k.rect.contains(*c),
                "frame {}: {c:?} outside {:?}",
                k.frame,
                k.rect
            );
            assert!(k.rect.x >= -1e-3 && k.rect.x + k.rect.w <= 160.001);
            assert_eq!(k.time, RATE.frame_start(k.frame as i64).unwrap());
        }
        assert!(plan.max_jerk < 0.2, "jerk {}", plan.max_jerk);
        let (a, b) = (
            plan.keyframes[0].rect.center().0,
            plan.keyframes[39].rect.center().0,
        );
        assert!(
            b - a > 40.0,
            "crop must travel with the subject: {a} -> {b}"
        );
    }

    #[test]
    fn tracking_from_a_middle_frame_covers_earlier_frames() {
        let (frames, centres) = moving_scene(30, 160, 90, (30.0, 45.0), (130.0, 45.0), 18);
        let plan = plan_reframe(
            &frames,
            RATE,
            Some((15, start_rect(centres[15], 18.0))),
            &ReframeConfig::default(),
        )
        .unwrap();
        for (k, c) in plan.keyframes.iter().zip(&centres) {
            assert!(k.rect.contains(*c), "frame {}", k.frame);
        }
    }

    #[test]
    fn saliency_only_follows_the_object() {
        let (frames, centres) = moving_scene(40, 160, 90, (35.0, 45.0), (125.0, 45.0), 20);
        let plan = plan_reframe(&frames, RATE, None, &ReframeConfig::default()).unwrap();
        let inside = plan
            .keyframes
            .iter()
            .zip(&centres)
            .filter(|(k, c)| k.rect.contains(**c))
            .count();
        assert!(inside >= 38, "subject inside crop in {inside}/40 frames");
        assert!(plan.max_jerk < 0.5, "jerk {}", plan.max_jerk);
    }

    #[test]
    fn zoom_makes_the_window_smaller_and_still_contains_subject() {
        let (frames, centres) = moving_scene(30, 160, 90, (40.0, 40.0), (120.0, 50.0), 18);
        let cfg = ReframeConfig {
            zoom: 1.5,
            ..ReframeConfig::default()
        };
        let plan =
            plan_reframe(&frames, RATE, Some((0, start_rect(centres[0], 18.0))), &cfg).unwrap();
        assert!((plan.keyframes[0].rect.h - 60.0).abs() < 0.01);
        for (k, c) in plan.keyframes.iter().zip(&centres) {
            assert!(k.rect.contains(*c));
            assert!(k.rect.y >= -1e-3 && k.rect.y + k.rect.h <= 90.001);
        }
    }

    #[test]
    fn landscape_target_from_portrait_source() {
        let (frames, centres) = moving_scene(20, 90, 160, (45.0, 40.0), (45.0, 120.0), 18);
        let cfg = ReframeConfig {
            target_aspect: 16.0 / 9.0,
            ..ReframeConfig::default()
        };
        let plan =
            plan_reframe(&frames, RATE, Some((0, start_rect(centres[0], 18.0))), &cfg).unwrap();
        for (k, c) in plan.keyframes.iter().zip(&centres) {
            assert!(k.rect.contains(*c));
            assert!((k.rect.w - 90.0).abs() < 0.01);
        }
    }

    #[test]
    fn static_scene_gives_a_static_crop() {
        let f = Frame::filled(64, 48, [40, 40, 40, 255]).unwrap();
        let plan = plan_reframe(&vec![f; 10], RATE, None, &ReframeConfig::default()).unwrap();
        assert_eq!(plan.max_jerk, 0.0);
        let first = plan.keyframes[0].rect;
        assert!(plan.keyframes.iter().all(|k| k.rect == first));
        let (cx, _) = first.center();
        assert!((cx - 32.0).abs() < 1.0, "no subject: centred, got {cx}");
    }

    #[test]
    fn single_frame_and_tiny_sizes() {
        let f = Frame::filled(1, 1, [1, 2, 3, 255]).unwrap();
        let plan = plan_reframe(&[f], RATE, None, &ReframeConfig::default()).unwrap();
        assert_eq!(plan.keyframes.len(), 1);
        assert!(plan.keyframes[0].rect.w > 0.0);
    }

    #[test]
    fn errors() {
        let f = Frame::filled(32, 32, [9, 9, 9, 255]).unwrap();
        assert!(matches!(
            plan_reframe(&[], RATE, None, &ReframeConfig::default()),
            Err(AiError::Empty(_))
        ));
        let other = Frame::filled(16, 16, [9, 9, 9, 255]).unwrap();
        assert!(matches!(
            plan_reframe(&[f.clone(), other], RATE, None, &ReframeConfig::default()),
            Err(AiError::SizeMismatch { .. })
        ));
        for bad in [
            ReframeConfig {
                target_aspect: 0.0,
                ..ReframeConfig::default()
            },
            ReframeConfig {
                zoom: 0.5,
                ..ReframeConfig::default()
            },
            ReframeConfig {
                smoothing_sigma_frames: -1.0,
                ..ReframeConfig::default()
            },
            ReframeConfig {
                safe_fraction: 0.0,
                ..ReframeConfig::default()
            },
            ReframeConfig {
                saliency_power: f32::NAN,
                ..ReframeConfig::default()
            },
            ReframeConfig {
                saliency: SaliencyConfig {
                    analysis_side: 1,
                    ..SaliencyConfig::default()
                },
                ..ReframeConfig::default()
            },
        ] {
            assert!(matches!(
                plan_reframe(std::slice::from_ref(&f), RATE, None, &bad),
                Err(AiError::InvalidParameter(_))
            ));
        }
        let outside = Rect {
            x: 100.0,
            y: 0.0,
            w: 20.0,
            h: 20.0,
        };
        assert!(matches!(
            plan_reframe(
                std::slice::from_ref(&f),
                RATE,
                Some((0, outside)),
                &ReframeConfig::default()
            ),
            Err(AiError::RegionOutside { .. })
        ));
    }

    #[test]
    fn lost_subject_holds_last_position() {
        // The subject vanishes after frame 10: the crop must hold, not jump to the centre.
        let (mut frames, centres) = moving_scene(24, 160, 90, (40.0, 45.0), (40.0, 45.0), 18);
        let empty = {
            let bg = texture(160, 90, 77, 6.0);
            gray_to_frame(
                &Gray::from_vec(160, 90, bg.data().iter().map(|v| 30.0 + v * 0.1).collect())
                    .unwrap(),
            )
        };
        for f in frames.iter_mut().skip(10) {
            *f = empty.clone();
        }
        let cfg = ReframeConfig {
            smoothing_sigma_frames: 2.0,
            ..ReframeConfig::default()
        };
        let plan =
            plan_reframe(&frames, RATE, Some((0, start_rect(centres[0], 18.0))), &cfg).unwrap();
        let last = plan.keyframes[23].rect;
        assert!(last.contains(centres[0]), "held crop {last:?}");
    }

    #[test]
    fn simplify_reduces_linear_motion_to_endpoints() {
        let key = |i: usize, x: f32| CropKeyframe {
            frame: i,
            time: Ticks(i as i64),
            rect: CropRect {
                x,
                y: 0.0,
                w: 50.0,
                h: 90.0,
            },
        };
        let keys: Vec<CropKeyframe> = (0..20).map(|i| key(i, 2.0 * i as f32)).collect();
        let kept = simplify_keyframes(&keys, 0.01).unwrap();
        assert_eq!(kept.len(), 2);
        assert_eq!((kept[0].frame, kept[1].frame), (0, 19));
        let mut bent = keys.clone();
        for k in bent.iter_mut().skip(10) {
            k.rect.x = 20.0;
        }
        let kept = simplify_keyframes(&bent, 0.01).unwrap();
        assert!(kept.iter().any(|k| k.frame == 10) && kept.len() >= 3);
        assert_eq!(simplify_keyframes(&keys[..2], 0.0).unwrap().len(), 2);
        assert_eq!(simplify_keyframes(&[], 1.0).unwrap(), vec![]);
        assert_eq!(simplify_keyframes(&keys, 1e6).unwrap().len(), 2);
        assert!(simplify_keyframes(&keys, -1.0).is_err());
        assert!(simplify_keyframes(&keys, f32::NAN).is_err());
    }

    #[test]
    fn simplified_plan_stays_within_tolerance() {
        let (frames, centres) = moving_scene(30, 160, 90, (30.0, 45.0), (130.0, 45.0), 18);
        let plan = plan_reframe(
            &frames,
            RATE,
            Some((0, start_rect(centres[0], 18.0))),
            &ReframeConfig::default(),
        )
        .unwrap();
        let kept = simplify_keyframes(&plan.keyframes, 0.5).unwrap();
        assert!(
            kept.len() < plan.keyframes.len() / 2,
            "{} keyframes kept",
            kept.len()
        );
        for pair in kept.windows(2) {
            for k in &plan.keyframes[pair[0].frame..=pair[1].frame] {
                let t = (k.frame - pair[0].frame) as f32 / (pair[1].frame - pair[0].frame) as f32;
                let x = pair[0].rect.x + (pair[1].rect.x - pair[0].rect.x) * t;
                assert!((x - k.rect.x).abs() <= 0.5 + 1e-4);
            }
        }
    }

    #[test]
    fn render_crop_extracts_pixels() {
        let mut f = Frame::filled(8, 4, [0, 0, 0, 255]).unwrap();
        f.data_mut()[(8 + 2) * 4..(8 + 2) * 4 + 3].copy_from_slice(&[200, 100, 50]);
        let out = render_crop(
            &f,
            &CropRect {
                x: 2.0,
                y: 0.0,
                w: 4.0,
                h: 4.0,
            },
            4,
            4,
        )
        .unwrap();
        assert_eq!((out.width(), out.height()), (4, 4));
        assert_eq!(&out.data()[16..19], &[200, 100, 50]);
        assert!(
            render_crop(
                &f,
                &CropRect {
                    x: 0.0,
                    y: 0.0,
                    w: 4.0,
                    h: 4.0
                },
                0,
                4
            )
            .is_err()
        );
        assert!(
            render_crop(
                &f,
                &CropRect {
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 4.0
                },
                2,
                2
            )
            .is_err()
        );
        assert!(
            render_crop(
                &f,
                &CropRect {
                    x: f32::NAN,
                    y: 0.0,
                    w: 4.0,
                    h: 4.0
                },
                2,
                2
            )
            .is_err()
        );
        assert!(
            render_crop(
                &f,
                &CropRect {
                    x: 0.0,
                    y: 0.0,
                    w: 4.0,
                    h: 4.0
                },
                20_000,
                20_000
            )
            .is_err()
        );
    }

    #[test]
    fn deterministic() {
        let (frames, centres) = moving_scene(15, 160, 90, (30.0, 45.0), (90.0, 45.0), 18);
        let r = Some((0, start_rect(centres[0], 18.0)));
        assert_eq!(
            plan_reframe(&frames, RATE, r, &ReframeConfig::default()).unwrap(),
            plan_reframe(&frames, RATE, r, &ReframeConfig::default()).unwrap()
        );
    }
}
