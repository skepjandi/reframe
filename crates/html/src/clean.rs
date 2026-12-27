//! Makes a page from elsewhere into one that is allowed, and says what was left out.
//!
//! This is no second way in. Foreign HTML is repaired as a browser would repair it and written anew
//! with elements that are allowed. Then [`check`](crate::check) reads it like every other page, and
//! what it refuses is taken out until it has nothing to say any more. So what is allowed stands in
//! one place only.

use std::ops::Range;

use html5ever::tendril::TendrilSink;
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{ParseOpts, parse_document};

use crate::lists::{self, why};
use crate::style::{self, Part, What};
use crate::tree::{Handle, Tree};
use crate::{MAX_DEPTH, Report, escaped, short, tags};

/// Of a page from elsewhere, with the pictures in it.
pub const MAX_FOREIGN_BYTES: usize = 40 * 1024 * 1024;
/// Different things that were left out.
pub const MAX_NOTES: usize = 50;
/// Elements inside of each other in a foreign page. What is deeper is left out.
const MAX_FOREIGN_DEPTH: usize = 256;
/// Each round takes out up to [`crate::MAX_PROBLEMS`] things.
const MAX_ROUNDS: usize = 400;

/// What a page needs from beside it.
pub trait Files {
    /// The text of a style sheet, by its address as the page writes it.
    fn style(&mut self, address: &str) -> Option<String>;
    /// Brings a picture into the project. `data:` addresses come here too.
    fn picture(&mut self, address: &str) -> Option<u64>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    pub html: String,
    /// In words for people, each once.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unclean {
    TooLarge,
    /// There is nothing in it, or it is too much for a page however much is taken out.
    Nothing,
    TooMuch,
}

/// Makes a page of `size` pixels, if it does not say its size itself.
///
/// # Errors
/// When nothing would be left of it, or too much.
pub fn clean(html: &str, size: (u32, u32), files: &mut dyn Files) -> Result<Cleaned, Unclean> {
    if html.len() > MAX_FOREIGN_BYTES {
        return Err(Unclean::TooLarge);
    }
    let options = ParseOpts {
        tree_builder: TreeBuilderOpts {
            scripting_enabled: false,
            ..TreeBuilderOpts::default()
        },
        ..ParseOpts::default()
    };
    let read = parse_document(Tree::default(), options).one(html);
    let mut writer = Writer {
        files,
        size,
        lang: String::new(),
        title: String::new(),
        styles: String::new(),
        body: String::new(),
        attributes: String::new(),
        notes: Notes::default(),
    };
    writer.document(&read);
    if writer.body.trim().is_empty() && writer.attributes.is_empty() {
        return Err(Unclean::Nothing);
    }
    let (html, mut notes) = writer.finish();
    let html = settled(html, &mut notes)?;
    Ok(Cleaned {
        html,
        notes: notes.0,
    })
}

#[derive(Default)]
struct Notes(Vec<String>);

impl Notes {
    fn add(&mut self, note: impl Into<String>) {
        let note = note.into();
        if self.0.len() < MAX_NOTES && !self.0.contains(&note) {
            self.0.push(note);
        }
    }
}

struct Writer<'f> {
    files: &'f mut dyn Files,
    size: (u32, u32),
    lang: String,
    title: String,
    styles: String,
    body: String,
    /// Of `<body>`.
    attributes: String,
    notes: Notes,
}

