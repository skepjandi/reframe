//! Actions that run the classical analysis in `reframe-ai`: auto-cut to the beat of a song,
//! beat markers, silence removal, and the one-tap clip tools (stabilize, deflicker, slow
//! motion, colour match, auto reframe, cutout and the long-video-to-shorts candidates).
//!
//! Every tool is a *plan* made from a [`SmartContext`] (a snapshot of the project that a worker
//! thread can own) and then applied to the live project as one undoable operation. The window
//! runs the plan on a worker through [`EditorState::start_smart`], with progress and cancel; the
//! direct methods (`stabilize`, `auto_cut`...) plan and apply in one call.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use reframe_ai::beat::{BeatConfig, analyze_beats, beat_markers};
use reframe_ai::colormatch::reinhard_params;
use reframe_ai::deflicker::{DeflickerConfig, frame_luma, plan_from_lumas};
use reframe_ai::motion::{MotionEstimate, Similarity, estimate_path};
use reframe_ai::planner::{
    AutoCutConfig, ShortsConfig, ShortsInput, SilenceConfig, SourceClip, autocut_to_beats,
    remove_silences, shorts_candidates,
};
use reframe_ai::reframe::{ReframeConfig, plan_reframe, simplify_keyframes};
use reframe_ai::scene::{SceneConfig, SceneCut, SceneFinder};
use reframe_ai::stabilize::{StabilizeConfig, plan_from_motion};
use reframe_ai::vad::{VadConfig, detect_silences, detect_speech};
use reframe_core::analysis::{
    self, AnalysisKey, Brightness, CameraPath, Measured, Method, StabilizeSample, Unmeasured,
    content_id,
};
use reframe_core::camera;
use reframe_core::clip::{Deflicker, Stabilization};
use reframe_core::color::Rgba;
use reframe_core::graphic::{Hold, ImageFit, Node, NodeKind, Pin};
use reframe_core::keyframe::Interpolation;
use reframe_core::property::PropertyPath;
use reframe_core::rational::Rational;
use reframe_core::time::TICKS_PER_SECOND;
use reframe_core::{AssetKind, Clip, ClipKind, Id, Operation, Project, Ticks, TrackKind};
use reframe_frame::{Audio, Frame};
use reframe_media::{
    CancelToken, DecodeOptions, ImageSource, MediaError, VideoDecoder, decode_audio, encode_png,
};
use reframe_render::CutoutResolver;
use serde_json::{Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::media::AssetInfo;
use crate::models::CUTOUT_MODEL;
use crate::photo;
use crate::pick::{Finder, FlatRequest, Reader, ThingRequest};
use crate::state::EditorState;

/// Analysis runs on a mono mix at this rate.
const ANALYSIS_RATE: u32 = 22_050;
/// Sound analysis refuses sources longer than this.
const MAX_ANALYSIS_SECS: i64 = 2 * 60 * 60;
/// Decoded analysis pictures held at once (four bytes per pixel). A longer clip is analysed at a
/// smaller size instead of being refused.
const MAX_ANALYSIS_PIXELS: u64 = 1 << 26;
const MAX_ANALYSIS_FRAMES: usize = 1_000_000;
/// The longer side of an analysis picture: what motion estimation gets, and the smallest size at
/// which finding the subject is still meaningful.
const MOTION_SIDE: u32 = 480;
const SMALLEST_SIDE: u32 = 96;
/// How much more than a clip shows is measured on either side, so that a small trim needs nothing.
const MARGIN_SECS: i64 = 2;
/// Brightness over time needs very little picture.
const LUMA_SIDE: u32 = 48;
/// Frames of motion estimated together; long clips stream through in runs of this many.
const MOTION_RUN: usize = 48;

/// How much of a photo its subject may cover for it to be taken apart.
const SUBJECT_SHARE: std::ops::Range<f64> = 0.01..0.85;

const DOWNBEAT_COLOR: Rgba = Rgba::new(255, 196, 0, 255);
const BEAT_COLOR: Rgba = Rgba::new(150, 150, 150, 255);

/// What a tool is asked to do.
#[derive(Debug, Clone, PartialEq)]
pub enum SmartRequest {
    Stabilize {
        clip: Id,
    },
    Deflicker {
        clip: Id,
    },
    /// What a clip asks for and does not have; its project does not change.
    Measure(Box<Unmeasured>),
    AutoReframe {
        clip: Id,
        aspect: f64,
    },
    ColorMatch {
        clip: Id,
        reference: Id,
    },
    BeatMarkers {
        clip: Id,
        beats_per_bar: u32,
    },
    RemoveSilences {
        clip: Id,
    },
    MarkSilences {
        clip: Id,
        min_seconds: f64,
    },
    MarkScenes {
        clip: Id,
    },
    AutoCut {
        music: Id,
        sources: Option<Vec<Id>>,
        config: AutoCutConfig,
    },
    FindShorts {
        asset: Id,
    },
    /// A photo in layers that a camera moves apart.
    LivingPhoto {
        clip: Id,
        preset: String,
    },
    /// Something in a picture of a graphic, chosen by pointing at it.
    Thing(Box<ThingRequest>),
    /// A flat picture of a graphic as text, shapes and what is left.
    Flat(Box<FlatRequest>),
}

/// The edit a tool worked out. `analysed` is the clip as the analysis saw it: the plan is only
/// good while the clip is still that.
#[derive(Debug, Clone, PartialEq)]
pub struct SmartPlan {
    pub ops: Vec<Operation>,
    pub analysed: Option<Clip>,
    /// A clip and the measurement made of its video. It stays good when the clip is edited
    /// meanwhile: the values belong to the video.
    pub measured: Option<(Clip, AnalysisKey)>,
    pub data: Value,
}

/// Everything a tool reads, detached from the session.
pub struct SmartContext {
    pub(crate) project: Arc<Project>,
    pub(crate) root: PathBuf,
    assets: HashMap<Id, AssetInfo>,
    pub(crate) cancel: CancelToken,
    pub(crate) progress: Box<dyn Fn(u64, u64) + Send>,
    cutout: Option<Arc<dyn CutoutResolver>>,
    pub(crate) finder: Option<Arc<dyn Finder>>,
    pub(crate) reader: Option<Arc<dyn Reader>>,
}

impl SmartContext {
    pub fn new(
        project: Arc<Project>,
        root: PathBuf,
        assets: HashMap<Id, AssetInfo>,
        cancel: CancelToken,
        progress: Box<dyn Fn(u64, u64) + Send>,
    ) -> SmartContext {
        SmartContext {
            project,
            root,
            assets,
            cancel,
            progress,
            cutout: None,
            finder: None,
            reader: None,
        }
    }

    /// What finds things in a picture, for a tool that needs it.
    pub(crate) fn with_finder(self, finder: Option<Arc<dyn Finder>>) -> SmartContext {
        SmartContext { finder, ..self }
    }

    /// What reads the text in a picture, for a tool that needs it.
    pub(crate) fn with_reader(self, reader: Option<Arc<dyn Reader>>) -> SmartContext {
        SmartContext { reader, ..self }
    }

    /// What finds the subject of a picture, when it is installed.
    pub fn with_cutout(self, cutout: Option<Arc<dyn CutoutResolver>>) -> SmartContext {
        SmartContext { cutout, ..self }
    }

    pub fn plan(&self, request: &SmartRequest) -> Result<SmartPlan> {
        match request {
            SmartRequest::Stabilize { clip } => self.measure(self.clip(*clip)?, Method::Stabilize),
            SmartRequest::Deflicker { clip } => self.measure(self.clip(*clip)?, Method::Deflicker),
            SmartRequest::Measure(one) => self.measure(one.clip.clone(), one.method),
            SmartRequest::AutoReframe { clip, aspect } => self.auto_reframe(*clip, *aspect),
            SmartRequest::ColorMatch { clip, reference } => self.color_match(*clip, *reference),
            SmartRequest::BeatMarkers {
                clip,
                beats_per_bar,
            } => self.beat_markers(*clip, *beats_per_bar),
            SmartRequest::RemoveSilences { clip } => self.remove_silences(*clip),
            SmartRequest::MarkSilences { clip, min_seconds } => {
                self.mark_silences(*clip, *min_seconds)
            }
            SmartRequest::MarkScenes { clip } => self.mark_scenes(*clip),
            SmartRequest::AutoCut {
                music,
                sources,
                config,
            } => self.auto_cut(*music, sources.as_deref(), config),
            SmartRequest::FindShorts { asset } => self.find_shorts(*asset),
            SmartRequest::LivingPhoto { clip, preset } => self.living_photo(*clip, preset),
            SmartRequest::Thing(wanted) => self.thing(wanted),
            SmartRequest::Flat(wanted) => self.flat(wanted),
        }
    }

    pub(crate) fn check_cancelled(&self) -> Result<()> {
        if self.cancel.is_cancelled() {
            return Err(AppError::Media(MediaError::Cancelled));
        }
        Ok(())
    }

    fn clip(&self, id: Id) -> Result<Clip> {
        self.project
            .timeline
            .clip(id)
            .cloned()
            .ok_or_else(|| AppError::missing(format!("clip {id} does not exist")))
    }

    pub(crate) fn info(&self, asset: Id) -> Result<&AssetInfo> {
        self.assets
            .get(&asset)
            .ok_or_else(|| AppError::missing(format!("asset {asset} does not exist")))
    }

    pub(crate) fn media_path(&self, asset: Id) -> Result<PathBuf> {
        let info = self.info(asset)?;
        if info.missing {
            return Err(AppError::state(format!("{} is missing", info.name)));
        }
        Ok(self.root.join(&info.path))
    }

    /// Decodes `range` of an asset's sound as mono analysis audio.
    fn audio(&self, asset: Id, range: std::ops::Range<Ticks>) -> Result<Audio> {
        let info = self.info(asset)?;
        if !info.has_audio && info.kind != AssetKind::Audio {
            return Err(AppError::invalid(format!("{} has no sound", info.name)));
        }
        if range.end.0 - range.start.0 > MAX_ANALYSIS_SECS * TICKS_PER_SECOND {
            return Err(AppError::invalid(
                "sound longer than two hours cannot be analysed",
            ));
        }
        Ok(decode_audio(
            self.media_path(asset)?,
            range,
            ANALYSIS_RATE,
            1,
        )?)
    }

    fn video(&self, asset: Id) -> Result<&AssetInfo> {
        let info = self.info(asset)?;
        if info.kind != AssetKind::Video {
            return Err(AppError::invalid(format!("{} is not a video", info.name)));
        }
        Ok(info)
    }

    /// Runs `each` over the pictures at `times`, downscaled to `side` on the longer side.
    /// Returns the factors that turn analysis pixels back into source pixels.
    fn decode(
        &self,
        asset: Id,
        side: u32,
        count: usize,
        time: impl Fn(usize) -> Result<Ticks>,
        each: &mut dyn FnMut(Frame) -> Result<()>,
    ) -> Result<(f64, f64)> {
        if count == 0 {
            return Err(AppError::state("there are no visible frames to analyse"));
        }
        if count > MAX_ANALYSIS_FRAMES {
            return Err(AppError::state("that is too long to analyse"));
        }
        let mut decoder = VideoDecoder::open(
            self.media_path(asset)?,
            DecodeOptions {
                max_dimension: Some(side),
                ..DecodeOptions::default()
            },
        )?;
        for i in 0..count {
            self.check_cancelled()?;
            each(decoder.frame_at(time(i)?)?)?;
            (self.progress)(i as u64 + 1, count as u64);
        }
        let (width, height) = decoder.output_size();
        Ok((
            f64::from(decoder.info().width) / f64::from(width),
            f64::from(decoder.info().height) / f64::from(height),
        ))
    }

    /// The largest analysis side (at most `MOTION_SIDE`) at which `count` pictures of `asset`
    /// fit in memory.
    fn affordable_side(&self, asset: Id, count: usize) -> Result<u32> {
        let info = self.video(asset)?;
        let (long, short) = (
            f64::from(info.width.max(info.height).max(1)),
            f64::from(info.width.min(info.height).max(1)),
        );
        let per_frame = MAX_ANALYSIS_PIXELS as f64 / count.max(1) as f64;
        let side = (per_frame * long / short).sqrt().floor() as u32;
        if side < SMALLEST_SIDE {
            return Err(AppError::state(
                "that clip is too long to analyse in one go; split it into shorter clips",
            ));
        }
        Ok(side.min(MOTION_SIDE))
    }

    /// How many project frames `clip` shows, and the source time of each: one per clip-relative
    /// timeline frame, through the clip's time map (trim, speed and reverse included).
    fn clip_times(
        &self,
        clip: &Clip,
    ) -> Result<(Id, usize, impl Fn(usize) -> Result<Ticks> + use<>)> {
        let ClipKind::Media { asset } = clip.kind else {
            return Err(AppError::invalid("that clip has no video to analyse"));
        };
        self.video(asset)?;
        let step = self.project.canvas.frame_rate.ticks_per_frame().0;
        let count = usize::try_from((clip.duration.0 + step - 1) / step)
            .map_err(|_| AppError::invalid("that clip has too many frames to analyse"))?;
        let map = clip
            .time_map()
            .map_err(|error| AppError::invalid(error.to_string()))?;
        let clip = clip.clone();
        let time = move |i: usize| {
            let rel = i64::try_from(i)
                .ok()
                .and_then(|i| i.checked_mul(step))
                .ok_or_else(|| AppError::invalid("frame timestamp overflow"))?;
            clip.shown_source_time(&map, Ticks(rel))
                .map_err(|error| AppError::invalid(error.to_string()))
        };
        Ok((asset, count, time))
    }

    /// Measures what `clip` shows of its video, unless a stored measurement already covers it.
    /// The clip's setting then names the result.
    fn measure(&self, clip: Clip, method: Method) -> Result<SmartPlan> {
        let ClipKind::Media { asset } = clip.kind else {
            return Err(AppError::invalid("that clip has no video to analyse"));
        };
        let info = self.video(asset)?;
        let path = self.media_path(asset)?;
        let content = content_id(&path).map_err(|e| AppError::io(info.name.clone(), e))?;
        let shown = clip
            .source_range()
            .map_err(|error| AppError::invalid(error.to_string()))?;
        let stored = analysis::find(&self.root, method, content, shown);
        let key = match stored {
            Some(key) => key,
            None => {
                let margin = |at: Ticks, by: i64| at.0.saturating_add(by * TICKS_PER_SECOND);
                let end = Ticks(margin(shown.1, MARGIN_SECS).min(info.duration.0.max(shown.1.0)));
                let key = AnalysisKey {
                    method,
                    version: method.version(),
                    content,
                    from: Ticks(margin(shown.0, -MARGIN_SECS).max(0)),
                    to: end,
                    step: self.picture_step(&clip, info),
                };
                match method {
                    Method::Stabilize => self.save(&key, &self.camera_path(asset, &key)?)?,
                    Method::Deflicker => self.save(&key, &self.brightness(asset, &key)?)?,
                }
                key
            }
        };
        Ok(SmartPlan {
            ops: Vec::new(),
            analysed: None,
            measured: Some((clip, key)),
            data: json!({ "pictures": self.times(&key)?.0 }),
        })
    }

    fn save<T: Measured>(&self, key: &AnalysisKey, values: &T) -> Result<()> {
        analysis::store(&self.root, key, values).map_err(|e| AppError::io("saving the analysis", e))
    }

    /// The time between two pictures worth measuring: the video's own, or the longer one between
    /// two that a faster clip shows.
    fn picture_step(&self, clip: &Clip, info: &AssetInfo) -> Ticks {
        let project = self.project.canvas.frame_rate.ticks_per_frame().0;
        let source = info.facts.as_ref().and_then(|facts| facts.frame_rate);
        let source = source.map_or(project, |rate| rate.ticks_per_frame().0);
        let steady = clip.speed.curve.is_none();
        let shown = steady.then(|| clip.speed.rate.mul_ticks_floor(Ticks(project)).ok());
        Ticks(
            shown
                .flatten()
                .map_or(source, |shown| shown.0.max(source))
                .max(1),
        )
    }

    /// Follows the camera and plans the correction of every picture.
    fn camera_path(&self, asset: Id, key: &AnalysisKey) -> Result<CameraPath> {
        let (count, time) = self.times(key)?;
        let config = StabilizeConfig::default();
        let mut run: Vec<Frame> = Vec::with_capacity(MOTION_RUN + 1);
        let mut motion: Vec<MotionEstimate> = Vec::with_capacity(count);
        let mut size = (0, 0);
        let mut seen = 0usize;
        // Runs overlap by one frame, so the motion across a seam is estimated like any other.
        let (scale_x, scale_y) = self.decode(asset, MOTION_SIDE, count, &time, &mut |frame| {
            size = (frame.width(), frame.height());
            run.push(frame);
            seen += 1;
            if run.len() > MOTION_RUN || seen == count {
                let estimates = estimate_path(&run, &config.motion)?;
                let known = usize::from(!motion.is_empty());
                motion.extend(estimates.into_iter().skip(known));
                run.drain(..run.len() - 1);
            }
            Ok(())
        })?;
        let plan = plan_from_motion(&motion, size.0, size.1, &config)?;
        let centre_x = f64::from(plan.width) / 2.0;
        let centre_y = f64::from(plan.height) / 2.0;
        let sample = |m: &Similarity| {
            let (dx, dy) = m.offset_at(centre_x, centre_y);
            StabilizeSample {
                translate_x: dx * scale_x,
                translate_y: dy * scale_y,
                rotation: m.angle(),
                scale: m.scale(),
            }
        };
        Ok(CameraPath {
            samples: plan.corrections.iter().map(sample).collect(),
            zoom: plan.zoom,
        })
    }

    /// Finds the gain that evens out the brightness of every picture.
    fn brightness(&self, asset: Id, key: &AnalysisKey) -> Result<Brightness> {
        let (count, time) = self.times(key)?;
        let mut lumas = Vec::with_capacity(count);
        self.decode(asset, LUMA_SIDE, count, &time, &mut |frame| {
            lumas.push(frame_luma(&frame));
            Ok(())
        })?;
        let plan = plan_from_lumas(&lumas, &DeflickerConfig::default())?;
        Ok(Brightness {
            gains: plan.gains.iter().map(|gain| f64::from(*gain)).collect(),
        })
    }

    fn times(&self, key: &AnalysisKey) -> Result<(usize, impl Fn(usize) -> Result<Ticks> + use<>)> {
        let (count, time) = analysis::times((key.from, key.to), key.step)
            .ok_or_else(|| AppError::state("that is too long to analyse"))?;
        Ok((count, move |index| Ok(time(index))))
    }

    /// The first picture of a video, or a still.
    pub(crate) fn first_frame(&self, asset: Id) -> Result<Frame> {
        let info = self.info(asset)?;
        let path = self.media_path(asset)?;
        match info.kind {
            AssetKind::Video => {
                Ok(VideoDecoder::open(path, DecodeOptions::default())?.frame_at(Ticks::ZERO)?)
            }
            AssetKind::Image => Ok(Frame::clone(ImageSource::open(path)?.frame_at(Ticks::ZERO))),
            AssetKind::Audio | AssetKind::Lut | AssetKind::Font => Err(AppError::invalid(format!(
                "{} is not a video or picture",
                info.name
            ))),
        }
    }

    /// Matches the clip's colour to the reference's first picture (Reinhard Lab transfer).
    fn color_match(&self, id: Id, reference: Id) -> Result<SmartPlan> {
        let clip = self.clip(id)?;
        let target = self.first_frame(reference)?;
        let ClipKind::Media { asset } = clip.kind else {
            return Err(AppError::invalid("that clip has no picture to match"));
        };
        let source = if self.info(asset)?.kind == AssetKind::Image {
            self.first_frame(asset)?
        } else {
            let (asset, _, time) = self.clip_times(&clip)?;
            let mut first = None;
            self.decode(asset, MOTION_SIDE, 1, time, &mut |frame| {
                first = Some(frame);
                Ok(())
            })?;
            first.ok_or_else(|| AppError::state("that clip has no visible frame"))?
        };
        let params = reinhard_params(&source, &target, 4.0)?;
        let mut adjustments = clip.adjustments.clone();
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
        Ok(SmartPlan {
            ops: vec![Operation::SetAdjustment {
                clip: id,
                adjustments,
            }],
            analysed: Some(clip),
            measured: None,
            data,
        })
    }

    /// Moves the camera over a photo. When its subject can be found, that and what is behind it
    /// become layers of their own, and what is behind moves less.
    fn living_photo(&self, id: Id, preset: &str) -> Result<SmartPlan> {
        if !camera::PRESETS.contains(&preset) {
            let what = format!("there is no camera preset {preset:?}");
            return Err(AppError::missing(what));
        }
        let clip = self.clip(id)?;
        let asset = match clip.kind {
            ClipKind::Media { asset } if self.info(asset)?.kind == AssetKind::Image => asset,
            _ => return Err(AppError::invalid("that clip is not a photo")),
        };
        let plan = |ops, data| SmartPlan {
            ops,
            analysed: Some(clip.clone()),
            measured: None,
            data,
        };
        let simple = |why: &str| {
            let data = json!({ "layers": 1, "why": why });
            plan(vec![camera::set(&clip, preset)], data)
        };
        let Some(cutout) = &self.cutout else {
            let mut simple = simple("the model that finds the subject is not installed");
            simple.data["model"] = CUTOUT_MODEL.into();
            return Ok(simple);
        };
        let picture = self.first_frame(asset)?;
        (self.progress)(1, 4);
        let alpha = cutout.matte(id.0, &picture)?;
        self.check_cancelled()?;
        if !SUBJECT_SHARE.contains(&photo::share(&alpha)) {
            return Ok(simple("there is no clear subject in it"));
        }
        (self.progress)(2, 4);
        let behind = self.picture_file(asset, "background", &photo::behind(&picture, &alpha)?)?;
        self.check_cancelled()?;
        (self.progress)(3, 4);
        let front = self.picture_file(asset, "subject", &photo::subject(&picture, &alpha)?)?;

        // The numbers that new things get are only known by doing it.
        let mut trial = Project::clone(&self.project);
        let mut ops = Vec::new();
        let mut run = |op: Operation| -> Result<Option<Id>> {
            ops.push(op.clone());
            Ok(reframe_core::apply(&mut trial, op)?
                .created
                .first()
                .copied())
        };
        let import = |path| Operation::ImportAsset {
            kind: AssetKind::Image,
            path,
            made: None,
        };
        let new = || AppError::state("the layers could not be added");
        let behind = run(import(behind))?.ok_or_else(new)?;
        let front = run(import(front))?.ok_or_else(new)?;
        let node = run(Operation::ConvertToGraphic { clip: id })?.ok_or_else(new)?;
        let changes = json!({ "name": "Background", "depth": 0.5, "kind": { "asset": behind } });
        run(Operation::UpdateNode {
            clip: id,
            node,
            changes: changes.as_object().cloned().unwrap_or_default(),
        })?;
        let [w, h] = [self.project.canvas.width, self.project.canvas.height].map(f64::from);
        let subject = Node {
            name: "Subject".to_owned(),
            pin: Pin {
                x: Hold::Stretch,
                y: Hold::Stretch,
            },
            ..Node::new(NodeKind::Image {
                asset: front,
                fit: ImageFit::Contain,
                corner_radius: 0.0,
            })
        };
        run(Operation::AddNode {
            clip: id,
            parent: None,
            index: None,
            node: Box::new(subject.at(0.0, 0.0, w, h)),
        })?;
        run(camera::set(&clip, preset))?;
        (self.progress)(4, 4);
        Ok(plan(ops, json!({ "layers": 2 })))
    }

    /// Writes a picture made from an asset beside it, and returns its path in the project.
    pub(crate) fn picture_file(&self, asset: Id, part: &str, picture: &Frame) -> Result<String> {
        let name = &self.info(asset)?.name;
        let stem = Path::new(name).file_stem().unwrap_or(name.as_ref());
        let stem: String = stem
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .take(40)
            .collect();
        let bytes = encode_png(picture)?;
        let failed = |e| AppError::io(format!("{stem}-{part}.png"), e);
        std::fs::create_dir_all(self.root.join("media")).map_err(failed)?;
        for number in 1.. {
            let path = format!("media/{stem}-{part}-{number}.png");
            match std::fs::File::create_new(self.root.join(&path)) {
                Ok(mut file) => {
                    file.write_all(&bytes).map_err(failed)?;
                    return Ok(path);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(failed(e)),
            }
        }
        Err(AppError::state("there is no free name for the picture"))
    }

    /// Follows the clip's subject into a new aspect ratio with smoothed crop keyframes.
    fn auto_reframe(&self, id: Id, aspect: f64) -> Result<SmartPlan> {
        let clip = self.clip(id)?;
        let (asset, count, time) = self.clip_times(&clip)?;
        let side = self.affordable_side(asset, count)?;
        let mut frames = Vec::with_capacity(count);
        self.decode(asset, side, count, time, &mut |frame| {
            frames.push(frame);
            Ok(())
        })?;
        let config = ReframeConfig {
            target_aspect: aspect,
            ..ReframeConfig::default()
        };
        let plan = plan_reframe(&frames, self.project.canvas.frame_rate, None, &config)?;
        // The tolerance is in analysis pixels; keep it the same fraction of the picture.
        let tolerance = 2.0 * f64::from(side) / 640.0;
        let keys = simplify_keyframes(&plan.keyframes, tolerance as f32)?;
        if keys.len().saturating_mul(4) > reframe_core::op::MAX_BATCH - 4 {
            return Err(AppError::state(
                "the crop path has too many keyframes to apply atomically",
            ));
        }
        let first = frames
            .first()
            .ok_or_else(|| AppError::state("that clip has no visible frame"))?;
        let (width, height) = (f64::from(first.width()), f64::from(first.height()));
        let paths = [
            PropertyPath::CropLeft,
            PropertyPath::CropTop,
            PropertyPath::CropRight,
            PropertyPath::CropBottom,
        ];
        let mut ops = Vec::with_capacity(keys.len() * 4);
        for path in &paths {
            for key in clip.keyframes.get(path).map_or(&[][..], |t| t.keys()) {
                ops.push(Operation::RemoveKeyframe {
                    clip: id,
                    path: path.clone(),
                    time: key.time,
                });
            }
        }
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
                    clip: id,
                    path,
                    time: key.time,
                    value: value.clamp(0.0, 0.99).into(),
                    interpolation: Interpolation::Linear,
                });
            }
        }
        Ok(SmartPlan {
            ops,
            analysed: Some(clip),
            measured: None,
            data: json!({ "keyframes": keys.len(), "aspect": aspect }),
        })
    }

    /// Cuts the picture assets `sources` (default: every video and image in the media pool) into
    /// shots that change on the beat of `music`, replaces the main track with them and puts the
    /// music on a new audio track.
    fn auto_cut(
        &self,
        music: Id,
        sources: Option<&[Id]>,
        config: &AutoCutConfig,
    ) -> Result<SmartPlan> {
        let info = self.info(music)?;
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
        let usable = |id: &Id| {
            self.assets.get(id).is_some_and(|i| {
                !i.missing
                    && i.error.is_none()
                    && matches!(i.kind, AssetKind::Video | AssetKind::Image)
            })
        };
        let used: Vec<Id> = match sources {
            Some(ids) => ids.iter().copied().filter(usable).collect(),
            None => self
                .project
                .assets
                .iter()
                .map(|a| a.id)
                .filter(usable)
                .collect(),
        };
        if used.is_empty() {
            return Err(AppError::state("there are no videos or images to cut"));
        }
        let clips = used
            .iter()
            .map(|id| {
                Ok(SourceClip {
                    duration: self.info(*id)?.default_duration(),
                    scene_cuts: Vec::new(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let audio = self.audio(music, Ticks::ZERO..total)?;
        self.check_cancelled()?;
        let analysis = analyze_beats(&audio, &BeatConfig::default())?;
        let shots = autocut_to_beats(&clips, &analysis.beats, total, config)?;
        if shots.is_empty() {
            return Err(AppError::state("the sources are too short to cut"));
        }
        let timeline = &self.project.timeline;
        let mut ops: Vec<Operation> = timeline
            .main
            .clips
            .iter()
            .map(|c| Operation::DeleteClip {
                clip: c.id,
                ripple: false,
            })
            .collect();
        let music_track = Id(self.project.next_id());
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
        for shot in &shots {
            ops.push(Operation::AddClip {
                track: timeline.main.id,
                kind: ClipKind::Media {
                    asset: used[shot.clip],
                },
                start: shot.timeline.start,
                duration: shot.timeline.duration(),
                trim_in: shot.source.start,
            });
        }
        Ok(SmartPlan {
            ops,
            analysed: None,
            measured: None,
            data: json!({
                "shots": shots.len(),
                "bpm": analysis.bpm,
                "on_beat": shots.iter().filter(|s| s.on_beat).count(),
            }),
        })
    }

    /// A marker on every beat of the clip's sound (the downbeats carry the bar position as their
    /// label). Works for clips of any constant speed; reversed clips are not supported.
    fn beat_markers(&self, id: Id, beats_per_bar: u32) -> Result<SmartPlan> {
        let (clip, audio) = self.clip_sound(id)?;
        let analysis = analyze_beats(&audio, &BeatConfig::default())?;
        let markers = beat_markers(&analysis, beats_per_bar);
        let end = clip.end()?;
        let ops: Vec<Operation> = markers
            .iter()
            .filter_map(|m| {
                let at = sound_on_timeline(&clip, m.time)?;
                (at < end).then(|| Operation::AddMarker {
                    time: at,
                    label: (m.beat_in_bar + 1).to_string(),
                    color: if m.is_downbeat {
                        DOWNBEAT_COLOR
                    } else {
                        BEAT_COLOR
                    },
                    follow: true,
                })
            })
            .collect();
        if ops.is_empty() {
            return Err(AppError::state("no beats were found in that clip"));
        }
        let data = json!({ "markers": ops.len(), "bpm": analysis.bpm });
        Ok(SmartPlan {
            ops,
            analysed: Some(clip),
            measured: None,
            data,
        })
    }

    /// What a clip lets hear, at its source's speed. [`sound_on_timeline`] places a moment of it.
    fn clip_sound(&self, id: Id) -> Result<(Clip, Audio)> {
        let clip = self.clip(id)?;
        let ClipKind::Media { asset } = clip.kind else {
            return Err(AppError::invalid(
                "only a clip of a video or sound has sound",
            ));
        };
        if clip.speed.reverse || clip.speed.curve.is_some() {
            return Err(AppError::invalid(
                "a reversed or speed-ramped clip cannot be listened to",
            ));
        }
        let span = Ticks((clip.duration.0 as f64 * clip.speed.rate.to_f64()).round() as i64);
        let audio = self.audio(asset, clip.trim_in..clip.trim_in.checked_add(span)?)?;
        self.check_cancelled()?;
        Ok((clip, audio))
    }

    /// Marks where each silent stretch of a clip starts and ends. Cuts nothing.
    fn mark_silences(&self, id: Id, min_seconds: f64) -> Result<SmartPlan> {
        let (clip, audio) = self.clip_sound(id)?;
        let config = VadConfig {
            min_pause_secs: min_seconds,
            ..VadConfig::default()
        };
        let gaps = detect_silences(&audio, &config, min_seconds)?;
        let ops: Vec<Operation> = gaps
            .iter()
            .flat_map(|gap| [(gap.start, "Silence start"), (gap.end, "Silence end")])
            .filter_map(|(time, label)| {
                Some(Operation::AddMarker {
                    time: sound_on_timeline(&clip, time)?,
                    label: label.to_owned(),
                    color: Rgba::GREEN,
                    follow: true,
                })
            })
            .collect();
        Ok(SmartPlan {
            data: json!({ "markers": ops.len() }),
            ops,
            analysed: Some(clip),
            measured: None,
        })
    }

    /// Marks every scene change that a clip shows.
    fn mark_scenes(&self, id: Id) -> Result<SmartPlan> {
        let clip = self.clip(id)?;
        let (asset, count, time) = self.clip_times(&clip)?;
        let ops = self
            .scene_cuts(asset, count, time)?
            .iter()
            .map(|cut| {
                Ok(Operation::AddMarker {
                    time: clip.start.checked_add(cut.time)?,
                    label: "Scene cut".to_owned(),
                    color: Rgba::GREEN,
                    follow: true,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(SmartPlan {
            data: json!({ "markers": ops.len() }),
            ops,
            analysed: Some(clip),
            measured: None,
        })
    }

    /// Cuts the silent stretches out of a clip and closes the gaps they leave inside it. The
    /// parts that stay keep everything the clip had: looks, sound settings and keyframes.
    /// Speed-changed clips are not supported.
    fn remove_silences(&self, id: Id) -> Result<SmartPlan> {
        let clip = self.clip(id)?;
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
        let audio = self.audio(
            asset,
            clip.trim_in..clip.trim_in.checked_add(clip.duration)?,
        )?;
        self.check_cancelled()?;
        let speech = detect_speech(&audio, &VadConfig::default())?;
        let plan = remove_silences(&speech, clip.duration, &SilenceConfig::default())?;
        if plan.keeps.is_empty() {
            return Err(AppError::state("no speech was found in that clip"));
        }
        let keeps: Vec<(Ticks, Ticks)> = plan
            .keeps
            .iter()
            .map(|keep| (keep.range.start, keep.range.end))
            .collect();
        Ok(SmartPlan {
            ops: keep_only(&self.project, &clip, &keeps)?,
            data: json!({ "keeps": keeps.len(), "removed": plan.removed.0 }),
            analysed: Some(clip),
            measured: None,
        })
    }

    /// The scene changes among the pictures of `asset` at `time(0..count)`, as frames and times
    /// counted from the first of them.
    fn scene_cuts(
        &self,
        asset: Id,
        count: usize,
        time: impl Fn(usize) -> Result<Ticks>,
    ) -> Result<Vec<SceneCut>> {
        let scene = SceneConfig::default();
        let rate = self.project.canvas.frame_rate;
        // Scene detection shrinks its pictures to this size anyway.
        let side = scene.analysis_side as u32;
        let mut finder = SceneFinder::new(scene)?;
        let mut changes = Vec::new();
        self.decode(asset, side, count, time, &mut |frame| {
            changes.extend(finder.push(&frame)?);
            Ok(())
        })?;
        changes.extend(finder.finish());
        let cuts = changes.into_iter().map(|change| {
            Ok(SceneCut {
                frame: change.frame,
                time: rate.frame_start(change.frame as i64)?,
                confidence: change.confidence,
                kind: change.kind,
            })
        });
        cuts.collect()
    }

    /// Ranks windows of a long video as shorts candidates (speech density, scene pacing, hook
    /// and clean edges). Changes nothing: the user accepts one with [`EditorState::add_short`].
    fn find_shorts(&self, asset: Id) -> Result<SmartPlan> {
        let info = self.video(asset)?;
        let duration = info.duration;
        if duration <= Ticks::ZERO {
            return Err(AppError::state(format!("{} has no length", info.name)));
        }
        let config = ShortsConfig::default();
        if duration.as_secs_f64() < config.min_secs {
            return Err(AppError::invalid(format!(
                "{} is shorter than {} seconds, so it is a short already",
                info.name, config.min_secs
            )));
        }
        let speech = if info.has_audio {
            detect_speech(
                &self.audio(asset, Ticks::ZERO..duration)?,
                &VadConfig::default(),
            )?
        } else {
            Vec::new()
        };
        let step = self.project.canvas.frame_rate.ticks_per_frame().0;
        let count = usize::try_from((duration.0 - 1) / step + 1)
            .map_err(|_| AppError::invalid("that video has too many frames to analyse"))?;
        let cuts = self.scene_cuts(asset, count, |i| Ok(Ticks(i as i64 * step)))?;
        let input = ShortsInput {
            duration,
            speech: &speech,
            scenes: &cuts,
            beats: None,
            words: &[],
        };
        let list: Vec<_> = shorts_candidates(&input, &config)?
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
        Ok(SmartPlan {
            ops: Vec::new(),
            analysed: None,
            measured: None,
            data: json!({ "asset": asset.0, "candidates": list }),
        })
    }
}

/// When a moment of [`SmartContext::clip_sound`] is heard; `None` past the end of time.
fn sound_on_timeline(clip: &Clip, time: Ticks) -> Option<Ticks> {
    let offset = (time.0 as f64 / clip.speed.rate.to_f64()).round() as i64;
    clip.start.checked_add(Ticks(offset)).ok()
}

/// The operations that leave only the clip-relative spans `keeps` of `clip`, packed together from
/// the clip's start. Splitting (rather than placing new clips) keeps everything set on the clip.
fn keep_only(project: &Project, clip: &Clip, keeps: &[(Ticks, Ticks)]) -> Result<Vec<Operation>> {
    let location = project
        .timeline
        .find_clip(clip.id)
        .ok_or_else(|| AppError::missing(format!("clip {} does not exist", clip.id)))?;
    let main = &project.timeline.main;
    let on_main = |id: Id| main.clips.iter().any(|clip| clip.id == id);
    // A clip linked to one on the main track goes where that one goes.
    let packed = on_main(clip.id) || project.linked_with(clip.id).into_iter().any(on_main);
    let packs_itself = packed && project.timeline.magnet;
    // Splits allocate ids for the right halves and their effects, so run them on a copy and read
    // the ids back.
    let mut scratch = project.clone();
    scratch.timeline.magnet = false;
    let mut ops = Vec::new();
    let mut run = |project: &mut Project, op: Operation| -> Result<Vec<Id>> {
        let created = reframe_core::apply(project, op.clone())?.created;
        ops.push(op);
        Ok(created)
    };
    let mut pieces = vec![(clip.id, Ticks::ZERO)];
    let edges = keeps.iter().flat_map(|(start, end)| [*start, *end]);
    for edge in edges {
        let (last, last_start) = pieces[pieces.len() - 1];
        if edge <= last_start || edge >= clip.duration {
            continue;
        }
        let at = clip.start.checked_add(edge)?;
        let created = run(&mut scratch, Operation::SplitClip { clip: last, at })?;
        let right = created
            .into_iter()
            .find(|id| scratch.timeline.clip(*id).is_some())
            .ok_or_else(|| AppError::state("the clip could not be split"))?;
        pieces.push((right, edge));
    }
    let kept = |start: Ticks| keeps.iter().any(|(a, b)| *a <= start && start < *b);
    for (id, _) in pieces.iter().filter(|(_, start)| !kept(*start)) {
        let op = Operation::DeleteClip {
            clip: *id,
            ripple: false,
        };
        run(&mut scratch, op)?;
    }
    if !packs_itself {
        let mut at = clip.start;
        for (id, _) in pieces.iter().filter(|(_, start)| kept(*start)) {
            let piece = scratch
                .timeline
                .clip(*id)
                .ok_or_else(|| AppError::state("the clip could not be split"))?;
            let (start, duration) = (piece.start, piece.duration);
            if start != at {
                let op = Operation::MoveClip {
                    clip: *id,
                    track: location.track,
                    start: at,
                };
                run(&mut scratch, op)?;
            }
            at = at.checked_add(duration)?;
        }
    }
    Ok(ops)
}

impl EditorState {
    pub(crate) fn media_path(&self, asset: Id) -> Result<PathBuf> {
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

    /// Plans `request` on the calling thread and applies it.
    fn run_smart(&mut self, request: &SmartRequest) -> Result<Outcome> {
        let context = SmartContext::new(
            self.project_arc(),
            self.root(),
            self.assets.all().clone(),
            CancelToken::new(),
            Box::new(|_, _| ()),
        );
        let context = context.with_cutout(self.cutout_of(request)?);
        let context = context.with_finder(self.finder_of(request)?);
        let context = context.with_reader(self.reader_of(request)?);
        let plan = context.plan(request)?;
        self.apply_smart(plan)
    }

    /// Applies a finished plan as one undo step, unless the clip it was made for changed.
    pub(crate) fn apply_smart(&mut self, plan: SmartPlan) -> Result<Outcome> {
        if let Some(analysed) = &plan.analysed
            && self.project().clip(analysed.id) != Some(analysed)
        {
            return Err(AppError::state(
                "the clip changed while it was being analysed; run the tool again",
            ));
        }
        let mut ops = plan.ops;
        if let Some((measured, key)) = &plan.measured {
            let clip = self.project().timeline.clip(measured.id);
            let clip = clip.filter(|clip| clip.asset() == measured.asset());
            let clip =
                clip.ok_or_else(|| AppError::state("the clip was removed while it was analysed"))?;
            let analysis = Some(*key);
            let (mut stabilization, mut deflicker) = (clip.stabilization, clip.deflicker);
            match key.method {
                Method::Stabilize => {
                    stabilization = Some(Stabilization {
                        strength: stabilization.map_or(1.0, |s| s.strength),
                        analysis,
                    });
                }
                Method::Deflicker => deflicker = Some(Deflicker { analysis }),
            }
            ops.push(Operation::SetSmartProcessing {
                clip: clip.id,
                stabilization,
                deflicker,
                slowmo: clip.slowmo,
                cutout: clip.cutout,
            });
        }
        if ops.is_empty() {
            return Ok(Outcome::data(plan.data));
        }
        let mut outcome = self.batch_ops(ops)?;
        outcome.data = plan.data;
        Ok(outcome)
    }

    /// Builds the request for the tool `name` from its named clip or the selection.
    pub(crate) fn smart_clip(&self, clip: Option<Id>) -> Result<Id> {
        self.target_clip(clip).map(|c| c.id)
    }

    /// Cuts the video assets `sources` (default: every video and image in the media pool) into
    /// shots that change on the beat of `music`. One undo step.
    pub fn auto_cut(
        &mut self,
        music: Id,
        sources: Option<&[Id]>,
        cfg: &AutoCutConfig,
    ) -> Result<Outcome> {
        self.run_smart(&SmartRequest::AutoCut {
            music,
            sources: sources.map(<[Id]>::to_vec),
            config: cfg.clone(),
        })
    }

    fn batch_ops(&mut self, ops: Vec<Operation>) -> Result<Outcome> {
        let applied = self.apply(Operation::Batch { ops })?;
        Ok(Outcome::created(&applied.created))
    }

    /// Puts a marker on every beat of the clip's sound. One undo step.
    pub fn beat_markers(&mut self, clip: Option<Id>, beats_per_bar: u32) -> Result<Outcome> {
        let clip = self.smart_clip(clip)?;
        self.run_smart(&SmartRequest::BeatMarkers {
            clip,
            beats_per_bar,
        })
    }

    /// Cuts the silent stretches out of a clip. One undo step.
    pub fn remove_silences(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let clip = self.smart_clip(clip)?;
        self.run_smart(&SmartRequest::RemoveSilences { clip })
    }

    /// Marks the silent stretches of a clip that last at least `min_seconds`. One undo step.
    pub fn mark_silences(&mut self, clip: Option<Id>, min_seconds: f64) -> Result<Outcome> {
        let clip = self.smart_clip(clip)?;
        self.run_smart(&SmartRequest::MarkSilences { clip, min_seconds })
    }

    /// Marks the scene changes a clip shows. One undo step.
    pub fn mark_scenes(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let clip = self.smart_clip(clip)?;
        self.run_smart(&SmartRequest::MarkScenes { clip })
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

    /// Makes a text or sticker follow what it is placed on: the picture under it at the playhead
    /// is tracked through the video clip below, from the playhead on.
    pub fn follow_motion(&mut self, overlay: Option<Id>) -> Result<Outcome> {
        let overlay = self.target_clip(overlay)?;
        if !matches!(overlay.kind, ClipKind::Text(_) | ClipKind::Sticker { .. }) {
            return Err(AppError::invalid(
                "select a text or sticker placed over the thing it should follow",
            ));
        }
        let at = self.playhead();
        let under = |c: &Clip| c.start <= at && c.end().is_ok_and(|end| at < end);
        if !under(&overlay) {
            return Err(AppError::state(
                "move the playhead to where the text or sticker shows",
            ));
        }
        let timeline = &self.project().timeline;
        let is_video = |c: &&Clip| {
            under(c)
                && matches!(c.kind, ClipKind::Media { asset }
                    if self.assets.get(asset).is_some_and(|i| i.kind == AssetKind::Video))
        };
        let target = timeline
            .overlay
            .iter()
            .chain(std::iter::once(&timeline.main))
            .flat_map(|t| &t.clips)
            .find(is_video)
            .map(|c| c.id)
            .ok_or_else(|| AppError::state("there is no video under the playhead to follow"))?;
        let region = self.overlay_region(&overlay)?;
        self.attach_track(target, overlay.id, region, at)
    }

    /// Where `overlay` is drawn at the playhead: `[x, y, width, height]` in canvas pixels, clamped
    /// to the canvas.
    fn overlay_region(&self, overlay: &Clip) -> Result<[f64; 4]> {
        let renderer = reframe_render::Renderer::new(
            self.root(),
            reframe_render::RenderOptions {
                preview_scale: 0.5,
                ..reframe_render::RenderOptions::default()
            },
        )?;
        let picture = renderer.clip_layer(self.project(), overlay.id, self.playhead())?;
        let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..picture.height() {
            for x in 0..picture.width() {
                if picture.pixel(x, y).is_some_and(|p| p[3] > 16) {
                    left = left.min(x);
                    top = top.min(y);
                    right = right.max(x + 1);
                    bottom = bottom.max(y + 1);
                }
            }
        }
        if right <= left || bottom <= top {
            return Err(AppError::state(
                "the text or sticker is not visible at the playhead",
            ));
        }
        let canvas = &self.project().canvas;
        let sx = f64::from(canvas.width) / f64::from(picture.width());
        let sy = f64::from(canvas.height) / f64::from(picture.height());
        Ok([
            f64::from(left) * sx,
            f64::from(top) * sy,
            f64::from(right - left) * sx,
            f64::from(bottom - top) * sy,
        ])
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

    /// Estimates the camera path of the selected clip and stores the compensating transform per
    /// frame on it. One undo step.
    pub fn stabilize(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let clip = self.smart_clip(clip)?;
        self.run_smart(&SmartRequest::Stabilize { clip })
    }

    /// Estimates per-frame brightness gains for the selected clip and stores them. One undo step.
    pub fn deflicker(&mut self, clip: Option<Id>) -> Result<Outcome> {
        let clip = self.smart_clip(clip)?;
        self.run_smart(&SmartRequest::Deflicker { clip })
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

    /// Matches the selected clip's colour to the reference video or picture. One undo step.
    pub fn color_match(&mut self, clip: Option<Id>, reference: Id) -> Result<Outcome> {
        let clip = self.smart_clip(clip)?;
        self.run_smart(&SmartRequest::ColorMatch { clip, reference })
    }

    /// Follows the clip's subject into a new aspect ratio with smoothed crop keyframes. One undo
    /// step.
    pub fn auto_reframe(&mut self, clip: Option<Id>, aspect: f64) -> Result<Outcome> {
        let clip = self.smart_clip(clip)?;
        self.run_smart(&SmartRequest::AutoReframe { clip, aspect })
    }

    /// Moves the camera over a photo, in layers when the cutout model is installed. One undo step.
    pub fn living_photo(&mut self, clip: Option<Id>, preset: &str) -> Result<Outcome> {
        let clip = self.smart_clip(clip)?;
        let preset = preset.to_owned();
        self.run_smart(&SmartRequest::LivingPhoto { clip, preset })
    }

    /// The cutout, for a tool that can use it.
    pub(crate) fn cutout_of(
        &self,
        request: &SmartRequest,
    ) -> Result<Option<Arc<dyn CutoutResolver>>> {
        if !matches!(request, SmartRequest::LivingPhoto { .. }) {
            return Ok(None);
        }
        if let Some(cutout) = &self.cutout {
            return Ok(Some(Arc::clone(cutout)));
        }
        match self.model_installed(CUTOUT_MODEL).unwrap_or_default() {
            true => self.installed_cutout(false).map(Some),
            false => Ok(None),
        }
    }

    /// What finds things, for a tool that looks for one.
    pub(crate) fn finder_of(&mut self, request: &SmartRequest) -> Result<Option<Arc<dyn Finder>>> {
        match request {
            SmartRequest::Thing(wanted) if wanted.shape.is_none() => self.ready_to_find().map(Some),
            _ => Ok(None),
        }
    }

    pub(crate) fn reader_of(&mut self, request: &SmartRequest) -> Result<Option<Arc<dyn Reader>>> {
        match request {
            SmartRequest::Flat(wanted) if wanted.lines.is_none() => self.ready_to_read().map(Some),
            _ => Ok(None),
        }
    }

    /// Loads the model for cutouts, or says that it is missing.
    pub fn ready_to_cut_out(&mut self) -> Result<()> {
        if self.cutout.is_none() {
            self.cutout = Some(self.installed_cutout(false)?);
        }
        Ok(())
    }

    /// Turns the U²-Net-P cutout on (or off) for the selected clip. Turning it on needs
    /// the model installed; Reframe never downloads it, so the refusal says what to
    /// place where. One undo step.
    pub fn set_cutout(&mut self, clip: Option<Id>, on: bool) -> Result<Outcome> {
        if on {
            self.ready_to_cut_out()?;
        }
        if let Some(done) = self.change_pictures(clip, "cutout", |photo| photo.cutout = on) {
            let mut outcome = done?;
            outcome.data = json!({ "cutout": on });
            return Ok(outcome);
        }
        let c = self.target_clip(clip)?;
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

    /// Ranks windows of a long video as shorts candidates; the user accepts one with
    /// [`EditorState::add_short`].
    pub fn find_shorts(&mut self, asset: Id) -> Result<Outcome> {
        self.run_smart(&SmartRequest::FindShorts { asset })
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
            .new_project(
                "Smart",
                1080,
                1920,
                FrameRate::FPS_30,
                Some(dir.path()),
                false,
            )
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

    /// Finds a subject in the lower middle, or nothing.
    struct Finds(bool);

    impl CutoutResolver for Finds {
        fn matte(
            &self,
            _clip: u64,
            frame: &Frame,
        ) -> reframe_render::error::Result<reframe_neural::matte::Alpha> {
            let (w, h) = (frame.width(), frame.height());
            let (_, alpha) = photo::test_photo(w, h, Rgba::WHITE, Rgba::BLACK);
            let nothing = vec![0; (w * h) as usize];
            Ok(match self.0 {
                true => alpha,
                false => reframe_neural::matte::Alpha::new(w, h, nothing).unwrap(),
            })
        }
    }

    #[test]
    fn a_photo_comes_apart_into_two_layers_and_back_in_one_step() {
        let dir = TempDir::new().unwrap();
        let mut state = stored_project(&dir);
        state.set_models_dir(dir.path().join("models"));
        let (photo, _) = photo::test_photo(300, 200, Rgba::new(90, 140, 220, 255), Rgba::BLACK);
        let path = dir.path().join("At the sea.png");
        std::fs::write(&path, encode_png(&photo).unwrap()).unwrap();
        let asset = import(&mut state, &path);
        let clip = place(&mut state, asset);
        let before = state.project().timeline.clone();
        let whole = |state: &EditorState| {
            let clip = state.project().clip(clip).unwrap();
            let slot = reframe_core::motion::AnimationSlot::Whole;
            clip.animation(slot).map(|a| a.preset.clone())
        };

        // Without the model, and without a subject, the photo moves as one.
        for (cutout, model) in [(None, true), (Some(Finds(false)), false)] {
            state.cutout = cutout.map(|finds| Arc::new(finds) as Arc<dyn CutoutResolver>);
            let outcome = state.living_photo(Some(clip), "drift").unwrap();
            assert_eq!(outcome.data["layers"], 1);
            assert_eq!(outcome.data["model"].is_string(), model);
            assert_eq!(whole(&state).as_deref(), Some("drift"));
            assert_eq!(state.project().assets.len(), 1);
            state.undo().unwrap();
            assert_eq!(state.project().timeline, before);
        }

        state.cutout = Some(Arc::new(Finds(true)));
        let outcome = state.living_photo(Some(clip), "push_in").unwrap();
        assert_eq!(outcome.data["layers"], 2);
        assert_eq!(whole(&state).as_deref(), Some("push_in"));
        let ClipKind::Graphic(graphic) = &state.project().clip(clip).unwrap().kind else {
            panic!("a graphic");
        };
        let depths: Vec<f64> = graphic.nodes.iter().map(|node| node.depth).collect();
        assert_eq!(depths, [0.5, 1.0]);
        let made: Vec<Id> = state.project().assets[1..].iter().map(|a| a.id).collect();
        assert_eq!(graphic.assets(), made);

        // It begins as the photo was.
        let options = reframe_render::RenderOptions {
            preview_scale: 0.25,
            ..Default::default()
        };
        let renderer = reframe_render::Renderer::new(dir.path(), options).unwrap();
        let now = state.project().clone();
        state.undo().unwrap();
        assert_eq!(state.project().timeline, before);
        let old = renderer.render_frame(state.project(), Ticks::ZERO).unwrap();
        let new = renderer.render_frame(&now, Ticks::ZERO).unwrap();
        let pairs = old.data().iter().zip(new.data());
        let far = pairs.filter(|(a, b)| a.abs_diff(**b) > 24).count();
        // The two ways of scaling differ along the edges.
        assert!(far * 50 < old.data().len(), "{far} of {}", old.data().len());

        assert!(state.living_photo(Some(clip), "warp").is_err());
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
        // The tone, from 5 to 10 s, is what the caption says.
        let (from, to) = (Ticks(6 * TPS), Ticks(8 * TPS));
        let said = reframe_core::caption::Cue::new(from, to, "tone");
        state
            .apply(Operation::CaptionClips {
                clips: vec![old],
                cues: vec![said],
            })
            .expect("captions");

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
        let shown = state.project().placed_cues();
        assert_eq!(shown.len(), 1, "still captioned");
        assert_eq!(shown[0].cue.start.0, 6 * TPS - trim_in, "and in sync");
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

    /// Pauses cut out of separated sound are cut out of its picture too, wherever it lies.
    #[test]
    fn cutting_separated_sound_cuts_its_picture() {
        let canvas = reframe_core::Canvas::new(64, 36, FrameRate::FPS_30);
        let mut project = Project::new("Cut", canvas).unwrap();
        let mut run = |op| reframe_core::apply(&mut project, op).unwrap().created;
        let path = "media/a.mp4".to_owned();
        let kind = AssetKind::Video;
        let asset = run(Operation::ImportAsset {
            kind,
            path,
            made: None,
        })[0];
        let clip = run(Operation::AddClip {
            track: Id(1),
            kind: ClipKind::Media { asset },
            start: Ticks::ZERO,
            duration: Ticks(10 * TPS),
            trim_in: Ticks::ZERO,
        })[0];
        run(Operation::ExtractAudio { clip, track: None });
        let keeps = [(1, 3), (5, 8)].map(|(a, b)| (Ticks(a * TPS), Ticks(b * TPS)));
        for magnet in [true, false] {
            let mut project = project.clone();
            reframe_core::apply(&mut project, Operation::SetMagnet { on: magnet }).unwrap();
            let sound = project.timeline.audio[0].clips[0].clone();
            let ops = keep_only(&project, &sound, &keeps).unwrap();
            reframe_core::apply(&mut project, Operation::Batch { ops }).unwrap();
            for track in [&project.timeline.main, &project.timeline.audio[0]] {
                let spans = track
                    .clips
                    .iter()
                    .map(|c| (c.start.0, c.trim_in.0, c.duration.0));
                let spans: Vec<_> = spans.map(|(a, b, c)| (a / TPS, b / TPS, c / TPS)).collect();
                assert_eq!(spans, [(0, 1, 2), (2, 5, 3)], "magnet {magnet}");
            }
        }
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
