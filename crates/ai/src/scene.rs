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
/// A dissolve changes the picture at least this much. Light that changes slowly does not.
const DISSOLVED: f32 = 0.04;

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
        // Shared between the two closest bins, so that a slow change of light moves the histogram
        // slowly and not by a whole bin at once.
        for c in 0..3 {
            let at = f32::from(p[c]) * (BINS - 1) as f32 / 255.0;
            let (bin, share) = (at as usize, at.fract());
            hist[c * BINS + bin] += 1.0 - share;
            hist[c * BINS + (bin + 1).min(BINS - 1)] += share;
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

/// How much the brightness of an average place of the picture differs, in 0..1.
fn thumb_distance(a: &Features, b: &Features) -> f32 {
    let differences = a.thumb.iter().zip(&b.thumb).map(|(x, y)| (x - y).abs());
    differences.sum::<f32>() / (a.thumb.len() as f32 * 255.0)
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
    let t = thumb_distance(a, b);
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
        let other_picture = thumb_distance(&feats[c - l], &feats[c + l]) >= DISSOLVED;
        if other_picture && s >= cfg.gradual_min && s >= 3.0 * before.max(after) {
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
    cuts_between(&feats, cfg)
        .into_iter()
        .map(|cut| {
            Ok(SceneCut {
                frame: cut.frame,
                time: rate.frame_start(cut.frame as i64)?,
                confidence: cut.confidence,
                kind: cut.kind,
            })
        })
        .collect()
}

/// A shot change, before it has a time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Change {
    /// Index of the first picture of the new shot.
    pub frame: usize,
    pub confidence: f32,
    pub kind: CutKind,
}

fn cuts_between(feats: &[Features], cfg: &SceneConfig) -> Vec<Change> {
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
        for (c, s) in gradual_cuts(feats, cfg, &hard) {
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
        .map(|(frame, confidence, kind)| Change {
            frame,
            confidence,
            kind,
        })
        .collect()
}

/// Finds the shot changes of a video of any length, picture by picture, in little memory: the same
/// ones that [`detect_scenes`] finds with all pictures at hand.
pub struct SceneFinder {
    cfg: SceneConfig,
    feats: Vec<Features>,
    /// The number of the first picture in `feats`.
    first: usize,
    /// Changes before this picture were reported.
    settled: usize,
    size: Option<(u32, u32)>,
}

/// Pictures looked at together.
const RUN: usize = 512;

impl SceneFinder {
    pub fn new(cfg: SceneConfig) -> Result<SceneFinder, AiError> {
        cfg.validate()?;
        Ok(SceneFinder {
            cfg,
            feats: Vec::new(),
            first: 0,
            settled: 0,
            size: None,
        })
    }

    /// How far a picture's neighbours have a say in whether it starts a shot.
    fn reach(&self) -> usize {
        2 * (self.cfg.window + 2 * self.cfg.gradual_half + self.cfg.min_scene_frames)
    }

    /// Takes the next picture. Returns the changes that no later picture can alter any more.
    pub fn push(&mut self, frame: &Frame) -> Result<Vec<Change>, AiError> {
        let size = (frame.width(), frame.height());
        let (want_w, want_h) = *self.size.get_or_insert(size);
        if size != (want_w, want_h) {
            return Err(AiError::SizeMismatch {
                index: self.first + self.feats.len(),
                want_w,
                want_h,
                got_w: size.0,
                got_h: size.1,
            });
        }
        self.feats.push(features(frame, &self.cfg));
        if self.feats.len() < RUN + 2 * self.reach() {
            return Ok(Vec::new());
        }
        let until = self.first + self.feats.len() - self.reach();
        let found = self.changes(until);
        let done = until - self.reach() - self.first;
        self.feats.drain(..done);
        self.first += done;
        Ok(found)
    }

    /// The changes that are left once the last picture was seen.
    pub fn finish(mut self) -> Vec<Change> {
        self.changes(usize::MAX)
    }

    /// Everything before this picture is settled.
    pub fn settled(&self) -> usize {
        self.settled
    }

    fn changes(&mut self, until: usize) -> Vec<Change> {
        let found = cuts_between(&self.feats, &self.cfg).into_iter();
        let found = found.map(|cut| Change {
            frame: cut.frame + self.first,
            ..cut
        });
        let fresh = self.settled..until;
        let found = found.filter(|cut| fresh.contains(&cut.frame)).collect();
        self.settled = until;
        found
    }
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
    fn an_empty_picture_that_gets_brighter_is_one_shot() {
        let frames: Vec<Frame> = (0..300)
            .map(|i| {
                let shade = (i * 250 / 300) as u8;
                Frame::filled(64, 36, [shade, shade, shade, 255]).unwrap()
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
    fn a_long_video_has_the_same_cuts_picture_by_picture() {
        // Cuts all over the place, also where one run of the finder ends and the next begins.
        let mut frames = Vec::new();
        let lengths = [500, 37, 60, 30, 90, 411, 29, 200];
        for (shot, length) in shots(lengths.len(), 1).into_iter().zip(lengths) {
            frames.extend(vec![shot; length]);
        }
        let cfg = SceneConfig::default();
        let whole = detect_scenes(&frames, RATE, &cfg).unwrap();
        let whole: Vec<usize> = whole.iter().map(|cut| cut.frame).collect();
        let mut finder = SceneFinder::new(cfg).unwrap();
        let mut found = Vec::new();
        for (index, frame) in frames.iter().enumerate() {
            found.extend(finder.push(frame).unwrap());
            assert!(finder.settled() <= index + 1);
        }
        found.extend(finder.finish());
        let found: Vec<usize> = found.iter().map(|cut| cut.frame).collect();
        assert_eq!(found, whole);
        assert_eq!(whole, [500, 537, 597, 627, 717, 1128, 1157]);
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
