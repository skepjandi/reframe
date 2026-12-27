//! Reads styles. Everything in them is a name of a list, a number within limits, or a text.

use std::collections::BTreeSet;
use std::ops::Range;

use cssparser::{ParseError, Parser, Token};

use crate::lists::{self, why};
use crate::time::{Numbers, span};
use crate::{
    MAX_DECLARATIONS, MAX_RULES, MAX_SECONDS, Page, Picture, Report, Value, ValueKind, short,
};

/// Brackets inside of each other.
const MAX_BRACKETS: usize = 12;
/// Of pixels and of plain numbers.
const MAX_NUMBER: f64 = 20_000.0;
/// Rows, columns and places in a grid.
const MAX_CELLS: f64 = 200.0;
/// A blur is worked out for each pixel.
const MAX_BLUR: f64 = 200.0;
/// Names, colons and signs of one selector.
const MAX_SELECTOR: usize = 40;
/// Rounds of an animation, and copies in `repeat()`.
const MAX_ROUNDS: f64 = 10_000.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// Bytes of the page.
    pub at: Range<usize>,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// Functions and units are in small letters, names as they are written.
    Ident(String),
    At(String),
    Hash(String),
    Text(String),
    Url(String),
    Sign(char),
    Number(f64),
    Size(f64, String),
    Space,
    Function(String, Vec<Part>),
    Round(Vec<Part>),
    Square(Vec<Part>),
    Curly(Vec<Part>),
    Bad,
}

/// The styles of a page, from `<style>` and from attributes.
#[derive(Default)]
pub struct Styles {
    rules: usize,
    declarations: usize,
    /// Of custom properties that are a number somewhere.
    numbers: Numbers,
    /// Declarations with times, looked at when all numbers are known.
    moving: Vec<Moving>,
    pub values: Vec<Value>,
    pub pictures: Vec<Picture>,
    fonts: Vec<String>,
    signs: BTreeSet<char>,
}

struct Moving {
    at: usize,
    declarations: Vec<(String, Vec<Part>)>,
}

/// Which declarations there are, and what they are for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    Plain,
    Root,
    /// One step of `@keyframes`.
    Step,
}

pub fn read(css: &str, offset: usize) -> Vec<Part> {
    parts(&mut Parser::new(css), offset, 0)
}

fn parts(parser: &mut Parser<'_>, offset: usize, depth: usize) -> Vec<Part> {
    let mut found = Vec::new();
    loop {
        let start = offset + parser.position().byte_index();
        let Ok(token) = parser.next_including_whitespace() else {
            return found;
        };
        let small = |name: &str| name.to_ascii_lowercase();
        let mut opens = None;
        let what = match token {
            Token::Ident(name) => What::Ident(name.to_string()),
            Token::AtKeyword(name) => What::At(small(name)),
            Token::Hash(name) | Token::IDHash(name) => What::Hash(name.to_string()),
            Token::QuotedString(text) => What::Text(text.to_string()),
            Token::UnquotedUrl(url) => What::Url(url.to_string()),
            Token::Delim(sign) => What::Sign(*sign),
            Token::Colon => What::Sign(':'),
            Token::Semicolon => What::Sign(';'),
            Token::Comma => What::Sign(','),
            Token::Number { value, .. } => What::Number(f64::from(*value)),
            Token::Percentage { unit_value, .. } => {
                What::Size(f64::from(*unit_value) * 100.0, "%".to_owned())
            }
            Token::Dimension { value, unit, .. } => What::Size(f64::from(*value), small(unit)),
            Token::WhiteSpace(_) | Token::Comment(_) => What::Space,
            Token::Function(name) => {
                opens = Some(What::Function(small(name), Vec::new()));
                What::Space
            }
            Token::ParenthesisBlock => {
                opens = Some(What::Round(Vec::new()));
                What::Space
            }
            Token::SquareBracketBlock => {
                opens = Some(What::Square(Vec::new()));
                What::Space
            }
            Token::CurlyBracketBlock => {
                opens = Some(What::Curly(Vec::new()));
                What::Space
            }
            _ => What::Bad,
        };
        let what = match opens {
            None => what,
            Some(_) if depth >= MAX_BRACKETS => What::Bad,
            Some(kind) => {
                let mut inside = Vec::new();
                let read = parser.parse_nested_block(|inner| {
                    inside = parts(inner, offset, depth + 1);
                    Ok::<_, ParseError<()>>(())
                });
                match (read, kind) {
                    (Err(_), _) => What::Bad,
                    (_, What::Function(name, _)) => What::Function(name, inside),
                    (_, What::Round(_)) => What::Round(inside),
                    (_, What::Square(_)) => What::Square(inside),
                    _ => What::Curly(inside),
                }
            }
        };
        let end = offset + parser.position().byte_index();
        found.push(Part {
            at: start..end,
            what,
        });
    }
}

