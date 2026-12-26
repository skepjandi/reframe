//! Changes to the file before `usvg` reads it. The size of the view box becomes the size of the
//! picture, so that its coordinates stay what they are. And every line of text becomes a small
//! rectangle in its place: `usvg` then works out colour and place, and no font is needed. So does a picture
//! of the project, which only has a number here.

use std::fmt::Write;
use std::ops::Range;

use reframe_core::graphic::ImageFit;
use usvg::roxmltree::{Document, Node};

use super::Media;

pub const MARK: &str = "reframe-words-";
pub const MEDIA_MARK: &str = "reframe-media-";
/// The longer side that a picture of an impossible size gets.
const USUAL_SIDE: f64 = 1_000.0;

/// A line of text and how it looks, but for its colour.
#[derive(Debug, Clone, PartialEq)]
pub struct Words {
    pub text: String,
    pub family: String,
    pub size: f64,
    pub weight: u16,
    pub italic: bool,
    pub anchor: Anchor,
    pub spacing: f64,
}

/// A picture of the project, and how it lies in its box.
#[derive(Debug, Clone, PartialEq)]
pub struct Pictured {
    pub asset: u64,
    pub name: String,
    pub fit: ImageFit,
    pub radius: f64,
}

/// The number in `media:12`.
pub fn media(href: &str) -> Option<u64> {
    href.trim().strip_prefix("media:")?.trim().parse().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    Start,
    Middle,
    End,
}

#[derive(Debug, Default)]
pub struct Prepared {
    pub text: String,
    pub words: Vec<Words>,
    pub pictured: Vec<Pictured>,
    pub notes: Vec<&'static str>,
}

/// The declarations of the style sheets, for simple selectors.
struct Sheet(Vec<(String, String, String)>);

impl Sheet {
    fn of(doc: &Document<'_>) -> Sheet {
        let mut rules = Vec::new();
        let sheets = doc
            .descendants()
            .filter(|node| node.has_tag_name("style") || node.tag_name().name() == "style");
        for sheet in sheets.filter_map(|node| node.text()) {
            for rule in sheet.split('}') {
                let Some((selectors, body)) = rule.split_once('{') else {
                    continue;
                };
                for selector in selectors.split(',') {
                    for (name, value) in declarations(body) {
                        rules.push((
                            selector.trim().to_owned(),
                            name.to_owned(),
                            value.to_owned(),
                        ));
                    }
                }
            }
        }
        Sheet(rules)
    }

    fn find(&self, node: Node<'_, '_>, name: &str) -> Option<&str> {
        let classes = node.attribute("class").unwrap_or_default();
        let fits = |selector: &str| {
            selector == node.tag_name().name()
                || selector
                    .strip_prefix('.')
                    .is_some_and(|class| classes.split_whitespace().any(|own| own == class))
                || selector
                    .strip_prefix('#')
                    .is_some_and(|id| node.attribute("id") == Some(id))
        };
        let mut rules = self.0.iter().rev();
        let rule = rules.find(|(selector, property, _)| property == name && fits(selector));
        rule.map(|(_, _, value)| value.as_str())
    }
}

fn declarations(body: &str) -> impl Iterator<Item = (&str, &str)> {
    let each = body.split(';').filter_map(|part| part.split_once(':'));
    each.map(|(name, value)| {
        (
            name.trim(),
            value.trim().trim_end_matches("!important").trim(),
        )
    })
}

/// A property as `node` itself gives it.
fn own<'a>(node: Node<'a, '_>, sheet: &'a Sheet, name: &str) -> Option<&'a str> {
    let style = node.attribute("style").unwrap_or_default();
    let mut inline = declarations(style).filter(|(known, _)| *known == name);
    let inline = inline.next().map(|(_, value)| value);
    inline
        .or_else(|| sheet.find(node, name))
        .or_else(|| node.attribute(name))
}

fn inherited<'a>(node: Node<'a, '_>, sheet: &'a Sheet, name: &str) -> Option<&'a str> {
    node.ancestors().find_map(|node| own(node, sheet, name))
}

fn number(text: &str) -> Option<f64> {
    let end = text
        .find(|c: char| !matches!(c, '0'..='9' | '.' | '-' | '+' | 'e'))
        .unwrap_or(text.len());
    text[..end]
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite())
}

/// The first length of an attribute, in the units of the file.
fn length(node: Node<'_, '_>, name: &str) -> Option<f64> {
    let text = node.attribute(name)?.trim();
    let first = text.split([' ', ',']).next()?;
    let by = if first.ends_with("em") {
        size_of_letters(node)
    } else {
        1.0
    };
    number(first).map(|number| number * by)
}

fn size_of_letters(node: Node<'_, '_>) -> f64 {
    let own = node
        .ancestors()
        .find_map(|node| node.attribute("font-size"));
    own.and_then(number).unwrap_or(16.0)
}

