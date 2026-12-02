//! Actions that run the classical analysis in `reframe-ai`: auto-cut to the beat of a song,
//! beat markers, silence removal, and the one-tap clip tools (stabilize, deflicker, slow
//! motion, colour match, auto reframe, cutout and the long-video-to-shorts candidates).
//! Each reads media from the project, plans with the ai crate and applies the result as one
//! undoable operation.

use reframe_ai::beat::{BeatConfig, analyze_beats, beat_markers};
use reframe_ai::colormatch::reinhard_params;
use reframe_ai::deflicker::{DeflickerConfig, plan_deflicker};
use reframe_ai::planner::{
    AutoCutConfig, ShortsConfig, ShortsInput, SilenceConfig, SourceClip, autocut_to_beats,
    remove_silences, shorts_candidates,
};
use reframe_ai::reframe::{ReframeConfig, plan_reframe, simplify_keyframes};
use reframe_ai::scene::{SceneConfig, detect_scenes};
use reframe_ai::stabilize::{StabilizeConfig, plan_stabilization};
use reframe_ai::vad::{VadConfig, detect_speech};
use reframe_core::clip::{Deflicker, Stabilization, StabilizeSample};
use reframe_core::color::Rgba;
use reframe_core::keyframe::Interpolation;
use reframe_core::property::PropertyPath;
use reframe_core::rational::Rational;
use reframe_core::speed::TimeMap;
use reframe_core::time::TICKS_PER_SECOND;
use reframe_core::{AssetKind, Clip, ClipKind, Id, Operation, Ticks, TrackKind};
use reframe_frame::{Audio, Frame};
use reframe_media::{DecodeOptions, VideoDecoder, decode_audio};
use serde_json::json;
use std::str::FromStr;

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

/// Analysis runs on a mono mix at this rate.
const ANALYSIS_RATE: u32 = 22_050;
/// Analysis refuses sources longer than this (a one-hour decode is over a gigabyte of samples).
const MAX_ANALYSIS_SECS: i64 = 20 * 60;

const DOWNBEAT_COLOR: Rgba = Rgba::new(255, 196, 0, 255);
const BEAT_COLOR: Rgba = Rgba::new(150, 150, 150, 255);

impl EditorState {
    pub(crate) fn media_path(&self, asset: Id) -> Result<std::path::PathBuf> {
        let a = self
            .project()
            .asset(asset)
            .ok_or_else(|| AppError::missing(format!("asset {} does not exist", asset.0)))?;
        let info = self.assets.get(asset);
        if info.is_some_and(|i| i.missing) {
            return Err(AppError::state(format!("{} is missing", a.path)));
        }
        Ok(self.root().join(&a.path))
    }

    /// Decodes `range` of an asset's sound as mono analysis audio.
    fn analysis_audio(&self, asset: Id, range: std::ops::Range<Ticks>) -> Result<Audio> {
        let path = self.media_path(asset)?;
        if range.end.0 - range.start.0 > MAX_ANALYSIS_SECS * reframe_core::TICKS_PER_SECOND {
            return Err(AppError::invalid("that is too long to analyse"));
        }
        Ok(decode_audio(path, range, ANALYSIS_RATE, 1)?)
    }

    fn asset_duration(&self, asset: Id) -> Result<Ticks> {
        self.assets
            .get(asset)
            .map(|i| i.default_duration())
            .ok_or_else(|| AppError::missing(format!("asset {} does not exist", asset.0)))
    }

    /// Cuts the video assets `sources` (default: every video and image in the media pool) into
    /// shots that change on the beat of `music`, replaces the main track with them and puts the
    /// music on a new audio track. One undo step.
    pub fn auto_cut(
        &mut self,
        music: Id,
        sources: Option<&[Id]>,
        cfg: &AutoCutConfig,
    ) -> Result<Outcome> {
        let info = self
            .assets
            .get(music)
            .cloned()
            .ok_or_else(|| AppError::missing(format!("asset {} does not exist", music.0)))?;
        // the music goes on an audio track, which only takes sound files
        if info.kind != AssetKind::Audio {
            return Err(AppError::invalid(format!(
                "{} is not a sound file; pick the music track to cut to",
                info.name
            )));
        }
        let total = info.duration;
        if total <= Ticks::ZERO {
            return Err(AppError::state(format!("{} has no length", info.name)));
        }
        let ids: Vec<Id> = match sources {
            Some(ids) => ids.to_vec(),
            None => self
                .project()
                .assets
                .iter()
                .filter(|a| matches!(a.kind, AssetKind::Video | AssetKind::Image) && a.id != music)
                .map(|a| a.id)
                .collect(),
        };
        let mut clips = Vec::new();
        let mut used = Vec::new();
        for id in ids {
            let source = self
                .assets
                .get(id)
                .filter(|i| !i.missing && i.error.is_none());
            if let Some(source) = source
                && matches!(source.kind, AssetKind::Video | AssetKind::Image)
            {
                clips.push(SourceClip {
                    duration: self.asset_duration(id)?,
                    scene_cuts: Vec::new(),
                });
                used.push(id);
            }
        }
        if clips.is_empty() {
            return Err(AppError::state("there are no videos or images to cut"));
        }
        let audio = self.analysis_audio(music, Ticks::ZERO..total)?;
        let analysis = analyze_beats(&audio, &BeatConfig::default())?;
        let shots = autocut_to_beats(&clips, &analysis.beats, total, cfg)?;
        if shots.is_empty() {
            return Err(AppError::state("the sources are too short to cut"));
        }
        let project = self.project();
        let mut ops: Vec<Operation> = project
            .timeline
            .main
            .clips
            .iter()
            .map(|c| Operation::DeleteClip {
                clip: c.id,
                ripple: false,
            })
            .collect();
        let music_track = Id(project.next_id());
        ops.push(Operation::AddTrack {
            kind: TrackKind::Audio,
            index: None,
        });
        ops.push(Operation::AddClip {
            track: music_track,
            kind: ClipKind::Media { asset: music },
            start: Ticks::ZERO,
            duration: total,
            trim_in: Ticks::ZERO,
        });
        let main = project.timeline.main.id;
        for shot in &shots {
            ops.push(Operation::AddClip {
                track: main,
                kind: ClipKind::Media {
                    asset: used[shot.clip],
                },
                start: shot.timeline.start,
                duration: shot.timeline.duration(),
                trim_in: shot.source.start,
            });
        }
        let mut outcome = self.batch_ops(ops)?;
        outcome.data = json!({
            "shots": shots.len(),
            "bpm": analysis.bpm,
            "on_beat": shots.iter().filter(|s| s.on_beat).count(),
        });
        Ok(outcome)
    }

