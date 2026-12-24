//! Hearing the video: loudness, speech, silence and beats, as numbers.

use std::path::PathBuf;

use reframe_ai::beat::{BeatConfig, analyze_beats};
use reframe_ai::vad::{VadConfig, detect_speech};
use reframe_audio::loudness::LoudnessMeter;
use reframe_audio::resample::{Quality, resample};
use reframe_core::{Project, TICKS_PER_SECOND, Ticks};
use reframe_frame::Audio;
use reframe_media::CancelToken;
use reframe_render::{MixOptions, RenderOptions, Renderer};
use reframe_session::state::EditorState;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::edit::Ref;
use crate::error::{Code, Result, ToolError};
use crate::look::subject;
use crate::reply::Reply;
use crate::time::{Time, show};

const MAX_SECONDS: i64 = 30 * 60;
const STEP: i64 = 20 * TICKS_PER_SECOND;
/// Speech and beats are found in a small mono copy.
const SMALL_RATE: u32 = 22_050;
const MAX_LISTED: usize = 200;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Listen {
    /// Hear this file in its own time. Without it, the mix of the timeline
    pub media: Option<Ref>,
    /// At most 30 minutes at once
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
    if to.0 - from.0 > MAX_SECONDS * TICKS_PER_SECOND {
        let reason = "that is more than 30 minutes; give `from` and `to`";
        return Err(ToolError::invalid(reason).at("to"));
    }
    let silence = args.silence.unwrap_or(0.5);
    if !(0.1..=60.0).contains(&silence) {
        return Err(ToolError::invalid("0.1 to 60 seconds").at("silence"));
    }
    Ok(Box::new(move |cancel| {
        hear(&project, root, from..to, silence, cancel)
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
    silence: f64,
    cancel: &CancelToken,
) -> Result<Reply> {
    let renderer = Renderer::new(root, RenderOptions::default()).map_err(failed)?;
    let options = MixOptions::default();
    let plan = renderer.audio_plan(project, options).map_err(failed)?;
    if plan.source_count() == 0 {
        return Err(ToolError::invalid("there is no sound"));
    }
    let mut meter = LoudnessMeter::new(options.sample_rate, options.channels).map_err(failed)?;
    let mut small: Vec<f32> = Vec::new();
    let mut at = span.start;
    while at < span.end {
        if cancel.is_cancelled() {
            return Err(ToolError::new(Code::Cancelled, "cancelled"));
        }
        let next = Ticks((at.0 + STEP).min(span.end.0));
        let sound = plan.mix(at..next).map_err(failed)?;
        meter.push(sound.samples()).map_err(failed)?;
        let (both, _) = sound.samples().as_chunks::<2>();
        let mono = both.iter().map(|pair| (pair[0] + pair[1]) / 2.0).collect();
        let mono = Audio::from_interleaved(options.sample_rate, 1, mono).map_err(failed)?;
        let mono = resample(&mono, SMALL_RATE, Quality::Fast).map_err(failed)?;
        small.extend_from_slice(mono.samples());
        at = next;
    }
    let small = Audio::from_interleaved(SMALL_RATE, 1, small).map_err(failed)?;
    let speech = detect_speech(&small, &VadConfig::default()).map_err(failed)?;
    let speech: Vec<(Ticks, Ticks)> = speech
        .iter()
        .map(|part| (part.range.start, part.range.end))
        .collect();
    let length = Ticks(span.end.0 - span.start.0);
    let quiet = gaps(&speech, length, silence);
    let absolute = |time: Ticks| show(Ticks(span.start.0 + time.0));
    let ranges = |ranges: &[(Ticks, Ticks)]| -> Value {
        let listed = ranges.iter().take(MAX_LISTED);
        listed
            .map(|(from, to)| json!([absolute(*from), absolute(*to)]))
            .collect()
    };
    let loudness = meter.report();
    let round = |value: f64| (value * 10.0).round() / 10.0;
    let level = |value: f64| value.is_finite().then(|| round(value));
    let mut out = json!({
        "from": show(span.start),
        "to": show(span.end),
        "loudness_lufs": loudness.integrated_lufs.map(round),
        "loudness_range_lu": loudness.range_lu.map(round),
        "loudest_moment_lufs": loudness.max_momentary_lufs.map(round),
        "true_peak_dbtp": level(loudness.true_peak_dbtp),
        "speech": ranges(&speech),
        "without_speech": ranges(&quiet),
    });
    // Beats found in talk mean nothing.
    let spoken: i64 = speech.iter().map(|(from, to)| to.0 - from.0).sum();
    if spoken < length.0 / 2 {
        let beats = analyze_beats(&small, &BeatConfig::default()).map_err(failed)?;
        if let Some(bpm) = beats.bpm.filter(|_| beats.confidence > 0.2) {
            let times = beats.beats.iter().take(MAX_LISTED);
            let times: Vec<String> = times.map(|beat| absolute(beat.time)).collect();
            out["beats"] = json!({ "per_minute": round(bpm), "at": times });
        }
    }
    let longest = speech.len().max(quiet.len());
    if longest > MAX_LISTED {
        out["cut"] = json!(format!(
            "lists end after {MAX_LISTED} entries; ask for a shorter part"
        ));
    }
    Reply::json(&out)
}

/// The parts between `speech` that last at least `shortest` seconds.
fn gaps(speech: &[(Ticks, Ticks)], length: Ticks, shortest: f64) -> Vec<(Ticks, Ticks)> {
    let shortest = (shortest * TICKS_PER_SECOND as f64) as i64;
    let starts = speech.iter().map(|(from, _)| *from).chain([length]);
    let ends = std::iter::once(Ticks::ZERO).chain(speech.iter().map(|(_, to)| *to));
    let gaps = ends.zip(starts);
    gaps.filter(|(from, to)| to.0 - from.0 >= shortest)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaps_are_what_speech_leaves() {
        let at = |seconds: i64| Ticks(seconds * TICKS_PER_SECOND);
        let speech = [(at(1), at(3)), (at(4), at(9))];
        assert_eq!(
            gaps(&speech, at(12), 1.0),
            [(at(0), at(1)), (at(3), at(4)), (at(9), at(12))]
        );
        assert_eq!(gaps(&speech, at(9), 1.5), []);
        assert_eq!(gaps(&[], at(2), 1.0), [(at(0), at(2))]);
    }
}
