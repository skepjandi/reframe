//! Small changes to the text of a page that was checked. Everything beside the change stays as it is
//! written. What comes out has to be checked again: these only say where something goes.

use std::ops::Range;

use crate::style::{self, Part, What};
use crate::{Page, escaped};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Before,
    After,
    /// Inside, before everything in it.
    First,
    Last,
}

/// An element by its `id` or by the name in its `data-control`: from its opening tag to the end of its
/// closing one.
pub fn element(html: &str, page: &Page, name: &str) -> Option<Range<usize>> {
    let by_id = page.elements.iter().find(|element| element.id == name);
    if let Some(element) = by_id {
        return Some(element.at.clone());
    }
    let text = page.texts.iter().find(|text| text.name == name)?;
    let from = opening(html, &text.at)?;
    let to = text.at.end + html.get(text.at.end..)?.find('>')? + 1;
    Some(from..to)
}

/// Where the tag before some words begins. A `<` cannot stand in the value of an attribute alone, so
/// tags are read from the start of the element that holds it.
fn opening(html: &str, words: &Range<usize>) -> Option<usize> {
    let mut before = html.get(..words.start)?;
    while let Some(at) = before.rfind('<') {
        if Tag::read(html, at).is_some_and(|tag| tag.end == words.start) {
            return Some(at);
        }
        before = &before[..at];
    }
    None
}

/// An opening tag, as the checker lets it through: values in quotation marks, no space around `=`.
struct Tag {
    name_end: usize,
    /// Behind the `>`.
    end: usize,
    /// `<br>` or `<path/>`: nothing is in it.
    is_closed: bool,
    attributes: Vec<Attribute>,
}

struct Attribute {
    name: Range<usize>,
    /// With the space before it.
    whole: Range<usize>,
    value: Range<usize>,
}

impl Tag {
    fn read(html: &str, at: usize) -> Option<Tag> {
        let rest = html.get(at + 1..)?;
        let name = rest.find(|sign: char| !sign.is_ascii_alphanumeric())?;
        let name_end = at + 1 + name;
        let mut place = name_end;
        let mut attributes = Vec::new();
        loop {
            let from = place;
            let rest = html.get(place..)?;
            place += rest.len() - rest.trim_ascii_start().len();
            let rest = html.get(place..)?;
            if rest.starts_with('>') || rest.starts_with("/>") {
                let is_closed = rest.starts_with('/');
                let end = place + if is_closed { 2 } else { 1 };
                return Some(Tag {
                    name_end,
                    end,
                    is_closed,
                    attributes,
                });
            }
            let length = rest.find(['=', ' ', '\n', '\t', '\r', '>', '/'])?;
            if length == 0 {
                return None;
            }
            let name = place..place + length;
            place = name.end;
            let mut value = place..place;
            if html.get(place..)?.starts_with('=') {
                let quote = html.get(place + 1..)?.chars().next()?;
                let start = place + 2;
                value = start..start + html.get(start..)?.find(quote)?;
                place = value.end + 1;
            }
            attributes.push(Attribute {
                name,
                whole: from..place,
                value,
            });
        }
    }

    fn attribute(&self, html: &str, name: &str) -> Option<&Attribute> {
        let mut all = self.attributes.iter();
        all.find(|one| html[one.name.clone()].eq_ignore_ascii_case(name))
    }

    /// Between the opening and the closing tag.
    fn inside(&self, html: &str, element: &Range<usize>) -> Option<Range<usize>> {
        if self.is_closed || self.end == element.end {
            return None;
        }
        let close = html.get(self.end..element.end)?.rfind("</")?;
        Some(self.end..self.end + close)
    }
}

/// The text with something else in one place.
pub fn replaced(html: &str, at: Range<usize>, new: &str) -> String {
    let mut made = String::with_capacity(html.len() + new.len());
    made.push_str(&html[..at.start]);
    made.push_str(new);
    made.push_str(&html[at.end..]);
    made
}

/// The element with these words in place of everything in it. Nothing for one that holds nothing.
pub fn with_words(html: &str, element: &Range<usize>, words: &str) -> Option<String> {
    let inside = Tag::read(html, element.start)?.inside(html, element)?;
    Some(replaced(html, inside, &escaped(words)))
}