/// Without space at both ends.
fn trimmed(mut parts: &[Part]) -> &[Part] {
    while let [first, rest @ ..] = parts
        && first.what == What::Space
    {
        parts = rest;
    }
    while let [rest @ .., last] = parts
        && last.what == What::Space
    {
        parts = rest;
    }
    parts
}

fn whole(parts: &[Part]) -> Option<Range<usize>> {
    Some(parts.first()?.at.start..parts.last()?.at.end)
}

impl Styles {
    /// What stands in `<style>`; `offset` is where it begins in the page.
    pub fn sheet(&mut self, css: &str, offset: usize, report: &mut Report<'_>) {
        self.rules(&read(css, offset), report);
    }

    fn rules(&mut self, parts: &[Part], report: &mut Report<'_>) {
        let mut rest = trimmed(parts);
        while !rest.is_empty() && !report.is_full() {
            let ends = |part: &Part| matches!(part.what, What::Curly(_) | What::Sign(';'));
            let end = rest.iter().position(ends);
            let (rule, behind) = rest.split_at(end.map_or(rest.len(), |end| end + 1));
            rest = trimmed(behind);
            self.rule(rule, report);
        }
    }

    fn rule(&mut self, rule: &[Part], report: &mut Report<'_>) {
        let Some((block, before)) = rule.split_last() else {
            return;
        };
        let at = rule[0].at.start;
        self.rules += 1;
        if self.rules > MAX_RULES {
            if self.rules == MAX_RULES + 1 {
                report.add(at, format!("there are more than {MAX_RULES} rules"));
            }
            return;
        }
        let before = trimmed(before);
        let name = match &rule[0].what {
            What::At(name) => Some(name.as_str()),
            _ => None,
        };
        let What::Curly(inside) = &block.what else {
            match name {
                Some(name) => report.add(at, format!("`@{name}` is not allowed{}", why(name))),
                None => report.add(at, "a rule needs `{ … }`"),
            }
            return;
        };
        match name {
            None if before.is_empty() => report.add(at, "a rule needs a selector"),
            None => {
                self.selector(before, report);
                let is_root = matches!(before, [Part { what: What::Sign(':'), .. },
                    Part { what: What::Ident(name), .. }] if name == "root");
                let block = if is_root { Block::Root } else { Block::Plain };
                self.declarations(inside, block, report);
            }
            // Other pages of the same author use it for small screens, or for people who get sick of
            // movement. The frame of a page never changes, so it is read once.
            Some("media") => {
                if !asks(&before[1..]) {
                    report.add(at, "`@media` may ask for `screen`, sizes, `orientation`, `prefers-reduced-motion` and `prefers-color-scheme`");
                }
                self.rules(inside, report);
            }
            Some("keyframes") => {
                if !matches!(
                    trimmed(&before[1..]),
                    [Part {
                        what: What::Ident(_),
                        ..
                    }]
                ) {
                    report.add(at, "`@keyframes` needs a name");
                }
                self.steps(inside, report);
            }
            Some("property") => {
                if !matches!(trimmed(&before[1..]), [Part { what: What::Ident(name), .. }] if name.starts_with("--"))
                {
                    report.add(at, "`@property` needs a name that begins with `--`");
                }
                self.property(inside, report);
            }
            Some(name) => report.add(at, format!("`@{name}` is not allowed{}", why(name))),
        }
    }

