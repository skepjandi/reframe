//! Versions the user chooses from. Nothing of them is in the project before that.

use reframe_session::state::EditorState;
use reframe_session::turns::AgentEdits;
use reframe_session::versions::Version;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::apply::{self, MAX_EDITS};
use crate::edit::AgentEdit;
use crate::error::{Result, ToolError};
use crate::time::Time;
use crate::{Question, Reply, view};

pub const NONE: &str = "None of these";
const MAX_LABEL: usize = 60;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OfferVersions {
    /// What the user decides, such as "Which opening?"
    pub question: String,
    /// 2 to 4
    pub versions: Vec<Offered>,
    /// Where the part to compare begins. Without it, shortly before the first difference
    pub from: Option<Time>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Offered {
    /// What this one tries and the others do not, in a few words
    pub tries: String,
    /// The `edits` of `apply_edits` as JSON text, for the project as it is now
    // Its whole schema a second time would be sent with every request.
    #[serde(default, deserialize_with = "edits")]
    #[schemars(with = "Option<String>")]
    pub edits: Option<Vec<AgentEdit>>,
    /// Or the number of a helper's draft
    pub draft: Option<u32>,
}

/// Some models write the list itself instead of its text.
fn edits<'de, D: Deserializer<'de>>(
    from: D,
) -> std::result::Result<Option<Vec<AgentEdit>>, D::Error> {
    let given = match Option::<Value>::deserialize(from)? {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(text)) => serde_json::from_str(&text),
        Some(list) => serde_json::from_value(list),
    };
    given.map(Some).map_err(serde::de::Error::custom)
}

fn check(args: &OfferVersions) -> Result<()> {
    let letters = |text: &str| text.trim().chars().count();
    if !(1..=300).contains(&letters(&args.question)) {
        return Err(ToolError::invalid("a question has 1 to 300 letters").at("question"));
    }
    if !(2..=4).contains(&args.versions.len()) {
        return Err(ToolError::invalid("offer 2 to 4 versions").at("versions"));
    }
    for (index, version) in args.versions.iter().enumerate() {
        let label = version.tries.trim();
        let same = |other: &Offered| other.tries.trim() == label;
        let twice = args.versions[..index].iter().any(same);
        if !(1..=MAX_LABEL).contains(&letters(label))
            || label.contains('\n')
            || label == NONE
            || twice
        {
            let reason = format!(
                "say in 1 to {MAX_LABEL} letters what this version tries, in other words than the others"
            );
            return Err(ToolError::invalid(reason).at("tries"));
        }
        let edits = version.edits.as_ref().map(Vec::len);
        if !matches!(
            (edits, version.draft),
            (Some(1..=MAX_EDITS), None) | (None, Some(_))
        ) {
            let reason = format!("{label:?} needs 1 to {MAX_EDITS} `edits`, or a `draft`");
            return Err(ToolError::invalid(reason).at("versions"));
        }
    }
    Ok(())
}

/// Makes one version in the draft that was opened for it.
fn fill(state: &mut EditorState, draft: u32, label: &str, edits: &[AgentEdit]) -> Result<()> {
    let editor = state.draft_editor(draft)?;
    let turn = editor.begin_turn("reframe", label);
    let batch = AgentEdits {
        turn: turn.clone(),
        label: Some(label.to_owned()),
        base_revision: editor.revision(),
        dry_run: false,
    };
    let made = editor.agent_edit(batch, |state| apply::run(state, edits));
    editor.end_turn(&turn);
    made?;
    // One in which nothing changed is thrown away.
    state.finish_draft(draft)?;
    if state.draft_project(draft).is_err() {
        return Err(ToolError::invalid("this is the same as the project").at("versions"));
    }
    Ok(())
}

fn make(state: &mut EditorState, label: &str, edits: &[AgentEdit]) -> Result<u32> {
    let draft = state.open_draft("reframe", label)?;
    match fill(state, draft, label, edits) {
        Ok(()) => Ok(draft),
        Err(error) => {
            // It may be gone already.
            let _ = state.discard_draft(draft);
            Err(error)
        }
    }
}

pub fn offer(state: &mut EditorState, args: &OfferVersions) -> Result<Question> {
    check(args)?;
    let rate = state.project().canvas.frame_rate;
    let from = args.from.as_ref().map(|time| time.ticks(rate));
    let from = from.transpose().map_err(|error| error.at("from"))?;
    for draft in args.versions.iter().filter_map(|version| version.draft) {
        state.draft_project(draft)?;
    }
    let mut versions = Vec::new();
    let mut made = Vec::new();
    for version in &args.versions {
        let label = version.tries.trim();
        let draft = match (&version.edits, version.draft) {
            (_, Some(draft)) => draft,
            (edits, None) => {
                let edits = edits.as_deref().unwrap_or_default();
                match make(state, label, edits) {
                    Ok(draft) => {
                        made.push(draft);
                        draft
                    }
                    Err(error) => {
                        for draft in made {
                            let _ = state.discard_draft(draft);
                        }
                        return Err(ToolError {
                            message: format!("{label:?}: {}", error.message),
                            ..error
                        });
                    }
                }
            }
        };
        versions.push(Version {
            draft,
            label: label.to_owned(),
        });
    }
    let labels = versions.iter().map(|version| version.label.clone());
    let question = Question {
        question: args.question.trim().to_owned(),
        options: labels.chain([NONE.to_owned()]).collect(),
        versions: versions.iter().map(|version| version.draft).collect(),
    };
    state.offer_versions(versions, from)?;
    Ok(question)
}

/// The user picked a version, with a word to it or none.
pub fn pick(
    state: &mut EditorState,
    turn: &str,
    draft: u32,
    label: &str,
    note: &str,
) -> Result<Reply> {
    let receipt = state.pick_version(draft, turn)?;
    let done = view::receipt(state, &receipt, &[], false)?;
    let said = json!({ "picked": label, "note": note, "now": "it is in the project" });
    let mut reply = Reply::json(&said)?;
    reply.parts.extend(done.parts);
    Ok(reply)
}