    fn batch_ops(&mut self, ops: Vec<Operation>) -> Result<Outcome> {
        let applied = self.apply(Operation::Batch { ops })?;
        Ok(Outcome::created(&applied.created))
    }

    /// Puts a marker on every beat of the clip's sound (the downbeats carry the bar position
    /// as their label). Works for clips of any speed; reversed clips are not supported.
    pub fn beat_markers(&mut self, clip: Option<Id>, beats_per_bar: u32) -> Result<Outcome> {
        let id = match clip {
            Some(c) => c,
            None => self
                .selection
                .primary()
                .ok_or_else(|| AppError::state("select a clip first"))?,
        };
        let clip: Clip = self
            .project()
            .timeline
            .clip(id)
            .cloned()
            .ok_or_else(|| AppError::missing(format!("clip {} does not exist", id.0)))?;
        let ClipKind::Media { asset } = clip.kind else {
            return Err(AppError::invalid(
                "only a clip of a video or sound has beats",
            ));
        };
        if clip.speed.reverse || clip.speed.curve.is_some() {
            return Err(AppError::invalid(
                "beats cannot be found in a reversed or speed-ramped clip",
            ));
        }
        let rate = clip.speed.rate.to_f64();
        let span = Ticks((clip.duration.0 as f64 * rate).round() as i64);
        let audio = self.analysis_audio(asset, clip.trim_in..clip.trim_in.checked_add(span)?)?;
        let analysis = analyze_beats(&audio, &BeatConfig::default())?;
        let markers = beat_markers(&analysis, beats_per_bar);
        let ops: Vec<Operation> = markers
            .iter()
            .filter_map(|m| {
                let at = clip
                    .start
                    .0
                    .checked_add((m.time.0 as f64 / rate).round() as i64)?;
                (at < clip.start.0.saturating_add(clip.duration.0)).then(|| Operation::AddMarker {
                    time: Ticks(at),
                    label: (m.beat_in_bar + 1).to_string(),
                    color: if m.is_downbeat {
                        DOWNBEAT_COLOR
                    } else {
                        BEAT_COLOR
                    },
                })
            })
            .collect();
        if ops.is_empty() {
            return Err(AppError::state("no beats were found in that clip"));
        }
        let count = ops.len();
        let mut outcome = self.batch_ops(ops)?;
        outcome.data = json!({ "markers": count, "bpm": analysis.bpm });
        Ok(outcome)
    }

    /// Cuts the silent stretches out of a clip: the clip is replaced by the parts where someone
    /// speaks, placed back to back. Speed-changed clips are not supported.
    pub fn remove_silences(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let id = match clip {
            Some(c) => c,
            None => self
                .selection
                .primary()
                .ok_or_else(|| AppError::state("select a clip first"))?,
        };
        let clip: Clip = self
            .project()
            .timeline
            .clip(id)
            .cloned()
            .ok_or_else(|| AppError::missing(format!("clip {} does not exist", id.0)))?;
        let ClipKind::Media { asset } = clip.kind else {
            return Err(AppError::invalid(
                "only a clip of a video or sound can be tightened",
            ));
        };
        if !clip.speed.is_default() {
            return Err(AppError::invalid(
                "remove silences before changing the speed",
            ));
        }
        let audio = self.analysis_audio(
            asset,
            clip.trim_in..clip.trim_in.checked_add(clip.duration)?,
        )?;
        let speech = detect_speech(&audio, &VadConfig::default())?;
        let plan = remove_silences(&speech, clip.duration, &SilenceConfig::default())?;
        if plan.keeps.is_empty() {
            return Err(AppError::state("no speech was found in that clip"));
        }
        let track = self
            .project()
            .timeline
            .find_clip(id)
            .map(|l| l.track)
            .ok_or_else(|| AppError::missing(format!("clip {} does not exist", id.0)))?;
        let mut ops = vec![Operation::DeleteClip {
            clip: id,
            ripple: false,
        }];
        let mut at = clip.start;
        for keep in &plan.keeps {
            let duration = keep.range.duration();
            ops.push(Operation::AddClip {
                track,
                kind: ClipKind::Media { asset },
                start: at,
                duration,
                trim_in: clip.trim_in.checked_add(keep.range.start)?,
            });
            at = at.checked_add(duration)?;
        }
        let keeps = plan.keeps.len();
        let mut outcome = self.batch_ops(ops)?;
        outcome.data = json!({ "keeps": keeps, "removed": plan.removed.0 });
        Ok(outcome)
    }

    /// Tracks a canvas-space region in a video clip and writes transform keys to a text or
    /// sticker overlay. A lost track is truncated at its last good frame.
    pub fn attach_track(
        &mut self,
        target_id: Id,
        overlay_id: Id,
        region: [f64; 4],
        start: Ticks,
    ) -> Result<Outcome> {
        let target = self
            .project()
            .timeline
            .clip(target_id)
            .cloned()
            .ok_or_else(|| AppError::missing(format!("clip {} does not exist", target_id.0)))?;
        let ClipKind::Media { asset } = target.kind else {
            return Err(AppError::invalid("only a video media clip can be tracked"));
        };
        let asset_record = self
            .project()
            .assets
            .iter()
            .find(|candidate| candidate.id == asset)
            .ok_or_else(|| AppError::missing(format!("asset {} does not exist", asset.0)))?;
        if asset_record.kind != AssetKind::Video {
            return Err(AppError::invalid("only a video media clip can be tracked"));
        }
        let media = self.media_path(asset)?;
        let plan =
            reframe_render::track::plan_attach_track(&reframe_render::track::TrackRequest {
                project: self.project(),
                media: &media,
                target: target_id,
                overlay: overlay_id,
                region,
                start,
            })?;
        let count = plan.keys.len();
        let lost_at = plan.lost_at;
        self.apply(Operation::AttachTrack {
            clip: overlay_id,
            keys: plan.keys,
        })?;
        Ok(Outcome::data(json!({
            "keyframes": count,
            "lost_at": lost_at.map(|time| time.0),
            "truncated": lost_at.is_some()
        })))
    }

