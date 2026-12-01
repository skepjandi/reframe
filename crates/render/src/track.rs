//! Attaching the classical motion tracker to a project: decode the frames a media clip
//! shows, track a region the user picked on the canvas and turn the result into the overlay
//! keyframes that make a text or sticker clip follow the subject.
//!
//! The front ends (`reframe smart track`, the editor session action) resolve the media file,
//! call [`plan_attach_track`] and apply the returned keys as one [`Operation::AttachTrack`]
//! ([`reframe_core::op`]). The rules the plan enforces:
//!
//! * the frames analysed are exactly the frames the target clip shows, decoded through its
//!   time map (trim, speed, reverse, project frame rate), from the frame containing `start`
//!   to the end of the clip — the same convention as stabilization and deflicker;
//! * the region is given in canvas pixels, where the user sees it, and is mapped into the
//!   decoded frame through the target clip's own crop, zoom, position and anchor at `start`;
//! * the overlay's base pose is its transform at `start`; position, scale and rotation keys
//!   then follow the tracked motion from there, so an overlay placed on the subject at
//!   `start` stays on it;
//! * a target clip that is rotated, flipped, stretched, moved by transform keyframes or
//!   stabilized has no single stable mapping from the canvas to its frames; tracking such a
//!   clip is refused instead of guessing;
//! * when the tracker loses the subject (NCC below the keep threshold and re-detection
//!   fails), the keys end at the last frame the subject was seen and the plan reports that
//!   time in `lost_at`; losing it on the very first frame is an error, not a track.

use std::path::Path;

use reframe_ai::track::{Rect, TrackStatus, TrackerConfig, track_region};
use reframe_core::clip::ClipKind;
use reframe_core::keyframe::MAX_KEYFRAMES;
use reframe_core::op::TrackKey;
use reframe_core::project::Project;
use reframe_core::property::PropertyPath;
use reframe_core::time::TICKS_PER_SECOND;
use reframe_core::time::Ticks;
use reframe_core::{AssetKind, Clip, Id};
use reframe_frame::Frame;
use reframe_media::{DecodeOptions, VideoDecoder};

use crate::convert;
use crate::error::{RenderError, Result};

/// Analysis decodes at most this many pixels at once, like every other smart feature.
const MAX_ANALYSIS_PIXELS: u64 = 128 * 1024 * 1024;
/// The longest side of an analysis frame.
const MAX_ANALYSIS_DIMENSION: u32 = 640;

/// What to track, and which clip follows it.
pub struct TrackRequest<'a> {
    pub project: &'a Project,
    /// The resolved media file of the target clip's asset.
    pub media: &'a Path,
    /// The media clip whose frames are tracked.
    pub target: Id,
    /// The text or sticker clip that follows the subject.
    pub overlay: Id,
    /// The region to follow, in canvas pixels at `start`: `[x, y, w, h]`.
    pub region: [f64; 4],
    /// The timeline time tracking starts at.
    pub start: Ticks,
}

/// The plan an analysis front end applies as `Operation::AttachTrack`.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackPlan {
    pub keys: Vec<TrackKey>,
    /// The timeline time where the subject was lost and the keys end, when the track did
    /// not reach the end of the analysed window.
    pub lost_at: Option<Ticks>,
}

/// How the target clip maps its decoded frames onto the canvas at the tracking start: the
/// compositor's contain fit of the cropped frame, then the clip's zoom, position and anchor.
#[derive(Debug, Clone, Copy)]
struct View {
    /// Canvas pixels per decoded-frame pixel.
    fit: f64,
    /// Canvas coordinates of the decoded frame's anchor point.
    origin: (f64, f64),
    /// Decoded-frame coordinates of the anchor point.
    anchor: (f64, f64),
}

