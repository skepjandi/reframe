//! Draws HTML pages (`docs/wiki/html-pages.md`). Only this crate knows the engine, Blitz, so that it
//! can be replaced.
//!
//! A [`Stage`] shows one page in one size. Its engine works in a thread of its own: a page that
//! makes it crash or never finish costs that thread and nothing else.

mod boxes;
mod engine;
mod loading;
mod painter;
pub mod parts;
pub mod values;

use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use reframe_frame::Frame;
use reframe_html::Problem;

/// How long one picture may take. The slowest page that passes the check is far below it.
const PATIENCE: Duration = Duration::from_secs(20);
/// Working out styles goes deep into nested elements.
const STACK: usize = 16 << 20;
/// Moments that are read at once, so that a page that is too slow is found out.
const MOMENTS: usize = 40;
/// Pixels on the longer side.
pub const MAX_SIDE: f64 = 8192.0;

pub type Result<T> = std::result::Result<T, PageError>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PageError {
    #[error("the page is not allowed: {}", .0.first().map(ToString::to_string).unwrap_or_default())]
    Refused(Vec<Problem>),
    /// More than a device should have to do for one picture.
    #[error("the page has too many {0} at the same time")]
    TooMuch(&'static str),
    #[error("the page took too long to draw")]
    TooSlow,
    #[error("the page could not be drawn")]
    Crashed,
}

/// A font file: TrueType or OpenType.
pub type FontFile = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// What a page is shown with.
#[derive(Clone, Default)]
pub struct Props {
    /// The page can use these and no others. The first ones stand in for a font that is missing, and
    /// for signs that a font does not have.
    pub fonts: Vec<FontFile>,
    /// The pictures of the project that the page names.
    pub pictures: Vec<(u64, Arc<Frame>)>,
}

/// An element that has a name or words of its own, at one time. In pixels of the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub id: Option<String>,
    /// Its `data-control`.
    pub control: Option<String>,
    /// Directly in it, not in elements inside, with one space between them. As they are written:
    /// `text-transform` does not count.
    pub words: String,
    /// Left, top, width and height, before `transform` moves, turns or scales it.
    pub rect: [f64; 4],
    /// `x' = a x + c y + e`, `y' = b x + d y + f`: all CSS transforms of the element and of those
    /// around it.
    pub transform: [f64; 6],
    /// Left, top, width and height of what `overflow` of the elements around leaves, as it is seen.
    /// `None` when none of them cuts.
    pub cut: Option<[f64; 4]>,
    pub font_size: f64,
    /// Of the words. See-through when a gradient fills them.
    pub color: [u8; 4],
    /// With those of the elements around.
    pub opacity: f64,
}

impl Placed {
    /// The corners as they are seen, clockwise from the left top one.
    pub fn corners(&self) -> [[f64; 2]; 4] {
        let [left, top, width, height] = self.rect;
        let [a, b, c, d, e, f] = self.transform;
        let (right, bottom) = (left + width, top + height);
        [[left, top], [right, top], [right, bottom], [left, bottom]]
            .map(|[x, y]| [a * x + c * y + e, b * x + d * y + f])
    }
}

type Work = Box<dyn FnOnce(&mut engine::Engine) + Send>;

/// One page in one size.
pub struct Stage {
    ask: Sender<Work>,
    last: Option<(f64, Arc<Frame>)>,
    broken: Option<PageError>,
    /// Without an animation all pictures are the same.
    stands_still: bool,
}

