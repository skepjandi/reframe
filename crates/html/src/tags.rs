//! Reads elements, attributes and text.
//!
//! Browsers repair what is wrong, each mistake in its own way: they close elements, move them out of
//! tables and guess where a comment ends. Here all of that is refused. What is left is read the same
//! by everybody, and the ranges are those of what is drawn.

use std::collections::HashSet;
use std::ops::Range;

use crate::lists::{self, why};
use crate::style::{Styles, media};
use crate::{
    Element, MAX_ANIMATIONS, MAX_DEPTH, MAX_ELEMENTS, MAX_PICTURES, Page, Picture, Report, SIDES,
    Text, short,
};

const MAX_ATTRIBUTES: usize = 30;
const MAX_NAME: usize = 60;
/// Of coordinates in `<svg>`.
const MAX_PLACE: f64 = 20_000.0;

const ENTITIES: &[(&str, char)] = &[
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
    ("copy", '©'),
    ("reg", '®'),
    ("trade", '™'),
    ("hellip", '…'),
    ("mdash", '—'),
    ("ndash", '–'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("laquo", '«'),
    ("raquo", '»'),
    ("bull", '•'),
    ("middot", '·'),
    ("times", '×'),
    ("deg", '°'),
    ("euro", '€'),
    ("pound", '£'),
    ("yen", '¥'),
    ("check", '✓'),
    ("larr", '←'),
    ("rarr", '→'),
    ("uarr", '↑'),
    ("darr", '↓'),
];

/// Whether an attribute is allowed on an element. `is_drawing` is for `<svg>` and what is in it.
pub fn is_attribute(written: &str, element: &str, is_drawing: bool) -> bool {
    let small = written.to_ascii_lowercase();
    let mut own = lists::OWN_ATTRIBUTES.iter();
    let own = own.find(|(name, _)| *name == element);
    lists::ATTRIBUTES.contains(&small.as_str())
        || own.is_some_and(|(_, names)| names.contains(&small.as_str()))
        || small.starts_with("data-")
        || small.starts_with("aria-")
        || (is_drawing && lists::SVG_ATTRIBUTES.contains(&written))
}

pub fn is_control(sign: char) -> bool {
    sign.is_control() && !matches!(sign, '\n' | '\r' | '\t')
}

struct Open {
    name: String,
    at: usize,
    inside: usize,
    id: Option<String>,
    control: Option<String>,
    has_elements: bool,
}

struct Attribute<'a> {
    name: &'a str,
    value: &'a str,
    at: usize,
    /// Where the value begins.
    from: usize,
}

struct Reader<'a, 'r> {
    html: &'a str,
    place: usize,
    open: Vec<Open>,
    elements: usize,
    /// Elements that may move: those with a style of their own or a class.
    ids: HashSet<String>,
    controls: HashSet<String>,
    /// Names of elements that came once and may come once only.
    once: HashSet<&'static str>,
    size: Option<(u32, u32)>,
    page: Page,
    styles: Styles,
    report: &'r mut Report<'a>,
}

pub fn read<'a>(html: &'a str, report: &mut Report<'a>) -> Page {
    if let Some(at) = html.find(is_control) {
        report.add(at, "there is a sign in the text that nobody can see");
        return Page::default();
    }
    let mut reader = Reader {
        html,
        place: 0,
        open: Vec::new(),
        elements: 0,
        ids: HashSet::new(),
        controls: HashSet::new(),
        once: HashSet::new(),
        size: None,
        page: Page::default(),
        styles: Styles::default(),
        report,
    };
    // After a mistake in the tags the rest cannot be told apart, so the first one ends it.
    if let Err((at, message)) = reader.all() {
        reader.report.add(at, message);
    }
    reader.finish()
}

type Step<T = ()> = Result<T, (usize, String)>;

fn stop<T>(at: usize, message: impl Into<String>) -> Step<T> {
    Err((at, message.into()))
}

