//! What becomes of the drafts that helpers made: look at one, take it over, or not.

use reframe_core::Project;
use reframe_core::store::ProjectStore;
use reframe_session::library;
use reframe_session::state::EditorState;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::error::{Code, Result, ToolError};
use crate::look::Look;
use crate::time::Time;
use crate::{Effect, Reply, Started, look, view};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// What applying it would change
    Changes,
    /// Pictures of it
    Look,
    /// Bring it into the project, as one undo step
    Apply,
    /// Make a project of its own from it, beside this one
    Keep,
    /// Throw it away
    Discard,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    /// Its number, from the result of the helper
    pub draft: u32,
    #[serde(rename = "do")]
    pub what: What,
    /// For `look`: exactly these moments. Without it, 12 spread over all of it
    pub at: Option<Vec<Time>>,
}

impl Draft {
    pub fn effect(&self) -> Effect {
        match self.what {
            What::Changes | What::Look => Effect::Read,
            What::Apply | What::Discard => Effect::Edit,
            What::Keep => Effect::File,
        }
    }
}

pub fn start(state: &mut EditorState, turn: &str, args: &Draft) -> Result<Started> {
    let number = args.draft;
    Ok(match args.what {
        What::Changes => {
            let receipt = state.draft_changes(number)?;
            Started::Done(view::receipt(state, &receipt, &[], true)?)
        }
        What::Look => {
            let wanted = Look {
                media: None,
                still: None,
                language: None,
                layer: None,
                outlines: None,
                at: args.at.clone(),
                from: None,
                to: None,
                count: None,
                per_shot: None,
                area: None,
                detail: None,
                grid: None,
            };
            Started::Work(look::look(state.draft_view(number)?, &wanted)?)
        }
        What::Apply => {
            let receipt = state.apply_draft(number, turn)?;
            Started::Done(view::receipt(state, &receipt, &[], false)?)
        }
        What::Keep => Started::Work(keep(state, number)?),
        What::Discard => {
            state.discard_draft(number)?;
            Started::Done(Reply::json(&json!({ "discarded": number }))?)
        }
    })
}

/// Copying media can take minutes, so it runs beside the session. The draft stays.
fn keep(state: &EditorState, number: u32) -> Result<crate::Work> {
    let root = state.folder().map(ToOwned::to_owned);
    let root =
        root.ok_or_else(|| ToolError::not_now("the project is not saved in a folder yet"))?;
    let notes = state.drafts();
    let label = notes.iter().find(|note| note.number == number);
    let label = label.map(|note| note.label.clone()).unwrap_or_default();
    let mut project: Project = state.draft_project(number)?.clone();
    let short: String = label.chars().take(40).collect();
    project.name = format!("{} - {}", project.name, short.trim());
    let beside = root.parent().map(ToOwned::to_owned);
    let beside =
        beside.ok_or_else(|| ToolError::not_now("there is no place beside the project"))?;
    Ok(Box::new(move |_| {
        let folder = library::free_folder(&beside, &project.name);
        ProjectStore::copy_of(&root, &project, &folder)
            .map_err(|error| ToolError::new(Code::Failed, error.to_string()))?;
        Reply::json(&json!({ "kept_as": project.name, "next": "discard the draft now" }))
    }))
}