fn letters(node: Node<'_, '_>, sheet: &Sheet, text: &str) -> Words {
    let find = |name| inherited(node, sheet, name);
    let size = find("font-size").and_then(|size| {
        let number = number(size)?;
        let by = match size.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.') {
            "pt" => 4.0 / 3.0,
            "em" | "rem" => 16.0,
            "%" => 0.16,
            _ => 1.0,
        };
        Some(number * by)
    });
    let family = find("font-family").unwrap_or_default();
    let family = family
        .split(',')
        .next()
        .unwrap_or_default()
        .trim()
        .trim_matches(['\'', '"']);
    let weight = match find("font-weight").unwrap_or("400") {
        "bold" | "bolder" => 700,
        "lighter" => 300,
        weight => number(weight).map_or(400, |weight| weight.clamp(100.0, 900.0) as u16),
    };
    Words {
        text: text.to_owned(),
        family: family.chars().take(100).collect(),
        size: size.unwrap_or(16.0),
        weight,
        italic: matches!(find("font-style"), Some("italic" | "oblique")),
        anchor: match find("text-anchor") {
            Some("middle") => Anchor::Middle,
            Some("end") => Anchor::End,
            _ => Anchor::Start,
        },
        spacing: find("letter-spacing").and_then(number).unwrap_or(0.0),
    }
}

pub fn prepare(text: &str, media: Option<&Media>) -> Prepared {
    let unchanged = || Prepared {
        text: text.to_owned(),
        ..Prepared::default()
    };
    let Ok(doc) = Document::parse(text) else {
        return unchanged();
    };
    let sheet = Sheet::of(&doc);
    let mut made = Prepared::default();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    size(doc.root_element(), &mut edits, &mut made);
    let mut last = 0;
    for node in doc
        .descendants()
        .filter(|node| node.tag_name().name() == "text")
    {
        // One inside of another is not allowed, and cannot be edited twice.
        if node.range().start < last {
            continue;
        }
        last = node.range().end;
        if node
            .descendants()
            .any(|inside| inside.tag_name().name() == "textPath")
        {
            made.notes.push("Text on a path is left out.");
            continue;
        }
        let rows = rows(node, &sheet, &mut made);
        edits.push((node.range(), group(text, node, &rows, &sheet)));
    }
    if let Some(media) = media {
        for node in doc.descendants() {
            if let Some(new) = pictured(text, node, media, &mut made) {
                edits.push((node.range(), new));
            }
        }
    }
    if edits.is_empty() {
        return Prepared {
            text: text.to_owned(),
            ..made
        };
    }
    edits.sort_by_key(|(range, _)| range.start);
    let mut at = 0;
    for (range, new) in edits {
        if range.start >= at {
            made.text.push_str(&text[at..range.start]);
            made.text.push_str(&new);
            at = range.end;
        }
    }
    made.text.push_str(&text[at..]);
    made
}

/// A rectangle for an `image` that names a file of the project.
fn pictured(
    source: &str,
    node: Node<'_, '_>,
    media: &Media,
    made: &mut Prepared,
) -> Option<String> {
    if node.tag_name().name() != "image" {
        return None;
    }
    let href = node.attributes().find(|a| a.name() == "href")?;
    let asset = self::media(href.value())?;
    let [w, h] = media.get(&asset).copied().unwrap_or([100.0, 100.0]);
    let (width, height) = match (length(node, "width"), length(node, "height")) {
        (Some(width), Some(height)) => (width, height),
        (Some(width), None) => (width, width * h / w),
        (None, Some(height)) => (height * w / h, height),
        (None, None) => (w, h),
    };
    let ratio = node.attribute("preserveAspectRatio").unwrap_or_default();
    let index = made.pictured.len();
    made.pictured.push(Pictured {
        asset,
        name: node.attribute("id").unwrap_or_default().to_owned(),
        fit: match ratio {
            "none" => ImageFit::Stretch,
            ratio if ratio.ends_with("slice") => ImageFit::Cover,
            _ => ImageFit::Contain,
        },
        radius: length(node, "rx").unwrap_or(0.0).max(0.0),
    });
    let (x, y) = (length(node, "x"), length(node, "y"));
    let mut out = format!(
        "<rect id=\"{MEDIA_MARK}{index}\" x=\"{}\" y=\"{}\" width=\"{width}\" height=\"{height}\"",
        x.unwrap_or(0.0),
        y.unwrap_or(0.0),
    );
    // Its place and look go along; the rest is said above, or means nothing for a picture.
    let kept = [
        "transform",
        "opacity",
        "style",
        "class",
        "clip-path",
        "mask",
        "filter",
        "display",
        "visibility",
    ];
    for attribute in node.attributes().filter(|a| kept.contains(&a.name())) {
        out.push(' ');
        out.push_str(&source[attribute.range()]);
    }
    out.push_str("/>");
    Some(out)
}

