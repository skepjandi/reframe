//! Motion tracking of a user-supplied region.
//!
//! Each step tracks Shi-Tomasi features inside the current region with pyramidal Lucas-Kanade
//! (forward-backward checked), fits a similarity with RANSAC and moves the region by it. The
//! result is verified by zero-mean normalized cross-correlation (NCC) against the *original*
//! template, so drift cannot accumulate silently:
//!
//! * NCC below `refine_ncc`: a local search over translation and scale polishes the pose;
//! * NCC still below `keep_ncc`: the region is reported [`TrackStatus::Lost`] and the tracker
//!   searches the whole frame for the template (re-detection), after which the status is
//!   [`TrackStatus::Redetected`].

use crate::error::{AiError, check_range};
use crate::gray::{Gray, common_size};
use crate::lk::{LkConfig, Pyramid, Region, good_features, track_checked};
use crate::motion::{Similarity, ransac_similarity};
use reframe_core::{FrameRate, Ticks};
use reframe_frame::Frame;

/// A region in continuous pixel coordinates (the top-left corner of the top-left pixel is 0,0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackStatus {
    Tracked,
    /// Found again by whole-frame template search after having been lost.
    Redetected,
    /// Not visible; the pose is held at the last good one and `confidence` is the best NCC seen.
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackSample {
    pub frame: usize,
    pub time: Ticks,
    pub status: TrackStatus,
    /// NCC of the region against the template (-1..1).
    pub confidence: f32,
    pub center: (f32, f32),
    /// Current size relative to the initial rectangle.
    pub scale: f32,
    /// Radians, positive clockwise on screen (y down).
    pub rotation: f32,
    /// Corners of the tracked region (top-left, top-right, bottom-right, bottom-left).
    pub quad: [(f32, f32); 4],
    /// Transform that carries anything attached to the first sample's region to this frame
    /// (continuous pixel coordinates).
    pub relative: Similarity,
}

