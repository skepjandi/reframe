//! Numbers that count up to what is written: `$4.2M` on its way is `$1.3M`.

use super::TextContent;

/// More digits than this are not a quantity, and more than a float can tell apart.
const MAX_DIGITS: usize = 15;

/// A number as it is written.
struct Number {
    /// Where it is, in characters.
    from: usize,
    to: usize,
    value: f64,
    /// Digits after the decimal separator, and that separator.
    decimals: Option<(char, usize)>,
    /// What stands between thousands.
    group: Option<char>,
    /// How many digits it has before the decimals when it is filled up with zeros.
    filled: usize,
}

fn is_separator(c: char) -> bool {
    matches!(c, ',' | '.' | '\'' | '\u{2019}' | '\u{a0}' | '\u{202f}')
}

fn numbers(text: &[char]) -> Vec<Number> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        if !text[at].is_ascii_digit() {
            at += 1;
            continue;
        }
        let from = at;
        while text.get(at).is_some_and(|c| {
            let inside = is_separator(*c) && text.get(at + 1).is_some_and(char::is_ascii_digit);
            c.is_ascii_digit() || inside
        }) {
            at += 1;
        }
        found.extend(read(&text[from..at], from));
    }
    found
}

fn read(written: &[char], from: usize) -> Option<Number> {
    let marks: Vec<(usize, char)> = written
        .iter()
        .enumerate()
        .filter(|(_, c)| is_separator(**c))
        .map(|(i, c)| (i, *c))
        .collect();
    let digits = |part: &[char]| -> String { part.iter().filter(|c| c.is_ascii_digit()).collect() };
    let decimal = marks.last().filter(|(at, mark)| {
        let after = written.len() - at - 1;
        let alone = marks.iter().filter(|(_, other)| other == mark).count() == 1;
        // One comma before three digits stands between thousands, as in 1,204.
        alone && (marks.len() > 1 || *mark == '.' || (*mark == ',' && after != 3))
    });
    let whole = &written[..decimal.map_or(written.len(), |(at, _)| *at)];
    let after = decimal.map_or(&[][..], |(at, _)| &written[at + 1..]);
    let (before, after) = (digits(whole), digits(after));
    if before.len() + after.len() > MAX_DIGITS {
        return None;
    }
    Some(Number {
        from,
        to: from + written.len(),
        value: format!("{before}.{after}0").parse().ok()?,
        decimals: decimal.map(|(_, mark)| (*mark, after.len())),
        group: whole.iter().copied().find(|c| is_separator(*c)),
        filled: if before.len() > 1 && before.starts_with('0') {
            before.len()
        } else {
            1
        },
    })
}

fn write(number: &Number, value: f64) -> String {
    let places = number.decimals.map_or(0, |(_, places)| places);
    let text = format!("{:.places$}", value.max(0.0));
    let (whole, after) = text.split_once('.').unwrap_or((&text, ""));
    let whole = format!("{whole:0>width$}", width = number.filled);
    let mut out = String::new();
    for (i, digit) in whole.chars().enumerate() {
        if let Some(group) = number.group
            && i > 0
            && (whole.len() - i).is_multiple_of(3)
        {
            out.push(group);
        }
        out.push(digit);
    }
    if let Some((mark, _)) = number.decimals {
        out.push(mark);
        out.push_str(after);
    }
    out
}

impl TextContent {
    /// The text with every number in it at `part` of its value, written as it was: with the same
    /// signs around it, separators and decimals. At 1 it is exactly the text.
    pub fn counted(&self, part: f64) -> TextContent {
        let mut counted = self.clone();
        if part == 1.0 {
            return counted;
        }
        let letters: Vec<char> = self.text.chars().collect();
        for number in numbers(&letters).iter().rev() {
            let now: Vec<char> = counted.text.chars().collect();
            let before: String = now[..number.from].iter().collect();
            let after: String = now[number.to..].iter().collect();
            let value = write(number, number.value * part);
            counted.set_text(&format!("{before}{value}{after}"));
        }
        counted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Span;

    fn at(text: &str, part: f64) -> String {
        TextContent::new(text).counted(part).text
    }

    #[test]
    fn numbers_keep_their_form() {
        for (text, half) in [
            ("1,204", "602"),
            ("12,408 users", "6,204 users"),
            ("98%", "49%"),
            ("$4.2M", "$2.1M"),
            ("1.234.500", "617.250"),
            ("1.234,50 €", "617,25 €"),
            ("3,5 km", "1,8 km"),
            ("1\u{a0}000\u{a0}000", "500\u{a0}000"),
            ("007", "004"),
            ("from 10 to 20", "from 5 to 10"),
            ("no numbers", "no numbers"),
            ("12:30", "6:15"),
        ] {
            assert_eq!(at(text, 0.5), half);
            assert_eq!(at(text, 1.0), text);
        }
        assert_eq!(at("1,204", 0.0), "0");
        assert_eq!(at("$4.2M", 0.0), "$0.0M");
        assert_eq!(at("10", 1.1), "11");
        assert_eq!(at("10", -0.1), "0");
        let long = "12345678901234567890";
        assert_eq!(at(long, 0.5), long);
    }

    #[test]
    fn a_styled_number_stays_styled() {
        let mut text = TextContent::new("Up 1,204 today");
        text.spans = vec![Span::new(3, 8)];
        let half = text.counted(0.5);
        assert_eq!(half.text, "Up 602 today");
        assert_eq!((half.spans[0].from, half.spans[0].to), (3, 6));
    }
}
