//! Tools that watch or listen to the media before they edit. They run in the background, one at a
//! time, and what they change is one undo step of the turn that asked.

use reframe_ai::planner::AutoCutConfig;
use reframe_core::{ClipKind, Id, Ticks};
use reframe_session::models::{CUTOUT_MODEL, model_missing};
use reframe_session::pick::{FlatRequest, Then, ThingRequest};
use reframe_session::smart::SmartRequest;
use reframe_session::smart_job::SmartState;
use reframe_session::state::EditorState;
use reframe_session::transcribe::TranscribeState;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::Job;
use crate::edit::Ref;
use crate::error::{Code, Result, ToolError};
use crate::graphic::part;
use crate::read::id;
use crate::reply::Reply;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SmartEdit {
    /// What it is for, in a few words; the user sees it
    pub label: String,
    pub edit: SmartKind,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(inline)]
pub enum SmartKind {
    /// Write down what is said, with the time of every word; becomes captions
    Transcribe {
        media: Ref,
        /// Such as `en`; found out without it
        language: Option<String>,
    },
    /// Cut the pauses out of a clip with speech
    RemoveSilences { clip: Ref },
    /// Markers at pauses of at least so many seconds
    MarkSilences { clip: Ref, seconds: f64 },
    /// Markers where the picture changes
    MarkScenes { clip: Ref },
    /// Markers on the beats of music
    MarkBeats {
        clip: Ref,
        /// 4 without it
        beats_per_bar: Option<u32>,
    },
    /// Fill the main track with shots that change on the beat
    CutToMusic {
        music: Ref,
        /// Videos and images to use; all without it
        media: Option<Vec<Ref>>,
    },
    /// Hold a shaking picture still
    Stabilize { clip: Ref },
    /// Even out flickering light
    Deflicker { clip: Ref },
    /// Keep the subject in view when the clip is wider or taller than the canvas
    FollowSubject { clip: Ref },
    /// Move the camera over a photo, its subject apart
    LivingPhoto {
        clip: Ref,
        /// As one; needs no model
        simple: Option<bool>,
        /// One of `camera_moves`; `push_in` without it
        preset: Option<String>,
    },
    /// Point at a thing in a picture of a graphic: it becomes a layer or a mask
    PickThing {
        clip: Ref,
        node: String,
        /// `[x, y]` on it, in units of the graphic
        on: Option<Vec<Vec<f64>>>,
        /// Beside it
        off: Option<Vec<Vec<f64>>>,
        /// Around it: left, top, right, bottom
        frame: Option<Vec<f64>>,
        then: ThingUse,
        name: Option<String>,
    },
    /// Turn a flat picture of a graphic into text, shapes and the rest
    TakeApart { clip: Ref, node: String },
    /// Make the colours of a clip like those of a media file
    MatchColor { clip: Ref, media: Ref },
    /// Find parts that would work as a short video; changes nothing
    FindShorts { media: Ref },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum ThingUse {
    Layer,
    Hide,
    /// Hides everything else
    Keep,
    /// To change its light and colour
    Part,
}

fn clip(state: &EditorState, given: &Ref) -> Result<Id> {
    let wanted = id(given, "clip")?;
    let project = state.project();
    if project.clip(wanted).is_some() {
        return Ok(wanted);
    }
    let all = project
        .timeline
        .tracks()
        .flat_map(|(track, _)| &track.clips);
    let all = all.map(|clip| clip.id.to_string());
    Err(ToolError::unknown("clip", &wanted.to_string(), all).at("clip"))
}

fn media(state: &EditorState, given: &Ref, field: &str) -> Result<Id> {
    let wanted = id(given, field)?;
    let all = &state.project().assets;
    if all.iter().any(|asset| asset.id == wanted) {
        return Ok(wanted);
    }
    let all = all.iter().map(|asset| asset.id.to_string());
    Err(ToolError::unknown("media file", &wanted.to_string(), all).at(field))
}

pub fn start(state: &mut EditorState, turn: &str, args: &SmartEdit) -> Result<Job> {
    let (name, request) = match &args.edit {
        SmartKind::Transcribe {
            media: file,
            language,
        } => {
            let file = media(state, file, "media")?;
            let length = state.asset_info(file).map_or(Ticks::ZERO, |i| i.duration);
            let language = language.clone();
            state.start_for_turn(turn, &args.label, |state| {
                state.start_transcription(file, Ticks::ZERO..length, language)
            })?;
            return Ok(Job::Transcription);
        }
        SmartKind::RemoveSilences { clip: c } => {
            let clip = clip(state, c)?;
            ("remove_silences", SmartRequest::RemoveSilences { clip })
        }
        SmartKind::MarkSilences { clip: c, seconds } => {
            let clip = clip(state, c)?;
            let min_seconds = *seconds;
            let request = SmartRequest::MarkSilences { clip, min_seconds };
            ("mark_silences", request)
        }
        SmartKind::MarkScenes { clip: c } => {
            let clip = clip(state, c)?;
            ("mark_scenes", SmartRequest::MarkScenes { clip })
        }
        SmartKind::MarkBeats {
            clip: c,
            beats_per_bar,
        } => {
            let request = SmartRequest::BeatMarkers {
                clip: clip(state, c)?,
                beats_per_bar: beats_per_bar.unwrap_or(4),
            };
            ("beat_markers", request)
        }
        SmartKind::CutToMusic { music, media: from } => {
            let from = from.as_ref().map(|files| {
                let files = files.iter().map(|file| media(state, file, "media"));
                files.collect::<Result<Vec<Id>>>()
            });
            let request = SmartRequest::AutoCut {
                music: media(state, music, "music")?,
                sources: from.transpose()?,
                config: AutoCutConfig::default(),
            };
            ("auto_cut", request)
        }
        SmartKind::Stabilize { clip: c } => {
            let clip = clip(state, c)?;
            ("stabilize", SmartRequest::Stabilize { clip })
        }
        SmartKind::Deflicker { clip: c } => {
            let clip = clip(state, c)?;
            ("deflicker", SmartRequest::Deflicker { clip })
        }
        SmartKind::FollowSubject { clip: c } => {
            let clip = clip(state, c)?;
            let canvas = &state.project().canvas;
            let aspect = f64::from(canvas.width) / f64::from(canvas.height);
            ("auto_reframe", SmartRequest::AutoReframe { clip, aspect })
        }
        SmartKind::LivingPhoto {
            clip: c,
            preset,
            simple,
        } => {
            // The user is asked for the model; `simple` is for when they do not want it.
            if !simple.unwrap_or_default() && !state.model_installed(CUTOUT_MODEL)? {
                return Err(model_missing(CUTOUT_MODEL, &state.models_dir()?).into());
            }
            let request = SmartRequest::LivingPhoto {
                clip: clip(state, c)?,
                preset: preset.clone().unwrap_or_else(|| "push_in".to_owned()),
            };
            ("living_photo", request)
        }
        SmartKind::PickThing {
            clip: c,
            node,
            on,
            off,
            frame,
            then,
            name,
        } => {
            let clip = clip(state, c)?;
            let graphic = match state.project().clip(clip).map(|clip| &clip.kind) {
                Some(ClipKind::Graphic(graphic)) => graphic,
                _ => return Err(ToolError::invalid("that clip is no graphic").at("clip")),
            };
            let node = part(graphic, node).map_err(|error| error.at("node"))?.id;
            let mut points = Vec::new();
            for (places, field, away) in [(on, "on", false), (off, "off", true)] {
                for place in places.iter().flatten() {
                    let place = <[f64; 2]>::try_from(place.as_slice());
                    let wrong = |_| ToolError::invalid("a place is `[x, y]`").at(field);
                    points.push((place.map_err(wrong)?, away));
                }
            }
            let frame = frame.as_ref().map(|frame| {
                let four = <[f64; 4]>::try_from(frame.as_slice());
                four.map_err(|_| {
                    ToolError::invalid("a frame is left, top, right and bottom").at("frame")
                })
            });
            let then = match then {
                ThingUse::Layer => Then::Layer { fill: true },
                ThingUse::Hide => Then::Hide,
                ThingUse::Keep => Then::Keep,
                ThingUse::Part => Then::Part,
            };
            let request = state.thing_at(clip, node, &points, frame.transpose()?, then)?;
            let request = ThingRequest {
                name: name.clone(),
                by_agent: state.project().still_of(clip).is_some(),
                ..request
            };
            ("pick_thing", SmartRequest::Thing(Box::new(request)))
        }
        SmartKind::TakeApart { clip: c, node } => {
            let clip = clip(state, c)?;
            let graphic = match state.project().clip(clip).map(|clip| &clip.kind) {
                Some(ClipKind::Graphic(graphic)) => graphic,
                _ => return Err(ToolError::invalid("that clip is no graphic").at("clip")),
            };
            let node = part(graphic, node).map_err(|error| error.at("node"))?.id;
            let request = FlatRequest {
                clip,
                node,
                look: false,
                lines: None,
                shapes: true,
                by_agent: state.project().still_of(clip).is_some(),
            };
            ("take_apart", SmartRequest::Flat(Box::new(request)))
        }
        SmartKind::MatchColor {
            clip: c,
            media: file,
        } => {
            let request = SmartRequest::ColorMatch {
                clip: clip(state, c)?,
                reference: media(state, file, "media")?,
            };
            ("color_match", request)
        }
        SmartKind::FindShorts { media: file } => {
            let asset = media(state, file, "media")?;
            ("find_shorts", SmartRequest::FindShorts { asset })
        }
    };
    state.start_for_turn(turn, &args.label, |state| state.start_smart(name, request))?;
    Ok(Job::Smart)
}

fn ended(message: Option<&String>) -> ToolError {
    let message = message.map_or("it did not work", String::as_str);
    ToolError::new(Code::Failed, message)
}

pub fn result(state: &EditorState) -> Result<Result<Reply>, f64> {
    let status = state.smart_status();
    match status.state {
        SmartState::Running => Err(status.fraction()),
        SmartState::Finished => Ok(Reply::json(&json!({
            "done": status.tool,
            "revision": state.revision(),
            "result": crate::view::with_times(&status.data),
        }))),
        SmartState::Cancelled | SmartState::Idle => {
            Ok(Err(ToolError::new(Code::Cancelled, "cancelled")))
        }
        SmartState::Failed => Ok(Err(ended(status.error.as_ref()))),
    }
}

pub fn transcription(state: &EditorState) -> Result<Result<Reply>, f64> {
    let status = state.transcribe_status();
    match status.state {
        TranscribeState::Running => Err(status.fraction()),
        TranscribeState::Finished => Ok(Reply::json(&json!({
            "captions": status.cues,
            "revision": state.revision(),
            "hint": "read them with get_transcript and `captions`",
        }))),
        TranscribeState::Cancelled | TranscribeState::Idle => {
            Ok(Err(ToolError::new(Code::Cancelled, "cancelled")))
        }
        TranscribeState::Failed => Ok(Err(ended(status.error.as_ref()))),
    }
}