    /// Peaks (`[[min, max], ...]`) of the asset's sound, `buckets` of them.
    pub fn asset_waveform(&self, asset: Id, buckets: usize) -> Result<Outcome> {
        if let Some(peaks) = self.worker.analysis(asset).and_then(|a| a.peaks)
            && peaks.len() == buckets
        {
            return Ok(Outcome::data(peaks_json(&peaks)));
        }
        let path = self.media_path(asset)?;
        let peaks = reframe_media::waveform_peaks(path, buckets)?;
        Ok(Outcome::data(peaks_json(&peaks)))
    }

    /// Peaks of one clip's sound over the span it plays (trim, speed and reverse applied).
    pub fn clip_waveform(&self, clip: Id, buckets: usize) -> Result<Outcome> {
        let project = self.project();
        let loc = project
            .timeline
            .find_clip(clip)
            .ok_or_else(|| AppError::missing(format!("clip {} does not exist", clip.0)))?;
        let renderer =
            reframe_render::Renderer::new(self.root(), reframe_render::RenderOptions::default())?;
        let waves = renderer.track_waveforms(project, loc.track, buckets)?;
        let wave = waves
            .into_iter()
            .find(|w| w.clip == clip)
            .ok_or_else(|| AppError::state("that clip makes no sound"))?;
        Ok(Outcome::data(peaks_json(&wave.peaks)))
    }

    // ------------------------------------------------------------ one-tap clip tools

    /// The clip to act on: the given id or the primary selection.
    fn target_clip(&self, clip: Option<Id>) -> Result<Clip> {
        let id = match clip {
            Some(c) => c,
            None => self
                .selection
                .primary()
                .ok_or_else(|| AppError::state("select a clip first"))?,
        };
        self.project()
            .timeline
            .clip(id)
            .cloned()
            .ok_or_else(|| AppError::missing(format!("clip {} does not exist", id.0)))
    }

    /// The frames this clip shows, one per clip-relative timeline frame at the project's
    /// frame rate, decoded through the clip's time map (trim, speed, reverse and source
    /// frame rate included), downscaled to at most 640 px on the longer side. Stabilization
    /// and deflicker data is indexed exactly this way by the compositor. The scale factors
    /// convert motion in analysis pixels back to source pixels.
    fn analysis_frames(&self, clip: &Clip) -> Result<(Vec<Frame>, f64, f64)> {
        let ClipKind::Media { asset } = &clip.kind else {
            return Err(AppError::invalid("that clip has no video to analyse"));
        };
        let asset = *asset;
        let info = self
            .assets
            .get(asset)
            .ok_or_else(|| AppError::missing(format!("asset {} does not exist", asset.0)))?;
        if info.kind != AssetKind::Video {
            return Err(AppError::invalid(format!("{} is not a video", info.name)));
        }
        let mut decoder = VideoDecoder::open(
            self.media_path(asset)?,
            DecodeOptions {
                max_dimension: Some(640),
                ..DecodeOptions::default()
            },
        )?;
        let rate = self.project().canvas.frame_rate;
        let step = rate.ticks_per_frame();
        if clip.duration.0 <= 0 {
            return Err(AppError::state("that clip has no visible frames"));
        }
        let count = usize::try_from((clip.duration.0 + step.0 - 1) / step.0)
            .map_err(|_| AppError::invalid("that clip has too many frames to analyse"))?;
        let (width, height) = decoder.output_size();
        let pixels = u64::from(width) * u64::from(height);
        if count == 0
            || count > 1_000_000
            || u64::try_from(count)
                .unwrap_or(u64::MAX)
                .saturating_mul(pixels)
                > 134_217_728
        {
            return Err(AppError::state("that clip is too long to analyse"));
        }
        let map = clip
            .time_map()
            .map_err(|error| AppError::invalid(error.to_string()))?;
        let frames = (0..count)
            .map(|i| {
                let rel = Ticks(
                    i64::try_from(i)
                        .map_err(|_| AppError::invalid("frame index overflow"))?
                        .checked_mul(step.0)
                        .ok_or_else(|| AppError::invalid("frame timestamp overflow"))?,
                );
                let time = shown_source_time(clip, &map, rel)?;
                decoder.frame_at(time).map_err(AppError::Media)
            })
            .collect::<Result<Vec<_>>>()?;
        let scale_x = f64::from(decoder.info().width) / f64::from(width);
        let scale_y = f64::from(decoder.info().height) / f64::from(height);
        Ok((frames, scale_x, scale_y))
    }

    /// Estimates the camera path of the selected clip and stores the compensating
    /// transform per frame on it. One undo step.
    pub fn stabilize(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let c = self.target_clip(clip)?;
        let (frames, scale_x, scale_y) = self.analysis_frames(&c)?;
        let plan = plan_stabilization(&frames, &StabilizeConfig::default())?;
        if plan.corrections.is_empty() {
            return Err(AppError::state("no motion was found to stabilise"));
        }
        let stabilization = Stabilization {
            samples: plan
                .corrections
                .iter()
                .map(|m| StabilizeSample {
                    translate_x: m.tx * scale_x,
                    translate_y: m.ty * scale_y,
                    rotation: m.angle(),
                    scale: m.scale(),
                })
                .collect(),
            zoom: plan.zoom,
        };
        let samples = stabilization.samples.len();
        let mut outcome = self.batch_ops(vec![Operation::SetSmartProcessing {
            clip: c.id,
            stabilization: Some(stabilization),
            deflicker: c.deflicker,
            slowmo: c.slowmo,
            cutout: c.cutout,
        }])?;
        outcome.data = json!({ "samples": samples, "zoom": plan.zoom });
        Ok(outcome)
    }