/// What becomes of an element.
enum Fate {
    /// It is written under this name.
    Kept(&'static str),
    /// Only what is in it.
    Opened,
    Gone,
}

fn fate(name: &str, in_svg: bool) -> Fate {
    let own = |list: &[&'static str]| list.iter().copied().find(|known| *known == name);
    if in_svg {
        return own(lists::SVG).map_or(Fate::Gone, Fate::Kept);
    }
    match name {
        "a" | "label" | "font" | "output" | "big" | "tt" | "ruby" | "data" | "slot" => {
            Fate::Kept("span")
        }
        "strike" => Fate::Kept("s"),
        "acronym" => Fate::Kept("abbr"),
        "form" | "fieldset" | "legend" | "details" | "summary" | "dialog" | "address"
        | "hgroup" | "search" | "menu" | "center" | "caption" => Fate::Kept("div"),
        "noscript" | "picture" => Fate::Opened,
        "script" | "style" | "link" | "meta" | "title" | "base" | "template" | "iframe"
        | "object" | "embed" | "video" | "audio" | "canvas" | "input" | "select" | "textarea"
        | "progress" | "meter" | "source" | "track" | "map" | "area" | "math" | "frame"
        | "frameset" | "applet" | "param" | "rt" | "rp" => Fate::Gone,
        _ => own(lists::ELEMENTS)
            .or_else(|| own(lists::EMPTY))
            // An element of the page's own is a line of text to a browser.
            .map_or(Fate::Kept("span"), Fate::Kept),
    }
}

/// The words in an element, whatever else is in it.
fn words(node: &Handle, depth: usize, found: &mut String) {
    if let Some(text) = node.words() {
        found.push_str(&text);
    }
    if depth < MAX_FOREIGN_DEPTH {
        for child in node.children.borrow().iter() {
            words(child, depth + 1, found);
        }
    }
}

fn plain(text: &str) -> String {
    let seen = text.chars().filter(|sign| !tags::is_control(*sign));
    escaped(&seen.collect::<String>())
}

/// Which elements a parent of this kind takes, and what everything else is put into.
fn wrapper(parent: &str) -> Option<(&'static [&'static str], &'static str)> {
    Some(match parent {
        "ul" | "ol" => (&["li"], "li"),
        "dl" => (&["dt", "dd", "div"], "dd"),
        _ => return None,
    })
}

impl Writer<'_> {
    fn document(&mut self, node: &Handle) {
        for child in node.children.borrow().iter() {
            if child.element() == Some("html") {
                self.lang = child.attribute("lang").unwrap_or_default();
                let parts = child.children.borrow();
                for part in parts.iter() {
                    self.half(part);
                }
            }
        }
    }

    /// `<head>` or `<body>`.
    fn half(&mut self, node: &Handle) {
        match node.element().unwrap_or_default() {
            "head" => {
                for child in node.children.borrow().iter() {
                    self.beside(child);
                }
            }
            "body" => {
                self.attributes = self.attributes_of(node, "body", false);
                self.inside(node, &mut vec!["body"], 0);
            }
            "frameset" => self.notes.add("`<frameset>` was left out"),
            _ => {}
        }
    }

    /// What is not drawn itself: styles, the title, the size. Whether it was one of them.
    fn beside(&mut self, node: &Handle) -> bool {
        let text = |node: &Handle| {
            let mut found = String::new();
            words(node, 0, &mut found);
            found
        };
        match node.element().unwrap_or_default() {
            "title" => self.title = text(node),
            "style" => {
                let css = text(node);
                self.sheet(&css, "", node.attribute("media"));
            }
            "link" => self.link(node),
            "meta" => {
                let content = node.attribute("content").unwrap_or_default();
                let sides = content.split_once('x');
                let sides = sides.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                if let (Some("size"), Some(size)) = (node.attribute("name").as_deref(), sides) {
                    self.size = size;
                }
            }
            "script" => self
                .notes
                .add("this page contains programs, which reframe does not run"),
            _ => return false,
        }
        true
    }

    fn link(&mut self, node: &Handle) {
        let kind = node.attribute("rel").unwrap_or_default();
        let is_style = kind
            .split_ascii_whitespace()
            .any(|one| one.eq_ignore_ascii_case("stylesheet"));
        let Some(address) = node.attribute("href").filter(|_| is_style) else {
            return;
        };
        match self.files.style(&address) {
            Some(css) => {
                let folder = address.rsplit_once('/').map_or("", |(folder, _)| folder);
                self.sheet(&css, folder, node.attribute("media"));
            }
            None => self.notes.add(format!(
                "the styles in `{}` were left out: nothing is loaded from elsewhere",
                short(&address)
            )),
        }
    }

    /// Adds styles; addresses in them count from `folder`.
    fn sheet(&mut self, css: &str, folder: &str, media: Option<String>) {
        let css: String = css
            .replace("<!--", " ")
            .replace("-->", " ")
            .replace("</", "<\\/")
            .replace("<!", "<\\!")
            .chars()
            .filter(|sign| !tags::is_control(*sign))
            .collect();
        let css = with_own_lines(&css);
        let css = self.addresses(css.trim_ascii(), folder);
        let media =
            media.filter(|media| !media.trim().is_empty() && !media.contains(['{', '}', '<']));
        match media {
            Some(media) => self
                .styles
                .push_str(&format!("@media {media} {{\n{css}\n}}")),
            None => self.styles.push_str(&css),
        }
        self.styles.push('\n');
    }

