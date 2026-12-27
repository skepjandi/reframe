//! From written text to the words that are spoken: numbers, money, times, abbreviations.

use super::phonemes;

/// What is spoken, or a sign that makes a pause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Token {
    /// In small letters.
    Word(String),
    /// Spoken letter by letter.
    Letters(String),
    /// One of `. , ! ? ; : — …`
    Sign(char),
}

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const LARGE: [(u64, &str); 4] = [
    (1_000_000_000_000, "trillion"),
    (1_000_000_000, "billion"),
    (1_000_000, "million"),
    (1_000, "thousand"),
];
/// With the point that belongs to them.
const SHORT: &[(&str, &str)] = &[
    ("dr.", "doctor"),
    ("mr.", "mister"),
    ("mrs.", "missus"),
    ("ms.", "miss"),
    ("prof.", "professor"),
    ("st.", "saint"),
    ("jr.", "junior"),
    ("sr.", "senior"),
    ("vs.", "versus"),
    ("vs", "versus"),
    ("etc.", "et cetera"),
    ("e.g.", "for example"),
    ("i.e.", "that is"),
    ("approx.", "approximately"),
    ("no.", "number"),
    ("a.m.", "a m"),
    ("p.m.", "p m"),
];
/// After a number.
const UNITS: &[(&str, &str, &str)] = &[
    ("km/h", "kilometer per hour", "kilometers per hour"),
    ("mph", "mile per hour", "miles per hour"),
    ("km", "kilometer", "kilometers"),
    ("cm", "centimeter", "centimeters"),
    ("mm", "millimeter", "millimeters"),
    ("m", "meter", "meters"),
    ("kg", "kilogram", "kilograms"),
    ("g", "gram", "grams"),
    ("lb", "pound", "pounds"),
    ("ft", "foot", "feet"),
    ("ml", "milliliter", "milliliters"),
    ("l", "liter", "liters"),
    ("ms", "millisecond", "milliseconds"),
    ("s", "second", "seconds"),
    ("min", "minute", "minutes"),
    ("h", "hour", "hours"),
    ("gb", "gigabyte", "gigabytes"),
    ("mb", "megabyte", "megabytes"),
    ("kb", "kilobyte", "kilobytes"),
    ("hz", "hertz", "hertz"),
    ("khz", "kilohertz", "kilohertz"),
    ("fps", "frame per second", "frames per second"),
    ("%", "percent", "percent"),
    ("°c", "degree celsius", "degrees celsius"),
    ("°f", "degree fahrenheit", "degrees fahrenheit"),
    ("°", "degree", "degrees"),
];
const MONEY: &[(char, &str, &str, &str)] = &[
    ('$', "dollar", "dollars", "cents"),
    ('€', "euro", "euros", "cents"),
    ('£', "pound", "pounds", "pence"),
];

pub(super) fn cardinal(number: u64) -> String {
    let small = usize::try_from(number).unwrap_or(usize::MAX);
    match small {
        0..20 => ONES[small].to_owned(),
        20..100 if small % 10 == 0 => TENS[small / 10].to_owned(),
        20..100 => format!("{} {}", TENS[small / 10], ONES[small % 10]),
        100..1000 if small % 100 == 0 => format!("{} hundred", ONES[small / 100]),
        100..1000 => format!("{} hundred {}", ONES[small / 100], cardinal(number % 100)),
        _ => {
            let size = LARGE.iter().find(|(size, _)| number >= *size);
            let (size, name) = size.copied().unwrap_or((1_000, "thousand"));
            let first = format!("{} {name}", cardinal(number / size));
            match number % size {
                0 => first,
                rest => format!("{first} {}", cardinal(rest)),
            }
        }
    }
}

fn ordinal(number: u64) -> String {
    let words = cardinal(number);
    let (before, last) = words.rsplit_once(' ').unwrap_or(("", &words));
    let last = match last {
        "one" => "first".to_owned(),
        "two" => "second".to_owned(),
        "three" => "third".to_owned(),
        "five" => "fifth".to_owned(),
        "eight" => "eighth".to_owned(),
        "nine" => "ninth".to_owned(),
        "twelve" => "twelfth".to_owned(),
        other => match other.strip_suffix('y') {
            Some(stem) => format!("{stem}ieth"),
            None => format!("{other}th"),
        },
    };
    format!("{before} {last}").trim_start().to_owned()
}