    /// Estimates per-frame brightness gains for the selected clip and stores them. One
    /// undo step.
    pub fn deflicker(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let c = self.target_clip(clip)?;
        let (frames, _, _) = self.analysis_frames(&c)?;
        let plan = plan_deflicker(&frames, &DeflickerConfig::default())?;
        if plan.gains.is_empty() {
            return Err(AppError::state("no frames to deflicker"));
        }
        let gains: Vec<f64> = plan.gains.iter().map(|g| f64::from(*g)).collect();
        let count = gains.len();
        let mut outcome = self.batch_ops(vec![Operation::SetSmartProcessing {
            clip: c.id,
            stabilization: c.stabilization,
            deflicker: Some(Deflicker { gains }),
            slowmo: c.slowmo,
            cutout: c.cutout,
        }])?;
        outcome.data = json!({ "gains": count });
        Ok(outcome)
    }

    /// Half-speed playback with optical-flow interpolation of the in-between frames.
    /// One undo step (the speed change and the slow-motion flag go together).
    pub fn slowmo(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let c = self.target_clip(clip)?;
        if !c.speed.is_default() {
            return Err(AppError::invalid(
                "slow motion applies to a clip at its recorded speed",
            ));
        }
        let rate = Rational::new(1, 2).map_err(|e| AppError::invalid(e.to_string()))?;
        self.batch_ops(vec![
            Operation::SetSpeed { clip: c.id, rate },
            Operation::SetSmartProcessing {
                clip: c.id,
                stabilization: c.stabilization,
                deflicker: c.deflicker,
                slowmo: true,
                cutout: c.cutout,
            },
        ])
    }

    /// Matches the selected clip's colour to the first frame of the reference asset
    /// (Reinhard Lab transfer). One undo step.
    pub fn color_match(&mut self, clip: Option<Id>, reference: Id) -> Result<Outcome> {
        let c = self.target_clip(clip)?;
        let info = self
            .assets
            .get(reference)
            .ok_or_else(|| AppError::missing(format!("asset {} does not exist", reference.0)))?;
        if info.kind != AssetKind::Video {
            return Err(AppError::invalid(format!("{} is not a video", info.name)));
        }
        let mut decoder =
            VideoDecoder::open(self.media_path(reference)?, DecodeOptions::default())?;
        let target = decoder.frame_at(Ticks::ZERO)?;
        let (frames, _, _) = self.analysis_frames(&c)?;
        let source = frames
            .first()
            .ok_or_else(|| AppError::state("that clip has no visible frame"))?;
        let params = reinhard_params(source, &target, 4.0)?;
        let mut adjustments = c.adjustments;
        adjustments.brightness = (params.dst_mean[0] - params.src_mean[0]).clamp(-50.0, 50.0);
        adjustments.contrast = ((params.scale[0] - 1.0) * 100.0).clamp(-100.0, 100.0);
        adjustments.tint = (params.dst_mean[1] - params.src_mean[1]).clamp(-100.0, 100.0);
        adjustments.temperature = (params.dst_mean[2] - params.src_mean[2]).clamp(-100.0, 100.0);
        let data = json!({
            "brightness": adjustments.brightness,
            "contrast": adjustments.contrast,
            "tint": adjustments.tint,
            "temperature": adjustments.temperature,
        });
        let mut outcome = self.batch_ops(vec![Operation::SetAdjustment {
            clip: c.id,
            adjustments,
        }])?;
        outcome.data = data;
        Ok(outcome)
    }

    /// Follows the clip's subject into a new aspect ratio with smoothed crop keyframes.
    /// One undo step.
    pub fn auto_reframe(&mut self, clip: Option<Id>, aspect: f64) -> Result<Outcome> {
        let c = self.target_clip(clip)?;
        let (frames, _, _) = self.analysis_frames(&c)?;
        let rate = self.project().canvas.frame_rate;
        let config = ReframeConfig {
            target_aspect: aspect,
            ..ReframeConfig::default()
        };
        let plan = plan_reframe(&frames, rate, None, &config)?;
        let keys = simplify_keyframes(&plan.keyframes, 2.0)?;
        if keys.len().saturating_mul(4) > 10_000 {
            return Err(AppError::state(
                "the crop path has too many keyframes to apply atomically",
            ));
        }
        let width = f64::from(frames[0].width());
        let height = f64::from(frames[0].height());
        let paths = [
            PropertyPath::from_str("transform.crop.left")
                .map_err(|e| AppError::invalid(e.to_string()))?,
            PropertyPath::from_str("transform.crop.top")
                .map_err(|e| AppError::invalid(e.to_string()))?,
            PropertyPath::from_str("transform.crop.right")
                .map_err(|e| AppError::invalid(e.to_string()))?,
            PropertyPath::from_str("transform.crop.bottom")
                .map_err(|e| AppError::invalid(e.to_string()))?,
        ];
        let mut ops = Vec::with_capacity(keys.len() * 4);
        for key in &keys {
            let rect = key.rect;
            let values = [
                f64::from(rect.x) / width,
                f64::from(rect.y) / height,
                1.0 - f64::from(rect.x + rect.w) / width,
                1.0 - f64::from(rect.y + rect.h) / height,
            ];
            for (path, value) in paths.iter().cloned().zip(values) {
                ops.push(Operation::SetKeyframe {
                    clip: c.id,
                    path,
                    time: key.time,
                    value,
                    interpolation: Interpolation::Linear,
                });
            }
        }
        let keys = keys.len();
        let mut outcome = self.batch_ops(ops)?;
        outcome.data = json!({ "keyframes": keys, "aspect": aspect });
        Ok(outcome)
    }

    /// Turns the U²-Net-P cutout on (or off) for the selected clip. Turning it on needs
    /// the model installed; Reframe never downloads it, so the refusal says what to
    /// place where. One undo step.
    pub fn set_cutout(&mut self, clip: Option<Id>, on: bool) -> Result<Outcome> {
        let c = self.target_clip(clip)?;
        if on && self.cutout.is_none() {
            let store = self.model_store()?;
            if !self.model_installed(crate::models::CUTOUT_MODEL)? {
                return Err(crate::models::model_missing(
                    crate::models::CUTOUT_MODEL,
                    &self.models_dir()?,
                ));
            }
            self.cutout = Some(crate::models::cutout_resolver(&store)?);
            self.request_preview();
        }
        let mut outcome = self.batch_ops(vec![Operation::SetSmartProcessing {
            clip: c.id,
            stabilization: c.stabilization,
            deflicker: c.deflicker,
            slowmo: c.slowmo,
            cutout: on,
        }])?;
        outcome.data = json!({ "cutout": on });
        Ok(outcome)
    }