impl View {
    fn new(
        project: &Project,
        target: &Clip,
        rel: Ticks,
        frame_w: f64,
        frame_h: f64,
    ) -> Result<View> {
        let t = convert::resolve(target, rel).transform;
        let bad = |what: &str| RenderError::bad_clip(target.id.0, what);
        if t.rotation != 0.0 {
            return Err(bad("reset the clip's rotation before tracking it"));
        }
        if t.flip_h || t.flip_v {
            return Err(bad("unflip the clip before tracking it"));
        }
        if (t.scale_x - t.scale_y).abs() > 1e-9 {
            return Err(bad("reset the clip's stretch before tracking it"));
        }
        if target.stabilization.is_some() {
            return Err(bad("detach stabilization before tracking it"));
        }
        for path in [
            PropertyPath::PositionX,
            PropertyPath::PositionY,
            PropertyPath::ScaleX,
            PropertyPath::ScaleY,
            PropertyPath::Rotation,
            PropertyPath::CropLeft,
            PropertyPath::CropTop,
            PropertyPath::CropRight,
            PropertyPath::CropBottom,
        ] {
            if target.keyframes.contains_key(&path) {
                return Err(bad(
                    "remove the clip's transform keyframes before tracking it",
                ));
            }
        }
        let crop = t.crop;
        let keep_x = 1.0 - crop.left - crop.right;
        let keep_y = 1.0 - crop.top - crop.bottom;
        if keep_x <= 0.01 || keep_y <= 0.01 {
            return Err(bad("the clip is cropped away entirely"));
        }
        let fit = (f64::from(project.canvas.width) / (frame_w * keep_x))
            .min(f64::from(project.canvas.height) / (frame_h * keep_y))
            * t.scale_x;
        if !fit.is_finite() || fit <= 0.0 {
            return Err(bad("the clip's zoom has no scale left to track"));
        }
        let anchor = (
            frame_w * crop.left + t.anchor_x * frame_w * keep_x,
            frame_h * crop.top + t.anchor_y * frame_h * keep_y,
        );
        let origin = (
            f64::from(project.canvas.width) / 2.0
                + t.position_x
                + (t.anchor_x - 0.5) * frame_w * keep_x * fit,
            f64::from(project.canvas.height) / 2.0
                + t.position_y
                + (t.anchor_y - 0.5) * frame_h * keep_y * fit,
        );
        Ok(View {
            fit,
            origin,
            anchor,
        })
    }

    /// A canvas point in continuous coordinates to decoded-frame pixels.
    fn frame_point(&self, x: f64, y: f64) -> (f64, f64) {
        let inv = 1.0 / self.fit;
        (
            (x - self.origin.0) * inv + self.anchor.0,
            (y - self.origin.1) * inv + self.anchor.1,
        )
    }

    /// A decoded-frame offset to canvas pixels.
    fn delta_to_canvas(&self, dx: f64, dy: f64) -> (f64, f64) {
        (dx * self.fit, dy * self.fit)
    }
}

/// The source time the compositor decodes for clip-relative timeline time `rel`, including
/// the reverse step (the renderer's `query_time`).
fn shown_source_time(c: &Clip, map: &reframe_core::speed::TimeMap, rel: Ticks) -> Result<Ticks> {
    let t = match map.source_time(rel) {
        Ok(t) => t,
        Err(_) => map.source_time(c.duration)?,
    };
    Ok(if c.speed.reverse {
        Ticks(t.0.saturating_sub(TICKS_PER_SECOND / 1000))
    } else {
        t
    })
}

/// The frames this clip shows from clip-relative frame `first` to its end, one per timeline
/// frame at the project's frame rate, decoded through the clip's time map.
fn clip_frames(
    project: &Project,
    media: &Path,
    asset: u64,
    c: &Clip,
    first: usize,
) -> Result<Vec<Frame>> {
    let bad = |what: &str| RenderError::bad_clip(c.id.0, what);
    let step = project.canvas.frame_rate.ticks_per_frame();
    if c.duration.0 <= 0 {
        return Err(bad("the clip has no visible frames"));
    }
    let count = usize::try_from((c.duration.0 + step.0 - 1) / step.0)
        .map_err(|_| bad("the clip has too many frames to track"))?;
    if first >= count {
        return Err(bad("tracking starts past the clip's end"));
    }
    let window = count - first;
    let mut decoder = VideoDecoder::open(
        media,
        DecodeOptions {
            max_dimension: Some(MAX_ANALYSIS_DIMENSION),
            ..DecodeOptions::default()
        },
    )
    .map_err(|e| RenderError::Media {
        asset,
        path: media.to_owned(),
        source: e,
    })?;
    let (width, height) = decoder.output_size();
    let pixels = u64::from(width) * u64::from(height);
    if u64::try_from(window)
        .unwrap_or(u64::MAX)
        .saturating_mul(pixels)
        > MAX_ANALYSIS_PIXELS
        || window > MAX_KEYFRAMES
    {
        return Err(bad(
            "that window is too long to track in one pass; split the clip first",
        ));
    }
    let map = c.time_map()?;
    (first..count)
        .map(|i| {
            let rel = Ticks(
                i64::try_from(i)
                    .map_err(|_| bad("frame index overflow"))?
                    .checked_mul(step.0)
                    .ok_or_else(|| bad("frame timestamp overflow"))?,
            );
            let time = shown_source_time(c, &map, rel)?;
            decoder.frame_at(time).map_err(|e| RenderError::Media {
                asset,
                path: media.to_owned(),
                source: e,
            })
        })
        .collect()
}

