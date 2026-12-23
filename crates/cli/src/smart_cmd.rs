//! Offline smart analysis exposed through the validated, journaled project store.

use reframe_ai::{
    beat::{BeatConfig, analyze_beats, beat_markers},
    colormatch::reinhard_params,
    deflicker::{DeflickerConfig, plan_deflicker},
    reframe::{ReframeConfig, plan_reframe, simplify_keyframes},
    scene::{SceneConfig, detect_scenes},
    stabilize::{StabilizeConfig, plan_stabilization},
    vad::{VadConfig, detect_silences},
};
use reframe_core::{
    AssetKind, Id, Operation, Project,
    clip::{
        Clip, ClipKind, Deflicker, DeflickerGain, Stabilization, StabilizeSample,
        keyed_by_source_time,
    },
    keyframe::Interpolation,
    property::PropertyPath,
    rational::Rational,
    store::{ProjectStore, StoreError},
    time::TICKS_PER_SECOND,
    time::Ticks,
};
use reframe_frame::{Audio, Frame};
use reframe_media::{AudioDecoder, DecodeOptions, VideoDecoder};
use reframe_neural::error::NeuralError;
use reframe_neural::models::{Manifest, ModelStore};
use reframe_neural::resample::{MODEL_RATE, to_mono_16k};
use reframe_neural::transcribe::{
    GateConfig, TranscribeOptions, Transcriber, offset_segments, plan_windows, to_captions,
};
use reframe_neural::vad::{VoiceActivity, spans_from_probabilities};
use reframe_neural::whisper::{SileroVad, WhisperTranscriber};
use reframe_render::track::{TrackRequest, plan_attach_track};
use std::path::Path;
use std::str::FromStr;

use crate::SmartCommand;

fn store_error(folder: &Path, error: StoreError) -> String {
    format!("{}: {error}", folder.display())
}

fn media_path(
    store: &ProjectStore,
    asset_id: u64,
    kind: AssetKind,
) -> Result<std::path::PathBuf, String> {
    let asset = store
        .project()
        .assets
        .iter()
        .find(|asset| asset.id == Id(asset_id))
        .ok_or_else(|| format!("unknown asset {asset_id}"))?;
    if asset.kind != kind {
        return Err(format!(
            "asset {asset_id} is {:?}, expected {kind:?}",
            asset.kind
        ));
    }
    store
        .resolve_media(&asset.path)
        .map_err(|e| store_error(store.folder(), e))?
        .ok_or_else(|| format!("missing media for asset {asset_id}: {}", asset.path))
}

fn clip(store: &ProjectStore, id: u64) -> Result<Clip, String> {
    find_clip(store.project(), id)
        .cloned()
        .ok_or_else(|| format!("unknown clip {id}"))
}

fn find_clip(project: &Project, id: u64) -> Option<&Clip> {
    fn in_track(track: &reframe_core::Track, id: u64) -> Option<&Clip> {
        track.clips.iter().find(|clip| clip.id == Id(id))
    }
    in_track(&project.timeline.main, id)
        .or_else(|| {
            project
                .timeline
                .overlay
                .iter()
                .find_map(|t| in_track(t, id))
        })
        .or_else(|| project.timeline.audio.iter().find_map(|t| in_track(t, id)))
}

fn asset_for_clip(c: &Clip) -> Result<u64, String> {
    match &c.kind {
        ClipKind::Media { asset } | ClipKind::Sticker { asset } => Ok(asset.0),
        _ => Err(format!("clip {:?} is not a media clip", c.id)),
    }
}