    /// Ranks windows of a long video as shorts candidates (speech density, scene pacing,
    /// hook and clean edges). Read-only: the user accepts a candidate with
    /// [`EditorState::add_short`].
    pub fn find_shorts(&mut self, asset: Id) -> Result<Outcome> {
        let info = self
            .assets
            .get(asset)
            .ok_or_else(|| AppError::missing(format!("asset {} does not exist", asset.0)))?;
        if info.kind != AssetKind::Video {
            return Err(AppError::invalid(format!("{} is not a video", info.name)));
        }
        let duration = info.duration;
        if duration <= Ticks::ZERO {
            return Err(AppError::state(format!("{} has no length", info.name)));
        }
        let audio = self.analysis_audio(asset, Ticks::ZERO..duration)?;
        let speech = detect_speech(&audio, &VadConfig::default())?;

        let mut decoder = VideoDecoder::open(
            self.media_path(asset)?,
            DecodeOptions {
                max_dimension: Some(640),
                ..DecodeOptions::default()
            },
        )?;
        let rate = self.project().canvas.frame_rate;
        let end = decoder.duration();
        if end.0 <= 0 {
            return Err(AppError::state("that video has no frames"));
        }
        let frame_ticks = rate.ticks_per_frame();
        let count = usize::try_from((end.0 - 1) / frame_ticks.0 + 1)
            .map_err(|_| AppError::invalid("that video has too many frames to analyse"))?;
        let (width, height) = decoder.output_size();
        let pixels = u64::from(width) * u64::from(height);
        if count == 0
            || count > 1_000_000
            || u64::try_from(count)
                .unwrap_or(u64::MAX)
                .saturating_mul(pixels)
                > 134_217_728
        {
            return Err(AppError::state("that video is too long to analyse"));
        }
        let frames = (0..count)
            .map(|i| {
                let time = Ticks(
                    i64::try_from(i)
                        .map_err(|_| AppError::invalid("frame index overflow"))?
                        .checked_mul(frame_ticks.0)
                        .ok_or_else(|| AppError::invalid("frame timestamp overflow"))?,
                );
                decoder.frame_at(time).map_err(AppError::Media)
            })
            .collect::<Result<Vec<_>>>()?;
        let cuts = if count > 1 {
            detect_scenes(&frames, rate, &SceneConfig::default())?
        } else {
            Vec::new()
        };
        drop(decoder);

        let input = ShortsInput {
            duration,
            speech: &speech,
            scenes: &cuts,
            beats: None,
            words: &[],
        };
        let candidates = shorts_candidates(&input, &ShortsConfig::default())?;
        let list: Vec<_> = candidates
            .iter()
            .map(|c| {
                json!({
                    "start": c.range.start.0,
                    "end": c.range.end.0,
                    "score": c.score,
                    "reasons": c.reasons.iter().map(reason_name).collect::<Vec<_>>(),
                })
            })
            .collect();
        Ok(Outcome::data(json!({ "candidates": list })))
    }

    /// Accepts one shorts candidate: the span `[start, end)` of `asset` becomes a clip
    /// appended to the main track. One undo step.
    pub fn add_short(&mut self, asset: Id, start: Ticks, end: Ticks) -> Result<Outcome> {
        let info = self
            .assets
            .get(asset)
            .ok_or_else(|| AppError::missing(format!("asset {} does not exist", asset.0)))?;
        if !matches!(info.kind, AssetKind::Video | AssetKind::Image) {
            return Err(AppError::invalid(format!("{} is not a video", info.name)));
        }
        let duration = info.duration;
        if start < Ticks::ZERO || end <= start || end > duration {
            return Err(AppError::invalid(
                "the span must be inside the asset, and not empty",
            ));
        }
        let main = self.project().timeline.main.id;
        let at = self
            .project()
            .timeline
            .main
            .clips
            .iter()
            .map(|c| c.start.0.saturating_add(c.duration.0))
            .max()
            .unwrap_or(0);
        let mut outcome = self.batch_ops(vec![Operation::AddClip {
            track: main,
            kind: ClipKind::Media { asset },
            start: Ticks(at),
            duration: end.checked_sub(start)?,
            trim_in: start,
        }])?;
        outcome.data = json!({ "start": start.0, "end": end.0 });
        Ok(outcome)
    }
}

fn peaks_json(peaks: &[reframe_media::Peak]) -> serde_json::Value {
    json!({ "peaks": peaks.iter().map(|p| [p.min, p.max]).collect::<Vec<_>>() })
}

/// The source time the compositor decodes for clip-relative timeline time `rel`: the
/// renderer's `query_time`, including the reverse step.
fn shown_source_time(c: &Clip, map: &TimeMap, rel: Ticks) -> Result<Ticks> {
    let t = match map.source_time(rel) {
        Ok(t) => t,
        Err(_) => map
            .source_time(c.duration)
            .map_err(|e| AppError::invalid(e.to_string()))?,
    };
    Ok(if c.speed.reverse {
        Ticks(t.0.saturating_sub(TICKS_PER_SECOND / 1000))
    } else {
        t
    })
}

fn reason_name(reason: &reframe_ai::planner::ShortReason) -> &'static str {
    match reason {
        reframe_ai::planner::ShortReason::SpeechDense => "speech",
        reframe_ai::planner::ShortReason::FastCut => "fast_cut",
        reframe_ai::planner::ShortReason::BeatDriven => "beats",
        reframe_ai::planner::ShortReason::StrongHook => "hook",
        reframe_ai::planner::ShortReason::CleanStart => "clean_start",
        reframe_ai::planner::ShortReason::CleanEnd => "clean_end",
    }
}
#[cfg(test)]
mod tests {
    //! Coverage for the smart actions, driving the real analysis in reframe-ai on media generated
    //! at test time: beat markers over a click track at a known BPM (tolerant where the detector
    //! is heuristic, exact where the code is: marker counts, bar labels, tick times), silence
    //! removal over a clip that is half silence and half tone, auto-cut over a click-track song
    //! and a generated source video (shots tile the music exactly and cut on the beat), and the
    //! waveform bucket counts. Every function's refusal paths - unknown ids, text clips, no
    //! selection, degenerate input - return a typed `AppError`, never a panic.