/// The overlay's keyframe values that follow `track` from the base pose.
fn follow_keys(
    view: &View,
    base: &reframe_core::visual::Transform,
    overlay_start: Ticks,
    target_start: Ticks,
    first_frame_offset: Ticks,
    window_end: Ticks,
    track: &reframe_ai::track::Track,
) -> Result<(Vec<TrackKey>, Option<Ticks>)> {
    let samples = &track.samples;
    let first = samples.first().ok_or_else(|| {
        RenderError::InvalidRequest("the tracker returned no frame samples".to_owned())
    })?;
    let last_good = samples
        .iter()
        .rposition(|s| s.status != TrackStatus::Lost)
        .ok_or_else(|| {
            RenderError::InvalidRequest(
                "the subject was lost immediately; pick a more textured region".to_owned(),
            )
        })?;
    if last_good == 0 && samples.len() > 1 {
        return Err(RenderError::InvalidRequest(
            "the subject was lost immediately; pick a more textured region".to_owned(),
        ));
    }
    let mut keys = Vec::with_capacity(last_good + 1);
    for sample in &samples[..=last_good] {
        let timeline = Ticks(target_start.0 + first_frame_offset.0 + sample.time.0);
        if timeline < overlay_start || timeline >= window_end {
            continue;
        }
        let (dx, dy) = (
            f64::from(sample.center.0 - first.center.0),
            f64::from(sample.center.1 - first.center.1),
        );
        let (cx, cy) = view.delta_to_canvas(dx, dy);
        keys.push(TrackKey {
            time: Ticks(timeline.0 - overlay_start.0),
            position_x: base.position_x + cx,
            position_y: base.position_y + cy,
            scale_x: base.scale_x * f64::from(sample.scale),
            scale_y: base.scale_y * f64::from(sample.scale),
            rotation: base.rotation + f64::from(sample.rotation).to_degrees(),
        });
    }
    let lost_at = (last_good + 1 < samples.len())
        .then(|| Ticks(target_start.0 + first_frame_offset.0 + samples[last_good + 1].time.0));
    Ok((keys, lost_at))
}