    fn steps(&mut self, inside: &[Part], report: &mut Report<'_>) {
        let mut rest = trimmed(inside);
        while !rest.is_empty() && !report.is_full() {
            let block = rest
                .iter()
                .position(|part| matches!(part.what, What::Curly(_)));
            let Some(block) = block else {
                return report.add(rest[0].at.start, "a step needs `{ … }`");
            };
            let fits = |part: &Part| match &part.what {
                What::Ident(name) => name == "from" || name == "to",
                What::Size(share, unit) => unit == "%" && (0.0..=100.0).contains(share),
                What::Sign(',') | What::Space => true,
                _ => false,
            };
            if block == 0 || !rest[..block].iter().all(fits) {
                report.add(
                    rest[0].at.start,
                    "a step is `from`, `to` or between 0% and 100%",
                );
            }
            if let What::Curly(inside) = &rest[block].what {
                self.declarations(inside, Block::Step, report);
            }
            rest = trimmed(&rest[block + 1..]);
        }
    }

    /// The three lines of `@property`.
    fn property(&mut self, inside: &[Part], report: &mut Report<'_>) {
        for (at, name, value) in declared(inside, report) {
            match (name.as_str(), value) {
                (
                    "syntax",
                    [
                        Part {
                            what: What::Text(_),
                            ..
                        },
                    ],
                )
                | (
                    "inherits",
                    [
                        Part {
                            what: What::Ident(_),
                            ..
                        },
                    ],
                ) => {}
                ("initial-value", value) => self.value("initial-value", value, report),
                _ => report.add(
                    at,
                    format!("`{}` does not belong into `@property`", short(&name)),
                ),
            }
        }
    }

    fn selector(&self, parts: &[Part], report: &mut Report<'_>) {
        let at = parts.first().map_or(0, |part| part.at.start);
        let mut count = 0;
        self.selected(parts, &mut count, report);
        if count > MAX_SELECTOR {
            report.add(at, "the selector is too long");
        }
    }

    fn selected(&self, parts: &[Part], count: &mut usize, report: &mut Report<'_>) {
        *count += parts.iter().filter(|part| part.what != What::Space).count();
        let mut before = None;
        for part in parts {
            let at = part.at.start;
            let after_colon = before == Some(&What::Sign(':'));
            match &part.what {
                What::Ident(name) if after_colon => {
                    let name = name.to_ascii_lowercase();
                    if !lists::PSEUDO.contains(&name.as_str()) {
                        report.add(
                            at,
                            format!("`:{}` is not allowed{}", short(&name), why(&name)),
                        );
                    }
                }
                What::Function(name, inside) if after_colon => {
                    if !lists::PSEUDO.contains(&name.as_str()) {
                        report.add(
                            at,
                            format!("`:{}()` is not allowed{}", short(name), why(name)),
                        );
                    } else {
                        self.selected(inside, count, report);
                    }
                }
                What::Square(inside) => *count += inside.len(),
                What::Ident(_) | What::Hash(_) | What::Space => {}
                // `2n+1`
                What::Number(_) | What::Size(..) => {}
                What::Sign('.' | ':' | ',' | '>' | '+' | '~' | '*' | '-') => {}
                _ => report.add(at, "this does not belong into a selector"),
            }
            before = Some(&part.what);
        }
    }

    /// What stands in `style="…"`.
    pub fn attribute(&mut self, css: &str, offset: usize, report: &mut Report<'_>) {
        let parts = read(css, offset);
        self.declarations(&parts, Block::Plain, report);
    }

