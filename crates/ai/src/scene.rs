//! Shot-cut and gradual-transition detection.
//!
//! Each frame is reduced to a colour histogram, a 16x16 luma thumbnail and a binary edge map.
//! The distance between two frames blends the histogram L1 distance, the thumbnail difference
//! and an edge-change ratio. Hard cuts are peaks of the consecutive-frame distance that exceed
//! an *adaptive* threshold (local median plus a multiple of the local MAD); dissolves and fades
//! are found by a windowed twin comparison: the distance across a window is high while both
//! sides of the window are stable and no hard cut is inside it.

use crate::error::{AiError, check_range};
use crate::gray::{Gray, analysis_gray, common_size};
use rayon::prelude::*;
use reframe_core::{FrameRate, Ticks};
use reframe_frame::Frame;

const BINS: usize = 16;
const THUMB: usize = 16;
const EDGE_LEVEL: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutKind {
    Hard,
    /// A dissolve or fade; `frame` is the centre of the transition.
    Gradual,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneCut {
    /// Index of the first frame of the new shot (centre frame for gradual transitions).
    pub frame: usize,
    pub time: Ticks,
    /// 0.5 at the detection threshold, rising to 1.0 at twice the threshold.
    pub confidence: f32,
    pub kind: CutKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SceneConfig {
    /// Longest side of the analysis image.
    pub analysis_side: usize,
    /// Half-width, in frames, of the window for the adaptive threshold.
    pub window: usize,
    /// Multiples of the (scaled) local MAD above the local median that a peak must reach.
    pub sensitivity: f32,
    /// Absolute floor for a hard-cut score (0..1).
    pub min_score: f32,
    /// Two cuts closer than this keep only the stronger one.
    pub min_scene_frames: usize,
    pub detect_gradual: bool,
    /// Half-length of the dissolve window in frames.
    pub gradual_half: usize,
    /// Minimum frame distance across the dissolve window.
    pub gradual_min: f32,
}

impl Default for SceneConfig {
    fn default() -> SceneConfig {
        SceneConfig {
            analysis_side: 96,
            window: 12,
            sensitivity: 6.0,
            min_score: 0.3,
            min_scene_frames: 3,
            detect_gradual: true,
            gradual_half: 5,
            gradual_min: 0.35,
        }
    }
}

impl SceneConfig {
    fn validate(&self) -> Result<(), AiError> {
        if self.analysis_side == 0 {
            return Err(AiError::InvalidParameter("analysis_side"));
        }
        if self.window == 0 {
            return Err(AiError::InvalidParameter("window"));
        }
        if self.gradual_half == 0 {
            return Err(AiError::InvalidParameter("gradual_half"));
        }
        check_range("sensitivity", f64::from(self.sensitivity), 0.0, 1e6)?;
        check_range("min_score", f64::from(self.min_score), 0.0, 1.0)?;
        check_range("gradual_min", f64::from(self.gradual_min), 0.0, 1.0)
    }
}

struct Features {
    hist: Vec<f32>,
    thumb: Vec<f32>,
    edges: Vec<bool>,
    dilated: Vec<bool>,
    edge_count: usize,
}

fn features(frame: &Frame, cfg: &SceneConfig) -> Features {
    let mut hist = vec![0.0f32; 3 * BINS];
    let pixels = frame.data().len() / 4;
    let step = (pixels / 16384).max(1);
    let mut counted = 0.0f32;
    for p in frame.data().chunks_exact(4).step_by(step) {
        for c in 0..3 {
            hist[c * BINS + usize::from(p[c]) * BINS / 256] += 1.0;
        }
        counted += 1.0;
    }
    hist.iter_mut().for_each(|v| *v /= counted);

    let g = analysis_gray(frame, cfg.analysis_side);
    let thumb = g
        .resize(THUMB, THUMB)
        .map(|t| t.data().to_vec())
        .unwrap_or_else(|_| vec![0.0; THUMB * THUMB]);
    let (gx, gy) = g.blur(1.0).gradients();
    let edges: Vec<bool> = gx
        .data()
        .iter()
        .zip(gy.data())
        .map(|(a, b)| a.hypot(*b) > EDGE_LEVEL)
        .collect();
    let dilated = dilate(&edges, g.width(), g.height());
    let edge_count = edges.iter().filter(|&&e| e).count();
    Features {
        hist,
        thumb,
        edges,
        dilated,
        edge_count,
    }
}

fn dilate(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut out = vec![false; mask.len()];
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] {
                for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        out[yy * w + xx] = true;
                    }
                }
            }
        }
    }
    out
}