/// 1998 is nineteen ninety eight.
fn year(number: u64) -> Option<String> {
    let (first, last) = (number / 100, number % 100);
    if !(1100..2100).contains(&number) || (2000..2010).contains(&number) {
        return None;
    }
    let last = match last {
        0 => "hundred".to_owned(),
        1..10 => format!("oh {}", cardinal(last)),
        _ => cardinal(last),
    };
    Some(format!("{} {last}", cardinal(first)))
}

fn digits(text: &str) -> String {
    let digits = text.chars().filter_map(|c| c.to_digit(10));
    let words: Vec<_> = digits.map(|digit| ONES[digit as usize]).collect();
    words.join(" ")
}

/// `12`, `1,200` or `3.5`: what stands before and after the point.
fn number(text: &str) -> Option<(u64, Option<&str>)> {
    let (whole, part) = match text.split_once('.') {
        Some((whole, part)) => (whole, Some(part)),
        None => (text, None),
    };
    let plain = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let groups: Vec<_> = whole.split(',').collect();
    let grouped = groups.len() == 1
        || (groups[0].len() <= 3 && groups[1..].iter().all(|group| group.len() == 3));
    if !groups.iter().all(|group| plain(group)) || !grouped || !part.is_none_or(plain) {
        return None;
    }
    // One with more digits than this is no amount but a row of digits.
    let whole = whole.replace(',', "");
    let whole = (whole.len() <= 15).then(|| whole.parse().ok()).flatten()?;
    Some((whole, part))
}

fn amount(text: &str) -> Option<String> {
    let (whole, part) = number(text)?;
    Some(match part {
        Some(part) => format!("{} point {}", cardinal(whole), digits(part)),
        None => cardinal(whole),
    })
}

fn money(word: &str) -> Option<String> {
    let first = word.chars().next()?;
    let (sign, one, many, small) = MONEY.iter().find(|(sign, ..)| *sign == first)?;
    let rest = &word[sign.len_utf8()..];
    let size = [("k", "thousand"), ("m", "million"), ("b", "billion")];
    for (end, name) in size {
        if let Some(amount) = rest.strip_suffix(end).and_then(amount) {
            return Some(format!("{amount} {name} {many}"));
        }
    }
    let (whole, part) = number(rest)?;
    let name = if whole == 1 { one } else { many };
    let first = format!("{} {name}", cardinal(whole));
    match part.map(|part| (part.len(), part.parse::<u64>())) {
        None | Some((2, Ok(0))) => Some(first),
        Some((2, Ok(part))) if whole == 0 => Some(format!("{} {small}", cardinal(part))),
        Some((2, Ok(part))) => Some(format!("{first} and {} {small}", cardinal(part))),
        Some(_) => Some(format!("{} {many}", amount(rest)?)),
    }
}

fn time(word: &str) -> Option<String> {
    let (hour, minute) = word.split_once(':')?;
    let (hour, minute) = match (hour.len(), minute.len()) {
        (1..=2, 2) => (hour.parse::<u64>().ok()?, minute.parse::<u64>().ok()?),
        _ => return None,
    };
    let hours = cardinal(hour);
    match (hour, minute) {
        (24.., _) | (_, 60..) => None,
        (_, 0) if hour > 12 => Some(format!("{hours} hundred")),
        (_, 0) => Some(format!("{hours} o'clock")),
        (_, 1..10) => Some(format!("{hours} oh {}", cardinal(minute))),
        _ => Some(format!("{hours} {}", cardinal(minute))),
    }
}

fn numbered(word: &str) -> Option<String> {
    if let Some(words) = money(word).or_else(|| time(word)) {
        return Some(words);
    }
    if let Some(rest) = word.strip_prefix(['-', '−']) {
        return number(rest).and_then(|_| Some(format!("minus {}", amount(rest)?)));
    }
    if word.len() == 4 && word.bytes().all(|b| b.is_ascii_digit()) {
        return year(word.parse().ok()?).or_else(|| amount(word));
    }
    if let Some(words) = amount(word) {
        return Some(words);
    }
    let end = word.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')?;
    let (first, unit) = word.split_at(end);
    if matches!(unit, "st" | "nd" | "rd" | "th") {
        return Some(ordinal(number(first)?.0));
    }
    // 1990s
    if unit == "s" && first.len() == 4 {
        let words = year(first.parse().ok()?)?;
        let stem = words.strip_suffix('y').map(|stem| format!("{stem}ies"));
        return Some(stem.unwrap_or_else(|| format!("{words}s")));
    }
    let (_, one, many) = UNITS.iter().find(|(short, ..)| *short == unit)?;
    let name = if first == "1" { one } else { many };
    Some(format!("{} {name}", amount(first)?))
}