    fn declarations(&mut self, inside: &[Part], block: Block, report: &mut Report<'_>) {
        let mut moving = Vec::new();
        for (at, name, value) in declared(inside, report) {
            self.declarations += 1;
            if self.declarations > MAX_DECLARATIONS {
                if self.declarations == MAX_DECLARATIONS + 1 {
                    let most = MAX_DECLARATIONS;
                    report.add(at, format!("there are more than {most} lines of styles"));
                }
                return;
            }
            let value = important_cut(value);
            if name.starts_with("--") {
                self.custom(at, &name, value, block, report);
                continue;
            }
            let name = name.to_ascii_lowercase();
            if !lists::PROPERTIES.contains(&name.as_str()) {
                report.add(
                    at,
                    format!("`{}` is not allowed{}", short(&name), why(&name)),
                );
                continue;
            }
            if value.is_empty() {
                report.add(at, format!("`{name}` has no value"));
                continue;
            }
            self.value(&name, value, report);
            self.families(&name, value);
            if name == "content" || name.starts_with("--") {
                for part in value {
                    if let What::Text(text) = &part.what {
                        self.signs
                            .extend(text.chars().filter(|sign| !sign.is_ascii()));
                    }
                }
            }
            if name.starts_with("animation") {
                match block {
                    Block::Step => report.add(at, format!("`{name}` does nothing in a step")),
                    _ => moving.push((name, value.to_vec())),
                }
            }
        }
        if let Some((_, value)) = moving.first() {
            let at = value[0].at.start;
            self.moving.push(Moving {
                at,
                declarations: moving,
            });
        }
    }

    fn custom(
        &mut self,
        at: usize,
        name: &str,
        value: &[Part],
        block: Block,
        report: &mut Report<'_>,
    ) {
        let Some(range) = whole(value) else {
            return report.add(at, format!("`{}` has no value", short(name)));
        };
        // Each could name two others, those two more, and so on: a few lines would fill the memory.
        if variables(value) > 1 {
            report.add(at, "a custom property may use one other at most");
        }
        self.value("--", value, report);
        let one = match value {
            [part] => span(part, &Numbers::new()),
            _ => None,
        };
        let known = self.numbers.get(name).copied();
        let both = match (known, one) {
            (None, Some(one)) => one,
            (Some(a), Some(b)) if a.2 == b.2 => (a.0.min(b.0), a.1.max(b.1), a.2),
            // No length can be told from it.
            _ => (f64::NEG_INFINITY, f64::INFINITY, true),
        };
        self.numbers.insert(name.to_owned(), both);
        if block == Block::Root {
            self.values.push(Value {
                name: name.to_owned(),
                value: report.html[range.clone()].to_owned(),
                kind: kind(value),
                at: range,
            });
        }
    }

    /// The first family of a list is the one that is wanted.
    fn families(&mut self, name: &str, value: &[Part]) {
        let from = match name {
            "font-family" => 0,
            // They stand behind the size: `700 42px/1.2 Inter, sans-serif`.
            "font" => {
                let is_size = |part: &Part| {
                    matches!(
                        part.what,
                        What::Size(..) | What::Number(_) | What::Function(..)
                    )
                };
                value
                    .iter()
                    .rposition(is_size)
                    .map_or(value.len(), |at| at + 1)
            }
            _ => return,
        };
        let first = value[from..]
            .split(|part| part.what == What::Sign(','))
            .next();
        let words: Vec<&str> = first
            .into_iter()
            .flatten()
            .filter_map(|part| match &part.what {
                What::Ident(word) | What::Text(word) => Some(word.as_str()),
                _ => None,
            })
            .collect();
        let family = words.join(" ");
        let is_general = lists::GENERAL_FONTS.contains(&family.to_ascii_lowercase().as_str());
        if !family.is_empty() && !is_general && !self.fonts.contains(&family) {
            self.fonts.push(family);
        }
    }

