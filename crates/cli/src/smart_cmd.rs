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
    clip::{Clip, ClipKind, Deflicker, Stabilization, StabilizeSample},
    keyframe::Interpolation,
    property::PropertyPath,
    rational::Rational,
    store::{ProjectStore, StoreError},
    time::Ticks,
};
use reframe_frame::{Audio, Frame};
use reframe_media::{AudioDecoder, DecodeOptions, VideoDecoder};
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

fn video_frames(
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
    let end = decoder.duration();
    if end.0 <= 0 {
        return Err(format!("clip {:?} has no video frames", c.id));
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
            let c = Clip {
                id: Id(0),
                kind: ClipKind::Media { asset: Id(asset) },
                start: Ticks::ZERO,
                duration: Ticks(1),
                trim_in: Ticks::ZERO,
                speed: Default::default(),
                transform: Default::default(),
                opacity: 1.0,
                blend: Default::default(),
                keyframes: Default::default(),
                effects: Vec::new(),
                mask: None,
                chroma_key: None,
                adjustments: Default::default(),
                filter: None,
                lut: None,
                transition_in: None,
                transition_out: None,
                animation_in: None,
                animation_out: None,
                animation_loop: None,
                audio: Default::default(),
                stabilization: None,
                deflicker: None,
                slowmo: false,
                cutout: false,
            };
            let (frames, rate, _, _) = video_frames(&store, &c)?;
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
            let (frames, _, scale_x, scale_y) = video_frames(&store, &c)?;
            let plan = plan_stabilization(&frames, &StabilizeConfig::default())
                .map_err(|e| e.to_string())?;
            let stabilization = Some(Stabilization {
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
            });
            store
                .apply(
                    Operation::SetSmartProcessing {
                        clip: Id(id),
                        stabilization,
                        deflicker: c.deflicker,
                        slowmo: c.slowmo,
                        cutout: c.cutout,
                    },
                    None,
                )
                .map_err(|e| e.to_string())?;
            store.save().map_err(|e| e.to_string())?;
            format!(
                "stabilize: {} samples, zoom {:.3}",
                plan.corrections.len(),
                plan.zoom
            )
        }
        SmartCommand::Deflicker { clip: id } => {
            let c = clip(&store, id)?;
            let (frames, _, _, _) = video_frames(&store, &c)?;
            let plan =
                plan_deflicker(&frames, &DeflickerConfig::default()).map_err(|e| e.to_string())?;
            let deflicker = Some(Deflicker {
                gains: plan.gains.iter().map(|g| f64::from(*g)).collect(),
            });
            store
                .apply(
                    Operation::SetSmartProcessing {
                        clip: Id(id),
                        stabilization: c.stabilization,
                        deflicker,
                        slowmo: c.slowmo,
                        cutout: c.cutout,
                    },
                    None,
                )
                .map_err(|e| e.to_string())?;
            store.save().map_err(|e| e.to_string())?;
            format!("deflicker: {} gains", plan.gains.len())
        }
        SmartCommand::Reframe { clip: id, aspect } => {
            let c = clip(&store, id)?;
            let (frames, rate, _, _) = video_frames(&store, &c)?;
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
                        value,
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
            let source = video_frame(&store, asset_for_clip(&c)?)?;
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
    };
    println!("{summary}");
    Ok(())
}
