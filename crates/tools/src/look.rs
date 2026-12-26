//! Seeing the video: single pictures or a sheet of many, of the timeline as it is cut or of one
//! file. Files are shown through the same renderer, so colours and rotation are what a clip shows.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use reframe_core::canvas::MIN_DIMENSION;
use reframe_core::{
    AssetKind, Canvas, ClipKind, Id, OpError, Operation, Project, Ticks, TrackKind,
};
use reframe_frame::Frame;
use reframe_media::CancelToken;
use reframe_render::options::MIN_PREVIEW_SCALE;
use reframe_render::{CutoutResolver, RenderOptions, Renderer};
use reframe_session::footage::{SIDE, Shot};
use reframe_session::state::EditorState;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::contact::{grid, outlines, sheet};
use crate::edit::Ref;
use crate::error::{Code, Result, ToolError};
use crate::read::id;
use crate::reply::{Part, Reply};
use crate::time::{Time, show};

const MAX_PICTURES: usize = 36;
/// At high detail. A sheet stays within what providers read without making it smaller.
const MAX_LARGE: usize = 12;
/// More than this and they go on a sheet.
const SINGLE: usize = 4;
const COLUMNS: u32 = 6;
const LARGE_COLUMNS: u32 = 4;
const QUALITY: u8 = 80;
/// The smallest part of a picture that can be enlarged.
const SMALLEST_AREA: f64 = 0.02;

/// How large the pictures are. More detail costs more
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Detail {
    Low,
    #[default]
    Normal,
    High,
}

impl Detail {
    /// The longer side of a single picture and of one on a sheet.
    fn sides(self) -> (f64, f64) {
        match self {
            Detail::Low => (384.0, 128.0),
            Detail::Normal => (768.0, f64::from(SIDE)),
            Detail::High => (1280.0, 384.0),
        }
    }
}

