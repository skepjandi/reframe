//! `reframe check`: the checks of the editor, for scripts and for people without a window.

use std::path::Path;

use reframe_core::{Id, Ticks};
use reframe_media::CancelToken;
use reframe_session::audio_engine::silent_factory;
use reframe_session::check::{Finding, Measures, Report, Severity, Target};
use reframe_session::state::EditorState;
use serde_json::{Value, json};

use crate::render_cmd::TimeArg;

pub fn run(
    folder: &Path,
    duration: Option<TimeArg>,
    shape: Option<(u32, u32)>,
    loudness: Option<f64>,
    still: Option<u64>,
    as_json: bool,
) -> Result<(), String> {
    let mut state = EditorState::with_audio(silent_factory());
    let opened = state.open_project(folder, false);
    opened.map_err(|error| error.to_string())?;
    let rate = state.project().canvas.frame_rate;
    let duration = duration.map(|time| match time {
        TimeArg::Seconds(ticks) => Ok(ticks),
        TimeArg::Frame(frame) => rate.frame_start(frame).map_err(|error| error.to_string()),
    });
    let target = Target {
        duration: duration.transpose()?,
        shape,
        frame_rate: None,
        loudness_lufs: loudness,
    };
    let cancel = CancelToken::new();
    let report = match still {
        Some(still) => state
            .check_still(Id(still))
            .and_then(|check| check.run(&cancel)),
        None => state
            .check(target, None)
            .and_then(|check| check.run(&cancel)),
    };
    let report = report.map_err(|error| error.to_string())?;
    if as_json {
        println!("{}", as_value(&report));
    } else {
        print(&report);
    }
    let errors = report
        .findings
        .iter()
        .filter(|f| f.severity == Severity::Error);
    match errors.count() {
        0 => Ok(()),
        1 => Err("the check found an error".to_owned()),
        errors => Err(format!("the check found {errors} errors")),
    }
}

/// Times are ticks, as in the project file.
fn as_value(report: &Report) -> Value {
    json!({
        "findings": report.findings,
        "left_out": report.left_out,
        "measures": report.measures,
        "unchecked": report.unchecked,
    })
}

fn at(time: Ticks) -> String {
    format!("{:.2}", time.as_secs_f64())
}

fn print(report: &Report) {
    for Finding {
        code,
        severity,
        from,
        to,
        message,
        ..
    } in &report.findings
    {
        let word = |value: Value| value.as_str().unwrap_or_default().to_owned();
        let (code, severity) = (word(json!(code)), word(json!(severity)));
        if report.still.is_some() {
            println!("{severity:<8}{code}: {message}");
            continue;
        }
        println!(
            "{severity:<8}{:>9} to {:<9}{code}: {message}",
            at(*from),
            at(*to)
        );
    }
    if report.left_out > 0 {
        println!("and {} more of the same kinds", report.left_out);
    }
    if report.findings.is_empty() {
        println!("nothing found");
    }
    for reason in &report.unchecked {
        println!("not checked: {reason}");
    }
    if report.still.is_some() {
        return;
    }
    let Measures {
        duration,
        cuts,
        cuts_per_minute,
        longest_hold,
        first_cut,
        first_words,
        ..
    } = &report.measures;
    println!(
        "length: {} s, cuts: {cuts} ({cuts_per_minute:.1} a minute)",
        at(*duration)
    );
    if let Some((from, to)) = longest_hold {
        println!("longest without a cut: {} s to {} s", at(*from), at(*to));
    }
    for (name, time) in [("first cut", first_cut), ("first words", first_words)] {
        if let Some(time) = time {
            println!("{name}: {} s", at(*time));
        }
    }
}