/// The element with an attribute, or without it.
pub fn with_attribute(
    html: &str,
    element: &Range<usize>,
    name: &str,
    value: Option<&str>,
) -> Option<String> {
    let tag = Tag::read(html, element.start)?;
    let new = value.map(|value| {
        let value = escaped(value).replace('"', "&quot;");
        format!(" {name}=\"{value}\"")
    });
    let at = match tag.attribute(html, name) {
        Some(known) => known.whole.clone(),
        None => tag.name_end..tag.name_end,
    };
    Some(replaced(html, at, &new.unwrap_or_default()))
}

/// The element with these lines in its `style`; one without a value goes.
pub fn with_styles(
    html: &str,
    element: &Range<usize>,
    changes: &[(String, Option<String>)],
) -> Option<String> {
    let tag = Tag::read(html, element.start)?;
    let known = tag.attribute(html, "style");
    let text = known.map_or("", |one| &html[one.value.clone()]);
    let parts = style::read(text, 0);
    let lines = parts.split(|part| part.what == What::Sign(';'));
    let mut lines: Vec<(String, String)> = lines
        .filter_map(|line| {
            let whole = line.first()?.at.start..line.last()?.at.end;
            let (name, value) = text[whole].split_once(':')?;
            Some((name.trim().to_owned(), value.trim().to_owned()))
        })
        .collect();
    for (name, value) in changes {
        let place = lines
            .iter()
            .position(|(known, _)| known.eq_ignore_ascii_case(name));
        match (place, value) {
            (Some(place), Some(value)) => lines[place].1.clone_from(value),
            (Some(place), None) => {
                lines.remove(place);
            }
            (None, Some(value)) => lines.push((name.clone(), value.clone())),
            (None, None) => {}
        }
    }
    let lines: Vec<String> = lines
        .iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .collect();
    // In an attribute the other quotation mark says the same.
    let style = lines.join("; ").replace('"', "'");
    let style = Some(style.as_str()).filter(|style| !style.is_empty());
    with_attribute(html, element, "style", style)
}

pub fn with_inserted(html: &str, element: &Range<usize>, spot: Spot, new: &str) -> Option<String> {
    let inside = || Tag::read(html, element.start)?.inside(html, element);
    let at = match spot {
        Spot::Before => element.start,
        Spot::After => element.end,
        Spot::First => inside()?.start,
        Spot::Last => inside()?.end,
    };
    Some(replaced(html, at..at, new))
}

/// What stands in each `<style>`.
fn sheets(html: &str) -> Vec<Range<usize>> {
    let small = html.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut place = 0;
    while let Some(at) = small[place..].find("<style") {
        let Some(open) = small[place + at..].find('>') else {
            break;
        };
        let from = place + at + open + 1;
        let Some(length) = small[from..].find("</style") else {
            break;
        };
        found.push(from..from + length);
        place = from + length;
    }
    found
}

fn squeezed(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ")
}

/// The page with other lines for a selector, `@keyframes name` or the like. The last rule with it is
/// exchanged; without one it is added behind the others. Without lines it goes.
pub fn with_rule(html: &str, selector: &str, lines: &str) -> String {
    let wanted = squeezed(selector);
    let ends = |part: &Part| matches!(part.what, What::Curly(_) | What::Sign(';'));
    let mut known = None;
    for sheet in sheets(html) {
        let parts = style::read(&html[sheet.clone()], sheet.start);
        for rule in parts.split_inclusive(ends) {
            let first = rule.iter().find(|part| part.what != What::Space);
            let (Some(first), Some(block)) = (first, rule.last()) else {
                continue;
            };
            let is_rule = matches!(block.what, What::Curly(_));
            if is_rule && squeezed(&html[first.at.start..block.at.start]) == wanted {
                known = Some(first.at.start..block.at.end);
            }
        }
    }
    let new = match lines.trim() {
        "" => String::new(),
        lines => format!("{} {{ {lines} }}", selector.trim()),
    };
    match (known, sheets(html).last()) {
        (Some(known), _) => replaced(html, known, &new),
        (None, Some(last)) => replaced(html, last.end..last.end, &format!("{new}\n")),
        (None, None) => with_first_styles(html, &new),
    }
}

/// The page with styles before all others, so that every other one counts more.
pub fn with_first_styles(html: &str, css: &str) -> String {
    if let Some(first) = sheets(html).first() {
        return replaced(html, first.start..first.start, &format!("\n{css}"));
    }
    let small = html.to_ascii_lowercase();
    let head = small.find("</head>").or_else(|| {
        let size = small.find("<meta")?;
        Some(size + small[size..].find('>')? + 1)
    });
    let at = head.unwrap_or(0);
    replaced(html, at..at, &format!("<style>\n{css}\n</style>\n"))
}
