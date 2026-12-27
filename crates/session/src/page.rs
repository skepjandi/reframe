//! Scenes in HTML and CSS: putting one on the timeline, changing its text, and taking it in from a
//! file and out to one.

mod foreign;
pub(crate) mod layers;
mod motion;
pub mod ready;

use std::collections::HashMap;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::{Fit, Source};
use reframe_core::page::Page;
use reframe_core::{AssetKind, ClipKind, Id, Operation, TICKS_PER_SECOND, Ticks, TrackKind};
use reframe_html::clean::{Unclean, clean};
use reframe_render::{Placed, RenderOptions, Renderer};
use serde_json::json;

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::media::STILL_DURATION;
use crate::shelf::Plan;
use crate::snapshots::graphic_on_canvas;
use crate::state::EditorState;
use crate::vector::keep;

pub(crate) use foreign::ENDINGS;
use foreign::{Beside, MAX_PICTURE_BYTES};

/// Time to read what has arrived, after which a page stands still.
const READING: Ticks = Ticks(3 * TICKS_PER_SECOND);

/// How long a scene shows that a person adds.
fn long_enough(page: &Page) -> Ticks {
    let moves = page.length().unwrap_or_default();
    Ticks(moves.0 + READING.0).max(STILL_DURATION)
}

fn holds(element: &Placed, at: [f64; 2]) -> bool {
    let [a, b, c, d, e, f] = element.transform;
    let Some(back) = (Affine { a, b, c, d, e, f }).inverse() else {
        return false;
    };
    let is_in = |[x, y]: [f64; 2], [left, top, width, height]: [f64; 4]| {
        (left..=left + width).contains(&x) && (top..=top + height).contains(&y)
    };
    is_in(back.apply(at), element.rect) && element.cut.is_none_or(|cut| is_in(at, cut))
}

impl EditorState {
    /// Brings in an HTML file, a folder with one or a ZIP file, with the pictures and styles beside
    /// it, as one undo step. `data.notes` says what was left out.
    ///
    /// # Errors
    /// When nothing of it can be shown; nothing has changed then.
    pub fn import_page(
        &mut self,
        path: &Path,
        credit: &str,
        start: Option<Ticks>,
    ) -> Result<Outcome> {
        let (html, beside) = foreign::open(path)?;
        let name = path.file_name().map(|name| name.to_string_lossy());
        let source = Source {
            file: name.unwrap_or_default().chars().take(200).collect(),
            credit: credit.trim().to_owned(),
        };
        self.take_page(&html, beside, source, start)
    }

    /// The same for a text from the clipboard, which has nothing beside it.
    pub fn paste_page(&mut self, html: &str) -> Result<Outcome> {
        let source = Source {
            file: "HTML".to_owned(),
            credit: String::new(),
        };
        self.take_page(html, Beside::default(), source, None)
    }

    fn take_page(
        &mut self,
        html: &str,
        mut beside: Beside,
        source: Source,
        start: Option<Ticks>,
    ) -> Result<Outcome> {
        let canvas = &self.project().canvas;
        let size = (canvas.width, canvas.height);
        // One that is allowed as it is keeps its text, down to the comments.
        let whole = Page::new(html);
        let is_ours = html.len() <= reframe_core::page::MAX_PAGE_BYTES
            && whole.problem().is_none()
            && whole.assets().is_empty();
        let (page, notes) = match is_ours {
            true => (whole, Vec::new()),
            false => {
                let made = clean(html, size, &mut beside).map_err(|why| {
                    AppError::invalid(match why {
                        Unclean::TooLarge => "this is too large",
                        Unclean::Nothing => "there is nothing to show in this page",
                        Unclean::TooMuch => "there is too much in this page",
                    })
                })?;
                (Page::new(made.html), made.notes)
            }
        };
        let shown = page.assets();
        let mut plan = Plan::new(self);
        let mut real = HashMap::new();
        for place in shown {
            let Some(picture) = beside.picture(place) else {
                continue;
            };
            let file = keep(picture).map_err(|error| AppError::io("keeping a picture", error))?;
            let asset = self.import_into(&mut plan, &file, AssetKind::Image, None)?;
            real.insert(place, asset);
        }
        let html = page.with_addresses(&mut |place| {
            format!("media:{}", real.get(&place).copied().unwrap_or(place))
        });
        let mut page = Page::new(html.map_err(|error| AppError::invalid(error.to_string()))?);
        page.source = Some(source);
        let duration = long_enough(&page);
        let mut made = self.place_page(plan, page, start, Some(duration))?;
        made.data = json!({ "notes": notes });
        Ok(made)
    }