/// The words of `text` in order. Nothing that can be spoken is left out.
pub(super) fn tokens(text: &str) -> Vec<Token> {
    let text = text.replace(['’', '‘', 'ʼ'], "'");
    let text = text.replace(['“', '”', '"', '«', '»', '*', '_', '`', '#'], " ");
    let text = text
        .replace("...", "…")
        .replace("--", "—")
        .replace('–', " — ");
    let mut tokens = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        for (at, word) in words.iter().enumerate() {
            written(word, words.get(at + 1).copied(), &mut tokens);
        }
        // A line that ends without a sign, such as a title, is a sentence too.
        if matches!(tokens.last(), Some(Token::Word(_) | Token::Letters(_))) {
            tokens.push(Token::Sign('.'));
        }
    }
    tokens
}

fn sign(c: char) -> Option<char> {
    match c {
        '.' | ',' | '!' | '?' | ';' | ':' | '—' | '…' => Some(c),
        '(' | ')' | '[' | ']' | '{' | '}' | '|' => Some(','),
        _ => None,
    }
}

/// One piece of text without spaces.
fn written(word: &str, next: Option<&str>, tokens: &mut Vec<Token>) {
    let word = word.trim_start_matches(|c| {
        let opens = matches!(c, '(' | '[' | '{');
        opens || (sign(c).is_some() && c != '—') || c == '\''
    });
    let small = word.to_lowercase();
    if let Some((_, long)) = SHORT.iter().find(|(short, _)| *short == small) {
        // `no.` is a number only before one.
        let counts = next.is_some_and(|next| next.starts_with(|c: char| c.is_ascii_digit()));
        if small != "no." || counts {
            say(long, tokens);
            return;
        }
    }
    let body = word.trim_end_matches(|c| sign(c).is_some() || c == '\'');
    spoken(body, tokens);
    for sign in word[body.len()..].chars().filter_map(sign) {
        pause(sign, tokens);
    }
}

fn say(words: &str, tokens: &mut Vec<Token>) {
    let words = words.split_whitespace();
    tokens.extend(words.map(|word| match word.len() {
        1 if word != "a" => Token::Letters(word.to_owned()),
        _ => Token::Word(word.to_owned()),
    }));
}

/// Two signs in a row are one pause, and there is none before the first word.
fn pause(sign: char, tokens: &mut Vec<Token>) {
    match tokens.last_mut() {
        None => {}
        Some(Token::Sign(last)) => {
            if matches!(sign, '.' | '!' | '?') && !matches!(last, '.' | '!' | '?') {
                *last = sign;
            }
        }
        Some(_) => tokens.push(Token::Sign(sign)),
    }
}

fn spoken(word: &str, tokens: &mut Vec<Token>) {
    if word.is_empty() {
        return;
    }
    let small = word.to_lowercase();
    if let Some(words) = numbered(&small) {
        return say(&words, tokens);
    }
    // An address: reframe dot app.
    let address = small.contains("://") || small.starts_with("www.") || small.contains('@');
    let short = small.split_once("://").map_or(&*small, |(_, rest)| rest);
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    if (2..=5).contains(&letters) && word.chars().all(|c| c.is_uppercase()) {
        let whole = phonemes::is_known(&small) || is_name(&small);
        return tokens.push(match whole {
            true => Token::Word(small),
            false => Token::Letters(small),
        });
    }
    if word.len() > 2 && letters * 2 == word.len() + 1 && word.split('.').all(|p| p.len() == 1) {
        // U.S.A
        return tokens.push(Token::Letters(small.replace('.', "")));
    }
    let mut part = String::new();
    let mut last = None;
    for c in short.chars().chain([' ']) {
        let kind = match c {
            '\'' => last,
            _ if c.is_alphabetic() => Some(true),
            _ if c.is_ascii_digit() => Some(false),
            _ => None,
        };
        if kind != last || kind.is_none() {
            piece(&std::mem::take(&mut part), tokens);
        }
        if kind.is_some() {
            part.push(c);
        }
        last = kind;
        match c {
            '&' | '+' => say(if c == '&' { "and" } else { "plus" }, tokens),
            '=' => say("equals", tokens),
            '%' => say("percent", tokens),
            '@' => say("at", tokens),
            '.' if address || !part.is_empty() || c == '.' => say("dot", tokens),
            '/' if address => say("slash", tokens),
            '—' | '…' | ',' | ';' | ':' if !address => pause(c, tokens),
            _ => {}
        }
    }
}

