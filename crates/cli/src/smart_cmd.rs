//! `reframe smart`: the editor's smart tools from the command line. Each command runs the action the
//! app's Smart panel runs, on the same session, and saves the project.

use std::path::Path;
use std::time::Duration;

use reframe_core::TICKS_PER_SECOND;
use reframe_session::audio_engine::silent_factory;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

use super::SmartCommand;

/// Runs a named session action and returns what it reports.
fn act(state: &mut EditorState, name: &str, args: Value) -> Result<Value, String> {
    let result = state.invoke(name, &args);
    if result.ok {
        Ok(result.data)
    } else {
        Err(result
            .error
            .unwrap_or_else(|| format!("{name} did not work")))
    }
}

/// JSON has no way to write NaN or infinity: they would reach the action as a missing argument.
fn finite(option: &str, value: f64) -> Result<f64, String> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(format!("{option} must be a finite number"))
    }
}

pub fn run(folder: &Path, command: SmartCommand) -> Result<(), String> {
    let mut state = EditorState::with_audio(silent_factory());
    let summary = state
        .open_project(folder, false)
        .map_err(|e| e.to_string())?;
    if summary.recoverable_ops > 0 {
        return Err("project has pending recovery; run `reframe recover` first".to_owned());
    }
    let report = match command {
        SmartCommand::Beats { clip } => {
            let data = act(&mut state, "beat_markers", json!({ "clip": clip }))?;
            let bpm = data["bpm"].as_f64();
            let bpm = bpm.map_or_else(|| "unknown".to_owned(), |v| format!("{v:.1}"));
            format!("beats: {} markers, tempo {bpm} BPM", data["markers"])
        }
        SmartCommand::Silence { clip, min_seconds } => {
            let min_seconds = finite("--min-seconds", min_seconds)?;
            let args = json!({ "clip": clip, "min_seconds": min_seconds });
            let data = act(&mut state, "mark_silences", args)?;
            format!("silence: {} boundary markers", data["markers"])
        }
        SmartCommand::RemoveSilences { clip } => {
            let data = act(&mut state, "remove_silences", json!({ "clip": clip }))?;
            let removed = data["removed"].as_i64().unwrap_or_default();
            format!(
                "remove-silences: {:.2} s cut, {} parts left",
                removed as f64 / TICKS_PER_SECOND as f64,
                data["keeps"]
            )
        }
        SmartCommand::Scenes { clip } => {
            let data = act(&mut state, "mark_scenes", json!({ "clip": clip }))?;
            format!("scenes: {} scene markers", data["markers"])
        }
        SmartCommand::Stabilize { clip } => {
            let data = act(&mut state, "stabilize", json!({ "clip": clip }))?;
            let zoom = data["zoom"].as_f64().unwrap_or(1.0);
            format!("stabilize: {} samples, zoom {zoom:.3}", data["samples"])
        }
        SmartCommand::Deflicker { clip } => {
            let data = act(&mut state, "deflicker", json!({ "clip": clip }))?;
            format!("deflicker: {} gains", data["gains"])
        }
        SmartCommand::Reframe { clip, aspect } => {
            let aspect = finite("--aspect", aspect)?;
            let args = json!({ "clip": clip, "aspect": aspect });
            let data = act(&mut state, "auto_reframe", args)?;
            format!(
                "reframe: {} crop keyframes at aspect {aspect:.4}",
                data["keyframes"]
            )
        }
        SmartCommand::Slowmo { clip } => {
            act(&mut state, "slowmo", json!({ "clip": clip }))?;
            "slowmo: optical-flow interpolation enabled".to_owned()
        }
        SmartCommand::Colormatch { clip, reference } => {
            let args = json!({ "clip": clip, "reference": reference });
            act(&mut state, "color_match", args)?;
            "colormatch: applied Lab mean and contrast adjustment".to_owned()
        }
        SmartCommand::Track {
            clip,
            overlay,
            region,
            start,
        } => {
            let start = start * TICKS_PER_SECOND as f64;
            if !(0.0..=i64::MAX as f64).contains(&start) {
                return Err("--start must be finite, non-negative seconds in range".to_owned());
            }
            let region: Vec<f64> = region
                .split(',')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map_err(|_| "--region must be x,y,width,height in canvas pixels".to_owned())?;
            let args = json!({
                "target": clip,
                "overlay": overlay,
                "region": region,
                "start": start.round() as i64,
            });
            let data = act(&mut state, "attach_track", args)?;
            match data["lost_at"].as_i64() {
                Some(time) => format!(
                    "track: {} keyframes, lost at {:.3}s; track truncated",
                    data["keyframes"],
                    time as f64 / TICKS_PER_SECOND as f64
                ),
                None => format!("track: {} keyframes", data["keyframes"]),
            }
        }
        SmartCommand::Transcribe {
            asset,
            models_dir,
            language,
        } => {
            state.set_models_dir(models_dir);
            let args = json!({ "asset": asset, "language": language });
            act(&mut state, "transcribe", args)?;
            format!(
                "transcribe: added {} caption cues",
                transcribed(&mut state)?
            )
        }
    };
    state.save_project().map_err(|e| e.to_string())?;
    println!("{report}");
    Ok(())
}

/// Waits for the running transcription and returns how many cues it added.
fn transcribed(state: &mut EditorState) -> Result<u64, String> {
    loop {
        state.wait_for_event(Duration::from_secs(60));
        let status: Value =
            serde_json::from_str(&state.transcribe_json()).map_err(|e| e.to_string())?;
        match status["state"].as_str() {
            Some("running") => {}
            Some("finished") => return Ok(status["cues"].as_u64().unwrap_or_default()),
            _ => {
                let error = status["error"].as_str().unwrap_or("transcription stopped");
                return Err(error.to_owned());
            }
        }
    }
}
