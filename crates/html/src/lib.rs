//! What an HTML page in a project may contain (`docs/wiki/html-pages.md`).
//!
//! A page can come from a stranger. [`check`] is the only way in: it knows what is allowed and
//! refuses everything else, with the line. It is stricter than a browser, so that whoever draws the
//! page cannot read it differently.

pub mod clean;
pub mod edit;
mod lists;
mod style;
mod tags;
mod time;
mod tree;

pub use style::media;

use std::collections::BTreeSet;
use std::fmt;
use std::ops::Range;

/// Of the whole text.
pub const MAX_BYTES: usize = 256 * 1024;
pub const MAX_ELEMENTS: usize = 2_000;
/// Elements inside of each other.
pub const MAX_DEPTH: usize = 32;
/// Of all styles together.
pub const MAX_RULES: usize = 1_000;
pub const MAX_DECLARATIONS: usize = 8_000;
pub const MAX_PICTURES: usize = 50;
/// Elements that move at the same time are worked out for every frame.
pub const MAX_ANIMATIONS: usize = 500;
/// Pixels on each side.
pub const SIDES: std::ops::RangeInclusive<u32> = 16..=4096;
pub const MAX_SECONDS: f64 = 600.0;
/// More would not help anybody to correct the page.
pub const MAX_PROBLEMS: usize = 50;

/// A page that may be drawn. All ranges are bytes of the text it was read from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub width: u32,
    pub height: u32,
    /// Until the last animation is over; an endless one counts one round. 0 for a page that stands
    /// still.
    pub seconds: f64,
    /// Elements with `data-control`, whose words can be changed.
    pub texts: Vec<Text>,
    /// Custom properties of `:root`.
    pub values: Vec<Value>,
    pub pictures: Vec<Picture>,
    /// Families that the page asks for, without the general ones, each once.
    pub fonts: Vec<String>,
    /// Signs beyond ASCII that it shows, each once: not every font has them.
    pub signs: BTreeSet<char>,
    /// Elements with an `id`.
    pub elements: Vec<Element>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    /// What `data-control` says.
    pub name: String,
    pub words: String,
    /// Between the tags. What is put there goes through [`escaped`].
    pub at: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    /// With the two dashes.
    pub name: String,
    pub value: String,
    pub kind: ValueKind,
    pub at: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Color,
    Length,
    Number,
    Text,
}

/// A picture of the project: `media:<id>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub media: u64,
    /// The whole address.
    pub at: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub id: String,
    /// From the opening tag to the end of the closing one.
    pub at: Range<usize>,
}

/// Why a page is refused, in words for whoever wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// From 1.
    pub line: usize,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// Reads a page.
///
/// # Errors
/// Everything that is wrong with it, at most [`MAX_PROBLEMS`].
pub fn check(html: &str) -> Result<Page, Vec<Problem>> {
    let mut report = Report::new(html);
    if html.len() > MAX_BYTES {
        let most = MAX_BYTES / 1024;
        report.add(0, format!("the page is larger than {most} KB"));
        return Err(report.problems());
    }
    let page = tags::read(html, &mut report);
    match report.found.is_empty() {
        true => Ok(page),
        false => Err(report.problems()),
    }
}

/// Words as they stand between two tags.
pub fn escaped(words: &str) -> String {
    let mut text = String::with_capacity(words.len());
    for sign in words.chars() {
        match sign {
            '&' => text.push_str("&amp;"),
            '<' => text.push_str("&lt;"),
            '>' => text.push_str("&gt;"),
            sign if tags::is_control(sign) => {}
            sign => text.push(sign),
        }
    }
    text
}

/// Collects what is wrong.
struct Report<'a> {
    html: &'a str,
    /// Where, and what.
    found: Vec<(usize, String)>,
}

impl<'a> Report<'a> {
    fn new(html: &'a str) -> Report<'a> {
        let found = Vec::new();
        Report { html, found }
    }

    fn add(&mut self, at: usize, message: impl Into<String>) {
        if !self.is_full() {
            self.found.push((at, message.into()));
        }
    }

    fn is_full(&self) -> bool {
        self.found.len() >= MAX_PROBLEMS
    }

    fn problems(mut self) -> Vec<Problem> {
        self.found.sort_by_key(|(at, _)| *at);
        let bytes = self.html.as_bytes();
        let (mut line, mut last) = (1, 0);
        let numbered = self.found.into_iter().map(|(at, message)| {
            let at = at.min(bytes.len());
            line += bytes[last..at]
                .iter()
                .filter(|&&byte| byte == b'\n')
                .count();
            last = at;
            Problem { line, message }
        });
        numbered.collect()
    }
}

/// A piece of the page for a message: short, and on one line.
fn short(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(40) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}