fn piece(part: &str, tokens: &mut Vec<Token>) {
    let part = part.trim_matches('\'');
    if part.is_empty() {
        return;
    }
    if part.starts_with(|c: char| c.is_ascii_digit()) {
        let words = amount(part).unwrap_or_else(|| digits(part));
        return say(&words, tokens);
    }
    tokens.push(match vowels(part) {
        0 if !part.contains('\'') => Token::Letters(part.to_owned()),
        _ => Token::Word(part.to_owned()),
    });
}

/// Whether capitals are said as a word, like `FIFA` and unlike `HDMI`.
fn is_name(word: &str) -> bool {
    let vowel = |c: char| "aeiou".contains(c);
    let mut letters = word.chars().enumerate();
    word.len() > 3 && letters.all(|(at, c)| vowel(c) == (at % 2 == 1))
}

fn vowels(word: &str) -> usize {
    let vowel = |c: &char| "aeiouyàáâäåæèéêëìíîïòóôöøùúûü".contains(*c);
    word.chars().filter(vowel).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Letters that are spelled stand with points.
    fn read(text: &str) -> String {
        let words = tokens(text).into_iter().map(|token| match token {
            Token::Word(word) => format!(" {word}"),
            Token::Letters(word) => {
                let letters: Vec<_> = word.chars().map(String::from).collect();
                format!(" {}", letters.join("."))
            }
            Token::Sign(sign) => sign.to_string(),
        });
        words.collect::<String>().trim().to_owned()
    }

    #[test]
    fn numbers_are_read_as_a_person_does() {
        for (written, spoken) in [
            ("42", "forty two."),
            ("1,250,007", "one million two hundred fifty thousand seven."),
            ("3.14", "three point one four."),
            ("in 1998", "in nineteen ninety eight."),
            ("in 2005", "in two thousand five."),
            ("in 2026", "in twenty twenty six."),
            ("the 1990s", "the nineteen nineties."),
            (
                "the 21st, 3rd and 40th",
                "the twenty first, third and fortieth.",
            ),
            ("$5", "five dollars."),
            ("$1.50", "one dollar and fifty cents."),
            ("£0.99!", "ninety nine pence!"),
            ("$2.5m", "two point five million dollars."),
            ("50% off", "fifty percent off."),
            ("at 7:30", "at seven thirty."),
            ("at 9:05", "at nine oh five."),
            ("10km and 1kg", "ten kilometers and one kilogram."),
            ("60fps", "sixty frames per second."),
            ("-4", "minus four."),
        ] {
            assert_eq!(read(written), spoken, "{written}");
        }
    }

    #[test]
    fn names_signs_and_addresses_are_not_lost() {
        for (written, spoken) in [
            (
                "Dr. Smith vs. Mr. Jones",
                "doctor smith versus mister jones.",
            ),
            ("Hello, world! Ready?", "hello, world! ready?"),
            ("Wait... what", "wait… what."),
            ("It’s “fine” (really).", "it's fine really."),
            ("Q&A", "q and a."),
            ("the UHD and FIFA", "the u.h.d and fifa."),
            ("STOP the HDMI", "stop the h.d.m.i."),
            ("an MP4 file", "an m.p four file."),
            (
                "see https://reframe.app/get",
                "see reframe dot app slash get.",
            ),
            ("well-known", "well known."),
            ("No. 5, please. No.", "number five, please. no."),
            ("A title\nThen text.", "a title. then text."),
        ] {
            assert_eq!(read(written), spoken, "{written}");
        }
    }
}