impl<'a> Reader<'a, '_> {
    fn rest(&self) -> &'a str {
        &self.html[self.place..]
    }

    fn all(&mut self) -> Step {
        while !self.rest().is_empty() && !self.report.is_full() {
            let rest = self.rest();
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                self.text(&rest[..end])?;
                self.place += end;
            } else if rest.starts_with("<!--") {
                self.comment()?;
            } else if rest.starts_with("<!") {
                self.doctype()?;
            } else if let Some(name) = rest.strip_prefix("</") {
                self.close(name)?;
            } else {
                self.element()?;
            }
        }
        match self.open.last() {
            Some(open) => stop(open.at, format!("`<{}>` is not closed", open.name)),
            None => Ok(()),
        }
    }

    fn finish(mut self) -> Page {
        match self.size {
            Some((width, height)) => (self.page.width, self.page.height) = (width, height),
            None => self.report.add(
                0,
                "the page does not say how large it is; write `<meta name=\"size\" content=\"1920x1080\">`",
            ),
        }
        self.styles.finish(&mut self.page, self.report);
        if self.page.pictures.len() > MAX_PICTURES {
            self.report
                .add(0, format!("there are more than {MAX_PICTURES} pictures"));
        }
        if self.page.seconds > 0.0 && self.elements > MAX_ANIMATIONS {
            let most = MAX_ANIMATIONS;
            self.report.add(
                0,
                format!("a page that moves may have {most} elements at most"),
            );
        }
        self.page.pictures.sort_by_key(|picture| picture.at.start);
        self.page
    }

    /// Browsers end a comment in odd places when it has such signs.
    fn comment(&mut self) -> Step {
        let inside = &self.rest()[4..];
        let Some(end) = inside.find("-->") else {
            return stop(self.place, "the comment is not closed");
        };
        let inside = &inside[..end];
        if inside.contains("--") || inside.contains(['<', '>']) || inside.ends_with('-') {
            return stop(self.place, "a comment may not contain `<`, `>` or `--`");
        }
        self.place += end + 7;
        Ok(())
    }

    fn doctype(&mut self) -> Step {
        let is_first = self.elements == 0 && !self.once.contains("doctype");
        let is_plain = |text: &str| text.eq_ignore_ascii_case("<!doctype html>");
        match self.rest().get(..15) {
            Some(text) if is_first && is_plain(text) => {
                self.once.insert("doctype");
                self.place += 15;
                Ok(())
            }
            _ => stop(
                self.place,
                "only `<!doctype html>` may stand here, once and first",
            ),
        }
    }

    fn text(&mut self, text: &str) -> Step {
        let words = decoded(text).map_err(|(at, message)| (self.place + at, message))?;
        let signs = words.chars().filter(|sign| !sign.is_ascii());
        self.page.signs.extend(signs);
        if text.trim_ascii().is_empty() {
            return Ok(());
        }
        let parent = self.open.last().map_or("", |open| open.name.as_str());
        let takes_words = !matches!(
            parent,
            "html"
                | "head"
                | "table"
                | "thead"
                | "tbody"
                | "tfoot"
                | "tr"
                | "colgroup"
                | "ul"
                | "ol"
                | "dl"
        ) && !self.is_in_svg();
        let at = self.place + (text.len() - text.trim_ascii_start().len());
        match takes_words && !(self.once.contains("html") && self.open.is_empty()) {
            true => Ok(()),
            false => stop(at, format!("`{}` cannot stand here", short(text))),
        }
    }

    fn is_in_svg(&self) -> bool {
        self.open.iter().any(|open| open.name == "svg")
    }

    fn close(&mut self, rest: &str) -> Step {
        let at = self.place;
        let end = rest
            .find('>')
            .ok_or((at, "the tag is not closed".to_owned()))?;
        let name = rest[..end].trim_ascii_end();
        let Some(open) = self.open.pop() else {
            return stop(at, format!("`</{}>` closes nothing", short(name)));
        };
        let is_same = match self.is_in_svg() || open.name == "svg" {
            true => name == open.name,
            false => name.eq_ignore_ascii_case(&open.name),
        };
        if !is_same {
            return stop(
                at,
                format!("`</{}>` comes before `</{}>`", short(name), open.name),
            );
        }
        self.place += 2 + end + 1;
        if let Some(name) = open.control {
            let inside = open.inside..at;
            if open.has_elements {
                self.report.add(
                    open.at,
                    "an element with `data-control` may hold words only",
                );
            }
            let words = decoded(&self.html[inside.clone()]).unwrap_or_default();
            self.page.texts.push(Text {
                name,
                words,
                at: inside,
            });
        }
        if let Some(id) = open.id {
            let at = open.at..self.place;
            self.page.elements.push(Element { id, at });
        }
        Ok(())
    }

    fn element(&mut self) -> Step {
        let at = self.place;
        let rest = &self.rest()[1..];
        let end = rest.find(|sign: char| !sign.is_ascii_alphanumeric());
        let written = &rest[..end.unwrap_or(rest.len())];
        if !written.starts_with(|sign: char| sign.is_ascii_alphabetic()) {
            return stop(at, "write `&lt;` for a `<` in the text");
        }
        let in_svg = self.is_in_svg();
        let name = match in_svg {
            true => written.to_owned(),
            false => written.to_ascii_lowercase(),
        };
        self.elements += 1;
        if self.elements > MAX_ELEMENTS {
            return stop(at, format!("there are more than {MAX_ELEMENTS} elements"));
        }
        let is_empty = lists::EMPTY.contains(&name.as_str()) && !in_svg;
        let known = match in_svg {
            true => lists::SVG.contains(&name.as_str()),
            false => is_empty || lists::ELEMENTS.contains(&name.as_str()),
        };
        if !known {
            return stop(
                at,
                format!("`<{}>` is not allowed{}", short(&name), why(&name)),
            );
        }
        self.belongs(at, &name)?;
        self.place += 1 + written.len();
        let (attributes, closes_itself) = self.attributes(at)?;
        let (id, control) = self.look_at(&name, in_svg, at, &attributes);
        if let Some(parent) = self.open.last_mut() {
            parent.has_elements = true;
        }
        if closes_itself && !in_svg && !is_empty {
            return stop(
                at,
                format!("write `<{name}></{name}>`; `/>` does not close it"),
            );
        }
        if is_empty || closes_itself {
            if let Some(id) = id {
                let at = at..self.place;
                self.page.elements.push(Element { id, at });
            }
            if control.is_some() {
                self.report
                    .add(at, "`data-control` needs an element with words");
            }
            return Ok(());
        }
        if self.open.len() >= MAX_DEPTH {
            return stop(
                at,
                format!("more than {MAX_DEPTH} elements inside of each other"),
            );
        }
        self.open.push(Open {
            name,
            at,
            inside: self.place,
            id,
            control,
            has_elements: false,
        });
        match self.open.last().is_some_and(|open| open.name == "style") {
            true => self.sheet(at),
            false => Ok(()),
        }
    }

    fn sheet(&mut self, at: usize) -> Step {
        let rest = self.rest();
        // `syntax: "<integer>"` is a style, everything else with a `<` is not.
        let is_odd = |(at, _): &(usize, &str)| rest[at + 1..].starts_with(['/', '!']);
        let end = rest.match_indices('<').find(is_odd).map(|(at, _)| at);
        let end = end.ok_or((at, "`<style>` is not closed".to_owned()))?;
        let is_end = rest[end..]
            .get(..8)
            .is_some_and(|tag| tag.eq_ignore_ascii_case("</style>"));
        if !is_end {
            return stop(
                self.place + end,
                "there may be no `</` and no `<!` in `<style>`",
            );
        }
        self.styles.sheet(&rest[..end], self.place, self.report);
        self.place += end;
        Ok(())
    }

    /// Whether an element may stand where it does, without a browser moving or closing something.
    fn belongs(&mut self, at: usize, name: &str) -> Step {
        let parent = self.open.last().map_or("", |open| open.name.as_str());
        let has = |names: &[&str]| {
            self.open
                .iter()
                .any(|open| names.contains(&open.name.as_str()))
        };
        let single = ["html", "head", "body", "title"]
            .into_iter()
            .find(|one| *one == name);
        if let Some(name) = single
            && !self.once.insert(name)
        {
            return stop(at, format!("there may be one `<{name}>` only"));
        }
        let fits = match name {
            "html" => parent.is_empty() && self.elements == 1,
            "head" => parent == "html" && self.elements == 2,
            "body" => parent == "html",
            "title" | "meta" => {
                parent == "head" || (parent.is_empty() && !self.once.contains("html"))
            }
            "style" => !has(&["table", "svg", "ul", "ol", "dl", "p"]),
            "li" => matches!(parent, "ul" | "ol"),
            "dt" | "dd" => {
                parent == "dl"
                    || (parent == "div"
                        && self
                            .open
                            .iter()
                            .rev()
                            .nth(1)
                            .is_some_and(|open| open.name == "dl"))
            }
            "thead" | "tbody" | "tfoot" | "colgroup" => parent == "table",
            "tr" => matches!(parent, "table" | "thead" | "tbody" | "tfoot"),
            "td" | "th" => parent == "tr",
            "col" => parent == "colgroup",
            _ => match parent {
                "" => !self.once.contains("html"),
                "dl" => name == "div",
                "html" | "head" | "title" | "table" | "thead" | "tbody" | "tfoot" | "tr"
                | "colgroup" | "ul" | "ol" => false,
                _ => true,
            },
        };
        let is_heading = |name: &str| matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
        if !fits {
            let place = match parent {
                "" => "here".to_owned(),
                parent => format!("directly inside of `<{parent}>`"),
            };
            return stop(at, format!("`<{name}>` cannot stand {place}"));
        }
        if lists::NOT_IN_P.contains(&name) && has(&["p"]) {
            return stop(at, format!("`<{name}>` cannot stand inside of `<p>`"));
        }
        if (name == "button" && has(&["button"])) || (is_heading(name) && is_heading(parent)) {
            return stop(
                at,
                format!("`<{name}>` cannot stand inside of `<{parent}>`"),
            );
        }
        Ok(())
    }

    /// Up to the end of the tag, and whether it ends with `/>`.
    fn attributes(&mut self, tag: usize) -> Step<(Vec<Attribute<'a>>, bool)> {
        let mut found: Vec<Attribute<'a>> = Vec::new();
        loop {
            let before = self.place;
            self.place += self.rest().len() - self.rest().trim_ascii_start().len();
            let rest = self.rest();
            if rest.starts_with('>') {
                self.place += 1;
                return Ok((found, false));
            }
            if rest.starts_with("/>") {
                self.place += 2;
                return Ok((found, true));
            }
            let at = self.place;
            let is_name = |sign: char| sign.is_ascii_alphanumeric() || matches!(sign, '-' | '_');
            let end = rest.find(|sign| !is_name(sign)).unwrap_or(rest.len());
            if end == 0 || before == at {
                return stop(tag, "the tag cannot be read");
            }
            let name = &rest[..end];
            self.place += end;
            let (value, from) = self.attribute_value(at)?;
            if found.iter().any(|one| one.name.eq_ignore_ascii_case(name)) {
                return stop(at, format!("`{}` is there twice", short(name)));
            }
            if found.len() == MAX_ATTRIBUTES {
                return stop(
                    at,
                    format!("there are more than {MAX_ATTRIBUTES} attributes"),
                );
            }
            found.push(Attribute {
                name,
                value,
                at,
                from,
            });
        }
    }

    fn attribute_value(&mut self, at: usize) -> Step<(&'a str, usize)> {
        let Some(rest) = self.rest().strip_prefix('=') else {
            return Ok(("", self.place));
        };
        let quote = rest
            .chars()
            .next()
            .filter(|sign| matches!(sign, '"' | '\''));
        let Some(quote) = quote else {
            return stop(
                at,
                "put the value of an attribute into quotation marks, without a space before them",
            );
        };
        let value = &rest[1..];
        let end = value
            .find(quote)
            .ok_or((at, "a quotation mark is missing".to_owned()))?;
        let from = self.place + 2;
        self.place = from + end + 1;
        Ok((&value[..end], from))
    }

    /// Checks the attributes. Returns `id` and `data-control`.
    fn look_at(
        &mut self,
        name: &str,
        in_svg: bool,
        tag: usize,
        attributes: &[Attribute<'a>],
    ) -> (Option<String>, Option<String>) {
        let (mut id, mut control) = (None, None);
        let is_drawing = in_svg || name == "svg";
        for one in attributes {
            let written = one.name;
            let small = written.to_ascii_lowercase();
            if !is_attribute(written, name, is_drawing) {
                let reason = match small.starts_with("on") {
                    true => ": nothing in a page can run".to_owned(),
                    false => why(&small),
                };
                self.report.add(
                    one.at,
                    format!("`{}` is not allowed{reason}", short(written)),
                );
                continue;
            }
            // Only where the words are for people. Elsewhere it could hide what is written.
            let for_people = matches!(small.as_str(), "alt" | "title" | "content" | "datetime")
                || small.starts_with("data-")
                || small.starts_with("aria-");
            if !for_people && one.value.contains('&') {
                self.report
                    .add(one.at, format!("write `{small}` without `&`"));
                continue;
            }
            if let Err((at, message)) = decoded(one.value) {
                self.report.add(one.from + at, message);
                continue;
            }
            match small.as_str() {
                "style" => self.styles.attribute(one.value, one.from, self.report),
                "id" => id = self.name(one, true),
                "data-control" => control = self.name(one, false),
                "src" => self.picture(one),
                "colspan" | "rowspan" | "span" => self.number(one, 1.0, 100.0),
                "start" | "value" => self.number(one, -1e6, 1e6),
                "width" | "height" if name == "img" => self.number(one, 1.0, 8192.0),
                _ if is_drawing => self.drawing(one),
                _ => {}
            }
        }
        if name == "meta" {
            self.meta(tag, attributes);
        }
        (id, control)
    }

    fn name(&mut self, one: &Attribute<'_>, is_id: bool) -> Option<String> {
        let name = decoded(one.value).unwrap_or_default().trim().to_owned();
        let fits = !name.is_empty() && name.chars().count() <= MAX_NAME;
        if !fits || (is_id && name.contains(char::is_whitespace)) {
            self.report
                .add(one.at, format!("`{}` needs a short name", one.name));
            return None;
        }
        let known = if is_id {
            &mut self.ids
        } else {
            &mut self.controls
        };
        if !known.insert(name.clone()) {
            self.report.add(
                one.at,
                format!("the name `{}` is there twice", short(&name)),
            );
            return None;
        }
        Some(name)
    }

    fn picture(&mut self, one: &Attribute<'_>) {
        let at = one.from..one.from + one.value.len();
        match media(one.value) {
            Some(media) => self.page.pictures.push(Picture { media, at }),
            None => self.report.add(
                one.at,
                format!(
                    "`{}` is not a picture of the project; write `media:` and its number",
                    short(one.value)
                ),
            ),
        }
    }

    fn number(&mut self, one: &Attribute<'_>, least: f64, most: f64) {
        let number: Option<f64> = one.value.parse().ok();
        if !number.is_some_and(|number| (least..=most).contains(&number)) {
            let name = one.name;
            self.report.add(
                one.at,
                format!("`{name}` needs a number from {least} to {most}"),
            );
        }
    }

    /// Attributes in `<svg>`: only addresses inside of it, and no numbers that make endless work.
    fn drawing(&mut self, one: &Attribute<'_>) {
        if one.name == "xmlns" {
            if one.value != "http://www.w3.org/2000/svg" {
                self.report
                    .add(one.at, "`xmlns` is `http://www.w3.org/2000/svg`");
            }
            return;
        }
        let small = one.value.to_ascii_lowercase();
        if small.contains(['\\', ':']) || small.contains("/*") {
            return self
                .report
                .add(one.at, format!("`{}` cannot be read", one.name));
        }
        let addresses = small
            .match_indices("url")
            .all(|(at, _)| small[at..].starts_with("url(#"));
        if !addresses {
            return self.report.add(
                one.at,
                "only `url(#…)` with an id of the same drawing is allowed",
            );
        }
        if matches!(
            one.name,
            "fill" | "stroke" | "stop-color" | "mask" | "clip-path"
        ) {
            return;
        }
        let is_number = |sign: char| sign.is_ascii_digit() || matches!(sign, '.' | 'e');
        for number in small.split(|sign| !is_number(sign)) {
            let has_digits = number.contains(|sign: char| sign.is_ascii_digit());
            if !has_digits {
                continue;
            }
            // `1.5.5` is two numbers in a path.
            let whole = number.split('.').next().unwrap_or_default();
            let fits = !number.contains('e')
                && (whole.is_empty() || whole.parse().is_ok_and(|whole: f64| whole <= MAX_PLACE));
            // Dashes of nearly no length are more than anybody can draw.
            let is_dash = one.name == "stroke-dasharray";
            let is_tiny = is_dash
                && number
                    .parse()
                    .is_ok_and(|dash: f64| dash > 0.0 && dash < 0.5);
            if !fits || is_tiny {
                return self.report.add(
                    one.at,
                    format!("`{}` has a number that is not allowed", one.name),
                );
            }
        }
    }

    fn meta(&mut self, at: usize, attributes: &[Attribute<'_>]) {
        let value = |name: &str| {
            let one = attributes
                .iter()
                .find(|one| one.name.eq_ignore_ascii_case(name));
            one.map(|one| one.value.to_ascii_lowercase())
        };
        if let Some(charset) = value("charset") {
            if charset != "utf-8" {
                self.report.add(at, "the page has to be in UTF-8");
            }
            return;
        }
        let name = value("name").unwrap_or_default();
        if !lists::META.contains(&name.as_str()) {
            return self.report.add(at, "this `<meta>` is not allowed");
        }
        if name != "size" {
            return;
        }
        let content = value("content").unwrap_or_default();
        let sides = content.split_once('x');
        let sides = sides.and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)));
        let sides = sides.filter(|(w, h)| SIDES.contains(w) && SIDES.contains(h));
        match sides {
            Some(sides) if self.size.is_none() => self.size = Some(sides),
            Some(_) => self.report.add(at, "the page says twice how large it is"),
            None => {
                let (least, most) = (SIDES.start(), SIDES.end());
                self.report.add(
                    at,
                    format!("the size is two numbers from {least} to {most}, like `1920x1080`"),
                );
            }
        }
    }
}