impl TrackSample {
    /// Axis-aligned bounds of the quad as `(x0, y0, x1, y1)`.
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let xs = self.quad.map(|p| p.0);
        let ys = self.quad.map(|p| p.1);
        (
            xs.iter().copied().fold(f32::MAX, f32::min),
            ys.iter().copied().fold(f32::MAX, f32::min),
            xs.iter().copied().fold(f32::MIN, f32::max),
            ys.iter().copied().fold(f32::MIN, f32::max),
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub samples: Vec<TrackSample>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrackerConfig {
    pub lk: LkConfig,
    pub pyramid_levels: usize,
    pub max_features: usize,
    /// Longest side of the NCC template grid.
    pub max_template_side: usize,
    pub keep_ncc: f32,
    pub refine_ncc: f32,
    pub redetect_ncc: f32,
    /// Stride (pixels) of the coarse whole-frame search.
    pub search_stride: usize,
    /// Largest accepted per-frame relative scale change (0.2 = 20 %).
    pub max_scale_step: f32,
}

impl Default for TrackerConfig {
    fn default() -> TrackerConfig {
        TrackerConfig {
            lk: LkConfig::default(),
            pyramid_levels: 4,
            max_features: 40,
            max_template_side: 40,
            keep_ncc: 0.7,
            refine_ncc: 0.9,
            redetect_ncc: 0.8,
            search_stride: 2,
            max_scale_step: 0.2,
        }
    }
}

impl TrackerConfig {
    pub(crate) fn validate(&self) -> Result<(), AiError> {
        if self.pyramid_levels == 0 || self.max_features == 0 || self.search_stride == 0 {
            return Err(AiError::InvalidParameter("tracker sizes"));
        }
        if self.max_template_side < 4 {
            return Err(AiError::InvalidParameter("max_template_side"));
        }
        check_range("keep_ncc", f64::from(self.keep_ncc), -1.0, 1.0)?;
        check_range("refine_ncc", f64::from(self.refine_ncc), -1.0, 1.0)?;
        check_range("redetect_ncc", f64::from(self.redetect_ncc), -1.0, 1.0)?;
        check_range("max_scale_step", f64::from(self.max_scale_step), 0.0, 1.0)
    }
}

struct Template {
    values: Vec<f32>,
    tw: usize,
    th: usize,
    /// Template-local size of one grid cell.
    sw: f32,
    sh: f32,
    w: f32,
    h: f32,
}

impl Template {
    fn local(&self, u: usize, v: usize) -> (f64, f64) {
        (
            f64::from((u as f32 + 0.5) * self.sw),
            f64::from((v as f32 + 0.5) * self.sh),
        )
    }

    /// NCC of the template against `gray` seen through `pose`, using every `step`-th grid cell.
    fn ncc(&self, gray: &Gray, pose: &Similarity, step: usize) -> f32 {
        let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let mut n = 0.0f64;
        for v in (0..self.th).step_by(step) {
            for u in (0..self.tw).step_by(step) {
                let (lx, ly) = self.local(u, v);
                let (fx, fy) = pose.apply(lx, ly);
                let a = f64::from(self.values[v * self.tw + u]);
                let b = f64::from(gray.sample(fx as f32, fy as f32));
                sa += a;
                sb += b;
                saa += a * a;
                sbb += b * b;
                sab += a * b;
                n += 1.0;
            }
        }
        let cov = sab - sa * sb / n;
        let va = saa - sa * sa / n;
        let vb = sbb - sb * sb / n;
        if va < 1e-6 || vb < 1e-6 {
            return 0.0;
        }
        (cov / (va * vb).sqrt()) as f32
    }
}

fn quad_of(template: &Template, pose: &Similarity) -> [(f64, f64); 4] {
    let (w, h) = (f64::from(template.w), f64::from(template.h));
    [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| pose.apply(x, y))
}

fn inside_quad(quad: &[(f64, f64); 4], p: (f64, f64)) -> bool {
    let mut sign = 0.0f64;
    for i in 0..4 {
        let (a, b) = (quad[i], quad[(i + 1) % 4]);
        let cross = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
        if cross.abs() < 1e-12 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

/// Moves the pose by `dx, dy` and scales it by `s` about the template centre in frame space.
fn adjust(pose: &Similarity, template: &Template, dx: f64, dy: f64, s: f64) -> Similarity {
    let (cx, cy) = pose.apply(f64::from(template.w) / 2.0, f64::from(template.h) / 2.0);
    let scale = Similarity::about(cx, cy, dx, dy, 0.0, s);
    scale.compose(*pose)
}

fn lk_step(
    prev: &Pyramid,
    next: &Pyramid,
    pose: &Similarity,
    template: &Template,
    cfg: &TrackerConfig,
) -> Option<Similarity> {
    let base = prev.base();
    let quad = quad_of(template, pose);
    let min = |f: fn(&(f64, f64)) -> f64| quad.iter().map(f).fold(f64::MAX, f64::min);
    let max = |f: fn(&(f64, f64)) -> f64| quad.iter().map(f).fold(f64::MIN, f64::max);
    let clampu = |v: f64, hi: usize| v.clamp(0.0, hi as f64) as usize;
    let region = Region {
        x0: clampu(min(|p| p.0).floor(), base.width()),
        y0: clampu(min(|p| p.1).floor(), base.height()),
        x1: clampu(max(|p| p.0).ceil() + 1.0, base.width()),
        y1: clampu(max(|p| p.1).ceil() + 1.0, base.height()),
    };
    let border = cfg.lk.radius + 1;
    let (mut src, mut dst) = (Vec::new(), Vec::new());
    for p in good_features(base, region, cfg.max_features, 3, 0.02, border) {
        if !inside_quad(&quad, (f64::from(p.0), f64::from(p.1))) {
            continue;
        }
        if let Some(q) = track_checked(prev, next, p, 0.6, &cfg.lk) {
            src.push((f64::from(p.0), f64::from(p.1)));
            dst.push((f64::from(q.0), f64::from(q.1)));
        }
    }
    let (step, mask) = ransac_similarity(&src, &dst, 1.0, 80)?;
    if mask.iter().filter(|&&m| m).count() < 4 {
        return None;
    }
    let ds = step.scale();
    let limit = f64::from(cfg.max_scale_step);
    if !(1.0 - limit..=1.0 + limit).contains(&ds) {
        return None;
    }
    Some(step.compose(*pose))
}

fn refine(gray: &Gray, template: &Template, pose: &Similarity, score: f32) -> (Similarity, f32) {
    let (mut best, mut best_score) = (*pose, score);
    for s in [0.96, 1.0, 1.04] {
        for dy in -4..=4 {
            for dx in -4..=4 {
                let candidate = adjust(pose, template, f64::from(dx), f64::from(dy), s);
                let c = template.ncc(gray, &candidate, 1);
                if c > best_score + 1e-4 {
                    best = candidate;
                    best_score = c;
                }
            }
        }
    }
    (best, best_score)
}

fn global_search(
    gray: &Gray,
    template: &Template,
    pose: &Similarity,
    cfg: &TrackerConfig,
) -> (Similarity, f32) {
    let (w, h) = (gray.width(), gray.height());
    let stride = cfg.search_stride;
    let centre = pose.apply(f64::from(template.w) / 2.0, f64::from(template.h) / 2.0);
    let coarse = template.tw.div_ceil(20).max(1);
    let at = |cx: f64, cy: f64| adjust(pose, template, cx - centre.0, cy - centre.1, 1.0);
    let mut best: (f64, f64, f32) = (centre.0, centre.1, -2.0);
    for y in (0..h).step_by(stride) {
        for x in (0..w).step_by(stride) {
            let c = template.ncc(gray, &at(x as f64, y as f64), coarse);
            if c > best.2 {
                best = (x as f64, y as f64, c);
            }
        }
    }
    let mut result = (at(best.0, best.1), -2.0f32);
    for dy in -(stride as isize)..=stride as isize {
        for dx in -(stride as isize)..=stride as isize {
            let candidate = at(best.0 + dx as f64, best.1 + dy as f64);
            let c = template.ncc(gray, &candidate, 1);
            if c > result.1 {
                result = (candidate, c);
            }
        }
    }
    result
}

fn make_sample(
    frame: usize,
    time: Ticks,
    status: TrackStatus,
    confidence: f32,
    template: &Template,
    pose: &Similarity,
    first: &Similarity,
) -> TrackSample {
    let quad = quad_of(template, pose).map(|(x, y)| ((x + 0.5) as f32, (y + 0.5) as f32));
    let centre = pose.apply(f64::from(template.w) / 2.0, f64::from(template.h) / 2.0);
    let relative_index = first
        .inverse()
        .map_or(Similarity::IDENTITY, |inv| pose.compose(inv));
    let half = Similarity::from_params(0.5, 0.5, 0.0, 1.0);
    let relative = match half.inverse() {
        Some(inv) => half.compose(relative_index.compose(inv)),
        None => relative_index,
    };
    TrackSample {
        frame,
        time,
        status,
        confidence,
        center: ((centre.0 + 0.5) as f32, (centre.1 + 0.5) as f32),
        scale: pose.scale() as f32,
        rotation: pose.angle() as f32,
        quad,
        relative,
    }
}

/// Tracks `rect` (given on `frames[start_frame]`) through the following frames.
pub fn track_region(
    frames: &[Frame],
    rate: FrameRate,
    start_frame: usize,
    rect: Rect,
    cfg: &TrackerConfig,
) -> Result<Track, AiError> {
    cfg.validate()?;
    let (fw, fh) = common_size(frames)?;
    if start_frame >= frames.len() {
        return Err(AiError::InvalidParameter("start_frame"));
    }
    let finite =
        rect.x.is_finite() && rect.y.is_finite() && rect.w.is_finite() && rect.h.is_finite();
    if !finite
        || rect.w < 8.0
        || rect.h < 8.0
        || rect.x < 0.0
        || rect.y < 0.0
        || rect.x + rect.w > fw as f32
        || rect.y + rect.h > fh as f32
    {
        return Err(AiError::RegionOutside {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            fw,
            fh,
        });
    }
    let grays: Vec<Gray> = frames[start_frame..].iter().map(Gray::from_frame).collect();
    let pyramids: Vec<Pyramid> = grays
        .iter()
        .map(|g| Pyramid::build(g, cfg.pyramid_levels))
        .collect();

    let longest = rect.w.max(rect.h);
    let cell = (longest / cfg.max_template_side as f32).max(1.0);
    let (tw, th) = (
        ((rect.w / cell).round() as usize).max(2),
        ((rect.h / cell).round() as usize).max(2),
    );
    let mut template = Template {
        values: Vec::new(),
        tw,
        th,
        sw: rect.w / tw as f32,
        sh: rect.h / th as f32,
        w: rect.w,
        h: rect.h,
    };
    let origin =
        Similarity::from_params(f64::from(rect.x) - 0.5, f64::from(rect.y) - 0.5, 0.0, 1.0);
    for v in 0..th {
        for u in 0..tw {
            let (lx, ly) = template.local(u, v);
            let (fx, fy) = origin.apply(lx, ly);
            template.values.push(grays[0].sample(fx as f32, fy as f32));
        }
    }
    let mean = template.values.iter().sum::<f32>() / template.values.len() as f32;
    let var = template
        .values
        .iter()
        .map(|v| (v - mean).powi(2))
        .sum::<f32>()
        / template.values.len() as f32;
    if var.sqrt() < 2.0 {
        return Err(AiError::FlatRegion);
    }

    let mut samples = Vec::with_capacity(grays.len());
    let mut pose = origin;
    let mut status = TrackStatus::Tracked;
    samples.push(make_sample(
        start_frame,
        rate.frame_start(start_frame as i64)?,
        status,
        1.0,
        &template,
        &pose,
        &origin,
    ));
    for i in 1..grays.len() {
        let was_lost = status == TrackStatus::Lost;
        let mut candidate = pose;
        if !was_lost
            && let Some(next) = lk_step(&pyramids[i - 1], &pyramids[i], &pose, &template, cfg)
        {
            candidate = next;
        }
        let mut score = template.ncc(&grays[i], &candidate, 1);
        if score < cfg.refine_ncc {
            let (p, s) = refine(&grays[i], &template, &candidate, score);
            candidate = p;
            score = s;
        }
        let mut shown = score;
        if score >= cfg.keep_ncc {
            pose = candidate;
            status = if was_lost {
                TrackStatus::Redetected
            } else {
                TrackStatus::Tracked
            };
        } else {
            let (found, found_score) = global_search(&grays[i], &template, &pose, cfg);
            shown = found_score.max(score);
            if found_score >= cfg.redetect_ncc {
                pose = found;
                status = TrackStatus::Redetected;
                shown = found_score;
            } else {
                status = TrackStatus::Lost;
            }
        }
        let index = start_frame + i;
        samples.push(make_sample(
            index,
            rate.frame_start(index as i64)?,
            status,
            shown,
            &template,
            &pose,
            &origin,
        ));
    }
    Ok(Track { samples })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{gray_to_frame, texture};

    const RATE: FrameRate = FrameRate::FPS_30;
    const W: usize = 176;
    const H: usize = 120;

    struct Scene {
        frames: Vec<Frame>,
        /// Ground-truth target centre (continuous coords) and size per frame.
        truth: Vec<(f32, f32, f32)>,
    }

    /// A 30 px textured square moving across a textured background, growing from 1.0x to 1.5x,
    /// optionally hidden behind a flat-textured occluder for frames in `hidden`.
    fn scene(n: usize, grow: f32, hidden: std::ops::Range<usize>) -> Scene {
        let background = texture(W, H, 301, 2.0);
        let target = texture(32, 32, 302, 1.2);
        let occluder = texture(W, H, 303, 3.0);
        let mut frames = Vec::new();
        let mut truth = Vec::new();
        for i in 0..n {
            let t = i as f32 / (n - 1).max(1) as f32;
            let size = 30.0 * (1.0 + grow * t);
            let cx = 40.0 + 80.0 * t;
            let cy = 50.0 + 12.0 * (t * 6.0).sin();
            let mut g = background.clone();
            for y in 0..H {
                for x in 0..W {
                    let (u, v) = (
                        (x as f32 + 0.5 - (cx - size / 2.0)) / size,
                        (y as f32 + 0.5 - (cy - size / 2.0)) / size,
                    );
                    if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                        g.data_mut()[y * W + x] = if hidden.contains(&i) {
                            occluder.data()[y * W + x]
                        } else {
                            target.sample(u * 31.0, v * 31.0)
                        };
                    }
                }
            }
            if hidden.contains(&i) {
                for y in 0..H {
                    for x in 0..W {
                        let inside = (x as f32 - cx).abs() < size / 2.0 + 6.0
                            && (y as f32 - cy).abs() < size / 2.0 + 6.0;
                        if inside {
                            g.data_mut()[y * W + x] = occluder.data()[y * W + x];
                        }
                    }
                }
            }
            frames.push(gray_to_frame(&g));
            truth.push((cx, cy, size));
        }
        Scene { frames, truth }
    }

    fn start_rect(s: &Scene) -> Rect {
        let (cx, cy, size) = s.truth[0];
        Rect {
            x: cx - size / 2.0,
            y: cy - size / 2.0,
            w: size,
            h: size,
        }
    }

    #[test]
    fn follows_a_moving_growing_target() {
        let s = scene(40, 0.5, 0..0);
        let track = track_region(
            &s.frames,
            RATE,
            0,
            start_rect(&s),
            &TrackerConfig::default(),
        )
        .unwrap();
        assert_eq!(track.samples.len(), 40);
        let mut worst: f32 = 0.0;
        for (sample, truth) in track.samples.iter().zip(&s.truth) {
            assert_eq!(
                sample.status,
                TrackStatus::Tracked,
                "frame {}",
                sample.frame
            );
            let err = (sample.center.0 - truth.0).hypot(sample.center.1 - truth.1);
            worst = worst.max(err);
            assert!(
                (sample.scale * 30.0 - truth.2).abs() / truth.2 < 0.06,
                "frame {}: scale {} vs {}",
                sample.frame,
                sample.scale * 30.0,
                truth.2
            );
            assert!(sample.confidence > 0.7);
        }
        assert!(worst < 1.5, "worst centre error {worst}");
        assert_eq!(track.samples[3].time, RATE.frame_start(3).unwrap());
        let last = track.samples[39];
        let (x0, y0, x1, y1) = last.bounds();
        assert!((x1 - x0 - s.truth[39].2).abs() < 3.0 && (y1 - y0 - s.truth[39].2).abs() < 3.0);
        assert!(last.relative.scale() > 1.4);
        let (px, py) = last
            .relative
            .apply(f64::from(s.truth[0].0), f64::from(s.truth[0].1));
        assert!(
            (px - f64::from(last.center.0)).abs() < 1.5
                && (py - f64::from(last.center.1)).abs() < 1.5
        );
    }

    #[test]
    fn reports_occlusion_and_redetects() {
        let s = scene(40, 0.0, 15..24);
        let track = track_region(
            &s.frames,
            RATE,
            0,
            start_rect(&s),
            &TrackerConfig::default(),
        )
        .unwrap();
        let lost: Vec<usize> = track
            .samples
            .iter()
            .filter(|x| x.status == TrackStatus::Lost)
            .map(|x| x.frame)
            .collect();
        assert!(
            lost.len() >= 6 && lost.iter().all(|f| (15..24).contains(f)),
            "{lost:?}"
        );
        let after = &track.samples[24];
        assert_eq!(after.status, TrackStatus::Redetected, "{after:?}");
        for (sample, truth) in track.samples.iter().zip(&s.truth).skip(24) {
            let err = (sample.center.0 - truth.0).hypot(sample.center.1 - truth.1);
            assert!(err < 2.0, "frame {} error {err}", sample.frame);
            assert_ne!(sample.status, TrackStatus::Lost);
        }
        assert!(track.samples[10].status == TrackStatus::Tracked);
    }

    #[test]
    fn starts_mid_sequence() {
        let s = scene(20, 0.0, 0..0);
        let (cx, cy, size) = s.truth[8];
        let rect = Rect {
            x: cx - size / 2.0,
            y: cy - size / 2.0,
            w: size,
            h: size,
        };
        let track = track_region(&s.frames, RATE, 8, rect, &TrackerConfig::default()).unwrap();
        assert_eq!(track.samples.len(), 12);
        assert_eq!(track.samples[0].frame, 8);
        let last = track.samples.last().unwrap();
        assert!((last.center.0 - s.truth[19].0).hypot(last.center.1 - s.truth[19].1) < 1.5);
    }

    #[test]
    fn rejects_bad_requests() {
        let s = scene(5, 0.0, 0..0);
        let cfg = TrackerConfig::default();
        let ok = start_rect(&s);
        assert!(matches!(
            track_region(&s.frames, RATE, 9, ok, &cfg),
            Err(AiError::InvalidParameter("start_frame"))
        ));
        assert!(matches!(
            track_region(&[], RATE, 0, ok, &cfg),
            Err(AiError::Empty(_))
        ));
        for bad in [
            Rect { x: -1.0, ..ok },
            Rect { w: 4.0, ..ok },
            Rect { x: 170.0, ..ok },
            Rect { y: 110.0, ..ok },
            Rect { x: f32::NAN, ..ok },
        ] {
            assert!(matches!(
                track_region(&s.frames, RATE, 0, bad, &cfg),
                Err(AiError::RegionOutside { .. })
            ));
        }
        let flat = vec![Frame::filled(64, 64, [50, 50, 50, 255]).unwrap(); 3];
        let r = Rect {
            x: 10.0,
            y: 10.0,
            w: 20.0,
            h: 20.0,
        };
        assert_eq!(
            track_region(&flat, RATE, 0, r, &cfg),
            Err(AiError::FlatRegion)
        );
        for bad in [
            TrackerConfig {
                pyramid_levels: 0,
                ..cfg.clone()
            },
            TrackerConfig {
                max_template_side: 2,
                ..cfg.clone()
            },
            TrackerConfig {
                keep_ncc: 2.0,
                ..cfg.clone()
            },
            TrackerConfig {
                refine_ncc: f32::NAN,
                ..cfg.clone()
            },
            TrackerConfig {
                redetect_ncc: -3.0,
                ..cfg.clone()
            },
            TrackerConfig {
                max_scale_step: 2.0,
                ..cfg.clone()
            },
        ] {
            assert!(track_region(&s.frames, RATE, 0, ok, &bad).is_err());
        }
    }

    #[test]
    fn lost_for_good_when_target_disappears() {
        let mut s = scene(14, 0.0, 0..0);
        let blank = gray_to_frame(&texture(W, H, 999, 2.0));
        for f in s.frames.iter_mut().skip(7) {
            *f = blank.clone();
        }
        let track = track_region(
            &s.frames,
            RATE,
            0,
            start_rect(&s),
            &TrackerConfig::default(),
        )
        .unwrap();
        assert!(
            track.samples[8..]
                .iter()
                .all(|x| x.status == TrackStatus::Lost)
        );
        assert!(track.samples[8..].iter().all(|x| x.confidence < 0.8));
    }

    #[test]
    fn point_in_quad() {
        let q = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        assert!(inside_quad(&q, (5.0, 5.0)));
        assert!(!inside_quad(&q, (11.0, 5.0)));
        assert!(inside_quad(&q, (0.0, 5.0)));
    }
}