/// Plans the keys that make `overlay` follow the subject in `region` on `target`'s frames.
/// `media` must already be the resolved file of the target clip's video asset.
pub fn plan_attach_track(req: &TrackRequest) -> Result<TrackPlan> {
    let project = req.project;
    let target = project
        .clip(req.target)
        .ok_or(RenderError::NoSuchClip(req.target.0))?
        .clone();
    let overlay = project
        .clip(req.overlay)
        .ok_or(RenderError::NoSuchClip(req.overlay.0))?
        .clone();
    let ClipKind::Media { asset } = target.kind else {
        return Err(RenderError::bad_clip(
            req.target.0,
            "only a video clip can be tracked",
        ));
    };
    let video_asset = project
        .assets
        .iter()
        .find(|candidate| candidate.id == asset)
        .ok_or(RenderError::WrongAsset {
            clip: req.target.0,
            asset: asset.0,
            expected: "video",
        })?;
    if !matches!(video_asset.kind, AssetKind::Video) {
        return Err(RenderError::WrongAsset {
            clip: req.target.0,
            asset: asset.0,
            expected: "video",
        });
    }

    if !matches!(overlay.kind, ClipKind::Text(_) | ClipKind::Sticker { .. }) {
        return Err(RenderError::bad_clip(
            req.overlay.0,
            "only a text or sticker clip can follow a subject",
        ));
    }
    let target_end = target.end()?;
    let window_end = target_end.min(overlay.end()?);
    if req.start < target.start || req.start >= target_end {
        return Err(RenderError::bad_clip(
            req.target.0,
            "tracking must start inside the target clip",
        ));
    }
    if window_end <= req.start.max(overlay.start) {
        return Err(RenderError::bad_clip(
            req.overlay.0,
            "the overlay does not overlap the tracked range",
        ));
    }
    let [x, y, w, h] = req.region;
    let canvas = &project.canvas;
    if ![x, y, w, h].iter().all(|v| v.is_finite()) || w <= 0.0 || h <= 0.0 {
        return Err(RenderError::InvalidRequest(
            "the region must be a finite rectangle with area".to_owned(),
        ));
    }
    if x < 0.0 || y < 0.0 || x + w > f64::from(canvas.width) || y + h > f64::from(canvas.height) {
        return Err(RenderError::InvalidRequest(
            "the region does not lie inside the canvas".to_owned(),
        ));
    }

    let step = canvas.frame_rate.ticks_per_frame();
    let rel = Ticks(req.start.0 - target.start.0);
    let first = usize::try_from(rel.0 / step.0)
        .map_err(|_| RenderError::bad_clip(req.target.0, "frame index overflow"))?;
    let first_frame_time = i64::try_from(first)
        .ok()
        .and_then(|frame| frame.checked_mul(step.0))
        .ok_or_else(|| RenderError::bad_clip(req.target.0, "frame timestamp overflow"))?;
    let frames = clip_frames(project, req.media, asset.0, &target, first)?;
    let first_frame = frames.first().ok_or_else(|| {
        RenderError::bad_clip(req.target.0, "the clip has no visible frames to track")
    })?;
    let (frame_w, frame_h) = (
        f64::from(first_frame.width()),
        f64::from(first_frame.height()),
    );
    let view = View::new(project, &target, Ticks(first_frame_time), frame_w, frame_h)?;
    // The canvas region, seen through the clip's crop and zoom, in decoded-frame pixels.
    let (fx, fy) = view.frame_point(x, y);
    let (fx2, fy2) = view.frame_point(x + w, y + h);
    let rect = Rect {
        x: fx as f32,
        y: fy as f32,
        w: (fx2 - fx) as f32,
        h: (fy2 - fy) as f32,
    };
    if fx < 0.0 || fy < 0.0 || fx2 > frame_w || fy2 > frame_h || rect.w < 8.0 || rect.h < 8.0 {
        return Err(RenderError::InvalidRequest(
            "the region is outside the tracked video or too small to track".to_owned(),
        ));
    }
    let track = track_region(
        &frames,
        canvas.frame_rate,
        0,
        rect,
        &TrackerConfig::default(),
    )?;
    let overlay_rel = Ticks((req.start.0 - overlay.start.0).clamp(0, overlay.duration.0));
    let base = convert::resolve(&overlay, overlay_rel).transform;
    let (keys, lost_at) = follow_keys(
        &view,
        &base,
        overlay.start,
        target.start,
        Ticks(first as i64 * step.0),
        window_end,
        &track,
    )?;
    if keys.is_empty() {
        return Err(RenderError::InvalidRequest(
            "the overlay is not visible anywhere the subject was tracked".to_owned(),
        ));
    }
    Ok(TrackPlan { keys, lost_at })
}

#[cfg(test)]
mod tests {
    use super::*;
    use reframe_ai::track::{Track, TrackSample};
    use reframe_core::visual::Transform;
    use reframe_core::{FrameRate, Project};

    fn sample(frame: i64, center: (f32, f32), scale: f32, rotation: f32) -> TrackSample {
        TrackSample {
            frame: frame as usize,
            time: FrameRate::FPS_30.frame_start(frame).expect("frame time"),
            status: TrackStatus::Tracked,
            confidence: 1.0,
            center,
            scale,
            rotation,
            quad: [(0.0, 0.0); 4],
            relative: reframe_ai::motion::Similarity::IDENTITY,
        }
    }

    fn track(samples: &[TrackSample]) -> Track {
        Track {
            samples: samples.to_vec(),
        }
    }

    fn view(fit: f64) -> View {
        View {
            fit,
            origin: (48.0, 32.0),
            anchor: (48.0, 32.0),
        }
    }

    fn media_clip() -> Clip {
        Clip::new(
            Id(1),
            ClipKind::Media { asset: Id(2) },
            Ticks::ZERO,
            Ticks(1_000),
            Ticks::ZERO,
        )
    }

