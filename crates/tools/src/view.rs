//! Tools for talking with the user: showing a moment, asking a question, and the history.

use reframe_core::{Id, TICKS_PER_SECOND, Ticks};
use reframe_session::selection::SelectMode;
use reframe_session::state::EditorState;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::edit::Ref;
use crate::error::{Result, ToolError};
use crate::read::id;
use crate::reply::{Reply, page};
use crate::time::{Time, show};

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShowUser {
    /// Move the playhead here
    pub at: Option<Time>,
    /// Select these clips
    pub clips: Option<Vec<Ref>>,
    /// Play from `at` up to here, again and again
    pub play_to: Option<Time>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskUser {
    pub question: String,
    /// 2 to 5 answers to choose from; the user may also write one
    pub options: Vec<String>,
}

/// A question that waits for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub question: String,
    pub options: Vec<String>,
    /// The drafts behind the first options, when the user chooses between versions.
    pub versions: Vec<u32>,
}

impl Question {
    /// The version that `answer` names in its first line, and what else it says.
    pub(crate) fn version<'a>(&'a self, answer: &'a str) -> Option<(u32, &'a str, &'a str)> {
        let (label, note) = answer.split_once('\n').unwrap_or((answer, ""));
        let mut versions = self.versions.iter().zip(&self.options);
        let (draft, label) = versions.find(|(_, option)| *option == label.trim())?;
        Some((*draft, label, note.trim()))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct History {
    /// Take back everything this turn did so far
    pub undo_own_turn: Option<bool>,
    pub skip: Option<usize>,
}

pub fn show_user(state: &mut EditorState, args: &ShowUser) -> Result<Reply> {
    let rate = state.project().canvas.frame_rate;
    let time = |time: &Option<Time>, field: &str| {
        let time = time.as_ref().map(|time| time.ticks(rate));
        time.transpose().map_err(|error| error.at(field))
    };
    let (at, to) = (time(&args.at, "at")?, time(&args.play_to, "play_to")?);
    if let Some(clips) = &args.clips {
        let mut ids = Vec::new();
        for clip in clips {
            let clip = id(clip, "clips")?;
            if state.project().clip(clip).is_none() {
                return Err(ToolError::unknown("clip", &clip.to_string(), [""; 0]).at("clips"));
            }
            ids.push(clip);
        }
        state.select(&ids, SelectMode::Replace);
    }
    if let Some(at) = at {
        state.seek(at)?;
    }
    if let Some(to) = to {
        let from = at.unwrap_or(state.playhead());
        state.set_loop(true, Some((from, to)))?;
        state.play()?;
    }
    Ok(Reply::text("shown"))
}

pub fn ask(args: &AskUser) -> Result<Question> {
    let blank = |text: &String| text.trim().is_empty() || text.chars().count() > 200;
    if args.question.trim().is_empty() || args.question.chars().count() > 1000 {
        return Err(ToolError::invalid("a question has 1 to 1000 letters").at("question"));
    }
    if !(2..=5).contains(&args.options.len()) || args.options.iter().any(blank) {
        let reason = "give 2 to 5 answers of at most 200 letters";
        return Err(ToolError::invalid(reason).at("options"));
    }
    Ok(Question {
        question: args.question.clone(),
        options: args.options.clone(),
        versions: Vec::new(),
    })
}

pub fn history(state: &mut EditorState, turn: &str, args: &History) -> Result<Reply> {
    if args.undo_own_turn == Some(true) {
        let steps = state.undo_own_turn(turn)?;
        return Reply::json(&json!({ "undone": steps, "revision": state.revision() }));
    }
    let steps = state.history().steps().map(|step| {
        let by = match step.origin.turn() {
            Some(other) if other == turn => "this turn",
            Some(_) => "an earlier turn",
            None => "the user",
        };
        let clips: Vec<u64> = step.changes.clips.iter().take(12).map(|id| id.0).collect();
        json!({ "step": step.label, "by": by, "clips": clips })
    });
    let (steps, next) = page(steps.collect(), args.skip.unwrap_or(0), 6_000);
    let mut out = json!({ "newest_first": steps, "revision": state.revision() });
    if let Some(next) = next {
        out["next"] = next.into();
    }
    Ok(Reply::json(&out)?.from_others())
}

/// The session tells times in ticks; these are the names it uses for them.
pub fn with_times(data: &Value) -> Value {
    match data {
        Value::Object(fields) => {
            let fields = fields.iter().map(|(name, value)| {
                let time = matches!(name.as_str(), "start" | "end" | "removed" | "duration");
                let value = match value.as_i64().filter(|_| time) {
                    Some(ticks) => show(Ticks(ticks)).into(),
                    None => with_times(value),
                };
                (name.clone(), value)
            });
            fields.collect()
        }
        Value::Array(items) => items.iter().map(with_times).collect(),
        other => other.clone(),
    }
}

/// A picture that stays for less after the end of its file is not told.
const HELD: Ticks = Ticks(TICKS_PER_SECOND);

/// What a batch of edits did, for the model.
pub fn receipt(
    state: &EditorState,
    receipt: &reframe_session::turns::EditReceipt,
    made: &[(String, Id)],
    dry_run: bool,
) -> Result<Reply> {
    let changes = &receipt.changes;
    let project = state.project();
    let clips: Vec<u64> = changes.clips.iter().take(100).map(|id| id.0).collect();
    let mut out = json!({
        "revision": receipt.revision,
        "duration": show(receipt.duration),
        "changed_clips": clips,
    });
    if changes.is_empty() {
        out["note"] = "nothing was different".into();
    }
    if changes.clips.len() > clips.len() {
        out["changed_clips_in_all"] = changes.clips.len().into();
    }
    // Nothing stops a clip from being longer than its file, and it is rarely meant.
    let held = changes.clips.iter().filter_map(|id| {
        let clip = project.clip(*id)?;
        let (from, to) = state.asset_info(clip.asset()?)?.held_in(clip)?;
        (to.0 - from.0 >= HELD.0)
            .then(|| json!({ "clip": id.0, "from": show(from), "to": show(to) }))
    });
    let held: Vec<Value> = held.take(20).collect();
    if !held.is_empty() {
        out["file_is_over_and_last_picture_stays"] = held.into();
    }
    if let Some((from, to)) = changes.time_range {
        out["changed_between"] = json!([show(from), show(to)]);
    }
    if dry_run {
        out["dry_run"] = true.into();
        return Reply::json(&out);
    }
    let made = made.iter().map(|(name, id)| {
        let mut entry = json!({ "id": id.0 });
        if let Some(clip) = project.clip(*id) {
            entry["from"] = show(clip.start).into();
            entry["to"] = show(Ticks(clip.start.0 + clip.duration.0)).into();
        }
        (name.clone(), entry)
    });
    let made: serde_json::Map<String, Value> = made.collect();
    if !made.is_empty() {
        out["made"] = made.into();
    }
    Reply::json(&out)
}