fn size(root: Node<'_, '_>, edits: &mut Vec<(Range<usize>, String)>, made: &mut Prepared) {
    let view = root.attribute("viewBox").unwrap_or_default();
    let view = view
        .split([' ', ',', '\n', '\t'])
        .filter(|part| !part.is_empty());
    let view: Vec<f64> = view.filter_map(number).collect();
    let [_, _, width, height] = view[..] else {
        return;
    };
    if !(width > 0.0 && height > 0.0) {
        return;
    }
    let longer = width.max(height);
    let fits = longer <= reframe_core::graphic::MAX_SIDE && width.min(height) >= 1.0;
    let mut sides = String::new();
    if !fits {
        let by = USUAL_SIDE / longer;
        let _ = write!(sides, "width=\"{}\" height=\"{}\"", width * by, height * by);
        made.notes
            .push("The picture has another size than in the file.");
    }
    let mut sides = Some(sides);
    let names = ["width", "height", "preserveAspectRatio"];
    for attribute in root
        .attributes()
        .filter(|attribute| names.contains(&attribute.name()))
    {
        edits.push((attribute.range(), sides.take().unwrap_or_default()));
    }
    if let Some(sides) = sides.filter(|sides| !sides.is_empty()) {
        // Right after the name of the element.
        let view = root
            .attributes()
            .find(|attribute| attribute.name() == "viewBox");
        if let Some(view) = view {
            let start = view.range().start;
            edits.push((start..start, sides + " "));
        }
    }
}

struct Row<'a, 'input> {
    at: [f64; 2],
    style: Node<'a, 'input>,
    text: String,
    index: usize,
}

/// The lines of a text: each `tspan` that has a place of its own begins one.
fn rows<'a, 'input>(
    text: Node<'a, 'input>,
    sheet: &Sheet,
    made: &mut Prepared,
) -> Vec<Row<'a, 'input>> {
    let mut rows: Vec<Row<'a, 'input>> = Vec::new();
    let mut at = [
        length(text, "x").unwrap_or(0.0),
        length(text, "y").unwrap_or(0.0),
    ];
    at[0] += length(text, "dx").unwrap_or(0.0);
    at[1] += length(text, "dy").unwrap_or(0.0);
    let mut begun = None;
    for piece in text.descendants().filter(Node::is_text) {
        let Some(style) = piece.parent() else {
            continue;
        };
        let words = piece.text().unwrap_or_default();
        let place = ["x", "y", "dy"]
            .iter()
            .any(|name| style.attribute(*name).is_some());
        if style != text && place && begun != Some(style) {
            at[0] = length(style, "x").unwrap_or(at[0]) + length(style, "dx").unwrap_or(0.0);
            at[1] = length(style, "y").unwrap_or(at[1]) + length(style, "dy").unwrap_or(0.0);
            begun = Some(style);
            rows.push(Row {
                at,
                style,
                text: words.to_owned(),
                index: 0,
            });
            continue;
        }
        match rows.last_mut() {
            Some(row) => {
                if style != row.style && style != text && !words.trim().is_empty() {
                    made.notes
                        .push("A line of text with several styles has only one.");
                }
                row.text.push_str(words);
            }
            None => rows.push(Row {
                at,
                style,
                text: words.to_owned(),
                index: 0,
            }),
        }
    }
    for row in &mut rows {
        row.text = row.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !row.text.is_empty() {
            row.index = made.words.len();
            made.words.push(letters(row.style, sheet, &row.text));
        }
    }
    rows.retain(|row| !row.text.is_empty());
    rows
}

fn group(source: &str, text: Node<'_, '_>, rows: &[Row<'_, '_>], sheet: &Sheet) -> String {
    let mut out = String::from("<g");
    let copy = |out: &mut String, node: Node<'_, '_>, but: &[&str]| {
        for attribute in node
            .attributes()
            .filter(|attribute| !but.contains(&attribute.name()))
        {
            out.push(' ');
            out.push_str(&source[attribute.range()]);
        }
    };
    let places = ["x", "y", "dx", "dy", "rotate", "textLength", "lengthAdjust"];
    copy(&mut out, text, &places);
    // A rule for the element `text` no longer finds it.
    let fill = |node| {
        sheet
            .find(node, "fill")
            .filter(|fill| !fill.contains(['"', '<', '&']))
    };
    out.push('>');
    for row in rows {
        let [x, y] = row.at;
        let index = row.index;
        let _ = write!(
            out,
            "<rect id=\"{MARK}{index}\" x=\"{x}\" y=\"{y}\" width=\"1\" height=\"1\""
        );
        let own = row.style != text;
        if own {
            copy(
                &mut out,
                row.style,
                &["id", "x", "y", "dx", "dy", "rotate", "fill"],
            );
        }
        let told = if own {
            row.style.attribute("fill")
        } else {
            None
        };
        if let Some(fill) = fill(row.style)
            .or(told)
            .filter(|fill| !fill.contains(['"', '<', '&']))
        {
            let _ = write!(out, " fill=\"{fill}\"");
        }
        out.push_str("/>");
    }
    out.push_str("</g>");
    out
}