    use super::*;
    use crate::audio_engine::silent_factory;
    use crate::selection::SelectMode;
    use reframe_core::{FrameRate, TICKS_PER_SECOND};
    use reframe_frame::Frame;
    use reframe_media::{
        AudioFileSettings, AudioFormat, Container, Encoder, ExportSettings, HwPolicy, RateControl,
        VideoCodec, export_audio,
    };
    use std::f32::consts::TAU;
    use std::path::Path;
    use tempfile::TempDir;

    const TPS: i64 = TICKS_PER_SECOND;
    const SR: u32 = 44_100;

    fn mono(samples: Vec<f32>) -> Audio {
        Audio::from_interleaved(SR, 1, samples).expect("audio")
    }

    /// A percussive click (an 1800 Hz burst decaying over ~1 ms) at `at` seconds: what the
    /// onset detector keys on.
    fn add_click(x: &mut [f32], at: f64, amp: f32) {
        let start = (at * f64::from(SR)).round() as usize;
        for j in 0..300 {
            if let Some(slot) = x.get_mut(start + j) {
                let t = j as f32 / SR as f32;
                *slot += amp * (TAU * 1800.0 * t).sin() * (-t / 0.0012).exp();
            }
        }
    }

    /// Clicks every `60 / bpm` seconds, starting at `offset`.
    fn click_track(bpm: f64, secs: f64, offset: f64) -> Audio {
        let mut x = vec![0.0f32; (secs * f64::from(SR)) as usize];
        let mut t = offset;
        while t < secs - 0.1 {
            add_click(&mut x, t, 0.8);
            t += 60.0 / bpm;
        }
        mono(x)
    }

    /// `silence_secs` of silence, then a 440 Hz tone for the rest of the clip.
    fn half_silent(secs: f64, silence_secs: f64) -> Audio {
        let frames = (secs * f64::from(SR)) as usize;
        let mut x = vec![0.0f32; frames];
        for (n, slot) in x
            .iter_mut()
            .enumerate()
            .skip((silence_secs * f64::from(SR)) as usize)
        {
            *slot = 0.5 * (TAU * 440.0 * n as f32 / SR as f32).sin();
        }
        mono(x)
    }

    fn silent(secs: f64) -> Audio {
        mono(vec![0.0; (secs * f64::from(SR)) as usize])
    }

    fn write_wav(path: &Path, audio: &Audio) {
        export_audio(
            path,
            audio,
            &AudioFileSettings::new(AudioFormat::Wav, SR, 1),
        )
        .expect("wav");
    }

    /// A 96x64 test pattern: a gradient with the frame index burned into the top row.
    fn pattern_frame(width: u32, height: u32, index: u32) -> Frame {
        let mut frame = Frame::new(width, height).expect("frame");
        let bits = 12;
        let cell_w = (width / bits).max(1);
        let cell_h = (height / 4).max(1);
        for y in 0..height {
            for x in 0..width {
                let bit = (x / cell_w).min(bits - 1);
                let pixel = if y < cell_h && x < cell_w * bits {
                    if (index >> bit) & 1 == 1 {
                        [235, 235, 235, 255]
                    } else {
                        [20, 20, 20, 255]
                    }
                } else {
                    [
                        (x * 255 / width.max(1)) as u8 / 2 + 60,
                        (y * 255 / height.max(1)) as u8 / 2 + 60,
                        128,
                        255,
                    ]
                };
                frame.set_pixel(x, y, pixel);
            }
        }
        frame
    }

    /// `frames` frames of 96x64 H.264 MP4 at 30 fps, without sound.
    fn tiny_video(path: &Path, frames: u32) {
        let mut settings =
            ExportSettings::new(96, 64, FrameRate::FPS_30, VideoCodec::H264, Container::Mp4);
        settings.hardware = HwPolicy::Off;
        settings.rate_control = RateControl::Crf(10);
        let mut encoder = Encoder::create(path, &settings).expect("encoder");
        for index in 0..frames {
            encoder
                .push_video(&pattern_frame(96, 64, index), i64::from(index))
                .expect("frame");
        }
        encoder.finish().expect("finish");
    }

    /// A stored project in `dir`: the smart actions read media through the project folder.
    fn stored_project(dir: &TempDir) -> EditorState {
        let mut state = EditorState::with_audio(silent_factory());
        state
            .new_project("Smart", 1080, 1920, FrameRate::FPS_30, Some(dir.path()))
            .expect("new project");
        state
    }

    fn import(state: &mut EditorState, path: &Path) -> Id {
        let report = state.import_media(&[path.to_path_buf()]).expect("import");
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        report.imported[0]
    }

    /// The first timeline clip that plays `asset`.
    fn clip_of(state: &EditorState, asset: Id) -> Id {
        state
            .project()
            .timeline
            .tracks()
            .flat_map(|(t, _)| t.clips.iter())
            .find(|c| c.asset() == Some(asset))
            .expect("the asset is on the timeline")
            .id
    }

    fn place(state: &mut EditorState, asset: Id) -> Id {
        state.add_to_timeline(asset, None, None).expect("place");
        clip_of(state, asset)
    }

