//! Seeing the video: single pictures or a sheet of many, of the timeline as it is cut or of one
//! file. Files are shown through the same renderer, so colours and rotation are what a clip shows.

use std::path::PathBuf;
use std::sync::Arc;

use reframe_core::{
    AssetKind, Canvas, ClipKind, Id, OpError, Operation, Project, Ticks, TrackKind,
};
use reframe_media::CancelToken;
use reframe_render::{RenderOptions, Renderer};
use reframe_session::state::EditorState;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::contact::sheet;
use crate::edit::Ref;
use crate::error::{Code, Result, ToolError};
use crate::read::id;
use crate::reply::{Part, Reply};
use crate::time::{Time, show};

const MAX_PICTURES: usize = 36;
/// More than this and they go on a sheet.
const SINGLE: usize = 4;
const SINGLE_SIDE: f64 = 768.0;
const CELL_SIDE: f64 = 256.0;
const COLUMNS: u32 = 6;
const QUALITY: u8 = 80;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// See this file in its own time. Without it, the timeline
    pub media: Option<Ref>,
    /// Exactly these moments
    pub at: Option<Vec<Time>>,
    /// Or `count` moments spread over this part (12 without a number, 36 at most)
    pub from: Option<Time>,
    pub to: Option<Time>,
    pub count: Option<usize>,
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
    let size = |side: u32| (side.max(2) + 1) & !1;
    let canvas = Canvas::new(
        size(info.width),
        size(info.height),
        project.canvas.frame_rate,
    );
    let failed = |_: OpError| ToolError::new(Code::Failed, "this file cannot be shown by itself");
    // Everything but the media goes; the ids stay ahead of those in use.
    let mut shown = project.clone();
    shown.canvas = canvas;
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

fn moments(project: &Project, args: &Look) -> Result<Vec<Ticks>> {
    let rate = project.canvas.frame_rate;
    let last = Ticks(project.duration().0 - 1);
    let count = args.count.unwrap_or(12);
    let many = args.at.as_ref().map_or(count, Vec::len);
    if many == 0 || many > MAX_PICTURES {
        let reason = format!("1 to {MAX_PICTURES} pictures fit into one answer");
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
    // The middle of equal parts: the first and last frames are often black.
    let count = count as i64;
    let part = |n: i64| from.0 + (to.0 - from.0) / count * n + (to.0 - from.0) / (2 * count);
    let frame = rate.ticks_per_frame().0;
    let mut times: Vec<Ticks> = (0..count).map(|n| Ticks(part(n) / frame * frame)).collect();
    times.dedup();
    Ok(times)
}

pub fn look(state: &EditorState, args: &Look) -> Result<crate::Work> {
    let (project, root) = subject(state, args.media.as_ref())?;
    if let Some(media) = &args.media {
        let info = state.asset_info(id(media, "media")?);
        if !info.is_some_and(|info| info.has_video || info.width > 0) {
            return Err(ToolError::invalid("this file has no picture; use listen").at("media"));
        }
    }
    let times = moments(&project, args)?;
    Ok(Box::new(move |cancel| {
        pictures(&project, root, &times, cancel)
    }))
}

fn pictures(
    project: &Project,
    root: PathBuf,
    times: &[Ticks],
    cancel: &CancelToken,
) -> Result<Reply> {
    let failed = |error: String| ToolError::new(Code::Failed, format!("no picture: {error}"));
    let single = times.len() <= SINGLE;
    let side = if single { SINGLE_SIDE } else { CELL_SIDE };
    let longer = f64::from(project.canvas.width.max(project.canvas.height));
    let options = RenderOptions {
        preview_scale: (side / longer).clamp(reframe_render::options::MIN_PREVIEW_SCALE, 1.0),
        ..RenderOptions::default()
    };
    let renderer = Renderer::new(root, options).map_err(|e| failed(e.to_string()))?;
    let mut shown = Vec::with_capacity(times.len());
    for time in times {
        if cancel.is_cancelled() {
            return Err(ToolError::new(Code::Cancelled, "cancelled"));
        }
        let picture = renderer.render_frame(project, *time);
        shown.push((show(*time), picture.map_err(|e| failed(e.to_string()))?));
    }
    let jpeg =
        |frame| reframe_media::encode_jpeg(frame, QUALITY).map_err(|e| failed(e.to_string()));
    let list: Vec<&str> = shown.iter().map(|(time, _)| time.as_str()).collect();
    let list = list.join(", ");
    let mut parts = Vec::new();
    if single {
        parts.push(Part::Text(format!("pictures at {list}")));
        for (_, picture) in &shown {
            parts.push(Part::Jpeg(jpeg(picture)?));
        }
    } else {
        parts.push(Part::Text(format!(
            "one sheet, row by row, pictures at {list}"
        )));
        parts.push(Part::Jpeg(jpeg(&sheet(&shown, COLUMNS)?)?));
    }
    Ok(Reply {
        parts,
        untrusted: true,
    })
}