    /// The pages that come with reframe.
    pub fn pages(&self) -> Outcome {
        let pages = ready::READY.iter();
        let pages = pages.map(
            |page| json!({ "id": page.id, "name": page.name, "description": page.description }),
        );
        Outcome::data(json!({ "pages": pages.collect::<Vec<_>>() }))
    }

    /// Adds one of them.
    pub fn add_ready_page(&mut self, id: &str, start: Option<Ticks>) -> Result<Outcome> {
        let page = ready::ready(id);
        let page = page.ok_or_else(|| AppError::missing("there is no such page"))?;
        let page = Page::new(page.html);
        let duration = long_enough(&page);
        self.place_page(Plan::new(self), page, start, Some(duration))
    }

    /// Writes a page as a file that opens in a browser, with its pictures in it. `data.notes` says
    /// what may look different there.
    pub fn save_page(&self, clip: Option<Id>, path: &Path) -> Result<Outcome> {
        if self.folder().is_some_and(|folder| path.starts_with(folder)) {
            return Err(AppError::invalid(
                "choose a place outside of the project folder",
            ));
        }
        let clip = self.page_clip(clip)?;
        let ClipKind::Page(page) = &self.clip(clip)?.kind else {
            return Err(AppError::state("select an HTML scene first"));
        };
        let mut notes: Vec<String> = Vec::new();
        let mut failed = None;
        let html = page.with_addresses(&mut |asset| {
            let file = self.media_path(asset);
            let file = file.and_then(|file| crate::files::read(&file, MAX_PICTURE_BYTES));
            match file {
                Ok(file) => {
                    let kind = foreign::kind(&file).unwrap_or_else(|| {
                        notes.push("not every browser shows all pictures in it".to_owned());
                        "image/*"
                    });
                    format!("data:{kind};base64,{}", STANDARD.encode(file))
                }
                Err(error) => {
                    failed.get_or_insert(error);
                    String::new()
                }
            }
        });
        if let Some(error) = failed {
            return Err(error);
        }
        let html = html.map_err(|error| AppError::invalid(error.to_string()))?;
        crate::files::write(path, &html)?;
        notes.dedup();
        Ok(Outcome::data(json!({ "notes": notes })))
    }
}

impl EditorState {
    /// Puts a page above the main track at `start`, or at the playhead, for `duration` or as long as it
    /// moves. `own` keeps its shape in place of laying it out for the canvas.
    pub fn add_page(
        &mut self,
        html: &str,
        source: Option<Source>,
        own: bool,
        start: Option<Ticks>,
        duration: Option<Ticks>,
    ) -> Result<Outcome> {
        let mut page = Page::new(html);
        page.source = source;
        if own {
            page.fit = Fit::Own;
        }
        self.place_page(Plan::new(self), page, start, duration)
    }

    /// Finishes a plan with a page in it, as one undo step.
    fn place_page(
        &mut self,
        mut plan: Plan,
        page: Page,
        start: Option<Ticks>,
        duration: Option<Ticks>,
    ) -> Result<Outcome> {
        let start = start.unwrap_or(self.playhead());
        // A text that is refused is told by the operation, which also knows how long it may be.
        let small = page.html().len() <= reframe_core::page::MAX_PAGE_BYTES;
        let length = small.then(|| page.length()).flatten();
        let duration = duration.or(length).unwrap_or(STILL_DURATION);
        let kind = ClipKind::Page(Box::new(page));
        let clip = plan.place(TrackKind::Overlay, kind, start, duration)?;
        self.follow_new(&mut plan.ops, start);
        self.finish_plan(plan, &[clip])
    }

    /// The name of the words of the selected scene that are seen at a place of the canvas, for
    /// [`set_control`](EditorState::set_control).
    ///
    /// # Errors
    /// When no scene is selected, or it cannot be drawn.
    pub fn page_words_at(&self, clip: Option<Id>, at: [f64; 2]) -> Result<Option<String>> {
        let clip = self.clip(self.page_clip(clip)?)?;
        let time = self.playhead_in(&clip);
        let time = time.ok_or_else(|| AppError::state("the scene is not shown now"))?;
        let renderer = Renderer::new(self.root(), RenderOptions::default())?;
        let shown = Ticks(clip.start.0.saturating_add(time.0));
        let Some(boxes) = renderer.page_boxes(self.project(), clip.id, shown)? else {
            return Ok(None);
        };
        let canvas = self.project().size_around(clip.id).map(f64::from);
        let map = graphic_on_canvas(canvas, &clip, time, boxes.size.map(f64::from));
        let Some(at) = map.inverse().map(|back| back.apply(at)) else {
            return Ok(None);
        };
        // The last one lies on top.
        let mut there = boxes
            .elements
            .into_iter()
            .rev()
            .filter(|one| holds(one, at));
        Ok(there.find_map(|one| one.control))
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