    #[test]
    fn beat_markers_follow_the_clicks_of_a_generated_track() {
        let dir = TempDir::new().expect("tempdir");
        let mut state = stored_project(&dir);
        let wav = dir.path().join("clicks.wav");
        write_wav(&wav, &click_track(120.0, 12.0, 0.25));
        let asset = import(&mut state, &wav);
        let clip = place(&mut state, asset);
        let before = state.project().markers.len();

        let outcome = state.beat_markers(Some(clip), 4).expect("beat markers");
        let added: Vec<(i64, String, Rgba)> = state.project().markers[before..]
            .iter()
            .map(|m| (m.time.0, m.label.clone(), m.color))
            .collect();

        // One marker per detected beat, exactly the ids the outcome created.
        assert_eq!(added.len(), outcome.created.len());
        assert!(
            added.len() >= 20 && added.len() <= 26,
            "{} markers",
            added.len()
        );
        let count = outcome.data["markers"].as_u64().expect("count") as usize;
        assert_eq!(count, added.len());
        let bpm = outcome.data["bpm"].as_f64().expect("bpm");
        assert!((bpm - 120.0).abs() < 3.0, "bpm {bpm}");

        // Labels are 1-based bar positions; the downbeats get the gold colour.
        assert!(
            added
                .iter()
                .all(|(_, label, _)| ["1", "2", "3", "4"].contains(&label.as_str()))
        );
        assert!(added.iter().any(|(_, label, _)| label == "1"));
        assert!(
            added
                .iter()
                .any(|(_, _, color)| *color == Rgba::new(255, 196, 0, 255))
        );

        // The detector is heuristic, but its beats are refined against the samples: every
        // marker sits on the click grid (0.25 s + n * 0.5 s) within 30 ms, inside the clip.
        let offset = TPS / 4;
        let period = TPS / 2;
        let duration = state
            .project()
            .timeline
            .clip(clip)
            .expect("clip")
            .duration
            .0;
        let mut last = -1;
        for (time, _, _) in &added {
            assert!(time < &duration, "marker at {time} is past the clip");
            let n = ((*time - offset) as f64 / period as f64).round();
            let nearest = offset + (n as i64) * period;
            let err_ms = (*time - nearest).abs() as f64 * 1000.0 / TPS as f64;
            assert!(
                err_ms < 30.0,
                "marker at {time} is {err_ms} ms off the grid"
            );
            assert!(*time > last, "markers are not in order at {time}");
            last = *time;
        }

        // All of it is one undo step, and a reversed clip has no beats.
        assert!(state.undo().expect("undo"));
        assert_eq!(state.project().markers.len(), before);
        state.reverse(Some(clip), true).expect("reverse");
        let error = state
            .beat_markers(Some(clip), 4)
            .expect_err("reversed clip");
        assert!(matches!(error, AppError::Invalid(_)), "{error}");
    }

    #[test]
    fn beat_marker_error_paths_are_typed() {
        let dir = TempDir::new().expect("tempdir");
        let mut state = stored_project(&dir);
        // Nothing is selected.
        let error = state.beat_markers(None, 4).expect_err("no selection");
        assert!(matches!(error, AppError::State(_)), "{error}");
        // An unknown clip.
        let error = state
            .beat_markers(Some(Id(9_999)), 4)
            .expect_err("unknown clip");
        assert!(matches!(error, AppError::NotFound(_)), "{error}");
        // Text carries no beats.
        let outcome = state
            .add_text("hi", None, None, None, None)
            .expect("text clip");
        let text = Id(*outcome.created.last().expect("the text clip"));
        let error = state.beat_markers(Some(text), 4).expect_err("text clip");
        assert!(matches!(error, AppError::Invalid(_)), "{error}");
        // Selection by hand drives the `None` form too.
        state.select(&[text], SelectMode::Replace);
        let error = state.beat_markers(None, 4).expect_err("text as selection");
        assert!(matches!(error, AppError::Invalid(_)), "{error}");
    }

    #[test]
    fn remove_silences_cuts_the_silent_half_and_keeps_the_tone() {
        let dir = TempDir::new().expect("tempdir");
        let mut state = stored_project(&dir);
        let wav = dir.path().join("half.wav");
        write_wav(&wav, &half_silent(10.0, 5.0));
        let asset = import(&mut state, &wav);
        let old = place(&mut state, asset);

        let outcome = state.remove_silences(Some(old)).expect("remove silences");
        assert_eq!(outcome.data["keeps"], json!(1));
        let removed = outcome.data["removed"].as_i64().expect("removed");

        // The old clip is replaced by one clip holding the audible span.
        assert_eq!(outcome.created.len(), 1);
        assert!(state.project().timeline.clip(old).is_none());
        let new = Id(outcome.created[0]);
        let (start, duration, trim_in) = {
            let clip = state.project().timeline.clip(new).expect("the kept clip");
            (clip.start.0, clip.duration.0, clip.trim_in.0)
        };
        assert_eq!(start, 0);
        assert!(
            duration > 48 * TPS / 10 && duration < 55 * TPS / 10,
            "kept {duration}"
        );
        assert!(
            trim_in > 45 * TPS / 10 && trim_in < 51 * TPS / 10,
            "trim_in {trim_in}"
        );
        // What was kept plus what was removed is exactly the original length.
        let original = state.asset_info(asset).expect("info").duration.0;
        assert_eq!(duration + removed, original);
        assert!(
            removed > 45 * TPS / 10 && removed < 51 * TPS / 10,
            "removed {removed}"
        );

        // And it is one undo step.
        assert!(state.undo().expect("undo"));
        assert!(state.project().timeline.clip(old).is_some());
        assert!(state.project().timeline.clip(new).is_none());
    }

    #[test]
    fn remove_silence_error_paths_are_typed() {
        let dir = TempDir::new().expect("tempdir");
        let mut state = stored_project(&dir);
        let error = state.remove_silences(None).expect_err("no selection");
        assert!(matches!(error, AppError::State(_)), "{error}");
        let error = state
            .remove_silences(Some(Id(9_999)))
            .expect_err("unknown clip");
        assert!(matches!(error, AppError::NotFound(_)), "{error}");
        let outcome = state
            .add_text("hi", None, None, None, None)
            .expect("text clip");
        let text = Id(*outcome.created.last().expect("the text clip"));
        let error = state.remove_silences(Some(text)).expect_err("text clip");
        assert!(matches!(error, AppError::Invalid(_)), "{error}");

        // A clip that is all silence has nothing to keep.
        let wav = dir.path().join("silent.wav");
        write_wav(&wav, &silent(4.0));
        let asset = import(&mut state, &wav);
        let clip = place(&mut state, asset);
        let error = state.remove_silences(Some(clip)).expect_err("all silence");
        assert!(matches!(error, AppError::State(_)), "{error}");

        // Speed-changed clips are refused before any analysis runs.
        state.set_speed(Some(clip), 2.0).expect("speed");
        let error = state.remove_silences(Some(clip)).expect_err("sped up");
        assert!(matches!(error, AppError::Invalid(_)), "{error}");
    }

    #[test]
    fn auto_cut_refuses_a_video_as_the_music() {
        let dir = TempDir::new().expect("tempdir");
        let mut state = stored_project(&dir);
        let video_path = dir.path().join("with-sound.mp4");
        tiny_video(&video_path, 30);
        let video = import(&mut state, &video_path);
        let error = state
            .auto_cut(video, Some(&[video]), &AutoCutConfig::default())
            .expect_err("a video is not music");
        assert!(error.to_string().contains("not a sound file"), "{error}");
        assert!(state.project().timeline.main.clips.is_empty());
    }

