//! Notes on the picture, as the user writes them and as they are shown.

use reframe_core::pin::{Area, MAX_PIN_CLIPS, Pin};
use reframe_core::{Id, Operation, Ticks};
use serde::{Deserialize, Serialize};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PinJson {
    pub id: u64,
    pub text: String,
    pub from: i64,
    /// The same as `from` for a moment.
    pub to: i64,
    pub area: Option<Area>,
    pub clips: Vec<u64>,
    /// A clip it was about is gone.
    pub lost: bool,
    /// What was done about it; `null` while it is open.
    pub answer: Option<String>,
}

impl EditorState {
    /// Adds a note at `from`, or at the playhead. It remembers the clips that are seen then.
    pub fn add_pin(
        &mut self,
        text: &str,
        from: Option<Ticks>,
        to: Option<Ticks>,
        area: Option<Area>,
    ) -> Result<Outcome> {
        let from = from.unwrap_or(self.playhead);
        let pin = Pin {
            id: Id(0),
            text: text.trim().to_owned(),
            from,
            to: to.unwrap_or(from),
            area,
            clips: self.clips_shown_at(from),
            answer: None,
        };
        let pin = Box::new(pin);
        self.batch(vec![Operation::AddPin { pin }])
    }

    /// Changes what a note says or how it was answered. `Some(None)` opens it again.
    pub fn set_pin(
        &mut self,
        pin: Id,
        text: Option<&str>,
        answer: Option<Option<&str>>,
    ) -> Result<Outcome> {
        let known = self.project().pins.iter().find(|known| known.id == pin);
        let missing = || AppError::missing(format!("note {pin} does not exist"));
        let mut pin = Box::new(known.ok_or_else(missing)?.clone());
        if let Some(text) = text {
            text.trim().clone_into(&mut pin.text);
        }
        if let Some(answer) = answer {
            pin.answer = answer.map(|answer| answer.trim().to_owned());
        }
        self.batch(vec![Operation::SetPin { pin }])
    }

    pub fn remove_pin(&mut self, pin: Id) -> Result<Outcome> {
        self.batch(vec![Operation::RemovePin { pin }])
    }

    /// From the front to the back.
    fn clips_shown_at(&self, time: Ticks) -> Vec<Id> {
        let timeline = &self.project().timeline;
        let tracks = timeline.overlay.iter().rev().chain([&timeline.main]);
        let clips = tracks
            .filter(|track| !track.hidden)
            .flat_map(|track| &track.clips);
        let shown =
            clips.filter(|clip| clip.start <= time && clip.end().is_ok_and(|end| time < end));
        shown.map(|clip| clip.id).take(MAX_PIN_CLIPS).collect()
    }

    pub(crate) fn pins_snapshot(&self) -> Vec<PinJson> {
        let project = self.project();
        let pins = project.pins.iter().map(|pin| PinJson {
            id: pin.id.0,
            text: pin.text.clone(),
            from: pin.from.0,
            to: pin.to.0,
            area: pin.area,
            clips: pin.clips.iter().map(|clip| clip.0).collect(),
            lost: pin.clips.iter().any(|clip| project.clip(*clip).is_none()),
            answer: pin.answer.clone(),
        });
        pins.collect()
    }
}