/// Text with its `&…;` read. Unknown ones are refused: browsers know thousands, some without the
/// semicolon.
fn decoded(text: &str) -> Step<String> {
    let mut words = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        let place = text.len() - rest.len() + at;
        words.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        if !rest.starts_with(|sign: char| sign.is_ascii_alphanumeric() || sign == '#') {
            words.push('&');
            continue;
        }
        let name: Option<Range<usize>> = rest.find(';').filter(|end| *end <= 10).map(|end| 0..end);
        let sign = name.clone().and_then(|name| sign(&rest[name]));
        let (Some(name), Some(sign)) = (name, sign) else {
            return stop(
                place,
                "write `&amp;` for a `&`, and other signs as they are",
            );
        };
        words.push(sign);
        rest = &rest[name.end + 1..];
    }
    words.push_str(rest);
    Ok(words)
}

fn sign(name: &str) -> Option<char> {
    let Some(number) = name.strip_prefix('#') else {
        return ENTITIES
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, sign)| *sign);
    };
    let number = match number.strip_prefix(['x', 'X']) {
        Some(number) => u32::from_str_radix(number, 16),
        None => number.parse(),
    };
    // From 128 to 159 browsers read an old list of signs.
    let number = number
        .ok()
        .filter(|number| *number >= 32 && !(127..160).contains(number))?;
    char::from_u32(number)
}