    /// Numbers, functions and addresses of a value.
    fn value(&mut self, name: &str, value: &[Part], report: &mut Report<'_>) {
        for part in value {
            let at = part.at.start;
            match &part.what {
                What::Number(number) => {
                    let most = match name {
                        name if name.starts_with("grid") => MAX_CELLS,
                        "z-index" => 1e9,
                        _ => MAX_NUMBER,
                    };
                    within(*number, most, at, report);
                }
                What::Size(number, unit) => {
                    if !lists::UNITS.contains(&unit.as_str()) {
                        report.add(at, format!("the unit `{}` is not allowed", short(unit)));
                    }
                    let most = match unit.as_str() {
                        "s" => MAX_SECONDS,
                        "ms" => MAX_SECONDS * 1000.0,
                        "em" | "rem" | "lh" | "vw" | "vh" | "vmin" | "vmax" => 1_000.0,
                        _ => MAX_NUMBER,
                    };
                    within(*number, most, at, report);
                }
                What::Function(function, inside) => self.function(name, function, inside, at, report),
                What::Url(url) => self.address(url, part, report),
                What::Round(inside) | What::Square(inside) => self.value(name, inside, report),
                What::Ident(_) | What::Hash(_) | What::Text(_) | What::Space => {}
                What::Sign('+' | '-' | '*' | '/' | ',') => {}
                What::Bad => report.add(at, "this cannot be read: a bracket or a quotation mark is missing, or there are too many inside of each other"),
                _ => report.add(at, format!("this does not belong into `{name}`")),
            }
        }
    }

    fn function(
        &mut self,
        name: &str,
        function: &str,
        inside: &[Part],
        at: usize,
        report: &mut Report<'_>,
    ) {
        if function == "url" {
            match trimmed(inside) {
                [part] => match &part.what {
                    What::Text(url) => self.address(url, part, report),
                    _ => report.add(at, "`url()` needs an address"),
                },
                _ => report.add(at, "`url()` needs an address"),
            }
            return;
        }
        if !lists::FUNCTIONS.contains(&function) {
            let reason = why(function);
            return report.add(
                at,
                format!("`{}()` is not allowed{reason}", short(function)),
            );
        }
        let first = trimmed(inside).first().map(|part| &part.what);
        match (function, first) {
            ("repeat", Some(What::Number(count))) if (1.0..=MAX_CELLS).contains(count) => {}
            ("repeat", _) => {
                let most = MAX_CELLS;
                report.add(
                    at,
                    format!("`repeat()` needs a number from 1 to {most} here"),
                );
            }
            ("blur", Some(What::Size(size, unit))) if unit == "px" => {
                within(*size, MAX_BLUR, at, report);
            }
            ("blur", _) => report.add(at, "`blur()` needs a size in px"),
            _ => {}
        }
        self.value(name, inside, report);
    }

    /// Only pictures of the project.
    fn address(&mut self, url: &str, part: &Part, report: &mut Report<'_>) {
        let source = &report.html[part.at.clone()];
        match (media(url), source.find(url)) {
            (Some(media), Some(from)) => {
                let from = part.at.start + from;
                let at = from..from + url.len();
                self.pictures.push(Picture { media, at });
            }
            _ => report.add(
                part.at.start,
                format!(
                    "`{}` is not a picture of the project; write `media:` and its number",
                    short(url)
                ),
            ),
        }
    }

    /// When everything was read: the length of the animations.
    pub fn finish(mut self, page: &mut Page, report: &mut Report<'_>) {
        let mut found = Vec::new();
        for moving in &self.moving {
            match Times::read(&moving.declarations, &self.numbers) {
                Some(times) => found.push((moving.at, times)),
                None => report.add(
                    moving.at,
                    "the length of this animation cannot be told; write its times as numbers, or with `calc()` and a custom property that is a number",
                ),
            }
        }
        let most = |list: fn(&Times) -> &Option<Vec<f64>>, least: f64| {
            let all = found.iter().filter_map(|(_, times)| list(times).as_ref());
            all.flatten().copied().reduce(f64::max).unwrap_or(least)
        };
        let others = [
            most(|times| &times.durations, 0.0),
            most(|times| &times.delays, 0.0),
            most(|times| &times.rounds, 1.0),
        ];
        for (at, times) in &found {
            let seconds = times.end(others);
            if seconds > MAX_SECONDS {
                let most = MAX_SECONDS;
                report.add(
                    *at,
                    format!("the animation takes longer than {most} seconds"),
                );
            } else {
                page.seconds = page.seconds.max(seconds);
            }
        }
        page.values = self.values;
        page.fonts = self.fonts;
        page.signs.append(&mut self.signs);
        page.pictures.extend(self.pictures);
    }
}

