//! What goes along with a message: what the user looks at, and what they changed by hand since the
//! agent last worked.

use reframe_core::Id;
use reframe_session::state::EditorState;
use reframe_tools::time::show;
use serde::Serialize;

const MAX_CLIPS: usize = 20;
const MAX_CHANGES: usize = 20;
/// Goes along with the message after a request that did not get to its end.
const UNFINISHED: &str = "The last request did not get to its end. If the user wants to go on with it, first look at the project and its exports: what was done there counts, also if you got no result for it. Do not make an export again or repeat anything that costs money if it is there already.";

/// One piece the user can take away before sending.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chip {
    /// `selection`, `playhead` or `changes`.
    pub kind: &'static str,
    /// For the interface to word: a number of clips or changes, or a time.
    pub value: String,
    #[serde(skip)]
    text: String,
}

fn numbers(clips: &[Id]) -> String {
    let shown = clips.iter().take(MAX_CLIPS).map(Id::to_string);
    let mut text = shown.collect::<Vec<_>>().join(", ");
    if clips.len() > MAX_CLIPS {
        text.push_str(" and more");
    }
    text
}

/// What there is to tell now. `seen` is the revision the agent last left the project at.
pub fn chips(state: &EditorState, seen: Option<u64>) -> Vec<Chip> {
    let mut chips = Vec::new();
    let selected = state.selection().clips();
    if !selected.is_empty() {
        chips.push(Chip {
            kind: "selection",
            value: selected.len().to_string(),
            text: format!("Selected clips: {}", numbers(selected)),
        });
    }
    if state.project().clip_count() > 0 {
        let at = show(state.playhead());
        chips.push(Chip {
            kind: "playhead",
            text: format!("The playhead is at {at}"),
            value: at,
        });
    }
    if let Some(seen) = seen {
        let changes = state.changes_by_user(seen);
        let (count, text) = match changes {
            Some(changes) => {
                let lines =
                    changes.iter().rev().take(MAX_CHANGES).map(|change| {
                        format!("- {} (clips {})", change.label, numbers(&change.clips))
                    });
                let lines = lines.collect::<Vec<_>>().join("\n");
                (
                    changes.len().to_string(),
                    format!(
                        "What the user changed by hand since your last turn, newest first. Keep it unless they ask for something else:\n{lines}"
                    ),
                )
            }
            None => (
                "many".to_owned(),
                "The user changed a lot by hand since your last turn. Read the project again."
                    .to_owned(),
            ),
        };
        if count != "0" {
            chips.push(Chip {
                kind: "changes",
                value: count,
                text,
            });
        }
    }
    chips
}

/// The chips the user left, as the model reads them.
pub fn text(chips: &[Chip], without: &[String], unfinished: bool) -> Option<String> {
    let kept = chips
        .iter()
        .filter(|chip| !without.iter().any(|kind| kind == chip.kind));
    let mut kept: Vec<&str> = kept.map(|chip| chip.text.as_str()).collect();
    if unfinished {
        kept.push(UNFINISHED);
    }
    (!kept.is_empty()).then(|| kept.join("\n"))
}
