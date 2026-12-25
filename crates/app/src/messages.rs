//! Messages from Rust in the language of the interface. They arrive as finished English sentences, the
//! same that the command line and the agent get. `i18n/messages.txt` lists the pattern of each
//! (`clip %1 is gone`); the pattern that fits is what a translator sees, and the values are put
//! into its translation.

use std::sync::LazyLock;

/// Written by `cargo xtask translations`, one pattern per line.
const LIST: &str = include_str!("../i18n/messages.txt");
/// A cause inside a cause inside a message is as deep as it gets.
const DEPTH: usize = 4;

struct Pattern {
    text: &'static str,
    /// What stands between the values. The first and the last may be empty.
    parts: Vec<&'static str>,
}

static PATTERNS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    let mut patterns: Vec<_> = LIST
        .lines()
        .filter(|line| !line.is_empty())
        .map(pattern)
        .collect();
    // What is more exact is tried first.
    patterns
        .sort_by_key(|p| std::cmp::Reverse(p.parts.iter().map(|part| part.len()).sum::<usize>()));
    patterns
});

fn pattern(text: &'static str) -> Pattern {
    let (mut parts, mut rest) = (Vec::new(), text);
    for number in 1.. {
        let mark = format!("%{number}");
        let Some((before, after)) = rest.split_once(&mark) else {
            break;
        };
        parts.push(before);
        rest = after;
    }
    parts.push(rest);
    Pattern { text, parts }
}

/// The values in `message`, if it was made from `pattern`.
fn values<'a>(pattern: &Pattern, message: &'a str) -> Option<Vec<&'a str>> {
    let (first, others) = pattern.parts.split_first()?;
    let mut rest = message.strip_prefix(first)?;
    let Some((last, between)) = others.split_last() else {
        return rest.is_empty().then(Vec::new);
    };
    let mut values = Vec::with_capacity(others.len());
    for part in between {
        let (value, after) = rest.split_once(part)?;
        values.push(value);
        rest = after;
    }
    values.push(rest.strip_suffix(last)?);
    Some(values)
}

/// `message` with `translate` applied to its pattern and to the causes inside it.
pub fn translated(message: &str, translate: &dyn Fn(&str) -> String) -> String {
    inside(message, translate, DEPTH)
}

fn inside(message: &str, translate: &dyn Fn(&str) -> String, depth: usize) -> String {
    let found = PATTERNS.iter().filter(|_| depth > 0);
    let found = found.filter(|p| {
        p.parts
            .iter()
            .any(|part| part.chars().any(char::is_alphabetic))
    });
    let Some((pattern, values)) = found
        .filter_map(|pattern| Some((pattern, values(pattern, message)?)))
        .next()
    else {
        return translate(message);
    };
    let mut out = translate(pattern.text);
    // From the last, so that %1 is not found in %12; a value cannot be taken for a mark.
    let marks: Vec<_> = (1..=values.len())
        .rev()
        .map(|n| (format!("%{n}"), n))
        .collect();
    for (mark, number) in &marks {
        out = out.replace(mark.as_str(), &format!("\u{1}{number}\u{2}"));
    }
    for (number, value) in (1..).zip(values) {
        let value = inside(value, translate, depth - 1);
        out = out.replace(&format!("\u{1}{number}\u{2}"), &value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_found_between_the_parts() {
        let of = |text, message| values(&pattern(text), message);
        assert_eq!(of("clip %1 is gone", "clip 7 is gone"), Some(vec!["7"]));
        assert_eq!(
            of("%1: %2", "saving: disk: full"),
            Some(vec!["saving", "disk: full"])
        );
        assert_eq!(of("nothing to undo", "nothing to undo"), Some(vec![]));
        assert_eq!(of("nothing to undo", "nothing to undo here"), None);
        assert_eq!(of("clip %1 is gone", "clip 7 is here"), None);
        assert_eq!(of("%1 of %2", "3"), None);
    }

    #[test]
    fn the_listed_patterns_are_well_formed() {
        assert!(PATTERNS.len() > 300, "{}", PATTERNS.len());
        for pattern in PATTERNS.iter() {
            assert!(!pattern.text.contains(['{', '}']), "{}", pattern.text);
        }
    }

    #[test]
    fn a_real_error_is_translated_with_its_values() {
        // The words turn around, as they do in other languages.
        let translate = |text: &str| match text {
            "that track does not exist" => "diese Spur gibt es nicht".to_owned(),
            other => format!("<{other}>"),
        };
        let shown = |message: &str| translated(message, &translate);
        assert_eq!(
            shown("that track does not exist"),
            "diese Spur gibt es nicht"
        );
        let error = reframe_session::error::AppError::ModelMissing {
            model: "small".to_owned(),
            file: "small.bin".to_owned(),
            directory: "%2".to_owned(),
        };
        assert_eq!(
            shown(&error.to_string()),
            "<model <\"small\"> is not installed; place <small.bin> in <%2>>"
        );
        assert_eq!(shown("Never seen before"), "<Never seen before>");
    }
}