impl Stage {
    /// `layout` is the size it is laid out for instead of its own. `scale` is pixels of the picture
    /// for one of the page.
    ///
    /// # Errors
    /// [`PageError::Refused`] when the page does not pass the check. It is made here again, so that
    /// nothing else can ever be drawn.
    pub fn new(html: &str, layout: Option<[u32; 2]>, scale: f64, props: Props) -> Result<Stage> {
        let page = reframe_html::check(html).map_err(PageError::Refused)?;
        let layout = layout.unwrap_or([page.width, page.height]);
        let longer = f64::from(layout[0].max(layout[1]).max(1));
        let scale = scale.clamp(1.0 / 64.0, MAX_SIDE / longer);
        let (ask, asked) = channel::<Work>();
        let html = html.to_owned();
        let work = move || {
            let mut engine = engine::Engine::new(html, layout, scale, &props);
            for work in asked {
                work(&mut engine);
            }
        };
        let thread = std::thread::Builder::new()
            .name("reframe-page".to_owned())
            .stack_size(STACK);
        thread.spawn(work).map_err(|_| PageError::Crashed)?;
        Ok(Stage {
            ask,
            last: None,
            broken: None,
            stands_still: page.seconds == 0.0,
        })
    }

    /// The time it is at. A later one is reached quickly; for an earlier one the page is laid out
    /// from the start.
    pub fn at(&self) -> f64 {
        self.last.as_ref().map_or(0.0, |(at, _)| *at)
    }

    /// The page at a time, with a see-through background. The same time always gives the same
    /// picture, whatever was asked for before.
    ///
    /// # Errors
    /// [`PageError::TooMuch`] at this time. [`PageError::TooSlow`] and [`PageError::Crashed`], and
    /// the same again from then on.
    pub fn frame(&mut self, seconds: f64) -> Result<Arc<Frame>> {
        let seconds = self.moment(seconds);
        if let Some((at, frame)) = &self.last
            && *at == seconds
            && self.broken.is_none()
        {
            return Ok(Arc::clone(frame));
        }
        let frame = self.ask(move |engine| engine.frame(seconds))??;
        self.last = Some((seconds, Arc::clone(&frame)));
        Ok(frame)
    }

    /// The elements with a name or words at a time, in the order in which they are drawn. Those that
    /// are not shown (`display: none`) and parts of an `<svg>` are left out.
    ///
    /// # Errors
    /// [`PageError::TooSlow`] and [`PageError::Crashed`], and the same again from then on.
    pub fn boxes(&mut self, seconds: f64) -> Result<Vec<Placed>> {
        let seconds = self.moment(seconds);
        self.ask(move |engine| engine.boxes(seconds))
    }

    /// What the page is made of at a time, for turning it into layers.
    ///
    /// # Errors
    /// [`PageError::TooSlow`] and [`PageError::Crashed`], and the same again from then on.
    pub fn parts(&mut self, seconds: f64) -> Result<Option<parts::Part>> {
        let seconds = self.moment(seconds);
        self.ask(move |engine| engine.parts(seconds))
    }

    /// How everything looks at each of these times.
    ///
    /// # Errors
    /// Those of [`Stage::parts`].
    pub fn looks(&mut self, times: &[f64]) -> Result<Vec<Vec<parts::Look>>> {
        let mut found = Vec::with_capacity(times.len());
        for some in times.chunks(MOMENTS) {
            let some: Vec<f64> = some.iter().map(|at| self.moment(*at)).collect();
            found.extend(self.ask(move |engine| engine.looks(&some))?);
        }
        Ok(found)
    }

    fn moment(&self, seconds: f64) -> f64 {
        match self.stands_still {
            true => 0.0,
            false => seconds.clamp(0.0, reframe_html::MAX_SECONDS),
        }
    }

    fn ask<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&mut engine::Engine) -> T + Send + 'static,
    ) -> Result<T> {
        if let Some(error) = &self.broken {
            return Err(error.clone());
        }
        let (answers, answer) = channel();
        let work = Box::new(move |engine: &mut engine::Engine| {
            // Nobody waits any more when it took too long.
            let _ = answers.send(work(engine));
        });
        let answer = match self.ask.send(work) {
            Ok(()) => answer.recv_timeout(PATIENCE),
            Err(_) => Err(RecvTimeoutError::Disconnected),
        };
        answer.map_err(|error| {
            // The thread cannot be ended from here. It ends when it is done, as nobody asks again.
            let error = match error {
                RecvTimeoutError::Timeout => PageError::TooSlow,
                RecvTimeoutError::Disconnected => PageError::Crashed,
            };
            self.broken = Some(error.clone());
            error
        })
    }
}
