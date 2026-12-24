//! The few lines of YAML at the top of a skill. Only what skills use: texts, lists and one level of
//! names with texts. Skills are written by hand for many programs, and a real YAML parser refuses a
//! common mistake: a description with a colon in it.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    List(Vec<String>),
    Map(BTreeMap<String, String>),
}

/// Splits a file into its front matter and the rest. `None` without a closed front matter.
pub fn split(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let inside = text.strip_prefix("---")?;
    let (rest, inside) = inside.split_once('\n')?;
    if !rest.trim().is_empty() {
        return None;
    }
    let mut at = 0;
    for line in inside.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Some((&inside[..at], &inside[at + line.len()..]));
        }
        at += line.len();
    }
    None
}

/// The first value of every name. What it does not understand it leaves out.
pub fn parse(front: &str) -> BTreeMap<String, Value> {
    let lines: Vec<&str> = front.lines().map(str::trim_end).collect();
    let mut out = BTreeMap::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        at += 1;
        if is_empty(line) || indent(line) > 0 {
            continue;
        }
        let Some((name, first)) = pair(line) else {
            continue;
        };
        let start = at;
        // A list may stand as far left as the name it belongs to.
        while at < lines.len()
            && (indent(lines[at]) > 0 || lines[at].is_empty() || item(lines[at]).is_some())
        {
            at += 1;
        }
        let value = value(first, &lines[start..at]);
        out.entry(name.to_owned()).or_insert(value);
    }
    out
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn is_empty(line: &str) -> bool {
    let line = line.trim_start();
    line.is_empty() || line.starts_with('#')
}

fn item(line: &str) -> Option<&str> {
    let line = line.trim_start();
    line.strip_prefix("- ").or((line == "-").then_some(""))
}

fn pair(line: &str) -> Option<(&str, &str)> {
    let (name, rest) = line.trim_start().split_once(':')?;
    let name = name.trim().trim_matches(['"', '\'']);
    // `a:b` is a text, `a: b` a name with its text.
    let fits = !name.is_empty() && (rest.is_empty() || rest.starts_with([' ', '\t']));
    fits.then_some((name, rest.trim()))
}

fn value(first: &str, more: &[&str]) -> Value {
    if let Some(style) = first.strip_prefix(['|', '>'])
        && style.chars().all(|c| matches!(c, '+' | '-' | '0'..='9'))
    {
        return Value::Text(block(more, first.starts_with('>')));
    }
    let first = uncommented(first);
    if let Some(inside) = first
        .strip_prefix('[')
        .and_then(|text| text.strip_suffix(']'))
    {
        let items = inside.split(',').map(plain).filter(|item| !item.is_empty());
        return Value::List(items.collect());
    }
    let mut kept = more
        .iter()
        .copied()
        .filter(|line| !is_empty(line))
        .peekable();
    if first.is_empty() {
        if kept.peek().is_some_and(|line| item(line).is_some()) {
            return Value::List(kept.filter_map(item).map(plain).collect());
        }
        let depth = kept.peek().map_or(0, |line| indent(line));
        let pairs: Vec<_> = kept
            .clone()
            .filter(|line| indent(line) == depth)
            .map(pair)
            .collect();
        if !pairs.is_empty() && pairs.iter().all(Option::is_some) {
            let pairs = pairs.into_iter().flatten();
            return Value::Map(
                pairs
                    .map(|(name, text)| (name.to_owned(), plain(text)))
                    .collect(),
            );
        }
    }
    let lines = std::iter::once(first).chain(kept.map(str::trim));
    Value::Text(plain(lines.collect::<Vec<_>>().join(" ").trim()))
}

/// Lines under `|` or `>`, which joins them.
fn block(lines: &[&str], folded: bool) -> String {
    let filled = lines.iter().filter(|line| !line.is_empty());
    let depth = filled.map(|line| indent(line)).min().unwrap_or(0);
    let lines: Vec<&str> = lines
        .iter()
        .map(|line| line.get(depth..).unwrap_or(""))
        .collect();
    let text = if folded {
        let paragraphs = lines.split(|line| line.is_empty());
        let paragraphs = paragraphs.map(|lines| lines.join(" "));
        paragraphs
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        lines.join("\n")
    };
    text.trim().to_owned()
}

