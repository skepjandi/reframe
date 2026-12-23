//! Deterministic edit planners built from analysis results.
//!
//! Three pure functions turn beats, scene cuts, speech segments and an optional word list into
//! plain data the project model can apply as operations:
//!
//! * [`autocut_to_beats`] cuts source clips to the beat grid with shot-length limits,
//! * [`remove_silences`] builds a keep-list from speech with padding, bridging and crossfade
//!   headroom,
//! * [`shorts_candidates`] scores windows of a long video and returns the best non-overlapping
//!   ones with the reasons they scored well.
//!
//! Inputs may be empty, unsorted, overlapping, out of range or contain non-finite numbers; they
//! are sanitized rather than rejected. Parameters are validated and report
//! [`AiError::InvalidParameter`]. Nothing here panics, allocates unboundedly in the input size
//! beyond the documented candidate cap, or depends on anything but its arguments.

use reframe_core::Ticks;

use crate::beat::{Beat, BeatAnalysis};
use crate::error::{AiError, check_range};
use crate::scene::SceneCut;
use crate::types::{TimeRange, secs_to_ticks, ticks_to_secs};
use crate::vad::SpeechSegment;

/// Upper bound on scored windows so a pathological step cannot exhaust memory or time.
const MAX_CANDIDATES: f64 = 2_000_000.0;
/// A component at or above this adds its reason to a candidate.
const REASON_MIN: f64 = 0.6;
/// Longest accepted duration/parameter in seconds (about 11.5 days).
const MAX_SECS: f64 = 1.0e6;

fn secs_param(name: &'static str, v: f64, lo: f64, hi: f64) -> Result<Ticks, AiError> {
    check_range(name, v, lo, hi)?;
    Ok(secs_to_ticks(v))
}

fn add(a: Ticks, b: Ticks) -> Ticks {
    Ticks(a.0.saturating_add(b.0))
}

fn sub(a: Ticks, b: Ticks) -> Ticks {
    Ticks(a.0.saturating_sub(b.0))
}

/// Clips to `[0, total]`, drops empty ranges, sorts and merges overlapping or touching ranges.
fn merge_ranges(mut ranges: Vec<TimeRange>, total: Ticks) -> Vec<TimeRange> {
    for r in &mut ranges {
        r.start = r.start.max(Ticks::ZERO).min(total);
        r.end = r.end.max(Ticks::ZERO).min(total);
    }
    ranges.retain(|r| r.end > r.start);
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<TimeRange> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// AutoCut to beats
// ---------------------------------------------------------------------------------------------

/// A source clip available to the auto-cutter.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceClip {
    pub duration: Ticks,
    /// Scene cuts inside the clip, as source-relative times. Any order; out-of-range ignored.
    pub scene_cuts: Vec<Ticks>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AutoCutConfig {
    /// Shortest shot in seconds.
    pub min_shot_secs: f64,
    /// Longest shot in seconds; must be at least twice the minimum.
    pub max_shot_secs: f64,
    /// Preferred shot length: the beat nearest to it inside the allowed window is chosen.
    pub target_shot_secs: f64,
}

impl Default for AutoCutConfig {
    fn default() -> Self {
        AutoCutConfig {
            min_shot_secs: 1.0,
            max_shot_secs: 6.0,
            target_shot_secs: 2.5,
        }
    }
}

/// One shot of the planned edit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlannedShot {
    /// Index into the clip slice.
    pub clip: usize,
    /// Source span used, `source.duration() == timeline.duration()`.
    pub source: TimeRange,
    /// Where the shot sits on the output timeline; shots tile `[0, total)` without gaps.
    pub timeline: TimeRange,
    /// True when the shot's end (the cut that follows it) sits exactly on a beat.
    pub on_beat: bool,
    /// True when a source scene cut falls strictly inside the used source span.
    pub crosses_scene_cut: bool,
}

/// Cuts `clips` into shots that tile `[0, total)` and change on beats.
///
/// Every shot lasts between the configured minimum and maximum (the maximum is further limited
/// by the longest clip). Cuts prefer the beat closest to `target_shot_secs`; when no beat falls
/// in the allowed window the cut is placed at the target off-beat. Clips are used round-robin,
/// each continuing where its last shot ended (wrapping to its start when exhausted) and starting
/// shots on a scene cut when that avoids a cut inside the shot. Clips shorter than the minimum
/// shot are ignored. Beats are used as given by time; unsorted, duplicate and out-of-range beats
/// are tolerated.
pub fn autocut_to_beats(
    clips: &[SourceClip],
    beats: &[Beat],
    total: Ticks,
    cfg: &AutoCutConfig,
) -> Result<Vec<PlannedShot>, AiError> {
    let min = secs_param("min_shot_secs", cfg.min_shot_secs, 1e-3, MAX_SECS)?;
    let max = secs_param("max_shot_secs", cfg.max_shot_secs, 2e-3, MAX_SECS)?;
    if max.0 < min.0.saturating_mul(2) {
        return Err(AiError::InvalidParameter("max_shot_secs"));
    }
    let target = secs_param(
        "target_shot_secs",
        cfg.target_shot_secs,
        cfg.min_shot_secs.min(MAX_SECS),
        cfg.max_shot_secs,
    )?;
    if total < min || total.0 > secs_to_ticks(MAX_SECS).0 {
        return Err(AiError::InvalidParameter("total"));
    }
    if clips.is_empty() {
        return Err(AiError::Empty("clips"));
    }
    let longest = clips
        .iter()
        .map(|c| c.duration)
        .max()
        .unwrap_or(Ticks::ZERO);
    if longest < min.max(Ticks(min.0.saturating_mul(2)).min(max)) {
        // The longest clip must hold at least two minimum shots' worth after capping.
        return Err(AiError::InvalidParameter("clips"));
    }
    let max = max.min(longest);

    let mut beat_times: Vec<Ticks> = beats.iter().map(|b| b.time).collect();
    beat_times.sort();
    beat_times.dedup();

    // Timeline cut points: (time, on_beat).
    let mut cuts: Vec<(Ticks, bool)> = Vec::new();
    let mut t = Ticks::ZERO;
    while sub(total, t) > max {
        let lo = add(t, min);
        let hi = add(t, max).min(sub(total, min));
        let want = add(t, target).clamp(lo, hi);
        let first = beat_times.partition_point(|&b| b < lo);
        let last = beat_times.partition_point(|&b| b <= hi);
        let best = beat_times[first..last]
            .iter()
            .copied()
            .min_by_key(|&b| (b.0 - want.0).unsigned_abs());
        match best {
            Some(b) => {
                cuts.push((b, true));
                t = b;
            }
            None => {
                cuts.push((want, false));
                t = want;
            }
        }
    }

    let mut cursors = vec![Ticks::ZERO; clips.len()];
    let mut scene: Vec<Vec<Ticks>> = clips
        .iter()
        .map(|c| {
            let mut v: Vec<Ticks> = c
                .scene_cuts
                .iter()
                .copied()
                .filter(|&x| x > Ticks::ZERO && x < c.duration)
                .collect();
            v.sort();
            v.dedup();
            v
        })
        .collect();
    let mut next = 0usize;
    let mut shots = Vec::with_capacity(cuts.len() + 1);
    let mut start = Ticks::ZERO;
    let ends = cuts.iter().copied().chain(std::iter::once((total, false)));
    for (end, on_beat) in ends {
        let len = sub(end, start);
        let mut chosen = None;
        for k in 0..clips.len() {
            let i = (next + k) % clips.len();
            if clips[i].duration >= len {
                chosen = Some(i);
                break;
            }
        }
        // `max <= longest`, so a clip always fits; the fallback keeps the function total.
        let i = chosen.unwrap_or(0);
        let dur = clips[i].duration;
        if add(cursors[i], len) > dur {
            cursors[i] = Ticks::ZERO;
        }
        let cuts_here = std::mem::take(&mut scene[i]);
        let mut src_start = cursors[i];
        let mut crosses = false;
        loop {
            let a = cuts_here.partition_point(|&c| c <= src_start);
            match cuts_here.get(a) {
                Some(&c) if c < add(src_start, len) => {
                    if add(c, len) <= dur {
                        src_start = c;
                    } else {
                        src_start = cursors[i];
                        crosses = true;
                        break;
                    }
                }
                _ => break,
            }
        }
        scene[i] = cuts_here;
        let source = TimeRange::new(src_start, add(src_start, len));
        cursors[i] = source.end;
        next = (i + 1) % clips.len();
        shots.push(PlannedShot {
            clip: i,
            source,
            timeline: TimeRange::new(start, end),
            on_beat,
            crosses_scene_cut: crosses,
        });
        start = end;
    }
    Ok(shots)
}