    #[test]
    fn keys_follow_the_tracked_centre_through_the_view() {
        let view = view(2.0);
        let base = Transform::default();
        let step = FrameRate::FPS_30.ticks_per_frame().0;
        let samples = [
            sample(0, (10.0, 8.0), 1.0, 0.0),
            sample(1, (14.0, 6.0), 1.0, 0.0),
            sample(2, (22.0, 8.0), 2.0, 0.2),
        ];
        // The target and the overlay both start at zero, so key times are frame times.
        let (keys, lost_at) = follow_keys(
            &view,
            &base,
            Ticks::ZERO,
            Ticks::ZERO,
            Ticks::ZERO,
            Ticks(30 * step),
            &track(&samples),
        )
        .expect("keys");
        assert_eq!(lost_at, None);
        assert_eq!(keys.len(), 3);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        assert!(near(keys[0].position_x, 0.0) && near(keys[0].position_y, 0.0));
        // The centre moved 4 px right, 2 up in the frame: 8 right, 4 up on the canvas.
        assert!(near(keys[1].position_x, 8.0) && near(keys[1].position_y, -4.0));
        assert!(near(keys[2].position_x, 24.0) && near(keys[2].position_y, 0.0));
        assert!(near(keys[2].scale_x, 2.0) && near(keys[2].scale_y, 2.0));
        assert!(near(keys[2].rotation, 0.2f64.to_degrees()));
        assert_eq!(keys[2].time, Ticks(2 * step));
    }