fn edge_change(a: &Features, b: &Features) -> f32 {
    let floor = (a.edges.len() / 100).max(1);
    if a.edge_count < floor && b.edge_count < floor {
        return 0.0;
    }
    let entering = b
        .edges
        .iter()
        .zip(&a.dilated)
        .filter(|(e, d)| **e && !**d)
        .count() as f32
        / b.edge_count.max(1) as f32;
    let leaving = a
        .edges
        .iter()
        .zip(&b.dilated)
        .filter(|(e, d)| **e && !**d)
        .count() as f32
        / a.edge_count.max(1) as f32;
    entering.max(leaving)
}

/// Distance between two frames in 0..1.
fn distance(a: &Features, b: &Features) -> f32 {
    let h = 0.5
        * a.hist
            .iter()
            .zip(&b.hist)
            .map(|(x, y)| (x - y).abs())
            .sum::<f32>()
        / 3.0;
    let t = a
        .thumb
        .iter()
        .zip(&b.thumb)
        .map(|(x, y)| (x - y).abs())
        .sum::<f32>()
        / (a.thumb.len() as f32 * 255.0);
    let e = edge_change(a, b);
    (0.45 * (2.0 * h).min(1.0) + 0.35 * (3.0 * t).min(1.0) + 0.2 * e).clamp(0.0, 1.0)
}

fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    let m = v.len() / 2;
    if v.len() % 2 == 1 {
        v[m]
    } else {
        0.5 * (v[m - 1] + v[m])
    }
}

/// Median and scaled MAD of `scores` over `[lo, hi)` excluding `skip` indices.
fn local_stats(scores: &[f32], lo: usize, hi: usize, skip: (usize, usize)) -> (f32, f32) {
    let mut v: Vec<f32> = (lo..hi)
        .filter(|&j| j < skip.0 || j > skip.1)
        .map(|j| scores[j])
        .collect();
    let m = median(&mut v);
    let mut dev: Vec<f32> = v.iter().map(|x| (x - m).abs()).collect();
    (m, 1.4826 * median(&mut dev))
}

fn hard_cuts(scores: &[f32], cfg: &SceneConfig) -> Vec<(usize, f32, f32)> {
    let n = scores.len();
    let mut found = Vec::new();
    for i in 1..n {
        let lo = i.saturating_sub(cfg.window).max(1);
        let hi = (i + cfg.window + 1).min(n);
        let (m, mad) = local_stats(scores, lo, hi, (i.saturating_sub(1), i + 1));
        let threshold = cfg.min_score.max(m + cfg.sensitivity * mad.max(0.02));
        let s = scores[i];
        let radius = cfg.min_scene_frames.max(1);
        let is_peak = (i.saturating_sub(radius).max(1)..(i + radius + 1).min(n))
            .all(|j| scores[j] < s || (scores[j] == s && j >= i));
        if s >= threshold && is_peak {
            found.push((i, s, threshold));
        }
    }
    found
}

fn confidence(score: f32, threshold: f32) -> f32 {
    (0.5 + (score - threshold) / (2.0 * threshold.max(1e-6))).clamp(0.0, 1.0)
}

fn gradual_cuts(
    feats: &[Features],
    cfg: &SceneConfig,
    hard: &[(usize, f32, f32)],
) -> Vec<(usize, f32)> {
    let n = feats.len();
    let l = cfg.gradual_half;
    if n < 2 * l + 1 {
        return Vec::new();
    }
    let span = |a: usize, b: usize| distance(&feats[a], &feats[b]);
    let mut candidate = vec![0.0f32; n];
    for c in l..n - l {
        if hard.iter().any(|&(h, _, _)| h + l > c && h <= c + l) {
            continue;
        }
        let s = span(c - l, c + l);
        let before = span(c.saturating_sub(2 * l), c - l);
        let after = span(c + l, (c + 2 * l).min(n - 1));
        if s >= cfg.gradual_min && s >= 3.0 * before.max(after) {
            candidate[c] = s;
        }
    }
    let mut out = Vec::new();
    let mut c = 0;
    while c < n {
        if candidate[c] <= 0.0 {
            c += 1;
            continue;
        }
        let start = c;
        while c < n && candidate[c] > 0.0 {
            c += 1;
        }
        let mid = (start + c - 1) as f32 / 2.0;
        let best = (start..c)
            .max_by(|&a, &b| {
                let ka = candidate[a] - 1e-4 * (a as f32 - mid).abs();
                let kb = candidate[b] - 1e-4 * (b as f32 - mid).abs();
                ka.total_cmp(&kb)
            })
            .unwrap_or(start);
        out.push((best, candidate[best]));
    }
    out
}