/// Every frame of a video asset, at the asset's own frame rate from time zero.
/// Scene detection runs over whole assets this way and reports asset times.
fn asset_frames(
    store: &ProjectStore,
    asset: u64,
) -> Result<(Vec<Frame>, reframe_core::FrameRate, f64, f64), String> {
    let path = media_path(store, asset, AssetKind::Video)?;
    let mut decoder = VideoDecoder::open(
        path,
        DecodeOptions {
            max_dimension: Some(640),
            ..DecodeOptions::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let end = decoder.duration();
    if end.0 <= 0 {
        return Err(format!("video asset {asset} has no video frames"));
    }
    // At 640 px maximum side, cap retained RGBA analysis frames to 512 MiB.
    let frame_rate = decoder
        .info()
        .frame_rate
        .unwrap_or(store.project().canvas.frame_rate);
    let frame_ticks = frame_rate.ticks_per_frame();
    let count = usize::try_from((end.0 - 1) / frame_ticks.0 + 1)
        .map_err(|_| "video frame count is out of range".to_owned())?;
    let (width, height) = decoder.output_size();
    let pixels = u64::from(width) * u64::from(height);
    if count == 0 || count > 1_000_000 || (count as u64).saturating_mul(pixels) > 134_217_728 {
        return Err(format!(
            "video has too many frames for bounded smart analysis ({count})"
        ));
    }
    let frames = (0..count)
        .map(|i| {
            let time = Ticks(
                i64::try_from(i)
                    .map_err(|_| "frame index overflow")?
                    .checked_mul(frame_ticks.0)
                    .ok_or("frame timestamp overflow")?,
            );
            decoder.frame_at(time).map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((
        frames,
        frame_rate,
        f64::from(decoder.info().width) / f64::from(width),
        f64::from(decoder.info().height) / f64::from(height),
    ))
}

/// The source time of each frame this clip shows: one per clip-relative timeline frame at the
/// project's frame rate, through the clip's time map (trim, speed, reverse and source frame
/// rate included). Analysis is keyed by these times, so the compositor finds it at any timing.
fn clip_frame_times(store: &ProjectStore, c: &Clip) -> Result<Vec<Ticks>, String> {
    let step = store.project().canvas.frame_rate.ticks_per_frame();
    if c.duration.0 <= 0 {
        return Err(format!("clip {:?} has no visible frames", c.id));
    }
    let count = usize::try_from((c.duration.0 + step.0 - 1) / step.0)
        .map_err(|_| "video frame count is out of range".to_owned())?;
    if count > 1_000_000 {
        return Err(format!(
            "video has too many frames for bounded smart analysis ({count})"
        ));
    }
    let map = c.time_map().map_err(|e| e.to_string())?;
    (0..count)
        .map(|i| {
            let rel = Ticks(
                i64::try_from(i)
                    .map_err(|_| "frame index overflow".to_owned())?
                    .checked_mul(step.0)
                    .ok_or_else(|| "frame timestamp overflow".to_owned())?,
            );
            c.shown_source_time(&map, rel).map_err(|e| e.to_string())
        })
        .collect()
}

/// The frames this clip shows, decoded at the times of `clip_frame_times`, with the factors
/// that turn analysis pixels back into source pixels.
fn clip_frames(
    store: &ProjectStore,
    c: &Clip,
) -> Result<(Vec<Frame>, reframe_core::FrameRate, f64, f64), String> {
    let path = media_path(store, asset_for_clip(c)?, AssetKind::Video)?;
    let mut decoder = VideoDecoder::open(
        path,
        DecodeOptions {
            max_dimension: Some(640),
            ..DecodeOptions::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let rate = store.project().canvas.frame_rate;
    let times = clip_frame_times(store, c)?;
    let (width, height) = decoder.output_size();
    let pixels = u64::from(width) * u64::from(height);
    let count = times.len();
    if (count as u64).saturating_mul(pixels) > 134_217_728 {
        return Err(format!(
            "video has too many frames for bounded smart analysis ({count})"
        ));
    }
    let frames = times
        .into_iter()
        .map(|time| decoder.frame_at(time).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, String>>()?;
    Ok((
        frames,
        rate,
        f64::from(decoder.info().width) / f64::from(width),
        f64::from(decoder.info().height) / f64::from(height),
    ))
}

/// The first frame this clip shows (not necessarily the asset's first frame).
fn clip_first_frame(store: &ProjectStore, c: &Clip) -> Result<Frame, String> {
    let path = media_path(store, asset_for_clip(c)?, AssetKind::Video)?;
    let mut decoder =
        VideoDecoder::open(path, DecodeOptions::default()).map_err(|e| e.to_string())?;
    let map = c.time_map().map_err(|e| e.to_string())?;
    let time = c
        .shown_source_time(&map, Ticks::ZERO)
        .map_err(|e| e.to_string())?;
    decoder.frame_at(time).map_err(|e| e.to_string())
}

fn video_frame(store: &ProjectStore, asset_id: u64) -> Result<Frame, String> {
    let path = media_path(store, asset_id, AssetKind::Video)?;
    let mut decoder =
        VideoDecoder::open(path, DecodeOptions::default()).map_err(|e| e.to_string())?;
    decoder.frame_at(Ticks::ZERO).map_err(|e| e.to_string())
}

fn audio(store: &ProjectStore, asset_id: u64) -> Result<Audio, String> {
    let path = media_path(store, asset_id, AssetKind::Audio)?;
    let mut decoder = AudioDecoder::open(path).map_err(|e| e.to_string())?;
    let duration = decoder
        .info()
        .duration
        .ok_or_else(|| format!("audio asset {asset_id} has unknown duration"))?;
    if duration.0 <= 0 {
        return Err(format!("audio asset {asset_id} has no samples"));
    }
    decoder
        .decode(Ticks::ZERO..duration, 16_000, 1)
        .map_err(|e| e.to_string())
}

fn add_markers(
    store: &mut ProjectStore,
    values: impl IntoIterator<Item = (Ticks, String)>,
) -> Result<usize, String> {
    let ops: Vec<_> = values
        .into_iter()
        .map(|(time, label)| Operation::AddMarker {
            time,
            label,
            color: reframe_core::Rgba::GREEN,
        })
        .collect();
    let count = ops.len();
    store
        .apply(Operation::Batch { ops }, None)
        .map_err(|e| e.to_string())?;
    store.save().map_err(|e| e.to_string())?;
    Ok(count)
}

pub fn run(folder: &Path, command: SmartCommand) -> Result<(), String> {
    let (mut store, report) = ProjectStore::open(folder).map_err(|e| store_error(folder, e))?;
    if report.recoverable_ops > 0 {
        return Err("project has pending recovery; run `reframe recover` first".to_owned());
    }
    let summary = match command {
        SmartCommand::Beats { asset } => {
            let decoded = audio(&store, asset)?;
            let analysis =
                analyze_beats(&decoded, &BeatConfig::default()).map_err(|e| e.to_string())?;
            let markers = beat_markers(&analysis, 4);
            let count = add_markers(
                &mut store,
                markers.into_iter().map(|m| (m.time, "Beat".to_owned())),
            )?;
            format!(
                "beats: {} markers, tempo {} BPM",
                count,
                analysis
                    .bpm
                    .map(|v| format!("{v:.1}"))
                    .unwrap_or_else(|| "unknown".to_owned())
            )
        }
        SmartCommand::Silence { asset, min_seconds } => {
            if !min_seconds.is_finite() || min_seconds < 0.0 {
                return Err("--min-seconds must be finite and non-negative".to_owned());
            }
            let decoded = audio(&store, asset)?;
            let cfg = VadConfig {
                min_pause_secs: min_seconds,
                ..VadConfig::default()
            };
            let gaps = detect_silences(&decoded, &cfg, min_seconds).map_err(|e| e.to_string())?;
            let count = add_markers(
                &mut store,
                gaps.iter()
                    .map(|r| (r.start, "Silence start".to_owned()))
                    .chain(gaps.iter().map(|r| (r.end, "Silence end".to_owned()))),
            )?;
            format!("silence: {} boundary markers", count)
        }
        SmartCommand::AutoCut { asset } => {
            let (frames, rate, _, _) = asset_frames(&store, asset)?;
            let cuts =
                detect_scenes(&frames, rate, &SceneConfig::default()).map_err(|e| e.to_string())?;
            let times = cuts
                .into_iter()
                .map(|cut| (cut.time, "Scene cut".to_owned()));
            let count = add_markers(&mut store, times)?;
            format!("autocut: {count} scene markers")
        }
        SmartCommand::Stabilize { clip: id } => {
            let c = clip(&store, id)?;
            let (frames, _, scale_x, scale_y) = clip_frames(&store, &c)?;
            let times = clip_frame_times(&store, &c)?;
            let plan = plan_stabilization(&frames, &StabilizeConfig::default())
                .map_err(|e| e.to_string())?;
            let centre_x = f64::from(plan.width) / 2.0;
            let centre_y = f64::from(plan.height) / 2.0;
            let samples: Vec<StabilizeSample> = times
                .iter()
                .zip(plan.corrections.iter())
                .map(|(&at, m)| {
                    let (dx, dy) = m.offset_at(centre_x, centre_y);
                    StabilizeSample {
                        at,
                        translate_x: dx * scale_x,
                        translate_y: dy * scale_y,
                        rotation: m.angle(),
                        scale: m.scale(),
                    }
                })
                .collect();
            let stabilization = Stabilization {
                samples: keyed_by_source_time(samples, |s| s.at),
                zoom: plan.zoom,
            };
            let count = stabilization.samples.len();
            store
                .apply(
                    Operation::SetSmartProcessing {
                        clip: Id(id),
                        stabilization: Some(stabilization),
                        deflicker: c.deflicker,
                        slowmo: c.slowmo,
                        cutout: c.cutout,
                    },
                    None,
                )
                .map_err(|e| e.to_string())?;
            store.save().map_err(|e| e.to_string())?;
            format!("stabilize: {} samples, zoom {:.3}", count, plan.zoom)
        }
        SmartCommand::Deflicker { clip: id } => {
            let c = clip(&store, id)?;
            let (frames, _, _, _) = clip_frames(&store, &c)?;
            let times = clip_frame_times(&store, &c)?;
            let plan =
                plan_deflicker(&frames, &DeflickerConfig::default()).map_err(|e| e.to_string())?;
            let gains: Vec<DeflickerGain> = times
                .iter()
                .zip(plan.gains.iter())
                .map(|(&at, g)| DeflickerGain {
                    at,
                    gain: f64::from(*g),
                })
                .collect();
            let deflicker = Deflicker {
                gains: keyed_by_source_time(gains, |g| g.at),
            };
            let count = deflicker.gains.len();
            store
                .apply(
                    Operation::SetSmartProcessing {
                        clip: Id(id),
                        stabilization: c.stabilization,
                        deflicker: Some(deflicker),
                        slowmo: c.slowmo,
                        cutout: c.cutout,
                    },
                    None,
                )
                .map_err(|e| e.to_string())?;
            store.save().map_err(|e| e.to_string())?;
            format!("deflicker: {} gains", count)
        }
        SmartCommand::Reframe { clip: id, aspect } => {
            let c = clip(&store, id)?;
            let (frames, rate, _, _) = clip_frames(&store, &c)?;
            let config = ReframeConfig {
                target_aspect: aspect,
                ..ReframeConfig::default()
            };
            let plan = plan_reframe(&frames, rate, None, &config).map_err(|e| e.to_string())?;
            let keys = simplify_keyframes(&plan.keyframes, 2.0).map_err(|e| e.to_string())?;
            if keys.len().saturating_mul(4) > 10_000 {
                return Err(
                    "reframe produced too many crop keyframes to apply atomically".to_owned(),
                );
            }
            let width = f64::from(frames[0].width());
            let height = f64::from(frames[0].height());
            let paths = [
                PropertyPath::from_str("transform.crop.left").map_err(|e| e.to_string())?,
                PropertyPath::from_str("transform.crop.top").map_err(|e| e.to_string())?,
                PropertyPath::from_str("transform.crop.right").map_err(|e| e.to_string())?,
                PropertyPath::from_str("transform.crop.bottom").map_err(|e| e.to_string())?,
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
                        clip: Id(id),
                        path,
                        time: key.time,
                        value: value.into(),
                        interpolation: Interpolation::Linear,
                    });
                }
            }
            store
                .apply(Operation::Batch { ops }, None)
                .map_err(|e| e.to_string())?;
            store.save().map_err(|e| e.to_string())?;
            format!(
                "reframe: {} crop keyframes at aspect {:.4}",
                keys.len(),
                aspect
            )
        }
        SmartCommand::Slowmo { clip: id } => {
            let c = clip(&store, id)?;
            let rate = Rational::new(1, 2).map_err(|e| e.to_string())?;
            store
                .apply(
                    Operation::Batch {
                        ops: vec![
                            Operation::SetSpeed { clip: Id(id), rate },
                            Operation::SetSmartProcessing {
                                clip: Id(id),
                                stabilization: c.stabilization,
                                deflicker: c.deflicker,
                                slowmo: true,
                                cutout: c.cutout,
                            },
                        ],
                    },
                    None,
                )
                .map_err(|e| e.to_string())?;
            store.save().map_err(|e| e.to_string())?;
            "slowmo: optical-flow interpolation enabled".to_owned()
        }
        SmartCommand::Colormatch {
            clip: id,
            reference,
        } => {
            let c = clip(&store, id)?;
            let source = clip_first_frame(&store, &c)?;
            let target = video_frame(&store, reference)?;
            let params = reinhard_params(&source, &target, 4.0).map_err(|e| e.to_string())?;
            let mut adjustments = c.adjustments;
            adjustments.brightness = (params.dst_mean[0] - params.src_mean[0]).clamp(-50.0, 50.0);
            adjustments.contrast = ((params.scale[0] - 1.0) * 100.0).clamp(-100.0, 100.0);
            adjustments.tint = (params.dst_mean[1] - params.src_mean[1]).clamp(-100.0, 100.0);
            adjustments.temperature =
                (params.dst_mean[2] - params.src_mean[2]).clamp(-100.0, 100.0);
            store
                .apply(
                    Operation::SetAdjustment {
                        clip: Id(id),
                        adjustments,
                    },
                    None,
                )
                .map_err(|e| e.to_string())?;
            store.save().map_err(|e| e.to_string())?;
            "colormatch: applied Lab mean and contrast adjustment".to_owned()
        }
        SmartCommand::Track {
            clip: target_id,
            overlay: overlay_id,
            region,
            start,
        } => {
            if !start.is_finite()
                || start < 0.0
                || start * TICKS_PER_SECOND as f64 > i64::MAX as f64
            {
                return Err("--start must be finite, non-negative seconds in range".to_owned());
            }
            let region = region
                .split(',')
                .map(str::parse::<f64>)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| "--region must be x,y,width,height in canvas pixels".to_owned())?;
            let [x, y, w, h] = <[f64; 4]>::try_from(region)
                .map_err(|_| "--region must contain exactly four numbers".to_owned())?;
            let target = clip(&store, target_id)?;
            let reframe_core::clip::ClipKind::Media { asset } = target.kind else {
                return Err(format!("clip {target_id} is not a video media clip"));
            };
            let path = media_path(&store, asset.0, AssetKind::Video)?;
            let start = Ticks((start * TICKS_PER_SECOND as f64).round() as i64);
            let plan = plan_attach_track(&TrackRequest {
                project: store.project(),
                media: &path,
                target: Id(target_id),
                overlay: Id(overlay_id),
                region: [x, y, w, h],
                start,
            })
            .map_err(|e| e.to_string())?;
            let count = plan.keys.len();
            let lost = plan.lost_at;
            store
                .apply(
                    Operation::AttachTrack {
                        clip: Id(overlay_id),
                        keys: plan.keys,
                    },
                    None,
                )
                .map_err(|e| e.to_string())?;
            store.save().map_err(|e| e.to_string())?;
            match lost {
                Some(time) => format!(
                    "track: {count} keyframes, lost at {:.3}s; track truncated",
                    time.0 as f64 / TICKS_PER_SECOND as f64
                ),
                None => format!("track: {count} keyframes"),
            }
        }
        SmartCommand::Transcribe {
            asset,
            models_dir,
            language,
        } => transcribe(&mut store, asset, &models_dir, language)?,
    };
    println!("{summary}");
    Ok(())
}

fn transcribe(
    store: &mut ProjectStore,
    asset_id: u64,
    models_dir: &Path,
    language: Option<String>,
) -> Result<String, String> {
    let asset = store
        .project()
        .asset(Id(asset_id))
        .ok_or_else(|| format!("unknown asset {asset_id}"))?;
    if !matches!(asset.kind, AssetKind::Video | AssetKind::Audio) {
        return Err(format!("asset {asset_id} has no audio stream"));
    }
    let path = store
        .resolve_media(&asset.path)
        .map_err(|e| store_error(store.folder(), e))?
        .ok_or_else(|| format!("missing media for asset {asset_id}: {}", asset.path))?;
    let manifest = Manifest::builtin().map_err(|e| e.to_string())?;
    let whisper_path = store_models_path(models_dir, "whisper-tiny-q5_1", &manifest)?;
    let vad_path = store_models_path(models_dir, "silero-vad-ggml", &manifest)?;
    let whisper = WhisperTranscriber::load(whisper_path).map_err(|e| e.to_string())?;
    let vad = SileroVad::load(vad_path).map_err(|e| e.to_string())?;
    let duration = reframe_media::probe(&path)
        .map_err(|e| e.to_string())?
        .duration;
    let audio = reframe_media::decode_audio(&path, Ticks::ZERO..duration, MODEL_RATE, 1)
        .map_err(|e| e.to_string())?;
    let mono = to_mono_16k(&audio).map_err(|e| e.to_string())?;
    let total = Ticks::from_samples(MODEL_RATE, mono.len() as i64).map_err(|e| e.to_string())?;
    let gate = GateConfig::default();
    let probs = vad.speech_probabilities(&mono).map_err(|e| e.to_string())?;
    let spans =
        spans_from_probabilities(&probs, mono.len(), &gate.vad).map_err(|e| e.to_string())?;
    let windows = plan_windows(&spans, total, &gate);
    let options = TranscribeOptions {
        language,
        ..TranscribeOptions::default()
    };
    let mut segments = Vec::new();
    for (start, end) in windows {
        let from = (i128::from(start.0) * i128::from(MODEL_RATE)
            / i128::from(reframe_core::TICKS_PER_SECOND)) as usize;
        let to = (i128::from(end.0) * i128::from(MODEL_RATE)
            / i128::from(reframe_core::TICKS_PER_SECOND)) as usize;
        if from >= mono.len() || to <= from {
            continue;
        }
        let mut part = whisper
            .transcribe(&mono[from..to.min(mono.len())], &options)
            .map_err(|e| e.to_string())?;
        offset_segments(&mut part, start);
        segments.append(&mut part);
    }
    let cues = to_captions(&segments, None, None);
    if cues.is_empty() {
        return Err("no speech was found in that media".to_owned());
    }
    let count = cues.len();
    store
        .apply(
            Operation::ImportCaptions {
                cues,
                replace: false,
            },
            None,
        )
        .map_err(|e| e.to_string())?;
    store.save().map_err(|e| e.to_string())?;
    Ok(format!("transcribe: added {count} caption cues"))
}

fn store_models_path(
    directory: &Path,
    id: &str,
    manifest: &Manifest,
) -> Result<std::path::PathBuf, String> {
    let file = manifest
        .get(id)
        .map(|entry| entry.file.as_str())
        .unwrap_or(id);
    let store = ModelStore::open(directory).map_err(|e| e.to_string())?;
    store.path(id).map_err(|error| match error {
        NeuralError::NotInstalled(_) => format!(
            "model {id:?} is not installed; place {file} in {} (Reframe never downloads models)",
            directory.display()
        ),
        other => other.to_string(),
    })
}