/// A part of the picture, as shares of its width and height: 0, 0 is the top left corner
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    fn check(self) -> Result<Area> {
        let sides = [self.width, self.height];
        let fits = |at: f64, size: f64| at >= 0.0 && at + size <= 1.0 + 1e-6;
        let large = sides.iter().all(|side| *side >= SMALLEST_AREA);
        if large && fits(self.x, self.width) && fits(self.y, self.height) {
            return Ok(self);
        }
        let reason =
            format!("shares of the picture from 0 to 1, at least {SMALLEST_AREA} wide and high");
        Err(ToolError::invalid(reason).at("area"))
    }

    fn cut_out(self, picture: &Frame) -> Result<Frame> {
        let span = |at: f64, size: f64, whole: u32| {
            let from = ((at * f64::from(whole)).round() as u32).min(whole - 1);
            let to = (((at + size) * f64::from(whole)).round() as u32).clamp(from + 1, whole);
            (from as usize, to as usize)
        };
        let (left, right) = span(self.x, self.width, picture.width());
        let (top, bottom) = span(self.y, self.height, picture.height());
        let rows = picture.data().chunks_exact(picture.row_len());
        let rows = rows.skip(top).take(bottom - top);
        let data = rows.flat_map(|row| &row[left * 4..right * 4]).copied();
        Frame::from_rgba((right - left) as u32, (bottom - top) as u32, data.collect())
            .map_err(|error| ToolError::new(Code::Failed, error.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// See this file in its own time. Without it, the timeline
    pub media: Option<Ref>,
    /// See a still, or a graphic of the timeline by itself, by its clip
    pub still: Option<Ref>,
    pub language: Option<String>,
    /// Only this part of the `still`
    pub layer: Option<String>,
    /// Boxes around the parts of the `still`, with their numbers
    pub outlines: Option<bool>,
    /// Exactly these moments
    pub at: Option<Vec<Time>>,
    /// Or `count` moments spread over this part (12 without a number, 36 at most)
    pub from: Option<Time>,
    pub to: Option<Time>,
    pub count: Option<usize>,
    /// Or one picture of every shot in this part, with its times and what is wrong with it: black, dark, frozen, blurred. On the timeline, one of every clip on the main track
    pub per_shot: Option<bool>,
    /// Look closer at a part of the picture
    pub area: Option<Area>,
    pub detail: Option<Detail>,
    /// Lines with the pixels of the video, to place something exactly
    pub grid: Option<bool>,
}

/// A project that shows only `media`, from its beginning to its end.
pub fn alone(state: &EditorState, media: Id) -> Result<Project> {
    let project = state.project();
    let info = state.asset_info(media).ok_or_else(|| {
        let all = project.assets.iter().map(|asset| asset.id.to_string());
        ToolError::unknown("media file", &media.to_string(), all).at("media")
    })?;
    if info.missing || info.error.is_some() {
        return Err(ToolError::not_now("this file is missing or cannot be read").at("media"));
    }
    let sound = info.kind == AssetKind::Audio;
    let failed = |error: OpError| {
        let reason = format!("this file cannot be opened by itself: {error}");
        ToolError::new(Code::Failed, reason)
    };
    // Everything but the media goes; the ids stay ahead of those in use.
    let mut shown = project.clone();
    if info.width > 0 && info.height > 0 {
        let size = |side: u32| (side.max(MIN_DIMENSION) + 1) & !1;
        let rate = project.canvas.frame_rate;
        shown.canvas = Canvas::new(size(info.width), size(info.height), rate);
    }
    shown.timeline.main.clips.clear();
    shown.timeline.overlay.clear();
    shown.timeline.audio.clear();
    shown.captions = reframe_core::caption::Captions::default();
    shown.markers.clear();
    shown.groups.clear();
    let track = if sound {
        let add = Operation::AddTrack {
            kind: TrackKind::Audio,
            index: None,
        };
        let made = reframe_core::apply(&mut shown, add).map_err(failed)?;
        made.created[0]
    } else {
        shown.timeline.main.id
    };
    let clip = Operation::AddClip {
        track,
        kind: ClipKind::Media { asset: media },
        start: Ticks::ZERO,
        duration: info.default_duration(),
        trim_in: Ticks::ZERO,
    };
    reframe_core::apply(&mut shown, clip).map_err(failed)?;
    Ok(shown)
}

/// What to show, and the folder its media is in.
pub fn subject(state: &EditorState, media: Option<&Ref>) -> Result<(Arc<Project>, PathBuf)> {
    let project = match media {
        Some(media) => alone(state, id(media, "media")?)?,
        None => state.project().clone(),
    };
    if project.duration() <= Ticks::ZERO {
        return Err(ToolError::not_now("the timeline is empty"));
    }
    Ok((Arc::new(project), state.root()))
}

/// The part that is asked about.
fn part(project: &Project, args: &Look) -> Result<Range<Ticks>> {
    let rate = project.canvas.frame_rate;
    let from = args.from.as_ref().map(|t| t.ticks(rate)).transpose();
    let to = args.to.as_ref().map(|t| t.ticks(rate)).transpose();
    let from = from
        .map_err(|error| error.at("from"))?
        .unwrap_or(Ticks::ZERO);
    let to = to.map_err(|error| error.at("to"))?;
    let to = to.unwrap_or(project.duration()).min(project.duration());
    if from >= to {
        return Err(ToolError::invalid("`from` must be before `to` and before the end").at("from"));
    }
    Ok(from..to)
}

fn moments(project: &Project, args: &Look, most: usize) -> Result<Vec<Ticks>> {
    let rate = project.canvas.frame_rate;
    let last = Ticks(project.duration().0 - 1);
    let count = args.count.unwrap_or(12);
    let many = args.at.as_ref().map_or(count, Vec::len);
    if many == 0 || many > most {
        let reason = format!("1 to {most} pictures of this detail fit into one answer");
        return Err(ToolError::invalid(reason).at("count"));
    }
    if let Some(at) = &args.at {
        let times = at.iter().map(|time| {
            let time = time.ticks(rate).map_err(|error| error.at("at"))?;
            if time > last {
                let reason = format!("it ends at {}", show(project.duration()));
                return Err(ToolError::invalid(reason).at("at"));
            }
            Ok(time)
        });
        return times.collect();
    }
    let Range { start, end } = part(project, args)?;
    // The middle of equal parts: the first and last frames are often black.
    let count = count as i64;
    let step = (end.0 - start.0) / count;
    let part = |n: i64| start.0 + step * n + (end.0 - start.0) / (2 * count);
    let frame = rate.ticks_per_frame().0;
    let mut times: Vec<Ticks> = (0..count).map(|n| Ticks(part(n) / frame * frame)).collect();
    times.dedup();
    Ok(times)
}

/// What is shown: the moments, and what is told about them.
struct Shown {
    times: Vec<Ticks>,
    about: String,
    /// Pictures that are there already.
    ready: Option<Vec<Frame>>,
}

impl Shown {
    fn at(times: Vec<Ticks>) -> Shown {
        let list: Vec<String> = times.iter().map(|time| show(*time)).collect();
        Shown {
            about: format!("pictures at {}", list.join(", ")),
            times,
            ready: None,
        }
    }

    /// One picture for each shot in `span`.
    fn shots(shots: &[Shot], span: &Range<Ticks>, most: usize) -> Shown {
        let within = |shot: &&Shot| shot.from < span.end && shot.to > span.start;
        let all: Vec<&Shot> = shots.iter().filter(within).collect();
        let told = all.iter().take(most).map(|shot| {
            let flaws = shot
                .flaws
                .iter()
                .map(|flaw| format!("{flaw:?}").to_lowercase());
            let flaws: Vec<String> = flaws.collect();
            let flaws = match flaws.is_empty() {
                true => String::new(),
                false => format!(" ({})", flaws.join(", ")),
            };
            format!(
                "{} to {}, seen at {}{flaws}",
                show(shot.from),
                show(shot.to),
                show(shot.at)
            )
        });
        let told: Vec<String> = told.collect();
        let mut about = format!("shots: {}", told.join("; "));
        if let Some(next) = all.get(most) {
            let more = all.len() - most;
            about.push_str(&format!(
                "; {more} more, go on with `from` {}",
                show(next.from)
            ));
        }
        Shown {
            times: all.iter().take(most).map(|shot| shot.at).collect(),
            about,
            ready: None,
        }
    }
}

/// The clips of the main track, as if they were shots.
fn main_clips(project: &Project) -> Vec<Shot> {
    let clips = project.timeline.main.clips.iter();
    let clips = clips.map(|clip| Shot {
        from: clip.start,
        to: Ticks(clip.start.0 + clip.duration.0),
        at: Ticks(clip.start.0 + clip.duration.0 / 2),
        flaws: Vec::new(),
    });
    clips.collect()
}

pub fn look(state: &EditorState, args: &Look) -> Result<crate::Work> {
    if let Some(still) = &args.still {
        return look_at_design(state, still, args);
    }
    if args.layer.is_some() || args.outlines.is_some() {
        let reason = "say of which `still`";
        return Err(ToolError::invalid(reason).at("layer"));
    }
    let (project, root) = subject(state, args.media.as_ref())?;
    let media = args.media.as_ref().map(|media| id(media, "media"));
    let media = media.transpose()?;
    let info = media.and_then(|media| state.asset_info(media));
    if info.is_some_and(|info| !info.has_video && info.width == 0) {
        return Err(ToolError::invalid("this file has no picture; use listen").at("media"));
    }
    let area = args.area.map(Area::check).transpose()?;
    let detail = args.detail.unwrap_or_default();
    let most = match detail {
        Detail::High => MAX_LARGE,
        _ => MAX_PICTURES,
    };
    let view = View {
        cutout: state.cutout_for(&project),
        project,
        root,
        area,
        detail,
        grid: args.grid == Some(true),
        outlined: None,
    };
    if args.per_shot != Some(true) {
        let shown = Shown::at(moments(&view.project, args, most)?);
        return Ok(Box::new(move |cancel| view.answer(shown, cancel)));
    }
    if args.at.is_some() || args.count.is_some() {
        let reason = "`per_shot` picks the moments itself; leave `at` and `count` out";
        return Err(ToolError::invalid(reason).at("per_shot"));
    }
    let span = part(&view.project, args)?;
    let Some(media) = media else {
        let clips = main_clips(&view.project);
        if clips.is_empty() {
            return Err(ToolError::not_now("the main track is empty"));
        }
        let shown = Shown::shots(&clips, &span, most);
        return Ok(Box::new(move |cancel| view.answer(shown, cancel)));
    };
    let index = state.footage();
    let ask = index.ask(media, reframe_session::footage::Part::Picture, None);
    let ask = ask.map_err(|error| ToolError::from(error).at("media"))?;
    Ok(Box::new(move |cancel| {
        let known = ask.wait(cancel, |_, _| ())?;
        let shots = known
            .picture
            .as_deref()
            .map_or(&[][..], |picture| &picture.shots);
        let mut shown = Shown::shots(shots, &span, most);
        if detail == Detail::Normal && area.is_none() && shown.times.len() > SINGLE {
            let first = shots.iter().position(|shot| shot.to > span.start);
            let first = first.unwrap_or(0);
            let numbers = first..first + shown.times.len();
            shown.ready = numbers
                .map(|shot| index.shot_picture(media, shot))
                .collect();
        }
        view.answer(shown, cancel)
    }))
}

/// The project with nothing but this still or graphic, and the moment to look at.
fn design(project: &Project, clip: Id, language: Option<&str>) -> Result<(Project, Ticks)> {
    if let Some(still) = project.still_of(clip) {
        return Ok((still.as_project(project, language), Ticks::ZERO));
    }
    let clips = project
        .timeline
        .tracks()
        .flat_map(|(track, _)| &track.clips);
    let graphics = clips.filter(|clip| matches!(clip.kind, ClipKind::Graphic(_)));
    let graphics: Vec<_> = graphics.collect();
    let Some(graphic) = graphics.iter().find(|one| one.id == clip) else {
        let stills = project.stills.iter().map(|still| &still.clip);
        let known = stills.chain(graphics).map(|clip| clip.id.to_string());
        return Err(ToolError::unknown("still", &clip.to_string(), known).at("still"));
    };
    let middle = Ticks(graphic.start.0 + graphic.duration.0 / 2);
    let mut shown = project.clone();
    shown.captions = reframe_core::caption::Captions::default();
    let timeline = &mut shown.timeline;
    let tracks = timeline.overlay.iter_mut().chain([&mut timeline.main]);
    for track in tracks.chain(&mut timeline.audio) {
        track.clips.retain(|one| one.id == clip);
    }
    Ok((shown, middle))
}

fn look_at_design(state: &EditorState, still: &Ref, args: &Look) -> Result<crate::Work> {
    let clip = id(still, "still")?;
    let (mut project, at) = design(state.project(), clip, args.language.as_deref())?;
    if let Some(layer) = &args.layer {
        crate::layers::alone(&mut project, clip, layer).map_err(|error| error.at("layer"))?;
    }
    let outlined = (args.outlines == Some(true)).then_some(clip);
    let view = View {
        project: Arc::new(project),
        root: state.root(),
        cutout: None,
        area: args.area.map(Area::check).transpose()?,
        detail: args.detail.unwrap_or_default(),
        grid: args.grid == Some(true),
        outlined,
    };
    let shown = Shown {
        times: vec![at],
        about: match &args.layer {
            Some(layer) => format!("only the part {layer:?}, on grey"),
            None => "the still".to_owned(),
        },
        ready: None,
    };
    Ok(Box::new(move |cancel| view.answer(shown, cancel)))
}

/// What is looked at, and how closely.
struct View {
    project: Arc<Project>,
    root: PathBuf,
    cutout: Option<Arc<dyn CutoutResolver>>,
    area: Option<Area>,
    detail: Detail,
    grid: bool,
    /// The graphic whose parts get a box.
    outlined: Option<Id>,
}

fn failed(error: impl std::fmt::Display) -> ToolError {
    ToolError::new(Code::Failed, format!("no picture: {error}"))
}

impl View {
    fn answer(&self, shown: Shown, cancel: &CancelToken) -> Result<Reply> {
        let single = shown.times.len() <= SINGLE;
        let (alone, on_sheet) = self.detail.sides();
        let mut frames = match shown.ready {
            Some(frames) => frames,
            None => self.draw(&shown.times, if single { alone } else { on_sheet }, cancel)?,
        };
        let canvas = [self.project.canvas.width, self.project.canvas.height].map(f64::from);
        let [w, h] = canvas;
        let shows = self.area.map_or([0.0, 0.0, w, h], |area| {
            [area.x * w, area.y * h, area.width * w, area.height * h]
        });
        if let Some(clip) = self.outlined.and_then(|clip| self.project.clip(clip)) {
            for (frame, time) in frames.iter_mut().zip(&shown.times) {
                let time = Ticks(time.0 - clip.start.0);
                let places = reframe_render::node_places(canvas, clip, time).into_iter();
                let boxes = places.map(|place| (place.node.0, place.area));
                let boxes: Vec<_> = boxes.collect();
                outlines(frame, shows, &boxes);
            }
        }
        if self.grid {
            for frame in &mut frames {
                grid(frame, shows);
            }
        }
        let jpeg = |frame| reframe_media::encode_jpeg(frame, QUALITY).map_err(failed);
        let mut parts = Vec::new();
        if single {
            parts.push(Part::Text(shown.about));
            for picture in &frames {
                parts.push(Part::Jpeg(jpeg(picture)?));
            }
        } else {
            let labels = shown.times.iter().map(|time| show(*time));
            let labelled: Vec<(String, Frame)> = labels.zip(frames).collect();
            let columns = match self.detail {
                Detail::High => LARGE_COLUMNS,
                _ => COLUMNS,
            };
            let about = format!("one sheet, row by row; {}", shown.about);
            parts.push(Part::Text(about));
            parts.push(Part::Jpeg(jpeg(&sheet(&labelled, columns)?)?));
        }
        Ok(Reply {
            parts,
            untrusted: true,
        })
    }

    /// Draws the moments as an export would, so that the longer side of what is shown has `side`
    /// pixels.
    fn draw(&self, times: &[Ticks], side: f64, cancel: &CancelToken) -> Result<Vec<Frame>> {
        let canvas = &self.project.canvas;
        let (width, height) = (f64::from(canvas.width), f64::from(canvas.height));
        let longer = self.area.map_or(width.max(height), |area| {
            (width * area.width).max(height * area.height)
        });
        let options = RenderOptions {
            preview_scale: (side / longer).clamp(MIN_PREVIEW_SCALE, 1.0),
            ..RenderOptions::default()
        };
        let renderer = match &self.cutout {
            Some(cutout) => Renderer::with_cutout_resolver(&self.root, options, Arc::clone(cutout)),
            None => Renderer::new(&self.root, options),
        };
        let renderer = renderer.map_err(failed)?;
        let drawn = times.iter().map(|time| {
            if cancel.is_cancelled() {
                return Err(ToolError::new(Code::Cancelled, "cancelled"));
            }
            let picture = renderer.render_frame(&self.project, *time);
            let picture = picture.map_err(failed)?;
            match self.area {
                Some(area) => area.cut_out(&picture),
                None => Ok(picture),
            }
        });
        drawn.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_is_cut_out_to_the_pixel() {
        let mut picture = Frame::filled(100, 50, [0, 0, 0, 255]).unwrap();
        picture.set_pixel(50, 25, [9, 8, 7, 255]);
        let area = |x, y, width, height| Area {
            x,
            y,
            width,
            height,
        };
        let corner = area(0.5, 0.5, 0.5, 0.5).check().unwrap();
        let corner = corner.cut_out(&picture).unwrap();
        assert_eq!((corner.width(), corner.height()), (50, 25));
        assert_eq!(corner.pixel(0, 0), Some([9, 8, 7, 255]));
        let edge = area(0.98, 0.98, 0.02, 0.02).check().unwrap();
        assert_eq!(edge.cut_out(&picture).unwrap().width(), 2);
        for wrong in [
            area(0.6, 0.0, 0.5, 1.0),
            area(-0.1, 0.0, 0.5, 1.0),
            area(0.0, 0.0, 0.0, 1.0),
            area(f64::NAN, 0.0, 0.5, 1.0),
        ] {
            assert!(wrong.check().is_err(), "{wrong:?}");
        }
    }
}