/// Detects shot changes in `frames` (all the same size) at `rate`. Returns them in frame order.
pub fn detect_scenes(
    frames: &[Frame],
    rate: FrameRate,
    cfg: &SceneConfig,
) -> Result<Vec<SceneCut>, AiError> {
    cfg.validate()?;
    if frames.is_empty() {
        return Ok(Vec::new());
    }
    common_size(frames)?;
    let feats: Vec<Features> = frames.par_iter().map(|f| features(f, cfg)).collect();
    let mut scores = vec![0.0f32; feats.len()];
    for i in 1..feats.len() {
        scores[i] = distance(&feats[i - 1], &feats[i]);
    }
    let hard = hard_cuts(&scores, cfg);
    let mut cuts: Vec<(usize, f32, CutKind)> = hard
        .iter()
        .map(|&(i, s, t)| (i, confidence(s, t), CutKind::Hard))
        .collect();
    if cfg.detect_gradual {
        for (c, s) in gradual_cuts(&feats, cfg, &hard) {
            let conf = confidence(s, cfg.gradual_min);
            cuts.push((c, conf, CutKind::Gradual));
        }
    }
    cuts.sort_by_key(|c| c.0);
    let mut kept: Vec<(usize, f32, CutKind)> = Vec::new();
    for cut in cuts {
        match kept.last() {
            Some(last) if cut.0 - last.0 < cfg.min_scene_frames => {
                if cut.1 > last.1 {
                    let slot = kept.len() - 1;
                    kept[slot] = cut;
                }
            }
            _ => kept.push(cut),
        }
    }
    kept.into_iter()
        .map(|(frame, confidence, kind)| {
            Ok(SceneCut {
                frame,
                time: rate.frame_start(frame as i64)?,
                confidence,
                kind,
            })
        })
        .collect()
}