    /// Brings the pictures in styles into the project.
    fn addresses(&mut self, css: &str, folder: &str) -> String {
        let mut found = Vec::new();
        urls(&style::read(css, 0), &mut found);
        let mut edits = Vec::new();
        for (at, address) in found {
            let is_whole = address.contains(':') || address.starts_with('/');
            let address = match folder.is_empty() || is_whole {
                true => address,
                false => format!("{folder}/{address}"),
            };
            match self.files.picture(&address) {
                Some(media) => edits.push((at, format!("url(media:{media})"))),
                None => self.missing(&address),
            }
        }
        edited(css, edits)
    }

    fn missing(&mut self, address: &str) {
        self.notes.add(format!(
            "the picture `{}` is not there, or of a kind that cannot be used",
            short(address)
        ));
    }

    /// Everything in an element. `open` are the elements around it, as they were written.
    fn inside(&mut self, node: &Handle, open: &mut Vec<&'static str>, depth: usize) {
        if depth >= MAX_FOREIGN_DEPTH {
            return self
                .notes
                .add("too many elements inside of each other were left out");
        }
        for child in node.children.borrow().iter() {
            if let Some(words) = child.words() {
                self.text(&words, open);
            } else if let Some(name) = child.element() {
                self.element(child, name, open, depth);
            }
        }
    }