    #[test]
    fn keys_stop_at_the_window_and_shift_into_overlay_time() {
        let view = view(1.0);
        let base = Transform {
            position_x: -5.0,
            scale_x: 2.0,
            scale_y: 2.0,
            ..Transform::default()
        };
        let step = FrameRate::FPS_30.ticks_per_frame().0;
        let samples = [
            sample(0, (0.0, 0.0), 1.0, 0.0),
            sample(1, (3.0, 0.0), 1.0, 0.0),
            sample(2, (6.0, 0.0), 1.0, 0.0),
        ];
        // The target starts at 0, the overlay two frames later: the first key lands inside
        // the overlay, in overlay-relative time, on the base pose moved by the track.
        let (keys, _) = follow_keys(
            &view,
            &base,
            Ticks(2 * step),
            Ticks::ZERO,
            Ticks::ZERO,
            Ticks(10 * step),
            &track(&samples),
        )
        .expect("keys");
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].time, Ticks::ZERO);
        assert!((keys[0].position_x - 1.0).abs() < 1e-9);
        assert_eq!(keys[0].scale_x, 2.0);
        // The window ends before the last sample, so that one is dropped.
        let (keys, _) = follow_keys(
            &view,
            &base,
            Ticks(2 * step),
            Ticks::ZERO,
            Ticks::ZERO,
            Ticks(3 * step),
            &track(&samples),
        )
        .expect("keys");
        assert_eq!(keys.len(), 1);
    }

    #[test]
    fn lost_samples_truncate_the_track() {
        let view = view(1.0);
        let step = FrameRate::FPS_30.ticks_per_frame().0;
        let mut samples = vec![
            sample(0, (0.0, 0.0), 1.0, 0.0),
            sample(1, (2.0, 0.0), 1.0, 0.0),
            sample(2, (2.0, 0.0), 1.0, 0.0),
            sample(3, (2.0, 0.0), 1.0, 0.0),
        ];
        samples[2].status = TrackStatus::Lost;
        samples[3].status = TrackStatus::Lost;
        let (keys, lost_at) = follow_keys(
            &view,
            &Transform::default(),
            Ticks::ZERO,
            Ticks::ZERO,
            Ticks::ZERO,
            Ticks(10 * step),
            &track(&samples),
        )
        .expect("keys");
        assert_eq!(keys.len(), 2);
        assert_eq!(lost_at, Some(Ticks(2 * step)));
        // Redetected samples are good again and keep the track alive.
        samples[3].status = TrackStatus::Redetected;
        let (keys, lost_at) = follow_keys(
            &view,
            &Transform::default(),
            Ticks::ZERO,
            Ticks::ZERO,
            Ticks::ZERO,
            Ticks(10 * step),
            &track(&samples),
        )
        .expect("keys");
        assert_eq!(keys.len(), 4);
        assert_eq!(lost_at, None);
        // Only the first sample good means the subject was never tracked.
        let mut lost = track(&[
            sample(0, (0.0, 0.0), 1.0, 0.0),
            sample(1, (0.0, 0.0), 1.0, 0.0),
        ]);
        lost.samples[1].status = TrackStatus::Lost;
        let err = follow_keys(
            &view,
            &Transform::default(),
            Ticks::ZERO,
            Ticks::ZERO,
            Ticks::ZERO,
            Ticks(10 * step),
            &lost,
        )
        .unwrap_err();
        assert!(err.to_string().contains("lost immediately"), "{err}");
    }

    #[test]
    fn the_view_matches_the_compositor_placement() {
        let mut project = Project::untitled();
        project.canvas.width = 192;
        project.canvas.height = 108;
        // A canvas-sized frame, zoomed to half size and pushed a quarter-canvas right: the
        // frame's centre lands on canvas (144, 81), and canvas points map through it.
        let mut target = media_clip();
        target.transform.scale_x = 0.5;
        target.transform.scale_y = 0.5;
        target.transform.position_x = 48.0;
        target.transform.position_y = 27.0;
        let view = View::new(&project, &target, Ticks::ZERO, 192.0, 108.0).expect("view");
        let (fx, fy) = view.frame_point(144.0, 81.0);
        assert!((fx - 96.0).abs() < 1e-9, "{fx}");
        assert!((fy - 54.0).abs() < 1e-9, "{fy}");
        let (fx, fy) = view.frame_point(96.0, 54.0);
        assert!(
            (fx - 0.0).abs() < 1e-9 && (fy - 0.0).abs() < 1e-9,
            "{fx} {fy}"
        );
        let (cx, cy) = view.delta_to_canvas(10.0, -4.0);
        assert!((cx - 5.0).abs() < 1e-9 && (cy + 2.0).abs() < 1e-9);
        // Cropping away the left half moves the frame's centre half a frame right.
        target.transform.crop.left = 0.5;
        let view = View::new(&project, &target, Ticks::ZERO, 192.0, 108.0).expect("view");
        let (fx, _) = view.frame_point(144.0, 81.0);
        assert!((fx - 144.0).abs() < 1e-9, "{fx}");
        let (fx, _) = view.frame_point(96.0, 54.0);
        assert!((fx - 48.0).abs() < 1e-9, "{fx}");
        // A corner anchor puts the frame's top-left on the canvas centre.
        target.transform.crop.left = 0.0;
        target.transform.anchor_x = 0.0;
        target.transform.anchor_y = 0.0;
        let view = View::new(&project, &target, Ticks::ZERO, 192.0, 108.0).expect("view");
        let (fx, fy) = view.frame_point(96.0, 54.0);
        assert!(
            (fx - 0.0).abs() < 1e-9 && (fy - 0.0).abs() < 1e-9,
            "{fx} {fy}"
        );
    }

    #[test]
    fn the_view_refuses_unstable_targets() {
        let mut project = Project::untitled();
        project.canvas.width = 64;
        project.canvas.height = 48;
        let mut target = media_clip();
        let mut refuse = |change: &dyn Fn(&mut Transform), needle: &str| {
            target.transform = Transform::default();
            change(&mut target.transform);
            let err = View::new(&project, &target, Ticks::ZERO, 64.0, 48.0).unwrap_err();
            assert!(err.to_string().contains(needle), "{err}");
        };
        refuse(&|t| t.rotation = 30.0, "rotation");
        refuse(&|t| t.flip_h = true, "unflip");
        refuse(&|t| t.scale_y = 2.0, "stretch");
        refuse(
            &|t| {
                t.crop.left = 0.9;
                t.crop.right = 0.9;
            },
            "cropped away",
        );
        target.transform = Transform::default();
        target.stabilization = Some(reframe_core::clip::Stabilization {
            samples: Vec::new(),
            zoom: 1.0,
        });
        let err = View::new(&project, &target, Ticks::ZERO, 64.0, 48.0).unwrap_err();
        assert!(err.to_string().contains("stabilization"), "{err}");
        target.stabilization = None;
        target.keyframes.insert(
            PropertyPath::PositionX,
            reframe_core::keyframe::KeyframeTrack::default(),
        );
        let err = View::new(&project, &target, Ticks::ZERO, 64.0, 48.0).unwrap_err();
        assert!(err.to_string().contains("transform keyframes"), "{err}");
    }
}