/// `screen and (max-width: 800px)`
fn asks(parts: &[Part]) -> bool {
    let words = ["all", "and", "not", "only", "or", "screen"];
    let known = |name: &str, list: &[&str]| list.contains(&name.to_ascii_lowercase().as_str());
    parts.iter().all(|part| match &part.what {
        What::Ident(name) => known(name, &words),
        What::Space | What::Sign(',') => true,
        What::Round(inside) => match trimmed(inside) {
            [
                Part {
                    what: What::Ident(name),
                    ..
                },
                rest @ ..,
            ] => {
                let value = |part: &Part| {
                    matches!(
                        part.what,
                        What::Ident(_) | What::Size(..) | What::Space | What::Sign(':')
                    )
                };
                known(name, lists::MEDIA) && rest.iter().all(value)
            }
            _ => false,
        },
        _ => false,
    })
}

/// `media:<id>`
pub fn media(url: &str) -> Option<u64> {
    let id = url.strip_prefix("media:")?;
    let plain = !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
    plain.then(|| id.parse().ok()).flatten()
}

fn within(number: f64, most: f64, at: usize, report: &mut Report<'_>) {
    if number.is_nan() || number.abs() > most {
        report.add(at, format!("the number is too large; at most {most} here"));
    }
}

fn variables(parts: &[Part]) -> usize {
    let count = |part: &Part| match &part.what {
        What::Function(name, inside) => usize::from(name == "var") + variables(inside),
        What::Round(inside) | What::Square(inside) => variables(inside),
        _ => 0,
    };
    parts.iter().map(count).sum()
}

/// `name: value` between semicolons: where, the name as it is written, and the value.
fn declared<'a>(inside: &'a [Part], report: &mut Report<'_>) -> Vec<(usize, String, &'a [Part])> {
    let mut found = Vec::new();
    for line in inside.split(|part| part.what == What::Sign(';')) {
        let line = trimmed(line);
        let Some(first) = line.first() else { continue };
        let colon = line.iter().position(|part| part.what == What::Sign(':'));
        match (&first.what, colon) {
            (What::Ident(name), Some(colon)) if trimmed(&line[1..colon]).is_empty() => {
                found.push((first.at.start, name.clone(), trimmed(&line[colon + 1..])));
            }
            _ => report.add(
                first.at.start,
                "a line of a style is `name: value;`, and rules do not stand inside of each other",
            ),
        }
    }
    found
}

fn important_cut(value: &[Part]) -> &[Part] {
    match value {
        [
            rest @ ..,
            Part {
                what: What::Sign('!'),
                ..
            },
            Part {
                what: What::Ident(name),
                ..
            },
        ] if name.eq_ignore_ascii_case("important") => trimmed(rest),
        value => value,
    }
}

fn kind(value: &[Part]) -> ValueKind {
    match value {
        [part] => match &part.what {
            What::Hash(hex) if cssparser::color::parse_hash_color(hex.as_bytes()).is_ok() => {
                ValueKind::Color
            }
            What::Ident(name) if cssparser::color::parse_named_color(name).is_ok() => {
                ValueKind::Color
            }
            What::Function(name, _)
                if ["rgb", "rgba", "hsl", "hsla", "oklch", "oklab"].contains(&name.as_str()) =>
            {
                ValueKind::Color
            }
            What::Number(_) => ValueKind::Number,
            What::Size(..) => ValueKind::Length,
            _ => ValueKind::Text,
        },
        _ => ValueKind::Text,
    }
}

