//! Draws HTML pages (`docs/wiki/html-pages.md`). Only this crate knows the engine, Blitz, so that it
//! can be replaced.
//!
//! A [`Stage`] shows one page in one size. Its engine works in a thread of its own: a page that
//! makes it crash or never finish costs that thread and nothing else.

mod engine;
mod loading;
mod painter;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use reframe_frame::Frame;
use reframe_html::Problem;

/// How long one picture may take. The slowest page that passes the check is far below it.
const PATIENCE: Duration = Duration::from_secs(20);
/// Working out styles goes deep into nested elements.
const STACK: usize = 16 << 20;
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

/// One page in one size.
pub struct Stage {
    ask: Sender<f64>,
    answer: Receiver<Result<Arc<Frame>>>,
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
        let (ask, asked) = channel();
        let (answers, answer) = channel();
        let html = html.to_owned();
        let work = move || {
            let mut engine = engine::Engine::new(html, layout, scale, &props);
            for seconds in asked {
                if answers.send(engine.frame(seconds)).is_err() {
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new()
            .name("reframe-page".to_owned())
            .stack_size(STACK);
        thread.spawn(work).map_err(|_| PageError::Crashed)?;
        Ok(Stage {
            ask,
            answer,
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
        let seconds = match self.stands_still {
            true => 0.0,
            false => seconds.clamp(0.0, reframe_html::MAX_SECONDS),
        };
        if let Some(error) = &self.broken {
            return Err(error.clone());
        }
        if let Some((at, frame)) = &self.last
            && *at == seconds
        {
            return Ok(Arc::clone(frame));
        }
        let answer = match self.ask.send(seconds) {
            Ok(()) => self.answer.recv_timeout(PATIENCE),
            Err(_) => Err(RecvTimeoutError::Disconnected),
        };
        let result = match answer {
            Ok(result) => result,
            // The thread cannot be ended from here. It ends when it is done, as nobody asks again.
            Err(RecvTimeoutError::Timeout) => Err(PageError::TooSlow),
            Err(RecvTimeoutError::Disconnected) => Err(PageError::Crashed),
        };
        match &result {
            Ok(frame) => self.last = Some((seconds, Arc::clone(frame))),
            Err(PageError::TooMuch(_)) => {}
            Err(error) => self.broken = Some(error.clone()),
        }
        result
    }
}
