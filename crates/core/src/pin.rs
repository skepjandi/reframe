//! Notes on the picture. The user points at a place and a time and writes what should change there;
//! they or an agent do it and say so. Nothing is rendered from them, and templates leave them out.

use serde::{Deserialize, Serialize};

use crate::project::Id;
use crate::time::Ticks;
use crate::visual::{FieldResult, check};

pub const MAX_PINS: usize = 500;
pub const MAX_PIN_CHARS: usize = 1_000;
pub const MAX_PIN_CLIPS: usize = 20;

/// A part of the picture, as fractions of its width and height. A point has no size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub width: f64,
    #[serde(default)]
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub id: Id,
    pub text: String,
    /// It moves along with the main-track clip under it.
    pub from: Ticks,
    /// The same as `from` for a moment.
    pub to: Ticks,
    /// `None` is the whole picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<Area>,
    /// What was there when it was written. A clip that was deleted since is still named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<Id>,
    /// What was done about it. A note without an answer is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
}

impl Area {
    pub fn validate(&self) -> FieldResult {
        let inside = |from: f64, size: f64| from >= 0.0 && size >= 0.0 && from + size <= 1.0;
        check(
            inside(self.x, self.width) && inside(self.y, self.height),
            "pin.area",
        )
    }
}

fn is_text(text: &str) -> bool {
    text.chars().count() <= MAX_PIN_CHARS && !text.contains('\0')
}

impl Pin {
    pub fn validate(&self) -> FieldResult {
        let said = !self.text.trim().is_empty() && is_text(&self.text);
        check(said, "pin.text")?;
        check(Ticks::ZERO <= self.from && self.from <= self.to, "pin.time")?;
        self.area.map_or(Ok(()), |area| area.validate())?;
        check(self.clips.len() <= MAX_PIN_CLIPS, "pin.clips")?;
        check(self.answer.as_deref().is_none_or(is_text), "pin.answer")
    }

    pub fn is_open(&self) -> bool {
        self.answer.is_none()
    }
}