/// Mean luma of each frame (helper for callers that also need a brightness curve).
pub fn mean_luma(frames: &[Frame]) -> Vec<f32> {
    frames.iter().map(|f| Gray::from_frame(f).mean()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{gray_to_frame, texture, view};

    const RATE: FrameRate = FrameRate::FPS_30;

    /// `shots` textures, each shown for `len` frames with a slow 0.5 px/frame pan.
    pub(crate) fn shots(count: usize, len: usize) -> Vec<Frame> {
        let mut frames = Vec::new();
        for s in 0..count {
            let big = texture(120, 72, 100 + s as u64 * 7, 1.5 + (s % 3) as f32 * 0.7);
            for i in 0..len {
                frames.push(gray_to_frame(&view(&big, i as f32 * 0.5, 0.0, 64, 48)));
            }
        }
        frames
    }

    fn crossfade(a: &Frame, b: &Frame, t: f32) -> Frame {
        let data = a
            .data()
            .iter()
            .zip(b.data())
            .map(|(&x, &y)| (f32::from(x) * (1.0 - t) + f32::from(y) * t).round() as u8)
            .collect();
        Frame::from_rgba(a.width(), a.height(), data).unwrap()
    }

    #[test]
    fn finds_every_hard_cut_exactly() {
        let frames = shots(5, 20);
        let cuts = detect_scenes(&frames, RATE, &SceneConfig::default()).unwrap();
        let at: Vec<usize> = cuts.iter().map(|c| c.frame).collect();
        assert_eq!(at, vec![20, 40, 60, 80]);
        assert!(
            cuts.iter()
                .all(|c| c.kind == CutKind::Hard && c.confidence >= 0.5)
        );
        assert_eq!(cuts[0].time, RATE.frame_start(20).unwrap());
    }

    #[test]
    fn pans_and_constant_frames_have_no_cuts() {
        let pan = shots(1, 60);
        assert!(
            detect_scenes(&pan, RATE, &SceneConfig::default())
                .unwrap()
                .is_empty()
        );
        let flat = vec![Frame::filled(16, 16, [90, 90, 90, 255]).unwrap(); 30];
        assert!(
            detect_scenes(&flat, RATE, &SceneConfig::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn slow_brightness_drift_is_not_a_cut() {
        let base = shots(1, 1).remove(0);
        let frames: Vec<Frame> = (0..60)
            .map(|i| {
                let data = base
                    .data()
                    .chunks_exact(4)
                    .flat_map(|p| {
                        let v = (f32::from(p[0]) * 0.5 + i as f32 * 1.5).clamp(0.0, 255.0) as u8;
                        [v, v, v, 255]
                    })
                    .collect();
                Frame::from_rgba(base.width(), base.height(), data).unwrap()
            })
            .collect();
        let cuts = detect_scenes(&frames, RATE, &SceneConfig::default()).unwrap();
        assert!(cuts.is_empty(), "{cuts:?}");
    }

    #[test]
    fn finds_a_dissolve_near_its_centre() {
        let a = shots(2, 1);
        let mut frames = vec![a[0].clone(); 20];
        for i in 0..10 {
            frames.push(crossfade(&a[0], &a[1], (i as f32 + 0.5) / 10.0));
        }
        frames.extend(vec![a[1].clone(); 20]);
        let cuts = detect_scenes(&frames, RATE, &SceneConfig::default()).unwrap();
        assert_eq!(cuts.len(), 1, "{cuts:?}");
        assert_eq!(cuts[0].kind, CutKind::Gradual);
        assert!((cuts[0].frame as isize - 25).abs() <= 2, "{:?}", cuts[0]);
        let off = SceneConfig {
            detect_gradual: false,
            ..SceneConfig::default()
        };
        assert!(detect_scenes(&frames, RATE, &off).unwrap().is_empty());
    }

    #[test]
    fn finds_a_fade_through_black() {
        let a = shots(2, 1);
        let black = Frame::filled(64, 48, [0, 0, 0, 255]).unwrap();
        let mut frames = vec![a[0].clone(); 15];
        for i in 1..=5 {
            frames.push(crossfade(&a[0], &black, i as f32 / 5.0));
        }
        for i in 1..=5 {
            frames.push(crossfade(&black, &a[1], i as f32 / 5.0));
        }
        frames.extend(vec![a[1].clone(); 15]);
        let cuts = detect_scenes(&frames, RATE, &SceneConfig::default()).unwrap();
        assert!(!cuts.is_empty());
        assert!(
            cuts.iter().all(|c| (14..=26).contains(&c.frame)),
            "{cuts:?}"
        );
    }

    #[test]
    fn close_cuts_keep_the_stronger() {
        let frames = shots(3, 2);
        let cfg = SceneConfig {
            min_scene_frames: 4,
            ..SceneConfig::default()
        };
        let cuts = detect_scenes(&frames, RATE, &cfg).unwrap();
        assert!(cuts.len() <= 1);
    }

    #[test]
    fn degenerate_inputs() {
        let cfg = SceneConfig::default();
        assert!(detect_scenes(&[], RATE, &cfg).unwrap().is_empty());
        let one = vec![Frame::new(1, 1).unwrap()];
        assert!(detect_scenes(&one, RATE, &cfg).unwrap().is_empty());
        let tiny = vec![
            Frame::filled(1, 1, [0, 0, 0, 255]).unwrap(),
            Frame::filled(1, 1, [255, 255, 255, 255]).unwrap(),
        ];
        assert_eq!(detect_scenes(&tiny, RATE, &cfg).unwrap().len(), 1);
        let mixed = vec![Frame::new(2, 2).unwrap(), Frame::new(3, 2).unwrap()];
        assert!(matches!(
            detect_scenes(&mixed, RATE, &cfg),
            Err(AiError::SizeMismatch { .. })
        ));
    }

    #[test]
    fn config_validation() {
        let bad = |f: fn(&mut SceneConfig)| {
            let mut c = SceneConfig::default();
            f(&mut c);
            detect_scenes(&[], RATE, &c).is_err()
        };
        assert!(bad(|c| c.analysis_side = 0));
        assert!(bad(|c| c.window = 0));
        assert!(bad(|c| c.gradual_half = 0));
        assert!(bad(|c| c.sensitivity = f32::NAN));
        assert!(bad(|c| c.min_score = 2.0));
        assert!(bad(|c| c.gradual_min = -1.0));
    }

    #[test]
    fn deterministic() {
        let frames = shots(3, 12);
        let a = detect_scenes(&frames, RATE, &SceneConfig::default()).unwrap();
        let b = detect_scenes(&frames, RATE, &SceneConfig::default()).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn mean_luma_helper_and_confidence_bounds() {
        let f = vec![Frame::filled(2, 2, [100, 100, 100, 255]).unwrap()];
        assert!((mean_luma(&f)[0] - 100.0).abs() < 0.01);
        assert_eq!(confidence(0.3, 0.3), 0.5);
        assert_eq!(confidence(10.0, 0.3), 1.0);
        assert_eq!(confidence(0.0, 0.3), 0.0);
        assert_eq!(median(&mut []), 0.0);
        assert_eq!(median(&mut [3.0, 1.0]), 2.0);
    }
}