    #[test]
    fn auto_cut_tiles_the_main_track_with_beat_aligned_shots() {
        let dir = TempDir::new().expect("tempdir");
        let mut state = stored_project(&dir);
        let music_wav = dir.path().join("music.wav");
        write_wav(&music_wav, &click_track(120.0, 12.0, 0.25));
        let music = import(&mut state, &music_wav);
        let source_path = dir.path().join("source.mp4");
        tiny_video(&source_path, 60); // two seconds of video
        let source = import(&mut state, &source_path);
        let total = state.asset_info(music).expect("info").duration;

        let outcome = state
            .auto_cut(music, Some(&[source]), &AutoCutConfig::default())
            .expect("auto cut");
        let shots = outcome.data["shots"].as_u64().expect("shots") as usize;
        let bpm = outcome.data["bpm"].as_f64().expect("bpm");
        assert!((bpm - 120.0).abs() < 3.0, "bpm {bpm}");
        assert!(shots >= 5, "{shots} shots");
        // With a click every 0.5 s every cut lands on a beat; the music's own end does not.
        assert_eq!(
            outcome.data["on_beat"].as_u64().expect("on beat") as usize,
            shots - 1
        );

        let project = state.project();
        // The main track is exactly the planned shots, tiling the music without gaps.
        let main = &project.timeline.main.clips;
        assert_eq!(main.len(), shots);
        let mut at = 0i64;
        for clip in main {
            assert_eq!(clip.start.0, at, "shots do not tile");
            assert_eq!(clip.asset(), Some(source));
            let len = clip.duration.0;
            assert!((TPS..=2 * TPS).contains(&len), "shot length {len}");
            at += len;
        }
        assert_eq!(Ticks(at), total);
        // The first shot starts the source at its beginning.
        assert_eq!(main[0].trim_in, Ticks::ZERO);

        // The music itself is placed once, in full, on a new audio track.
        let audio_clips: Vec<(Id, Ticks, Ticks, Ticks)> = project
            .timeline
            .audio
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(|c| (c.id, c.start, c.duration, c.trim_in))
            .collect();
        assert_eq!(audio_clips.len(), 1);
        assert_eq!(audio_clips[0].1, Ticks::ZERO);
        assert_eq!(audio_clips[0].2, total);
        assert_eq!(audio_clips[0].3, Ticks::ZERO);
        assert_eq!(clip_of(&state, music), audio_clips[0].0);
    }

    #[test]
    fn auto_cut_error_paths_are_typed() {
        let dir = TempDir::new().expect("tempdir");
        let mut state = stored_project(&dir);
        let music_wav = dir.path().join("music.wav");
        write_wav(&music_wav, &click_track(120.0, 12.0, 0.25));
        let music = import(&mut state, &music_wav);
        let source_path = dir.path().join("source.mp4");
        tiny_video(&source_path, 60);
        let source = import(&mut state, &source_path);

        // Unknown music.
        let error = state
            .auto_cut(Id(9_999), None, &AutoCutConfig::default())
            .expect_err("unknown music");
        assert!(matches!(error, AppError::NotFound(_)), "{error}");
        // No sources were given.
        let error = state
            .auto_cut(music, Some(&[]), &AutoCutConfig::default())
            .expect_err("no sources");
        assert!(matches!(error, AppError::State(_)), "{error}");
        // The music itself is not a video source.
        let error = state
            .auto_cut(music, Some(&[music]), &AutoCutConfig::default())
            .expect_err("music as its own source");
        assert!(matches!(error, AppError::State(_)), "{error}");
        // Sources shorter than the shot limits: the planner refuses them.
        let huge = AutoCutConfig {
            min_shot_secs: 6.0,
            max_shot_secs: 12.0,
            target_shot_secs: 9.0,
        };
        let error = state
            .auto_cut(music, Some(&[source]), &huge)
            .expect_err("sources too short");
        assert!(matches!(error, AppError::Ai(_)), "{error}");
    }

    #[test]
    fn waveforms_honour_the_bucket_count_and_reject_unknown_ids() {
        let dir = TempDir::new().expect("tempdir");
        let mut state = stored_project(&dir);
        let wav = dir.path().join("clicks.wav");
        write_wav(&wav, &click_track(120.0, 4.0, 0.25));
        let asset = import(&mut state, &wav);
        let clip = place(&mut state, asset);

        let outcome = state.asset_waveform(asset, 16).expect("asset waveform");
        let peaks = outcome.data["peaks"].as_array().expect("peaks");
        assert_eq!(peaks.len(), 16);
        for pair in peaks {
            let pair = pair.as_array().expect("a min/max pair");
            assert_eq!(pair.len(), 2);
            let min = pair[0].as_f64().expect("min");
            let max = pair[1].as_f64().expect("max");
            assert!(min <= max);
            assert!(min.abs() <= 1.0 && max.abs() <= 1.0);
        }
        // The clicks are loud somewhere in the asset.
        let loudest = peaks
            .iter()
            .filter_map(|p| p.as_array())
            .map(|p| p[1].as_f64().unwrap_or(0.0))
            .fold(0.0, f64::max);
        assert!(loudest > 0.3, "loudest bucket {loudest}");

        let outcome = state.clip_waveform(clip, 16).expect("clip waveform");
        let clip_peaks = outcome.data["peaks"].as_array().expect("peaks");
        assert_eq!(clip_peaks.len(), 16);

        // A text clip makes no sound at all.
        let text_outcome = state
            .add_text("hi", None, None, None, None)
            .expect("text clip");
        let text = Id(*text_outcome.created.last().expect("the text clip"));
        let error = state.clip_waveform(text, 16).expect_err("text clip");
        assert!(matches!(error, AppError::State(_)), "{error}");

        // Unknown ids are refused, never a panic.
        let error = state
            .asset_waveform(Id(9_999), 16)
            .expect_err("unknown asset");
        assert!(matches!(error, AppError::NotFound(_)), "{error}");
        let error = state
            .clip_waveform(Id(9_999), 16)
            .expect_err("unknown clip");
        assert!(matches!(error, AppError::NotFound(_)), "{error}");
    }
}