/// Without a comment behind it. In quotes, `#` is a letter.
fn uncommented(text: &str) -> &str {
    if text.starts_with(['"', '\'']) {
        return text;
    }
    if text.starts_with('#') {
        return "";
    }
    text.split_once(" #")
        .map_or(text, |(text, _)| text.trim_end())
}

/// A text without its quotes.
fn plain(text: &str) -> String {
    let text = text.trim();
    let quoted = |mark: char| {
        let inside = text.strip_prefix(mark)?;
        let end = inside.rfind(mark)?;
        let rest = inside[end + 1..].trim_start();
        (rest.is_empty() || rest.starts_with('#')).then(|| &inside[..end])
    };
    if let Some(inside) = quoted('"') {
        return unescaped(inside);
    }
    if let Some(inside) = quoted('\'') {
        return inside.replace("''", "'");
    }
    text.to_owned()
}

fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        if letter != '\\' {
            out.push(letter);
            continue;
        }
        match letters.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(front: &str, name: &str) -> String {
        match parse(front).remove(name) {
            Some(Value::Text(text)) => text,
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn front_matter_ends_at_its_own_line() {
        let file = "\u{feff}---\r\nname: a\r\n---\r\nBody --- here\n---\n";
        assert_eq!(split(file), Some(("name: a\r\n", "Body --- here\n---\n")));
        assert_eq!(split("---\nname: a\n---"), Some(("name: a\n", "")));
        for broken in [
            "",
            "name: a",
            "---",
            "---\nname: a\n",
            "--- x\nname: a\n---\n",
        ] {
            assert_eq!(split(broken), None, "{broken:?}");
        }
    }

    #[test]
    fn texts_are_read_in_every_way_people_write_them() {
        let all = "\
plain: Cut it. Use when: the user says so # a comment
double: \"a \\\"b\\\": c # no comment\"
single: 'it''s'
long: one
  two
  three
folded: >-
  one
  two

  three
kept: |
  one
    two
empty:
after: yes";
        assert_eq!(text(all, "plain"), "Cut it. Use when: the user says so");
        assert_eq!(text(all, "double"), "a \"b\": c # no comment");
        assert_eq!(text(all, "single"), "it's");
        assert_eq!(text(all, "long"), "one two three");
        assert_eq!(text(all, "folded"), "one two\nthree");
        assert_eq!(text(all, "kept"), "one\n  two");
        assert_eq!(text(all, "empty"), "");
        assert_eq!(text(all, "after"), "yes");
    }

    #[test]
    fn lists_and_names_are_read() {
        let all =
            parse("a: [x, 'y']\nb:\n- x\n- \"y\"\nc:\n  - x\nm:\n  one: 1\n  two: \"2\"\nm: again");
        let list = |items: &[&str]| Value::List(items.iter().map(|&item| item.into()).collect());
        assert_eq!(all["a"], list(&["x", "y"]));
        assert_eq!(all["b"], list(&["x", "y"]));
        assert_eq!(all["c"], list(&["x"]));
        let map = [("one", "1"), ("two", "2")].map(|(a, b)| (a.to_owned(), b.to_owned()));
        assert_eq!(all["m"], Value::Map(map.into()));
    }

    #[test]
    fn nonsense_never_breaks_it() {
        let odd = [
            ":",
            ": x",
            "a",
            "\"",
            "a: \"",
            "a: '",
            "a: [",
            "- x",
            "a: |9",
            "a:\n\t- ",
            "é: ü\n  ö",
            "a: \\",
            "a: \"\\",
        ];
        for one in odd {
            for two in odd {
                parse(&format!("{one}\n{two}"));
                parse(&format!("a: >\n   {one}\n é{two}"));
            }
        }
    }
}