// ---------------------------------------------------------------------------------------------
// Silence removal
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct SilenceConfig {
    /// Seconds of context kept before and after each speech segment.
    pub pad_secs: f64,
    /// Gaps shorter than this (after padding) are kept, bridging neighbouring segments.
    pub min_silence_secs: f64,
    /// Kept ranges shorter than this are grown into the adjacent silence, or dropped.
    pub min_keep_secs: f64,
    /// Crossfade length at each junction; every kept range is at least twice this long.
    pub crossfade_secs: f64,
}

impl Default for SilenceConfig {
    fn default() -> Self {
        SilenceConfig {
            pad_secs: 0.1,
            min_silence_secs: 0.4,
            min_keep_secs: 0.3,
            crossfade_secs: 0.03,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepRange {
    /// Source span to keep.
    pub range: TimeRange,
    /// Start on the output timeline once silences are removed and junctions overlapped by the
    /// crossfade.
    pub timeline_start: Ticks,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SilencePlan {
    /// Sorted, non-overlapping, separated by removed silence.
    pub keeps: Vec<KeepRange>,
    /// Crossfade to apply at every junction between consecutive keeps.
    pub crossfade: Ticks,
    /// Total source time removed.
    pub removed: Ticks,
}

impl SilencePlan {
    /// Output duration after removal and crossfade overlap.
    pub fn output_duration(&self) -> Ticks {
        match self.keeps.last() {
            Some(k) => add(k.timeline_start, k.range.duration()),
            None => Ticks::ZERO,
        }
    }
}

/// Builds the keep-list for a source of length `total` from detected `speech`.
///
/// Segments are clipped to `[0, total]`, padded, merged when overlapping or separated by less
/// than `min_silence_secs`, then grown to the larger of `min_keep_secs` and twice the crossfade
/// (each side may take at most half of the neighbouring silence, so ranges never collide); a
/// range that cannot reach that length is dropped. With no speech the keep-list is empty.
pub fn remove_silences(
    speech: &[SpeechSegment],
    total: Ticks,
    cfg: &SilenceConfig,
) -> Result<SilencePlan, AiError> {
    let pad = secs_param("pad_secs", cfg.pad_secs, 0.0, 3600.0)?;
    let min_sil = secs_param("min_silence_secs", cfg.min_silence_secs, 0.0, 3600.0)?;
    let min_keep = secs_param("min_keep_secs", cfg.min_keep_secs, 0.0, 3600.0)?;
    let xf = secs_param("crossfade_secs", cfg.crossfade_secs, 0.0, 10.0)?;
    if total <= Ticks::ZERO || total.0 > secs_to_ticks(MAX_SECS).0 {
        return Err(AiError::InvalidParameter("total"));
    }

    let padded: Vec<TimeRange> = speech
        .iter()
        .map(|s| TimeRange::new(sub(s.range.start, pad), add(s.range.end, pad)))
        .collect();
    let merged = merge_ranges(padded, total);
    let mut bridged: Vec<TimeRange> = Vec::with_capacity(merged.len());
    for r in merged {
        match bridged.last_mut() {
            Some(last) if sub(r.start, last.end) < min_sil => last.end = r.end,
            _ => bridged.push(r),
        }
    }

    let need = min_keep.max(Ticks(xf.0.saturating_mul(2)));
    let mut grown: Vec<TimeRange> = Vec::with_capacity(bridged.len());
    for (i, r) in bridged.iter().enumerate() {
        let dur = r.duration();
        if dur >= need {
            grown.push(*r);
            continue;
        }
        let left_room = match i.checked_sub(1) {
            Some(p) => Ticks(sub(r.start, bridged[p].end).0 / 2),
            None => r.start,
        };
        let right_room = match bridged.get(i + 1) {
            Some(n) => Ticks(sub(n.start, r.end).0 / 2),
            None => sub(total, r.end),
        };
        let want = sub(need, dur);
        let mut left = Ticks(want.0 / 2).min(left_room);
        let right = sub(want, left).min(right_room);
        left = sub(want, right).min(left_room);
        let g = TimeRange::new(sub(r.start, left), add(r.end, right));
        if g.duration() >= need {
            grown.push(g);
        }
    }
    let keeps_r = merge_ranges(grown, total);

    let mut keeps = Vec::with_capacity(keeps_r.len());
    let mut ts = Ticks::ZERO;
    let mut kept = Ticks::ZERO;
    for (i, r) in keeps_r.iter().enumerate() {
        if i > 0 {
            ts = sub(ts, xf);
        }
        keeps.push(KeepRange {
            range: *r,
            timeline_start: ts,
        });
        ts = add(ts, r.duration());
        kept = add(kept, r.duration());
    }
    Ok(SilencePlan {
        keeps,
        crossfade: xf,
        removed: sub(total, kept),
    })
}

// ---------------------------------------------------------------------------------------------
// Shorts candidates
// ---------------------------------------------------------------------------------------------

/// A transcript word with its time span; the text only decides whether the word counts
/// (blank text is ignored). Produced by whatever recognizer the caller uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptWord {
    pub range: TimeRange,
    pub text: String,
}

/// Relative importance of each score component; any non-negative finite values with a positive sum.
#[derive(Debug, Clone, PartialEq)]
pub struct ShortsWeights {
    pub speech: f64,
    pub scene: f64,
    pub beat: f64,
    pub hook: f64,
    pub boundary: f64,
}

impl Default for ShortsWeights {
    fn default() -> Self {
        ShortsWeights {
            speech: 0.30,
            scene: 0.15,
            beat: 0.15,
            hook: 0.20,
            boundary: 0.20,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShortsConfig {
    pub min_secs: f64,
    pub max_secs: f64,
    /// Number of candidates to return at most.
    pub top_n: usize,
    /// Stride between window starts.
    pub step_secs: f64,
    /// Distinct lengths tried between min and max (at least 1).
    pub length_steps: usize,
    /// Length of the opening whose speech coverage defines the hook.
    pub hook_secs: f64,
    /// Window edges snap to a natural boundary within this distance.
    pub snap_secs: f64,
    /// Scene cuts per second that earn a full pacing score.
    pub ideal_cuts_per_sec: f64,
    /// Beats per second (relative strength 1) that earn a full beat score.
    pub ideal_beats_per_sec: f64,
    /// Candidates scoring below this are discarded.
    pub min_score: f64,
    pub weights: ShortsWeights,
}

impl Default for ShortsConfig {
    fn default() -> Self {
        ShortsConfig {
            min_secs: 15.0,
            max_secs: 60.0,
            top_n: 5,
            step_secs: 1.0,
            length_steps: 4,
            hook_secs: 3.0,
            snap_secs: 1.0,
            ideal_cuts_per_sec: 0.3,
            ideal_beats_per_sec: 2.0,
            min_score: 0.0,
            weights: ShortsWeights::default(),
        }
    }
}

/// Why a candidate scored well.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ShortReason {
    /// Most of the window is speech.
    SpeechDense,
    /// Scene cuts at a lively pace.
    FastCut,
    /// Strong, frequent beats.
    BeatDriven,
    /// Speech starts right away.
    StrongHook,
    /// Starts on a speech start, scene cut or word start.
    CleanStart,
    /// Ends on a speech end, scene cut or word end.
    CleanEnd,
}

/// The 0..1 components behind a score.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoreParts {
    pub speech: f64,
    pub scene: f64,
    pub beat: f64,
    pub hook: f64,
    pub boundary: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShortCandidate {
    pub range: TimeRange,
    /// Weighted mean of the available components, 0..1.
    pub score: f64,
    pub parts: ScoreParts,
    /// In a fixed order (declaration order of [`ShortReason`]).
    pub reasons: Vec<ShortReason>,
}

/// Analysis results over the long video, all in its own time base.
#[derive(Debug, Clone, Copy)]
pub struct ShortsInput<'a> {
    pub duration: Ticks,
    pub speech: &'a [SpeechSegment],
    pub scenes: &'a [SceneCut],
    pub beats: Option<&'a BeatAnalysis>,
    pub words: &'a [TranscriptWord],
}

/// Sorted disjoint spans with prefix sums for O(log n) coverage queries.
struct Spans {
    spans: Vec<TimeRange>,
    prefix: Vec<i64>,
}

impl Spans {
    fn new(spans: Vec<TimeRange>) -> Spans {
        let mut prefix = Vec::with_capacity(spans.len() + 1);
        prefix.push(0i64);
        let mut acc = 0i64;
        for s in &spans {
            acc = acc.saturating_add(s.duration().0);
            prefix.push(acc);
        }
        Spans { spans, prefix }
    }

    fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Covered length inside `[a, b)`.
    fn covered(&self, a: Ticks, b: Ticks) -> i64 {
        if b <= a {
            return 0;
        }
        let i = self.spans.partition_point(|s| s.end <= a);
        let j = self.spans.partition_point(|s| s.start < b);
        if i >= j {
            return 0;
        }
        let mut sum = self.prefix[j] - self.prefix[i];
        let first = self.spans[i];
        if first.start < a {
            sum -= a.0 - first.start.0;
        }
        let last = self.spans[j - 1];
        if last.end > b {
            sum -= last.end.0 - b.0;
        }
        sum.max(0)
    }

    /// The span strictly containing `t` in its interior, if any.
    fn interior(&self, t: Ticks) -> Option<TimeRange> {
        let idx = self.spans.partition_point(|s| s.start < t);
        let s = *self.spans.get(idx.checked_sub(1)?)?;
        (s.end > t).then_some(s)
    }
}

fn count_in(times: &[Ticks], a: Ticks, b: Ticks) -> usize {
    times.partition_point(|&t| t < b) - times.partition_point(|&t| t < a)
}

/// Nearest of `points` (sorted) to `t` within `tol`; ties go to the earlier point.
fn nearest(points: &[Ticks], t: Ticks, tol: Ticks) -> Option<Ticks> {
    let idx = points.partition_point(|&p| p < t);
    let lo = idx.checked_sub(1).map(|i| points[i]);
    let hi = points.get(idx).copied();
    let best = match (lo, hi) {
        (Some(l), Some(h)) => {
            if t.0 - l.0 <= h.0 - t.0 {
                l
            } else {
                h
            }
        }
        (Some(l), None) => l,
        (None, Some(h)) => h,
        (None, None) => return None,
    };
    ((best.0 - t.0).abs() <= tol.0).then_some(best)
}

fn sorted_unique(mut v: Vec<Ticks>) -> Vec<Ticks> {
    v.sort();
    v.dedup();
    v
}

fn validate_shorts(cfg: &ShortsConfig) -> Result<(), AiError> {
    check_range("min_secs", cfg.min_secs, 1e-3, MAX_SECS)?;
    check_range("max_secs", cfg.max_secs, cfg.min_secs, MAX_SECS)?;
    check_range("step_secs", cfg.step_secs, 1e-3, MAX_SECS)?;
    check_range("hook_secs", cfg.hook_secs, 1e-3, MAX_SECS)?;
    check_range("snap_secs", cfg.snap_secs, 0.0, MAX_SECS)?;
    check_range("ideal_cuts_per_sec", cfg.ideal_cuts_per_sec, 1e-6, 1e6)?;
    check_range("ideal_beats_per_sec", cfg.ideal_beats_per_sec, 1e-6, 1e6)?;
    check_range("min_score", cfg.min_score, 0.0, 1.0)?;
    if cfg.top_n == 0 {
        return Err(AiError::InvalidParameter("top_n"));
    }
    if cfg.length_steps == 0 || cfg.length_steps > 1000 {
        return Err(AiError::InvalidParameter("length_steps"));
    }
    let w = &cfg.weights;
    for (name, v) in [
        ("weights.speech", w.speech),
        ("weights.scene", w.scene),
        ("weights.beat", w.beat),
        ("weights.hook", w.hook),
        ("weights.boundary", w.boundary),
    ] {
        check_range(name, v, 0.0, 1e6)?;
    }
    if w.speech + w.scene + w.beat + w.hook + w.boundary <= 0.0 {
        return Err(AiError::InvalidParameter("weights"));
    }
    Ok(())
}

/// Scores windows of a long video and returns up to `top_n` non-overlapping candidates, best
/// first (ties by earlier start).
///
/// Windows start on a `step_secs` grid and take `length_steps` lengths between `min_secs` and
/// `max_secs` (a window running past the end is cut at the end). Each edge then snaps to the
/// nearest natural boundary within `snap_secs` (speech start/scene cut/word start for the
/// start, speech end/scene cut/word end for the end) and is moved out of any word, so a cut
/// never lands mid-word; windows whose snapped length leaves `[min, max]` are dropped.
///
/// The score is the weighted mean of speech density, scene-cut pacing, beat energy, hook
/// strength (speech coverage of the first `hook_secs`) and boundary quality. Components without
/// data (no beats; neither speech nor words) are left out of the mean instead of counting as
/// zero. Words with blank text are ignored; when `speech` is empty the word spans stand in for
/// it.
pub fn shorts_candidates(
    input: &ShortsInput<'_>,
    cfg: &ShortsConfig,
) -> Result<Vec<ShortCandidate>, AiError> {
    validate_shorts(cfg)?;
    if input.duration <= Ticks::ZERO || input.duration.0 > secs_to_ticks(MAX_SECS).0 {
        return Err(AiError::InvalidParameter("duration"));
    }
    let dur = input.duration;
    let min = secs_to_ticks(cfg.min_secs);
    let max = secs_to_ticks(cfg.max_secs);
    if min > dur {
        return Ok(Vec::new());
    }
    let step = secs_to_ticks(cfg.step_secs).max(Ticks(1));
    let n_starts = (ticks_to_secs(dur) / cfg.step_secs).ceil();
    if n_starts * cfg.length_steps as f64 > MAX_CANDIDATES {
        return Err(AiError::InvalidParameter("step_secs"));
    }
    let hook = secs_to_ticks(cfg.hook_secs);
    let tol = secs_to_ticks(cfg.snap_secs);

    // Prepared data.
    let word_spans = Spans::new(merge_overlapping_words(input.words, dur));
    let speech_spans = {
        let r: Vec<TimeRange> = input.speech.iter().map(|s| s.range).collect();
        let merged = merge_ranges(r, dur);
        if merged.is_empty() {
            Spans::new(word_spans.spans.clone())
        } else {
            Spans::new(merged)
        }
    };
    let has_speech = !speech_spans.is_empty();
    let scene_times = sorted_unique(
        input
            .scenes
            .iter()
            .map(|c| c.time)
            .filter(|&t| t > Ticks::ZERO && t < dur)
            .collect(),
    );
    let mut beat_pairs: Vec<(Ticks, f64)> = input
        .beats
        .map(|b| {
            b.beats
                .iter()
                .filter(|x| x.time >= Ticks::ZERO && x.time < dur)
                .map(|x| (x.time, f64::from(x.strength)))
                .collect()
        })
        .unwrap_or_default();
    beat_pairs.sort_by_key(|p| p.0);
    let top = beat_pairs
        .iter()
        .map(|p| p.1)
        .filter(|v| v.is_finite())
        .fold(0.0f64, f64::max);
    let beat_times: Vec<Ticks> = beat_pairs.iter().map(|p| p.0).collect();
    let mut beat_prefix = Vec::with_capacity(beat_pairs.len() + 1);
    beat_prefix.push(0.0f64);
    let mut acc = 0.0;
    for p in &beat_pairs {
        let rel = if top > 0.0 && p.1.is_finite() {
            (p.1 / top).clamp(0.0, 1.0)
        } else {
            0.0
        };
        acc += rel;
        beat_prefix.push(acc);
    }
    let has_beats = !beat_times.is_empty();

    let start_points = sorted_unique(
        speech_spans
            .spans
            .iter()
            .map(|s| s.start)
            .chain(word_spans.spans.iter().map(|s| s.start))
            .chain(scene_times.iter().copied())
            .collect(),
    );
    let end_points = sorted_unique(
        speech_spans
            .spans
            .iter()
            .map(|s| s.end)
            .chain(word_spans.spans.iter().map(|s| s.end))
            .chain(scene_times.iter().copied())
            .collect(),
    );

    let unword = |t: Ticks| -> Ticks {
        match word_spans.interior(t) {
            Some(w) if t.0 - w.start.0 <= w.end.0 - t.0 => w.start,
            Some(w) => w.end,
            None => t,
        }
    };
    let quality = |t: Ticks, points: &[Ticks]| -> f64 {
        if points.binary_search(&t).is_ok() {
            1.0
        } else if speech_spans.interior(t).is_none() && word_spans.interior(t).is_none() {
            0.5
        } else {
            0.0
        }
    };

    let w = &cfg.weights;
    let w_speech = if has_speech { w.speech } else { 0.0 };
    let w_hook = if has_speech { w.hook } else { 0.0 };
    let w_beat = if has_beats { w.beat } else { 0.0 };
    let w_sum = w_speech + w_hook + w_beat + w.scene + w.boundary;

    let mut cands: Vec<ShortCandidate> = Vec::new();
    let mut s = Ticks::ZERO;
    while s.0.saturating_add(min.0) <= dur.0 {
        for j in 0..cfg.length_steps {
            let len = if cfg.length_steps == 1 {
                min
            } else {
                let f = j as f64 / (cfg.length_steps - 1) as f64;
                add(min, secs_to_ticks(f * (cfg.max_secs - cfg.min_secs)))
            };
            let raw_end = add(s, len).min(dur);
            let a = unword(nearest(&start_points, s, tol).unwrap_or(s));
            let b = unword(nearest(&end_points, raw_end, tol).unwrap_or(raw_end));
            let range = TimeRange::new(a, b);
            let d = range.duration();
            if b <= a || d < min || d > max || a < Ticks::ZERO || b > dur {
                continue;
            }
            let secs = ticks_to_secs(d);
            let speech_c = speech_spans.covered(a, b) as f64 / d.0 as f64;
            let rate = count_in(&scene_times, a, b) as f64 / secs;
            let scene_c = (rate / cfg.ideal_cuts_per_sec).min(1.0);
            let beat_c = if has_beats {
                let i = beat_times.partition_point(|&t| t < a);
                let k = beat_times.partition_point(|&t| t < b);
                ((beat_prefix[k] - beat_prefix[i]) / secs / cfg.ideal_beats_per_sec).min(1.0)
            } else {
                0.0
            };
            let hook_end = add(a, hook).min(b);
            let hook_c = speech_spans.covered(a, hook_end) as f64 / sub(hook_end, a).0 as f64;
            let boundary_c = (quality(a, &start_points) + quality(b, &end_points)) / 2.0;
            let parts = ScoreParts {
                speech: speech_c,
                scene: scene_c,
                beat: beat_c,
                hook: hook_c,
                boundary: boundary_c,
            };
            let score = ((w_speech * speech_c
                + w.scene * scene_c
                + w_beat * beat_c
                + w_hook * hook_c
                + w.boundary * boundary_c)
                / w_sum)
                .clamp(0.0, 1.0);
            if score < cfg.min_score {
                continue;
            }
            let mut reasons = Vec::new();
            if has_speech && speech_c >= REASON_MIN {
                reasons.push(ShortReason::SpeechDense);
            }
            if scene_c >= REASON_MIN {
                reasons.push(ShortReason::FastCut);
            }
            if has_beats && beat_c >= REASON_MIN {
                reasons.push(ShortReason::BeatDriven);
            }
            if has_speech && hook_c >= REASON_MIN {
                reasons.push(ShortReason::StrongHook);
            }
            if quality(a, &start_points) >= 1.0 {
                reasons.push(ShortReason::CleanStart);
            }
            if quality(b, &end_points) >= 1.0 {
                reasons.push(ShortReason::CleanEnd);
            }
            cands.push(ShortCandidate {
                range,
                score,
                parts,
                reasons,
            });
        }
        s = add(s, step);
    }

    cands.sort_by(|x, y| {
        y.score
            .total_cmp(&x.score)
            .then(x.range.start.cmp(&y.range.start))
            .then(x.range.end.cmp(&y.range.end))
    });
    let mut picked: Vec<ShortCandidate> = Vec::new();
    for c in cands {
        if picked.len() >= cfg.top_n {
            break;
        }
        if picked.iter().all(|p| !p.range.overlaps(c.range)) {
            picked.push(c);
        }
    }
    Ok(picked)
}

/// Word spans (non-blank text) clipped to `[0, dur]`, with strictly overlapping words merged.
fn merge_overlapping_words(words: &[TranscriptWord], dur: Ticks) -> Vec<TimeRange> {
    let mut v: Vec<TimeRange> = words
        .iter()
        .filter(|w| !w.text.trim().is_empty())
        .map(|w| {
            TimeRange::new(
                w.range.start.max(Ticks::ZERO).min(dur),
                w.range.end.max(Ticks::ZERO).min(dur),
            )
        })
        .filter(|r| r.end > r.start)
        .collect();
    v.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<TimeRange> = Vec::with_capacity(v.len());
    for r in v {
        match out.last_mut() {
            Some(last) if r.start < last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::CutKind;
    use proptest::prelude::*;

    fn t(s: f64) -> Ticks {
        secs_to_ticks(s)
    }
    fn rng(a: f64, b: f64) -> TimeRange {
        TimeRange::new(t(a), t(b))
    }
    fn beat(s: f64) -> Beat {
        Beat {
            time: t(s),
            strength: 1.0,
        }
    }
    fn beats_every(period: f64, until: f64) -> Vec<Beat> {
        let mut v = Vec::new();
        let mut x = period;
        while x < until {
            v.push(beat(x));
            x += period;
        }
        v
    }
    fn clip(d: f64) -> SourceClip {
        SourceClip {
            duration: t(d),
            scene_cuts: Vec::new(),
        }
    }
    fn seg(a: f64, b: f64) -> SpeechSegment {
        SpeechSegment {
            range: rng(a, b),
            confidence: 1.0,
        }
    }
    fn word(a: f64, b: f64, text: &str) -> TranscriptWord {
        TranscriptWord {
            range: rng(a, b),
            text: text.to_string(),
        }
    }
    fn cut(s: f64) -> SceneCut {
        SceneCut {
            frame: 0,
            time: t(s),
            confidence: 1.0,
            kind: CutKind::Hard,
        }
    }

    // ---- autocut ------------------------------------------------------------------------

    fn check_tiling(shots: &[PlannedShot], total: Ticks) {
        assert!(!shots.is_empty());
        assert_eq!(shots[0].timeline.start, Ticks::ZERO);
        assert_eq!(shots.last().map(|s| s.timeline.end), Some(total));
        for w in shots.windows(2) {
            assert_eq!(w[0].timeline.end, w[1].timeline.start);
        }
        for s in shots {
            assert_eq!(s.source.duration(), s.timeline.duration());
        }
    }

    #[test]
    fn autocut_exact_cut_times() {
        let cfg = AutoCutConfig {
            min_shot_secs: 1.0,
            max_shot_secs: 4.0,
            target_shot_secs: 2.0,
        };
        let shots =
            autocut_to_beats(&[clip(100.0)], &beats_every(0.5, 20.0), t(8.0), &cfg).unwrap();
        let ends: Vec<Ticks> = shots.iter().map(|s| s.timeline.end).collect();
        assert_eq!(ends, vec![t(2.0), t(4.0), t(8.0)]);
        let shots =
            autocut_to_beats(&[clip(100.0)], &beats_every(0.5, 20.0), t(9.0), &cfg).unwrap();
        let ends: Vec<Ticks> = shots.iter().map(|s| s.timeline.end).collect();
        assert_eq!(ends, vec![t(2.0), t(4.0), t(6.0), t(9.0)]);
    }

    #[test]
    fn autocut_without_beats_uses_target_off_beat() {
        let cfg = AutoCutConfig {
            min_shot_secs: 1.0,
            max_shot_secs: 4.0,
            target_shot_secs: 2.0,
        };
        let shots = autocut_to_beats(&[clip(100.0)], &[], t(7.0), &cfg).unwrap();
        check_tiling(&shots, t(7.0));
        assert_eq!(shots[0].timeline.end, t(2.0));
        assert!(shots.iter().all(|s| !s.on_beat));
    }

    #[test]
    fn autocut_shot_lengths_bounded_and_unsorted_beats_ok() {
        let cfg = AutoCutConfig::default();
        let mut bs = beats_every(0.37, 60.0);
        bs.reverse();
        bs.push(beat(-3.0));
        bs.push(beat(1e6));
        bs.push(bs[3]);
        let shots = autocut_to_beats(&[clip(30.0), clip(8.0)], &bs, t(45.0), &cfg).unwrap();
        check_tiling(&shots, t(45.0));
        for s in &shots {
            let d = s.timeline.duration();
            assert!(d >= t(1.0) && d <= t(6.0), "{d:?}");
        }
    }

    #[test]
    fn autocut_round_robin_and_wraps_clips() {
        let cfg = AutoCutConfig {
            min_shot_secs: 1.0,
            max_shot_secs: 2.0,
            target_shot_secs: 2.0,
        };
        let shots = autocut_to_beats(&[clip(3.0), clip(3.0)], &[], t(12.0), &cfg).unwrap();
        check_tiling(&shots, t(12.0));
        let clips: Vec<usize> = shots.iter().map(|s| s.clip).collect();
        assert_eq!(clips, vec![0, 1, 0, 1, 0, 1]);
        // clip 0: [0,2) then wraps because 2+2 > 3.
        assert_eq!(shots[0].source, rng(0.0, 2.0));
        assert_eq!(shots[2].source, rng(0.0, 2.0));
        for s in &shots {
            assert!(s.source.end <= t(3.0));
        }
    }

    #[test]
    fn autocut_starts_on_scene_cut_to_avoid_crossing() {
        let cfg = AutoCutConfig {
            min_shot_secs: 1.0,
            max_shot_secs: 2.0,
            target_shot_secs: 2.0,
        };
        let c = SourceClip {
            duration: t(20.0),
            scene_cuts: vec![t(1.0), t(1.0), t(-5.0), t(50.0), t(0.0)],
        };
        let shots = autocut_to_beats(&[c], &[], t(2.0), &cfg).unwrap();
        assert_eq!(shots.len(), 1);
        assert_eq!(shots[0].source, rng(1.0, 3.0));
        assert!(!shots[0].crosses_scene_cut);
    }

    #[test]
    fn autocut_reports_unavoidable_scene_crossing() {
        let cfg = AutoCutConfig {
            min_shot_secs: 1.0,
            max_shot_secs: 2.0,
            target_shot_secs: 2.0,
        };
        // Cut at 1.0 in a 2.5 s clip: starting at 1.0 would overrun, so the shot crosses it.
        let c = SourceClip {
            duration: t(2.5),
            scene_cuts: vec![t(1.0)],
        };
        let shots = autocut_to_beats(&[c], &[], t(2.0), &cfg).unwrap();
        assert_eq!(shots[0].source, rng(0.0, 2.0));
        assert!(shots[0].crosses_scene_cut);
    }

    #[test]
    fn autocut_limits_max_by_longest_clip() {
        let cfg = AutoCutConfig {
            min_shot_secs: 1.0,
            max_shot_secs: 10.0,
            target_shot_secs: 8.0,
        };
        let shots = autocut_to_beats(&[clip(3.0)], &[], t(20.0), &cfg).unwrap();
        check_tiling(&shots, t(20.0));
        assert!(shots.iter().all(|s| s.timeline.duration() <= t(3.0)));
    }

    #[test]
    fn autocut_single_shot_when_total_fits() {
        let shots =
            autocut_to_beats(&[clip(10.0)], &[], t(3.0), &AutoCutConfig::default()).unwrap();
        assert_eq!(shots.len(), 1);
        assert_eq!(shots[0].timeline, rng(0.0, 3.0));
    }

    #[test]
    fn autocut_rejects_bad_parameters() {
        let ok = AutoCutConfig::default();
        let c = [clip(30.0)];
        let bad = |cfg: AutoCutConfig, clips: &[SourceClip], total: Ticks| {
            autocut_to_beats(clips, &[], total, &cfg).unwrap_err()
        };
        let with = |f: &dyn Fn(&mut AutoCutConfig)| {
            let mut c = ok.clone();
            f(&mut c);
            c
        };
        assert_eq!(
            bad(with(&|c| c.min_shot_secs = f64::NAN), &c, t(10.0)),
            AiError::InvalidParameter("min_shot_secs")
        );
        assert_eq!(
            bad(with(&|c| c.min_shot_secs = 0.0), &c, t(10.0)),
            AiError::InvalidParameter("min_shot_secs")
        );
        assert_eq!(
            bad(with(&|c| c.max_shot_secs = f64::INFINITY), &c, t(10.0)),
            AiError::InvalidParameter("max_shot_secs")
        );
        assert_eq!(
            bad(with(&|c| c.max_shot_secs = 1.5), &c, t(10.0)),
            AiError::InvalidParameter("max_shot_secs")
        );
        assert_eq!(
            bad(with(&|c| c.target_shot_secs = 0.5), &c, t(10.0)),
            AiError::InvalidParameter("target_shot_secs")
        );
        assert_eq!(
            bad(with(&|c| c.target_shot_secs = 7.0), &c, t(10.0)),
            AiError::InvalidParameter("target_shot_secs")
        );
        assert_eq!(
            bad(ok.clone(), &c, t(0.5)),
            AiError::InvalidParameter("total")
        );
        assert_eq!(
            bad(ok.clone(), &c, Ticks(i64::MAX)),
            AiError::InvalidParameter("total")
        );
        assert_eq!(bad(ok.clone(), &[], t(10.0)), AiError::Empty("clips"));
        assert_eq!(
            bad(ok.clone(), &[clip(1.5)], t(10.0)),
            AiError::InvalidParameter("clips")
        );
        assert_eq!(
            bad(ok, &[clip(f64::NAN), clip(-1.0)], t(10.0)),
            AiError::InvalidParameter("clips")
        );
    }

    #[test]
    fn autocut_is_deterministic() {
        let bs = beats_every(0.43, 50.0);
        let cs = [clip(12.0), clip(20.0)];
        let cfg = AutoCutConfig::default();
        assert_eq!(
            autocut_to_beats(&cs, &bs, t(40.0), &cfg),
            autocut_to_beats(&cs, &bs, t(40.0), &cfg)
        );
    }

    // ---- silences -----------------------------------------------------------------------

    fn silence_cfg(pad: f64, min_sil: f64, min_keep: f64, xf: f64) -> SilenceConfig {
        SilenceConfig {
            pad_secs: pad,
            min_silence_secs: min_sil,
            min_keep_secs: min_keep,
            crossfade_secs: xf,
        }
    }

    #[test]
    fn silences_basic_padding_and_removal() {
        let plan = remove_silences(
            &[seg(2.0, 4.0), seg(8.0, 9.0)],
            t(12.0),
            &silence_cfg(0.5, 0.0, 0.0, 0.0),
        )
        .unwrap();
        let r: Vec<TimeRange> = plan.keeps.iter().map(|k| k.range).collect();
        assert_eq!(r, vec![rng(1.5, 4.5), rng(7.5, 9.5)]);
        assert_eq!(plan.removed, t(12.0 - 3.0 - 2.0));
        assert_eq!(plan.keeps[0].timeline_start, Ticks::ZERO);
        assert_eq!(plan.keeps[1].timeline_start, t(3.0));
        assert_eq!(plan.output_duration(), t(5.0));
    }

    #[test]
    fn silences_merge_close_segments() {
        // Gap of 0.3 s between padded ranges (pad 0): bridged because min_silence is 0.5.
        let plan = remove_silences(
            &[seg(1.0, 2.0), seg(2.3, 3.0), seg(6.0, 7.0)],
            t(10.0),
            &silence_cfg(0.0, 0.5, 0.0, 0.0),
        )
        .unwrap();
        let r: Vec<TimeRange> = plan.keeps.iter().map(|k| k.range).collect();
        assert_eq!(r, vec![rng(1.0, 3.0), rng(6.0, 7.0)]);
    }

    #[test]
    fn silences_overlapping_unsorted_and_out_of_range() {
        let plan = remove_silences(
            &[
                seg(5.0, 6.0),
                seg(-3.0, 1.0),
                seg(0.5, 2.0),
                seg(9.5, 99.0),
                seg(4.0, 4.0),
                seg(7.0, 3.0),
            ],
            t(10.0),
            &silence_cfg(0.0, 0.0, 0.0, 0.0),
        )
        .unwrap();
        let r: Vec<TimeRange> = plan.keeps.iter().map(|k| k.range).collect();
        assert_eq!(r, vec![rng(0.0, 2.0), rng(5.0, 6.0), rng(9.5, 10.0)]);
    }

    #[test]
    fn silences_crossfade_headroom_grows_short_ranges() {
        // A 0.02 s blip with xf 0.05 needs 0.1 s; grows symmetrically into the silence.
        let plan = remove_silences(
            &[seg(5.0, 5.02)],
            t(10.0),
            &silence_cfg(0.0, 0.0, 0.0, 0.05),
        )
        .unwrap();
        assert_eq!(plan.keeps.len(), 1);
        let d = plan.keeps[0].range.duration();
        assert!(d >= sub(t(0.1), Ticks(1)) && d <= add(t(0.1), Ticks(1)));
        assert!(plan.keeps[0].range.start < t(5.0));
        assert!(plan.keeps[0].range.end > t(5.02));
    }

    #[test]
    fn silences_growth_at_edges_uses_other_side() {
        // Blip at the very start can only grow to the right.
        let plan =
            remove_silences(&[seg(0.0, 0.01)], t(10.0), &silence_cfg(0.0, 0.0, 0.5, 0.0)).unwrap();
        assert_eq!(plan.keeps[0].range, rng(0.0, 0.5));
        // And one at the very end only to the left.
        let plan = remove_silences(
            &[seg(9.99, 10.0)],
            t(10.0),
            &silence_cfg(0.0, 0.0, 0.5, 0.0),
        )
        .unwrap();
        assert_eq!(plan.keeps[0].range, rng(9.5, 10.0));
    }

    #[test]
    fn silences_drop_ranges_that_cannot_grow() {
        // Whole source is 0.2 s but 0.5 s is required: dropped.
        let plan =
            remove_silences(&[seg(0.0, 0.1)], t(0.2), &silence_cfg(0.0, 0.0, 0.5, 0.0)).unwrap();
        assert!(plan.keeps.is_empty());
        assert_eq!(plan.removed, t(0.2));
        assert_eq!(plan.output_duration(), Ticks::ZERO);
    }

    #[test]
    fn silences_growth_never_collides_and_junctions_overlap() {
        // Two blips 0.2 s apart; each may take at most half the gap, so they touch at most and
        // merge, which is fine; ranges stay disjoint and long enough.
        let cfg = silence_cfg(0.0, 0.0, 0.5, 0.1);
        let plan = remove_silences(
            &[seg(1.0, 1.1), seg(1.3, 1.4), seg(8.0, 9.0)],
            t(10.0),
            &cfg,
        )
        .unwrap();
        for w in plan.keeps.windows(2) {
            assert!(w[0].range.end <= w[1].range.start);
            assert_eq!(
                w[1].timeline_start,
                sub(
                    add(w[0].timeline_start, w[0].range.duration()),
                    plan.crossfade
                )
            );
        }
        for k in &plan.keeps {
            assert!(k.range.duration() >= t(0.5));
        }
    }

    #[test]
    fn silences_no_speech_is_empty_plan() {
        let plan = remove_silences(&[], t(5.0), &SilenceConfig::default()).unwrap();
        assert!(plan.keeps.is_empty());
        assert_eq!(plan.removed, t(5.0));
    }

    #[test]
    fn silences_rejects_bad_parameters() {
        let s = [seg(1.0, 2.0)];
        let run = |cfg: SilenceConfig, total: Ticks| remove_silences(&s, total, &cfg).unwrap_err();
        let d = SilenceConfig::default;
        assert_eq!(
            run(
                SilenceConfig {
                    pad_secs: -1.0,
                    ..d()
                },
                t(5.0)
            ),
            AiError::InvalidParameter("pad_secs")
        );
        assert_eq!(
            run(
                SilenceConfig {
                    min_silence_secs: f64::NAN,
                    ..d()
                },
                t(5.0)
            ),
            AiError::InvalidParameter("min_silence_secs")
        );
        assert_eq!(
            run(
                SilenceConfig {
                    min_keep_secs: f64::INFINITY,
                    ..d()
                },
                t(5.0)
            ),
            AiError::InvalidParameter("min_keep_secs")
        );
        assert_eq!(
            run(
                SilenceConfig {
                    crossfade_secs: 11.0,
                    ..d()
                },
                t(5.0)
            ),
            AiError::InvalidParameter("crossfade_secs")
        );
        assert_eq!(run(d(), Ticks::ZERO), AiError::InvalidParameter("total"));
        assert_eq!(run(d(), Ticks(-5)), AiError::InvalidParameter("total"));
        assert_eq!(
            run(d(), Ticks(i64::MAX)),
            AiError::InvalidParameter("total")
        );
    }

    #[test]
    fn silences_survive_extreme_segments() {
        let s = [SpeechSegment {
            range: TimeRange::new(Ticks(i64::MIN), Ticks(i64::MAX)),
            confidence: f32::NAN,
        }];
        let plan = remove_silences(&s, t(10.0), &SilenceConfig::default()).unwrap();
        assert_eq!(plan.keeps.len(), 1);
        assert_eq!(plan.keeps[0].range, rng(0.0, 10.0));
        assert_eq!(plan.removed, Ticks::ZERO);
    }

    // ---- shorts -------------------------------------------------------------------------

    fn base_cfg() -> ShortsConfig {
        ShortsConfig {
            min_secs: 10.0,
            max_secs: 20.0,
            top_n: 3,
            step_secs: 1.0,
            length_steps: 3,
            hook_secs: 2.0,
            snap_secs: 1.0,
            ..ShortsConfig::default()
        }
    }

    fn input<'a>(
        duration: f64,
        speech: &'a [SpeechSegment],
        scenes: &'a [SceneCut],
        beats: Option<&'a BeatAnalysis>,
        words: &'a [TranscriptWord],
    ) -> ShortsInput<'a> {
        ShortsInput {
            duration: t(duration),
            speech,
            scenes,
            beats,
            words,
        }
    }

    #[test]
    fn shorts_prefers_the_speech_dense_region() {
        let speech = [seg(40.0, 58.0)];
        let out = shorts_candidates(&input(100.0, &speech, &[], None, &[]), &base_cfg()).unwrap();
        let best = &out[0];
        assert!(
            best.range.start >= t(39.0) && best.range.end <= t(59.0),
            "{:?}",
            best.range
        );
        assert!(best.parts.speech > 0.9);
        assert!(best.reasons.contains(&ShortReason::SpeechDense));
        assert!(best.reasons.contains(&ShortReason::StrongHook));
        // The edges snapped exactly onto speech start/end.
        assert_eq!(best.range.start, t(40.0));
        assert!(best.reasons.contains(&ShortReason::CleanStart));
    }

    #[test]
    fn shorts_results_are_ranked_and_disjoint() {
        let speech = [seg(0.0, 15.0), seg(30.0, 45.0), seg(60.0, 75.0)];
        let out = shorts_candidates(&input(90.0, &speech, &[], None, &[]), &base_cfg()).unwrap();
        assert_eq!(out.len(), 3);
        for w in out.windows(2) {
            assert!(w[0].score >= w[1].score);
        }
        for (i, a) in out.iter().enumerate() {
            for b in &out[i + 1..] {
                assert!(!a.range.overlaps(b.range));
            }
        }
    }

    #[test]
    fn shorts_scene_pace_and_beats_raise_score() {
        let speech = [seg(0.0, 100.0)];
        let scenes: Vec<SceneCut> = (60..80).map(|i| cut(f64::from(i))).collect();
        let analysis = BeatAnalysis {
            bpm: Some(120.0),
            confidence: 1.0,
            beats: (60..80)
                .flat_map(|i| [beat(f64::from(i)), beat(f64::from(i) + 0.5)])
                .collect(),
            onsets: Vec::new(),
        };
        let out = shorts_candidates(
            &input(100.0, &speech, &scenes, Some(&analysis), &[]),
            &ShortsConfig {
                top_n: 1,
                ..base_cfg()
            },
        )
        .unwrap();
        let c = &out[0];
        assert!(
            c.range.start >= t(58.0) && c.range.end <= t(82.0),
            "{:?}",
            c.range
        );
        assert!(c.reasons.contains(&ShortReason::FastCut));
        assert!(c.reasons.contains(&ShortReason::BeatDriven));
        assert!(c.parts.scene > 0.9 && c.parts.beat > 0.9);
    }

    #[test]
    fn shorts_cuts_never_land_mid_word() {
        // One long continuous word run with a word spanning each integer-second boundary.
        let words: Vec<TranscriptWord> = (0..60)
            .map(|i| word(f64::from(i) * 1.0 + 0.1, f64::from(i) * 1.0 + 0.9, "w"))
            .collect();
        // Make a long word straddling many grid points.
        let mut words = words;
        words.push(word(30.3, 33.7, "extraordinarily"));
        let cfg = ShortsConfig {
            snap_secs: 0.0,
            top_n: 20,
            ..base_cfg()
        };
        let out = shorts_candidates(&input(60.0, &[], &[], None, &words), &cfg).unwrap();
        assert!(!out.is_empty());
        let spans = Spans::new(merge_overlapping_words(&words, t(60.0)));
        for c in &out {
            assert!(spans.interior(c.range.start).is_none(), "{:?}", c.range);
            assert!(spans.interior(c.range.end).is_none(), "{:?}", c.range);
        }
    }

    #[test]
    fn shorts_blank_words_ignored_and_words_stand_in_for_speech() {
        let words = vec![word(10.0, 25.0, "hello"), word(26.0, 27.0, "   ")];
        let out = shorts_candidates(&input(60.0, &[], &[], None, &words), &base_cfg()).unwrap();
        assert!(out[0].parts.speech > 0.8);
        let none = shorts_candidates(
            &input(60.0, &[], &[], None, &[word(10.0, 25.0, "")]),
            &base_cfg(),
        )
        .unwrap();
        // No speech signal at all: speech and hook are excluded, not zero.
        assert!(none[0].parts.speech == 0.0);
        assert!(!none[0].reasons.contains(&ShortReason::SpeechDense));
    }

    #[test]
    fn shorts_snaps_edges_to_scene_cuts() {
        let scenes = [cut(20.4), cut(40.6)];
        let cfg = ShortsConfig {
            min_secs: 20.0,
            max_secs: 21.0,
            length_steps: 1,
            ..base_cfg()
        };
        let out = shorts_candidates(&input(100.0, &[], &scenes, None, &[]), &cfg).unwrap();
        let best = out.iter().find(|c| c.range.start == t(20.4)).unwrap();
        assert_eq!(best.range.end, t(40.6));
        assert!(best.reasons.contains(&ShortReason::CleanStart));
        assert!(best.reasons.contains(&ShortReason::CleanEnd));
    }

    #[test]
    fn shorts_boundary_inside_speech_scores_lower_than_silent_boundary() {
        // Speech everywhere except a pause at 30..32: windows ending in the pause are cleaner.
        let speech = [seg(0.0, 30.0), seg(32.0, 100.0)];
        let cfg = ShortsConfig {
            min_secs: 10.0,
            max_secs: 10.0,
            length_steps: 1,
            snap_secs: 0.0,
            top_n: 100,
            ..base_cfg()
        };
        let out = shorts_candidates(&input(100.0, &speech, &[], None, &[]), &cfg).unwrap();
        let clean = out.iter().find(|c| c.range.end == t(30.0)).unwrap();
        let mid = out.iter().find(|c| c.range.end == t(50.0));
        assert_eq!(clean.parts.boundary, (clean.parts.boundary).min(1.0));
        if let Some(m) = mid {
            assert!(clean.parts.boundary > m.parts.boundary);
        }
    }

    #[test]
    fn shorts_too_short_video_gives_nothing() {
        let out = shorts_candidates(&input(5.0, &[], &[], None, &[]), &base_cfg()).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn shorts_min_score_filters_and_window_clamped_at_end() {
        let cfg = ShortsConfig {
            min_score: 0.99,
            ..base_cfg()
        };
        let out = shorts_candidates(&input(40.0, &[], &[], None, &[]), &cfg).unwrap();
        assert!(out.is_empty());
        // Window running past the end is cut at it.
        let cfg = ShortsConfig {
            min_secs: 10.0,
            max_secs: 30.0,
            length_steps: 2,
            top_n: 50,
            ..base_cfg()
        };
        let sp = [seg(0.0, 25.0)];
        let out = shorts_candidates(&input(25.0, &sp, &[], None, &[]), &cfg).unwrap();
        assert!(out.iter().all(|c| c.range.end <= t(25.0)));
        assert!(out.iter().any(|c| c.range.end == t(25.0)));
    }

    #[test]
    fn shorts_sanitizes_hostile_inputs() {
        let speech = [
            seg(f64::NAN.max(0.0), 5.0),
            SpeechSegment {
                range: TimeRange::new(Ticks(i64::MIN), Ticks(i64::MAX)),
                confidence: 0.0,
            },
        ];
        let scenes = [cut(-1.0), cut(1e9), cut(30.0), cut(30.0)];
        let analysis = BeatAnalysis {
            bpm: None,
            confidence: 0.0,
            beats: vec![
                Beat {
                    time: t(31.0),
                    strength: f32::NAN,
                },
                Beat {
                    time: t(5.0),
                    strength: f32::INFINITY,
                },
                Beat {
                    time: Ticks(i64::MAX),
                    strength: 1.0,
                },
                Beat {
                    time: t(-2.0),
                    strength: 1.0,
                },
            ],
            onsets: Vec::new(),
        };
        let words = [
            word(5.0, 5.0, "x"),
            word(9.0, 2.0, "y"),
            word(-9.0, 1e9, "z"),
        ];
        let out = shorts_candidates(
            &input(60.0, &speech, &scenes, Some(&analysis), &words),
            &base_cfg(),
        )
        .unwrap();
        for c in &out {
            assert!(c.score.is_finite() && (0.0..=1.0).contains(&c.score));
        }
    }

    #[test]
    fn shorts_zero_strength_beats_score_zero_beat_component() {
        let analysis = BeatAnalysis {
            bpm: None,
            confidence: 0.0,
            beats: vec![Beat {
                time: t(5.0),
                strength: 0.0,
            }],
            onsets: Vec::new(),
        };
        let out =
            shorts_candidates(&input(40.0, &[], &[], Some(&analysis), &[]), &base_cfg()).unwrap();
        assert!(out.iter().all(|c| c.parts.beat == 0.0));
    }

    #[test]
    fn shorts_rejects_bad_parameters() {
        let inp = input(60.0, &[], &[], None, &[]);
        let d = base_cfg;
        let err = |cfg: ShortsConfig| shorts_candidates(&inp, &cfg).unwrap_err();
        assert_eq!(
            err(ShortsConfig {
                min_secs: 0.0,
                ..d()
            }),
            AiError::InvalidParameter("min_secs")
        );
        assert_eq!(
            err(ShortsConfig {
                max_secs: 5.0,
                ..d()
            }),
            AiError::InvalidParameter("max_secs")
        );
        assert_eq!(
            err(ShortsConfig {
                max_secs: f64::NAN,
                ..d()
            }),
            AiError::InvalidParameter("max_secs")
        );
        assert_eq!(
            err(ShortsConfig {
                step_secs: 0.0,
                ..d()
            }),
            AiError::InvalidParameter("step_secs")
        );
        assert_eq!(
            err(ShortsConfig {
                hook_secs: -1.0,
                ..d()
            }),
            AiError::InvalidParameter("hook_secs")
        );
        assert_eq!(
            err(ShortsConfig {
                snap_secs: f64::INFINITY,
                ..d()
            }),
            AiError::InvalidParameter("snap_secs")
        );
        assert_eq!(
            err(ShortsConfig {
                ideal_cuts_per_sec: 0.0,
                ..d()
            }),
            AiError::InvalidParameter("ideal_cuts_per_sec")
        );
        assert_eq!(
            err(ShortsConfig {
                ideal_beats_per_sec: f64::NAN,
                ..d()
            }),
            AiError::InvalidParameter("ideal_beats_per_sec")
        );
        assert_eq!(
            err(ShortsConfig {
                min_score: 1.5,
                ..d()
            }),
            AiError::InvalidParameter("min_score")
        );
        assert_eq!(
            err(ShortsConfig { top_n: 0, ..d() }),
            AiError::InvalidParameter("top_n")
        );
        assert_eq!(
            err(ShortsConfig {
                length_steps: 0,
                ..d()
            }),
            AiError::InvalidParameter("length_steps")
        );
        assert_eq!(
            err(ShortsConfig {
                length_steps: 5000,
                ..d()
            }),
            AiError::InvalidParameter("length_steps")
        );
        for (i, name) in [
            "weights.speech",
            "weights.scene",
            "weights.beat",
            "weights.hook",
            "weights.boundary",
        ]
        .into_iter()
        .enumerate()
        {
            let mut w = ShortsWeights::default();
            match i {
                0 => w.speech = -1.0,
                1 => w.scene = f64::NAN,
                2 => w.beat = -0.1,
                3 => w.hook = f64::INFINITY,
                _ => w.boundary = -2.0,
            }
            assert_eq!(
                err(ShortsConfig { weights: w, ..d() }),
                AiError::InvalidParameter(name)
            );
        }
        let zero = ShortsWeights {
            speech: 0.0,
            scene: 0.0,
            beat: 0.0,
            hook: 0.0,
            boundary: 0.0,
        };
        assert_eq!(
            err(ShortsConfig {
                weights: zero,
                ..d()
            }),
            AiError::InvalidParameter("weights")
        );
        for dur in [Ticks::ZERO, Ticks(-1), Ticks(i64::MAX)] {
            let i = ShortsInput {
                duration: dur,
                ..inp
            };
            assert_eq!(
                shorts_candidates(&i, &d()).unwrap_err(),
                AiError::InvalidParameter("duration")
            );
        }
        // Too many windows.
        let i = input(MAX_SECS, &[], &[], None, &[]);
        assert_eq!(
            shorts_candidates(
                &i,
                &ShortsConfig {
                    step_secs: 0.001,
                    ..d()
                }
            )
            .unwrap_err(),
            AiError::InvalidParameter("step_secs")
        );
    }

    #[test]
    fn shorts_deterministic() {
        let speech = [seg(3.0, 20.0), seg(30.0, 41.0)];
        let scenes = [cut(10.0), cut(33.0)];
        let i = input(80.0, &speech, &scenes, None, &[]);
        assert_eq!(
            shorts_candidates(&i, &base_cfg()),
            shorts_candidates(&i, &base_cfg())
        );
    }

    // ---- helpers ------------------------------------------------------------------------

    #[test]
    fn spans_coverage_is_exact() {
        let s = Spans::new(vec![rng(1.0, 3.0), rng(5.0, 9.0)]);
        assert_eq!(s.covered(t(0.0), t(10.0)), t(6.0).0);
        assert_eq!(s.covered(t(2.0), t(6.0)), t(2.0).0);
        assert_eq!(s.covered(t(6.0), t(7.0)), t(1.0).0);
        assert_eq!(s.covered(t(3.0), t(5.0)), 0);
        assert_eq!(s.covered(t(5.0), t(5.0)), 0);
        assert_eq!(s.covered(t(2.0), t(2.5)), t(0.5).0);
        assert!(s.interior(t(2.0)).is_some());
        assert!(s.interior(t(1.0)).is_none());
        assert!(s.interior(t(3.0)).is_none());
        assert!(s.interior(t(0.5)).is_none());
        assert!(!s.is_empty());
    }

    #[test]
    fn nearest_picks_closest_earlier_on_tie() {
        let p = [t(1.0), t(3.0)];
        assert_eq!(nearest(&p, t(2.0), t(1.0)), Some(t(1.0)));
        assert_eq!(nearest(&p, t(2.5), t(1.0)), Some(t(3.0)));
        assert_eq!(nearest(&p, t(2.0), t(0.5)), None);
        assert_eq!(nearest(&p, t(0.0), t(1.0)), Some(t(1.0)));
        assert_eq!(nearest(&p, t(9.0), t(1.0)), None);
        assert_eq!(nearest(&p, t(3.5), t(1.0)), Some(t(3.0)));
        assert_eq!(nearest(&[], t(1.0), t(1.0)), None);
    }

    // ---- proptests ----------------------------------------------------------------------

    fn secs_vec(max: f64, n: usize) -> impl Strategy<Value = Vec<f64>> {
        proptest::collection::vec(-5.0..max, 0..n)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]

        #[test]
        fn prop_autocut_tiles_within_bounds(
            beat_s in secs_vec(80.0, 60),
            durs in proptest::collection::vec(2.0..40.0f64, 1..4),
            total in 2.0..70.0f64,
            min in 0.5..2.0f64,
            span in 0.0..6.0f64,
        ) {
            let cfg = AutoCutConfig {
                min_shot_secs: min,
                max_shot_secs: 2.0 * min + span,
                target_shot_secs: min + span / 2.0,
            };
            let beats: Vec<Beat> = beat_s.iter().map(|&b| beat(b)).collect();
            let clips: Vec<SourceClip> = durs.iter().map(|&d| clip(d)).collect();
            let r = autocut_to_beats(&clips, &beats, t(total), &cfg);
            let again = autocut_to_beats(&clips, &beats, t(total), &cfg);
            prop_assert_eq!(&r, &again);
            if let Ok(shots) = r {
                check_tiling(&shots, t(total));
                for s in &shots {
                    prop_assert!(s.source.start >= Ticks::ZERO);
                    prop_assert!(s.source.end <= clips[s.clip].duration);
                    prop_assert!(s.timeline.duration() <= add(t(cfg.max_shot_secs), Ticks(1)));
                }
                for s in &shots[..shots.len() - 1] {
                    prop_assert!(s.timeline.duration() >= t(min));
                }
            }
        }

        #[test]
        fn prop_silences_sorted_disjoint_bounded(
            segs in proptest::collection::vec((-5.0..60.0f64, -2.0..10.0f64), 0..12),
            total in 1.0..50.0f64,
            pad in 0.0..1.0f64,
            min_sil in 0.0..2.0f64,
            min_keep in 0.0..1.0f64,
            xf in 0.0..0.3f64,
        ) {
            let speech: Vec<SpeechSegment> = segs.iter().map(|&(a, l)| seg(a, a + l)).collect();
            let cfg = silence_cfg(pad, min_sil, min_keep, xf);
            let plan = remove_silences(&speech, t(total), &cfg).unwrap();
            prop_assert_eq!(&plan, &remove_silences(&speech, t(total), &cfg).unwrap());
            let need = t(min_keep).max(add(t(xf), t(xf)));
            let mut kept = Ticks::ZERO;
            for (i, k) in plan.keeps.iter().enumerate() {
                prop_assert!(k.range.start >= Ticks::ZERO && k.range.end <= t(total));
                prop_assert!(k.range.duration() >= need);
                if i > 0 {
                    prop_assert!(plan.keeps[i - 1].range.end <= k.range.start);
                    prop_assert!(k.timeline_start >= plan.keeps[i - 1].timeline_start);
                }
                kept = add(kept, k.range.duration());
            }
            prop_assert_eq!(plan.removed, sub(t(total), kept));
        }

        #[test]
        fn prop_shorts_disjoint_in_bounds_deterministic(
            segs in proptest::collection::vec((0.0..120.0f64, 0.0..15.0f64), 0..10),
            cuts in secs_vec(130.0, 15),
            beat_s in secs_vec(130.0, 30),
            words in proptest::collection::vec((0.0..120.0f64, 0.0..3.0f64), 0..30),
            dur in 5.0..130.0f64,
            min in 3.0..15.0f64,
            span in 0.0..15.0f64,
            top_n in 1usize..6,
            snap in 0.0..2.0f64,
        ) {
            let speech: Vec<SpeechSegment> = segs.iter().map(|&(a, l)| seg(a, a + l)).collect();
            let scenes: Vec<SceneCut> = cuts.iter().map(|&c| cut(c)).collect();
            let analysis = BeatAnalysis {
                bpm: None,
                confidence: 0.0,
                beats: beat_s.iter().map(|&b| beat(b)).collect(),
                onsets: Vec::new(),
            };
            let ws: Vec<TranscriptWord> = words.iter().map(|&(a, l)| word(a, a + l, "w")).collect();
            let inp = input(dur, &speech, &scenes, Some(&analysis), &ws);
            let cfg = ShortsConfig {
                min_secs: min,
                max_secs: min + span,
                top_n,
                step_secs: 1.5,
                length_steps: 3,
                hook_secs: 2.0,
                snap_secs: snap,
                ..ShortsConfig::default()
            };
            let a = shorts_candidates(&inp, &cfg).unwrap();
            prop_assert_eq!(&a, &shorts_candidates(&inp, &cfg).unwrap());
            prop_assert!(a.len() <= top_n);
            let spans = Spans::new(merge_overlapping_words(&ws, t(dur)));
            for (i, c) in a.iter().enumerate() {
                prop_assert!(c.range.start >= Ticks::ZERO && c.range.end <= t(dur));
                prop_assert!(c.range.duration() >= t(min) && c.range.duration() <= t(min + span));
                prop_assert!((0.0..=1.0).contains(&c.score));
                prop_assert!(spans.interior(c.range.start).is_none());
                prop_assert!(spans.interior(c.range.end).is_none());
                for o in &a[i + 1..] {
                    prop_assert!(!c.range.overlaps(o.range));
                    prop_assert!(c.score >= o.score);
                }
            }
        }
    }
}
