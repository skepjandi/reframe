//! Hearing the video: loudness, speech, silence and beats, as numbers.

use std::path::PathBuf;

use reframe_core::{Project, TICKS_PER_SECOND, Ticks};
use reframe_media::CancelToken;
use reframe_render::{MixOptions, RenderOptions, Renderer};
use reframe_session::footage::{CHANNELS, Part, RATE, Sound, SoundMeter};
use reframe_session::state::EditorState;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::edit::Ref;
use crate::error::{Code, Result, ToolError};
use crate::look::subject;
use crate::read::id;
use crate::reply::Reply;
use crate::time::{Time, show};

const STEP: i64 = 20 * TICKS_PER_SECOND;
const MAX_LISTED: usize = 200;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Listen {
    /// Hear this file in its own time. Without it, the mix of the timeline
    pub media: Option<Ref>,
    pub from: Option<Time>,
    pub to: Option<Time>,
    /// Shortest silence worth telling, in seconds; 0.5 without it
    pub silence: Option<f64>,
}

pub fn listen(state: &EditorState, args: &Listen) -> Result<crate::Work> {
    let (project, root) = subject(state, args.media.as_ref())?;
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
    let silence = args.silence.unwrap_or(0.5);
    if !(0.1..=60.0).contains(&silence) {
        return Err(ToolError::invalid("0.1 to 60 seconds").at("silence"));
    }
    let silence = Ticks((silence * TICKS_PER_SECOND as f64) as i64);
    // What is known of a whole file need not be measured again.
    if let Some(media) = &args.media
        && args.from.is_none()
        && args.to.is_none()
    {
        let ask = state.footage().ask(id(media, "media")?, Part::Sound, None);
        let ask = ask.map_err(|error| ToolError::from(error).at("media"))?;
        return Ok(Box::new(move |cancel| {
            let known = ask.wait(cancel, |_, _| ())?;
            let sound = known.sound.ok_or_else(|| failed("nothing was measured"))?;
            tell(&sound, Ticks::ZERO, silence)
        }));
    }
    Ok(Box::new(move |cancel| {
        let sound = hear(&project, root, from..to, cancel)?;
        tell(&sound, from, silence)
    }))
}

fn failed(error: impl std::fmt::Display) -> ToolError {
    ToolError::new(
        Code::Failed,
        format!("the sound could not be read: {error}"),
    )
}

fn hear(
    project: &Project,
    root: PathBuf,
    span: std::ops::Range<Ticks>,
    cancel: &CancelToken,
) -> Result<Sound> {
    let renderer = Renderer::new(root, RenderOptions::default()).map_err(failed)?;
    let options = MixOptions {
        sample_rate: RATE,
        channels: CHANNELS,
    };
    let plan = renderer.audio_plan(project, options).map_err(failed)?;
    if plan.source_count() == 0 {
        return Err(ToolError::invalid("there is no sound"));
    }
    let mut meter = SoundMeter::new()?;
    let mut at = span.start;
    while at < span.end {
        if cancel.is_cancelled() {
            return Err(ToolError::new(Code::Cancelled, "cancelled"));
        }
        let next = Ticks((at.0 + STEP).min(span.end.0));
        meter.push(&plan.mix(at..next).map_err(failed)?)?;
        at = next;
    }
    Ok(meter.finish()?)
}

/// The numbers in words. The sound begins at `from`.
fn tell(sound: &Sound, from: Ticks, silence: Ticks) -> Result<Reply> {
    let absolute = |time: Ticks| show(Ticks(from.0 + time.0));
    let ranges = |ranges: &[(Ticks, Ticks)]| -> Value {
        let listed = ranges.iter().take(MAX_LISTED);
        listed
            .map(|(from, to)| json!([absolute(*from), absolute(*to)]))
            .collect()
    };
    let round = |value: f64| (value * 10.0).round() / 10.0;
    let quiet = sound.pauses(silence);
    let mut out = json!({
        "from": show(from),
        "to": absolute(sound.duration),
        "loudness_lufs": sound.loudness_lufs.map(round),
        "loudness_range_lu": sound.loudness_range_lu.map(round),
        "loudest_moment_lufs": sound.loudest_moment_lufs.map(round),
        "true_peak_dbtp": sound.true_peak_dbtp.map(round),
        "speech": ranges(&sound.speech),
        "without_speech": ranges(&quiet),
    });
    if let Some(tempo) = sound.beats_per_minute {
        let times = sound.beats.iter().take(MAX_LISTED);
        let times: Vec<String> = times.map(|beat| absolute(*beat)).collect();
        out["beats"] = json!({ "per_minute": round(tempo), "at": times });
    }
    let longest = sound.speech.len().max(quiet.len()).max(sound.beats.len());
    if longest > MAX_LISTED {
        out["cut"] = json!(format!(
            "lists end after {MAX_LISTED} entries; ask for a shorter part"
        ));
    }
    Reply::json(&out)
}
