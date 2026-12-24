//! Who made an edit. A turn of the agent is one request of the user and everything the agent did
//! for it, which the user can see and take back as a whole.

use serde::{Deserialize, Serialize};

use crate::history::GestureId;

/// The longest turn id, agent name and label kept.
const MAX_TEXT: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case", deny_unknown_fields)]
pub enum Author {
    #[default]
    User,
    Agent {
        /// The same for every edit of one turn.
        turn: String,
        /// Which agent or helper it was.
        name: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    pub author: Author,
    /// What the edit is for, in words ("Tighten the intro"); without one the operation's name says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl Origin {
    pub fn agent(turn: &str, name: &str, label: Option<&str>) -> Origin {
        let short = |text: &str| text.chars().take(MAX_TEXT).collect::<String>();
        Origin {
            author: Author::Agent {
                turn: short(turn),
                name: short(name),
            },
            label: label.map(short).filter(|label| !label.trim().is_empty()),
        }
    }

    pub fn turn(&self) -> Option<&str> {
        match &self.author {
            Author::User => None,
            Author::Agent { turn, .. } => Some(turn),
        }
    }

    pub(crate) fn is_plain(&self) -> bool {
        *self == Origin::default()
    }
}

/// How an operation is recorded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entered {
    /// Consecutive operations of one gesture become one undo step.
    pub gesture: Option<GestureId>,
    pub origin: Origin,
}

impl From<Option<GestureId>> for Entered {
    fn from(gesture: Option<GestureId>) -> Entered {
        Entered {
            gesture,
            origin: Origin::default(),
        }
    }
}

impl From<Origin> for Entered {
    fn from(origin: Origin) -> Entered {
        Entered {
            gesture: None,
            origin,
        }
    }
}