    fn text(&mut self, text: &str, open: &[&'static str]) {
        let parent = open.last().copied().unwrap_or_default();
        let is_blank = text.trim_ascii().is_empty();
        if open.contains(&"svg") && !is_blank {
            return self.notes.add("text in a drawing was left out");
        }
        match wrapper(parent) {
            Some((_, around)) if !is_blank => {
                self.body
                    .push_str(&format!("<{around}>{}</{around}>", plain(text)));
            }
            _ if is_blank || !lists::is_table_part(parent) => self.body.push_str(&plain(text)),
            _ => self
                .notes
                .add("text between the cells of a table was left out"),
        }
    }

    fn element(&mut self, node: &Handle, name: &str, open: &mut Vec<&'static str>, depth: usize) {
        let in_svg = open.contains(&"svg");
        // The title of a drawing, and what says something about other elements.
        let is_quiet = (in_svg && matches!(name, "title" | "desc" | "metadata"))
            || matches!(name, "source" | "track" | "param" | "template" | "base");
        // A caption is written before its table.
        if is_quiet || name == "caption" || self.beside(node) {
            return;
        }
        let kept = match fate(name, in_svg) {
            Fate::Kept(kept) => kept,
            Fate::Opened => return self.inside(node, open, depth + 1),
            Fate::Gone => {
                return self
                    .notes
                    .add(format!("`<{}>` was left out{}", short(name), why(name)));
            }
        };
        if kept == "img" {
            return self.picture(node, open);
        }
        // The document around it and an element between it and a list count too.
        if open.len() + 3 >= MAX_DEPTH {
            // Its words stay, without a box of their own.
            return self.inside(node, open, depth + 1);
        }
        let parent = open.last().copied().unwrap_or_default();
        let around = wrapper(parent)
            .filter(|(takes, _)| !takes.contains(&kept))
            .map(|(_, around)| around);
        let kept = match kept {
            "li" if !matches!(parent, "ul" | "ol") => "div",
            "dt" | "dd" if parent != "dl" => "div",
            "button" if open.contains(&"button") => "span",
            kept if lists::NOT_IN_P.contains(&kept) && open.contains(&"p") => "span",
            kept => kept,
        };
        if let Some(around) = around {
            self.body.push_str(&format!("<{around}>"));
            open.push(around);
        }
        if kept == "table" {
            self.captions(node, open, depth);
        }
        let attributes = self.attributes_of(node, kept, in_svg || kept == "svg");
        self.body.push_str(&format!("<{kept}{attributes}>"));
        if !lists::EMPTY.contains(&kept) || in_svg {
            open.push(kept);
            self.inside(node, open, depth + 1);
            open.pop();
            self.body.push_str(&format!("</{kept}>"));
        }
        if let Some(around) = around {
            open.pop();
            self.body.push_str(&format!("</{around}>"));
        }
    }

    /// A caption is not drawn as part of a table yet, so it becomes a line above it.
    fn captions(&mut self, table: &Handle, open: &mut Vec<&'static str>, depth: usize) {
        for child in table.children.borrow().iter() {
            if child.element() == Some("caption") {
                let attributes = self.attributes_of(child, "div", false);
                self.body.push_str(&format!("<div{attributes}>"));
                open.push("div");
                self.inside(child, open, depth + 1);
                open.pop();
                self.body.push_str("</div>");
            }
        }
    }

    fn picture(&mut self, node: &Handle, open: &[&'static str]) {
        let address = node.attribute("src").unwrap_or_default();
        let Some(media) = self.files.picture(&address) else {
            return self.missing(&address);
        };
        let attributes = self.attributes_of(node, "img", false);
        let tag = format!("<img src=\"media:{media}\"{attributes}>");
        let parent = open.last().copied().unwrap_or_default();
        match wrapper(parent) {
            Some((_, around)) => self.body.push_str(&format!("<{around}>{tag}</{around}>")),
            None => self.body.push_str(&tag),
        }
    }

    /// Those that are allowed, with a space before each.
    fn attributes_of(&mut self, node: &Handle, name: &str, in_svg: bool) -> String {
        let mut written = String::new();
        for one in node.attributes.borrow().iter() {
            let known = &*one.name.local;
            // The address of a picture is written by itself. Links and programs need no word each.
            if known == "src" || !tags::is_attribute(known, name, in_svg) {
                continue;
            }
            let value = match known {
                "style" => self.addresses(&one.value, ""),
                _ => one.value.to_string(),
            };
            let value = plain(&value).replace('"', "&quot;");
            // In styles and names `&` is refused, and a quotation mark can be the other one.
            let value = match known {
                "style" => with_own_lines(&value.replace("&quot;", "'")),
                _ => value,
            };
            written.push_str(&format!(" {known}=\"{value}\""));
        }
        written
    }

    fn finish(self) -> (String, Notes) {
        let (width, height) = self.size;
        let lang = match self.lang.is_empty() {
            true => String::new(),
            false => format!(" lang=\"{}\"", plain(&self.lang).replace('"', "&quot;")),
        };
        let title = match self.title.trim() {
            "" => String::new(),
            title => format!("<title>{}</title>\n", plain(title)),
        };
        let html = format!(
            "<!doctype html>\n<html{lang}>\n<head>\n<meta charset=\"utf-8\">\n\
             <meta name=\"size\" content=\"{width}x{height}\">\n{title}<style>\n{}</style>\n\
             </head>\n<body{}>{}</body>\n</html>\n",
            self.styles,
            self.attributes,
            self.body.trim_ascii()
        );
        (html, self.notes)
    }
}

/// `url(…)` in styles, with what stands in it.
/// Tables with lines that are shared between cells. The lines are not drawn that way, and without room
/// between the cells it looks the same.
fn with_own_lines(css: &str) -> String {
    const NAME: &str = "border-collapse";
    let mut made = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find(NAME) {
        let after = &rest[at + NAME.len()..];
        let value = after.trim_start().strip_prefix(':').map(str::trim_start);
        let value = value.and_then(|value| value.strip_prefix("collapse"));
        made.push_str(&rest[..at]);
        match value {
            Some(end) => {
                made.push_str("border-spacing: 0");
                rest = end;
            }
            None => {
                made.push_str(NAME);
                rest = after;
            }
        }
    }
    made.push_str(rest);
    made
}

fn urls(parts: &[Part], found: &mut Vec<(Range<usize>, String)>) {
    for part in parts {
        match &part.what {
            What::Url(address) => found.push((part.at.clone(), address.clone())),
            What::Function(name, inside) if name == "url" => {
                let text = inside.iter().find_map(|part| match &part.what {
                    What::Text(address) => Some(address.clone()),
                    _ => None,
                });
                found.extend(text.map(|address| (part.at.clone(), address)));
            }
            What::Function(_, inside)
            | What::Round(inside)
            | What::Square(inside)
            | What::Curly(inside) => urls(inside, found),
            _ => {}
        }
    }
}

/// `text` with other words at some places, which do not overlap.
fn edited(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(at, _)| (at.start, std::cmp::Reverse(at.end)));
    let mut made = String::with_capacity(text.len());
    let mut done = 0;
    for (at, new) in edits {
        // One inside of another goes with it.
        if at.start < done {
            continue;
        }
        made.push_str(text.get(done..at.start).unwrap_or_default());
        made.push_str(&new);
        done = at.end;
    }
    made.push_str(text.get(done..).unwrap_or_default());
    made
}

/// Takes out what the checker refuses until it refuses nothing.
fn settled(mut html: String, notes: &mut Notes) -> Result<String, Unclean> {
    for _ in 0..MAX_ROUNDS {
        if html.len() > crate::MAX_BYTES {
            return Err(Unclean::TooMuch);
        }
        let mut report = Report::new(&html);
        tags::read(&html, &mut report);
        if report.found.is_empty() {
            return Ok(html);
        }
        let mut edits = Vec::new();
        for (at, message) in &report.found {
            let unit = unit(&html, *at).ok_or(Unclean::TooMuch)?;
            notes.add(format!("left out: {message}"));
            edits.push(unit);
        }
        html = edited(&html, edits);
    }
    Err(Unclean::TooMuch)
}

/// The smallest thing around a place that can be taken out, and what stays of it.
fn unit(html: &str, at: usize) -> Option<(Range<usize>, String)> {
    let from = html.find("<style>")? + 7;
    let to = from + html[from..].find("</style>")?;
    if (from..to).contains(&at) {
        return rule(&style::read(&html[from..to], from), at, html);
    }
    // In a tag. The writer puts no `<` and no `>` into attributes.
    let tag = html[..at].rfind('<').filter(|_| at > to)?;
    let end = tag + html[tag..].find('>')?;
    let mut place = tag + html[tag..end].find(' ')?;
    while place < end {
        let value = place + html[place..end].find('"')? + 1;
        let next = value + html[value..end].find('"')? + 1;
        if at < next {
            let is_style = html[place..value].trim_ascii_start().starts_with("style=");
            let inside = value..next - 1;
            if is_style && inside.contains(&at) {
                let parts = style::read(&html[inside.clone()], inside.start);
                if let Some(line) = line(&parts, at) {
                    return Some((line, String::new()));
                }
            }
            return Some((place..next, String::new()));
        }
        place = next;
    }
    None
}

/// The rule at a place, or the line in it.
fn rule(parts: &[Part], at: usize, html: &str) -> Option<(Range<usize>, String)> {
    let ends = |part: &Part| matches!(part.what, What::Curly(_) | What::Sign(';'));
    for one in parts.split_inclusive(ends) {
        let mut own = one.iter().skip_while(|part| part.what == What::Space);
        let first = own.next()?;
        let last = one.last()?;
        let whole = first.at.start..last.at.end;
        if !whole.contains(&at) {
            continue;
        }
        let name = match &first.what {
            What::At(name) => name.as_str(),
            _ => "",
        };
        if let What::Curly(inside) = &last.what {
            let text = last.at.start + 1..last.at.end.saturating_sub(1).max(last.at.start + 1);
            if text.contains(&at) {
                let found = match name {
                    "media" | "keyframes" => rule(inside, at, html),
                    _ => line(inside, at).map(|line| (line, String::new())),
                };
                if found.is_some() {
                    return found;
                }
            } else if matches!(name, "layer" | "supports") {
                // What is in them counts in a browser of today.
                return Some((whole, html.get(text)?.to_owned()));
            }
        }
        return Some((whole, String::new()));
    }
    None
}

/// The line `name: value;` at a place.
fn line(parts: &[Part], at: usize) -> Option<Range<usize>> {
    let ends = |part: &Part| part.what == What::Sign(';');
    let mut lines = parts.split_inclusive(ends);
    lines.find_map(|line| {
        let whole = line.first()?.at.start..line.last()?.at.end;
        whole.contains(&at).then_some(whole)
    })
}
