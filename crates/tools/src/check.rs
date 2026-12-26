//! Looking over the edit: mistakes that can be measured, and numbers about its craft.

use std::collections::BTreeMap;

use reframe_core::Ticks;
use reframe_session::check::{Finding, Measures, Report, Target};
use reframe_session::state::EditorState;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::edit::Ref;
use crate::error::{Result, ToolError};
use crate::read::id;
use crate::reply::Reply;
use crate::time::{Time, show};

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckEdit {
    /// How long it should be. The brief of the project is used without it
    pub duration: Option<Time>,
    /// The shape it should have, such as `9:16`, if not the one of the brief
    pub aspect: Option<String>,
    pub fps: Option<f64>,
    /// The loudness it should have in LUFS, such as -14
    pub loudness: Option<f64>,
    /// A video of the project whose pace and rhythm to compare with. The one of the brief is used without it
    pub reference: Option<Ref>,
    /// The clip of a still: then its layers are looked over, and not the timeline
    pub still: Option<Ref>,
}

fn shape(text: &str) -> Option<(u32, u32)> {
    let (width, height) = text.split_once([':', 'x', '/'])?;
    let side = |text: &str| {
        text.trim()
            .parse()
            .ok()
            .filter(|side| (1..=10_000).contains(side))
    };
    Some((side(width)?, side(height)?))
}

pub fn check(state: &EditorState, args: &CheckEdit) -> Result<crate::Work> {
    if let Some(given) = &args.still {
        let clip = id(given, "still")?;
        let still = state.project().still_of(clip).map(|still| still.id);
        let still = still.or(state.project().still(clip).map(|still| still.id));
        let still =
            still.ok_or_else(|| ToolError::invalid("there is no such still").at("still"))?;
        let check = state.check_still(still)?;
        return Ok(Box::new(move |cancel| {
            Ok(tell(&check.run(cancel)?, true)?.from_others())
        }));
    }
    let rate = state.project().canvas.frame_rate;
    let duration = args.duration.as_ref().map(|time| time.ticks(rate));
    let aspect = args.aspect.as_deref().map(|text| {
        let wrong = || ToolError::invalid("write it like `9:16`").at("aspect");
        shape(text).ok_or_else(wrong)
    });
    let reference = args.reference.as_ref().map(|given| id(given, "reference"));
    let target = Target {
        duration: duration.transpose().map_err(|error| error.at("duration"))?,
        shape: aspect.transpose()?,
        frame_rate: args.fps,
        loudness_lufs: args.loudness,
    };
    let check = state.check(target, reference.transpose()?)?;
    Ok(Box::new(move |cancel| {
        Ok(tell(&check.run(cancel)?, false)?.from_others())
    }))
}

fn finding(finding: &Finding, still: bool) -> Value {
    let mut told = json!({
        "code": finding.code,
        "severity": finding.severity,
        "what": finding.message,
    });
    if !finding.nodes.is_empty() {
        told["layers"] = finding.nodes.iter().map(|node| json!(node.0)).collect();
    }
    if still {
        return told;
    }
    (told["from"], told["to"]) = (show(finding.from).into(), show(finding.to).into());
    if !finding.clips.is_empty() {
        told["clips"] = finding.clips.iter().map(|clip| json!(clip.0)).collect();
    }
    told
}

fn numbers(measures: &Measures) -> Value {
    let round = |value: f64| (value * 100.0).round() / 100.0;
    let span = |(from, to): (Ticks, Ticks)| json!([show(from), show(to)]);
    let mut told = json!({
        "duration": show(measures.duration),
        "cuts": measures.cuts,
        "cuts_per_minute": round(measures.cuts_per_minute),
        "cuts_per_minute_over_time": measures.pace.iter().map(|p| p.round()).collect::<Vec<_>>(),
        "longest_without_a_cut": measures.longest_hold.map(span),
        "middle_length_of_a_shot": show(measures.middle_hold),
        "first_cut": measures.first_cut.map(show),
        "first_words": measures.first_words.map(show),
        "share_with_speech": measures.speech.map(round),
        "share_in_silence": measures.silence.map(round),
        "loudness_lufs": measures.loudness.map(round),
        "beats_per_minute": measures.beats_per_minute.map(round),
        "share_of_cuts_on_a_beat": measures.on_the_beat.map(round),
        "files_seen": measures.files,
        "shots_seen": measures.shots,
    });
    if let Some(told) = told.as_object_mut() {
        told.retain(|_, value| !value.is_null());
    }
    told
}

fn tell(report: &Report, still: bool) -> Result<Reply> {
    let codes = report.findings.iter().map(|finding| finding.code);
    let fixes: BTreeMap<String, &str> = codes
        .filter_map(|code| Some((json!(code).as_str()?.to_owned(), code.fix())))
        .collect();
    let mut out = json!({
        "revision": report.revision,
        "findings": report.findings.iter().map(|own| finding(own, still)).collect::<Vec<_>>(),
    });
    if !still {
        out["numbers"] = numbers(&report.measures);
    }
    if !fixes.is_empty() {
        out["what_usually_helps"] = json!(fixes);
    }
    if report.left_out > 0 {
        out["more_of_the_same"] = report.left_out.into();
    }
    if let Some(reference) = &report.reference {
        out["numbers_of_the_reference"] = numbers(reference);
    }
    if !report.unchecked.is_empty() {
        out["not_checked"] = json!(report.unchecked);
    }
    Reply::json(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_are_read_as_people_write_them() {
        assert_eq!(shape("9:16"), Some((9, 16)));
        assert_eq!(shape("1080x1920"), Some((1080, 1920)));
        for wrong in [
            "",
            "9",
            "9:",
            ":",
            "0:1",
            "-9:16",
            "9:16:2",
            "a:b",
            "1:99999999999",
        ] {
            assert_eq!(shape(wrong), None, "{wrong}");
        }
    }
}
