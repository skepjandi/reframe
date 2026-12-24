//! Watching a short part move, with its sound: motion and timing are what still pictures miss.
//!
//! Only for models that take video, and only when the user lets recordings be sent; without both the
//! tool is not offered.

use reframe_core::{FrameRate, TICKS_PER_SECOND, Ticks};
use reframe_media::CancelToken;
use reframe_render::export::{
    ExportKind, ExportRequest, Preset, export, export_with_cutout_resolver,
};
use reframe_session::state::EditorState;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::edit::Ref;
use crate::error::{Code, Result, ToolError};
use crate::look::subject;
use crate::reply::{Part, Reply};
use crate::time::{Time, show};

/// Seconds in one answer.
const LONGEST: i64 = 30;
/// The longer side. Providers look at video in small pictures anyway.
const SIDE: f64 = 480.0;
const SOUND: u32 = 64_000;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Watch {
    /// Watch this file in its own time. Without it, the timeline
    pub media: Option<Ref>,
    pub from: Time,
    /// At most 30 seconds later
    pub to: Time,
}

/// `width` by `height` made small, with even sides as the codec wants them.
fn small(width: u32, height: u32) -> (u32, u32) {
    let scale = (SIDE / f64::from(width.max(height))).min(1.0);
    let side = |side: u32| ((f64::from(side) * scale / 2.0).round() as u32).max(8) * 2;
    (side(width), side(height))
}

pub fn watch(state: &EditorState, args: &Watch) -> Result<crate::Work> {
    let (project, root) = subject(state, args.media.as_ref())?;
    let rate = project.canvas.frame_rate;
    let from = args.from.ticks(rate).map_err(|error| error.at("from"))?;
    let to = args.to.ticks(rate).map_err(|error| error.at("to"))?;
    let to = to.min(project.duration());
    if from >= to {
        return Err(ToolError::invalid("`from` must be before `to` and before the end").at("from"));
    }
    if to.0 - from.0 > LONGEST * TICKS_PER_SECOND {
        let reason = format!("at most {LONGEST} seconds at once; use `look` for more");
        return Err(ToolError::invalid(reason).at("to"));
    }
    let cutout = state.cutout_for(&project);
    Ok(Box::new(move |cancel: &CancelToken| {
        let failed = |error: &dyn std::fmt::Display| match cancel.is_cancelled() {
            true => ToolError::new(Code::Cancelled, "cancelled"),
            false => ToolError::new(Code::Failed, format!("no video: {error}")),
        };
        let folder = tempfile::tempdir().map_err(|error| failed(&error))?;
        let file = folder.path().join("part.mp4");
        let mut request = ExportRequest::from_preset(Preset::Mp4H264, &file);
        if let ExportKind::Video(video) = &mut request.kind {
            video.audio_bitrate = SOUND;
        }
        request.resolution = Some(small(project.canvas.width, project.canvas.height));
        let faster = rate.ticks_per_frame() < FrameRate::FPS_24.ticks_per_frame();
        request.frame_rate = faster.then_some(FrameRate::FPS_24);
        request.range = Some(from..to);
        let mut quiet = |_| ();
        let done = match &cutout {
            Some(cutout) => {
                let cutout = std::sync::Arc::clone(cutout);
                export_with_cutout_resolver(&root, &project, &request, &mut quiet, cancel, cutout)
            }
            None => export(&root, &project, &request, &mut quiet, cancel),
        };
        done.map_err(|error| failed(&error))?;
        let video = std::fs::read(&file).map_err(|error| failed(&error))?;
        let about = format!(
            "video from {} to {}; its own time starts at 0",
            show(from),
            show(Ticks(to.0))
        );
        Ok(Reply {
            parts: vec![Part::Text(about), Part::Mp4(video)],
            untrusted: true,
        })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_picture_keeps_its_shape_and_even_sides() {
        assert_eq!(small(1920, 1080), (480, 270));
        assert_eq!(small(1080, 1920), (270, 480));
        assert_eq!(small(320, 180), (320, 180));
        assert_eq!(small(4000, 10), (480, 16));
    }
}