/// What one block says about its animations. Nothing where it leaves that to another rule.
#[derive(Default)]
struct Times {
    durations: Option<Vec<f64>>,
    delays: Option<Vec<f64>>,
    rounds: Option<Vec<f64>>,
}

impl Times {
    fn read(declarations: &[(String, Vec<Part>)], numbers: &Numbers) -> Option<Times> {
        let mut found = Times::default();
        for (name, value) in declarations {
            let each: Vec<_> = value
                .split(|part| part.what == What::Sign(','))
                .map(trimmed)
                .collect();
            match name.as_str() {
                "animation" => {
                    let (mut durations, mut delays, mut rounds) = Default::default();
                    for one in each {
                        let (duration, delay, round) = shorthand(one, numbers)?;
                        Vec::push(&mut durations, duration);
                        Vec::push(&mut delays, delay);
                        Vec::push(&mut rounds, round);
                    }
                    found = Times {
                        durations: Some(durations),
                        delays: Some(delays),
                        rounds: Some(rounds),
                    };
                }
                "animation-duration" => found.durations = Some(times(&each, numbers)?),
                "animation-delay" => found.delays = Some(times(&each, numbers)?),
                "animation-iteration-count" => {
                    let round = |one: &&[Part]| rounds_of(one.first()?, numbers);
                    found.rounds = Some(each.iter().map(round).collect::<Option<_>>()?);
                }
                _ => {}
            }
        }
        Some(found)
    }

    /// Seconds until the last one is over. `others` are the longest times of the page: which rules
    /// meet on an element is not known, and too long is better than too short.
    fn end(&self, others: [f64; 3]) -> f64 {
        let [durations, delays, rounds] = [&self.durations, &self.delays, &self.rounds];
        let given = [durations, delays, rounds].map(|list| list.as_deref().unwrap_or_default());
        let count = given.iter().map(|list| list.len()).max().unwrap_or(0);
        let ends = (0..count).map(|at| {
            let mut values = others;
            for (value, list) in values.iter_mut().zip(given) {
                if !list.is_empty() {
                    *value = list[at % list.len()];
                }
            }
            let [duration, delay, rounds] = values;
            delay + duration * rounds
        });
        ends.fold(0.0, f64::max)
    }
}

fn times(each: &[&[Part]], numbers: &Numbers) -> Option<Vec<f64>> {
    let time = |one: &&[Part]| match one {
        [part] => most_seconds(part, numbers),
        _ => None,
    };
    each.iter().map(time).collect()
}

fn most_seconds(part: &Part, numbers: &Numbers) -> Option<f64> {
    span(part, numbers)
        .filter(|span| span.2 || span.1 == 0.0)
        .map(|span| span.1)
}

fn rounds_of(part: &Part, numbers: &Numbers) -> Option<f64> {
    match &part.what {
        What::Ident(name) if name.eq_ignore_ascii_case("infinite") => Some(1.0),
        _ => span(part, numbers)
            .filter(|span| !span.2 && (0.0..=MAX_ROUNDS).contains(&span.1))
            .map(|span| span.1),
    }
}

/// Duration, delay and rounds of `rise .6s .2s 3 both`.
fn shorthand(one: &[Part], numbers: &Numbers) -> Option<(f64, f64, f64)> {
    let (mut found, mut rounds) = (Vec::new(), 1.0);
    for part in one {
        match &part.what {
            What::Space => {}
            What::Ident(name) if name.eq_ignore_ascii_case("infinite") => rounds = 1.0,
            What::Ident(_) | What::Text(_) => {}
            What::Function(name, _)
                if ["steps", "cubic-bezier", "linear"].contains(&name.as_str()) => {}
            _ => match span(part, numbers)? {
                (_, most, true) => found.push(most),
                _ => rounds = rounds_of(part, numbers)?,
            },
        }
    }
    let at = |number: usize| found.get(number).copied().unwrap_or(0.0);
    Some((at(0), at(1), rounds))
}
