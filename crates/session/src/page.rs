//! Scenes in HTML and CSS: putting one on the timeline and changing its text.

use reframe_core::graphic::{Fit, Source};
use reframe_core::page::Page;
use reframe_core::{ClipKind, Id, Operation, Ticks};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::media::STILL_DURATION;
use crate::state::EditorState;

impl EditorState {
    /// Puts a page above the main track at `start`, or at the playhead, for as long as it moves.
    /// `own` keeps its shape in place of laying it out for the canvas.
    pub fn add_page(
        &mut self,
        html: &str,
        source: Option<Source>,
        own: bool,
        start: Option<Ticks>,
    ) -> Result<Outcome> {
        let mut page = Page::new(html);
        page.source = source;
        if own {
            page.fit = Fit::Own;
        }
        let start = start.unwrap_or(self.playhead());
        // A text that is refused is told by the operation, which also knows how long it may be.
        let small = html.len() <= reframe_core::page::MAX_PAGE_BYTES;
        let length = small.then(|| page.length()).flatten();
        let duration = length.unwrap_or(STILL_DURATION);
        let (track, mut ops) = self.overlay_for(start, duration, None);
        ops.push(Operation::AddClip {
            track,
            kind: ClipKind::Page(Box::new(page)),
            start,
            duration,
            trim_in: Ticks::ZERO,
        });
        self.follow_new(&mut ops, start);
        let made = self.batch(ops)?;
        Ok(self.selecting(made))
    }

    fn page_clip(&self, clip: Option<Id>) -> Result<Id> {
        let clip = self.clip(self.primary_or(clip)?)?;
        match clip.kind {
            ClipKind::Page(_) => Ok(clip.id),
            _ => Err(AppError::state("select an HTML scene first")),
        }
    }

    /// Puts another page in the place of the one in a clip.
    pub fn set_page(&mut self, clip: Option<Id>, html: &str) -> Result<Outcome> {
        let clip = self.page_clip(clip)?;
        self.batch(vec![Operation::SetPage {
            clip,
            html: html.to_owned(),
            fit: None,
        }])
    }

    /// Changes one element of a page, by its `id`.
    pub fn set_page_element(
        &mut self,
        clip: Option<Id>,
        element: &str,
        html: &str,
    ) -> Result<Outcome> {
        let clip = self.page_clip(clip)?;
        self.batch(vec![Operation::SetPageElement {
            clip,
            element: element.to_owned(),
            html: html.to_owned(),
        }])
    }
}
