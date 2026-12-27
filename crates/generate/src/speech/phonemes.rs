//! From words to the signs of the sounds that the model was trained with: those of misaki
//! (<https://github.com/hexgrad/misaki>, `EN_PHONES.md`). The pronunciations are from the CMU
//! dictionary (`data/README.md`), and for words it does not have from the rules here.

use std::collections::HashMap;
use std::io::Read as _;
use std::sync::OnceLock;

use super::text::Token;

static PACKED: &[u8] = include_bytes!("../../data/cmudict.deflate");
const VOWELS: &str = "AIOWYiuæɑəɛɪɹʊʌɔɜᵊᵻɐ";
const HISSING: [char; 6] = ['s', 'z', 'ʃ', 'ʒ', 'ʧ', 'ʤ'];
const QUIET: [char; 6] = ['p', 't', 'k', 'f', 'θ', 'T'];

/// Words that carry no stress in a sentence.
const WEAK: &[&str] = &[
    "and", "of", "in", "on", "at", "for", "from", "with", "that", "this", "is", "are", "was", "be",
    "have", "has", "had", "can", "will", "would", "you", "your", "he", "she", "it", "we", "they",
    "my", "or", "if", "as", "by", "his", "him", "her", "its", "us", "been", "were", "than", "am",
    "them", "their", "our", "do", "it's", "i'm", "you're", "we're", "they're",
];
/// Words that carry a little.
const HALF_WEAK: &[&str] = &[
    "i", "me", "but", "so", "not", "should", "could", "may", "must", "into", "then", "there",
    "when", "where", "who", "what", "how", "because", "about", "over", "just",
];
/// Where the dictionary's first entry is not what one says in a sentence.
const OWN: &[(&str, &str)] = &[
    ("a", "ɐ"),
    ("an", "ɐn"),
    ("and", "ænd"),
    ("was", "wʌz"),
    ("for", "fɔɹ"),
    ("your", "jʊɹ"),
    ("our", "Wəɹ"),
    ("been", "bɪn"),
    ("because", "bəkˌʌz"),
    ("ok", "ˌOkˈA"),
    ("okay", "ˌOkˈA"),
    ("ai", "ˌAˈI"),
    ("app", "ˈæp"),
    ("apps", "ˈæps"),
    ("online", "ˌɔnlˈIn"),
    ("offline", "ˌɔflˈIn"),
    ("emoji", "ɪmˈOʤi"),
    ("wifi", "wˈIfˌI"),
    ("youtube", "jˈutˌub"),
    ("tiktok", "tˈɪktˌɑk"),
];
const LETTERS: [&str; 26] = [
    "ˈA",
    "bˈi",
    "sˈi",
    "dˈi",
    "ˈi",
    "ˈɛf",
    "ʤˈi",
    "ˈAʧ",
    "ˈI",
    "ʤˈA",
    "kˈA",
    "ˈɛl",
    "ˈɛm",
    "ˈɛn",
    "ˈO",
    "pˈi",
    "kjˈu",
    "ˈɑɹ",
    "ˈɛs",
    "tˈi",
    "jˈu",
    "vˈi",
    "dˈʌbᵊlju",
    "ˈɛks",
    "wˈI",
    "zˈi",
];

/// What letters sound like where the dictionary does not help; the longest come first.
const RULES: &[(&str, &str)] = &[
    ("tion", "ʃən"),
    ("sion", "ʒən"),
    ("ture", "ʧəɹ"),
    ("ough", "O"),
    ("augh", "ɔ"),
    ("eigh", "A"),
    ("tch", "ʧ"),
    ("igh", "I"),
    ("dge", "ʤ"),
    ("sch", "sk"),
    ("ck", "k"),
    ("ch", "ʧ"),
    ("sh", "ʃ"),
    ("th", "θ"),
    ("ph", "f"),
    ("wh", "w"),
    ("gh", "ɡ"),
    ("ng", "ŋ"),
    ("qu", "kw"),
    ("kn", "n"),
    ("wr", "ɹ"),
    ("ee", "i"),
    ("ea", "i"),
    ("oo", "u"),
    ("ou", "W"),
    ("ow", "O"),
    ("oi", "Y"),
    ("oy", "Y"),
    ("ai", "A"),
    ("ay", "A"),
    ("au", "ɔ"),
    ("aw", "ɔ"),
    ("ie", "i"),
    ("ei", "I"),
    ("ey", "i"),
    ("oa", "O"),
    ("ue", "u"),
    ("ew", "u"),
    ("eu", "u"),
    ("ar", "ɑɹ"),
    ("or", "ɔɹ"),
    ("er", "əɹ"),
    ("ir", "ɜɹ"),
    ("ur", "ɜɹ"),
    ("bb", "b"),
    ("cc", "k"),
    ("dd", "d"),
    ("ff", "f"),
    ("gg", "ɡ"),
    ("ll", "l"),
    ("mm", "m"),
    ("nn", "n"),
    ("pp", "p"),
    ("rr", "ɹ"),
    ("ss", "s"),
    ("tt", "t"),
    ("zz", "z"),
];

fn dictionary() -> &'static HashMap<&'static str, &'static str> {
    static WORDS: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    WORDS.get_or_init(|| {
        let mut text = String::new();
        // It is compiled in, and a test reads it, so there is nothing to do about an error.
        let _ = flate2::read::DeflateDecoder::new(PACKED).read_to_string(&mut text);
        let text: &'static str = Box::leak(text.into_boxed_str());
        text.lines()
            .filter_map(|line| line.split_once(' '))
            .collect()
    })
}

/// The dictionary's signs in the model's.
fn from_arpabet(word: &str, sounds: &str) -> String {
    let sounds: Vec<&str> = sounds.split(' ').collect();
    let mut out = String::new();
    for (at, sound) in sounds.iter().enumerate() {
        let (next, last) = (sounds.get(at + 1).copied(), at + 1 == sounds.len());
        let before = at.checked_sub(1).map(|at| sounds[at]);
        let is_vowel = |sound: &str| sound.ends_with(|c: char| c.is_ascii_digit());
        let (name, stress) = match sound.chars().last() {
            Some(stress @ '0'..='2') => (&sound[..sound.len() - 1], stress),
            _ => (*sound, ' '),
        };
        match stress {
            '1' => out.push('ˈ'),
            '2' => out.push('ˌ'),
            _ => {}
        }
        let after_consonant = before.is_some_and(|before| !is_vowel(before));
        // An L that begins a syllable, as in `hello`.
        let opens = sounds.get(at + 2).is_some_and(|sound| is_vowel(sound));
        let ends = |sound: &str| next == Some(sound) && at + 2 == sounds.len();
        let ending = (word.ends_with("ed") && ends("D")) || (word.ends_with("es") && ends("Z"));
        out.push_str(match (name, stress) {
            ("AH" | "IH", '0') if ending => "ᵻ",
            ("AH", '0') if after_consonant && next == Some("L") && !opens => "ᵊ",
            ("AH", '0') if matches!(before, Some("T" | "D")) && ends("N") => "ᵊ",
            ("AH", '0') => "ə",
            ("AH", _) => "ʌ",
            ("ER", '0') => "əɹ",
            ("ER", _) => "ɜɹ",
            ("IY", _) if next == Some("R") => "ɪ",
            ("T", _) if !last && taps(before, &sounds[at + 1..]) => "T",
            _ => plain(name),
        });
    }
    out
}

/// Whether a T is the soft one of `water`.
fn taps(before: Option<&str>, after: &[&str]) -> bool {
    let vowel = |sound: &str| sound.ends_with(|c: char| c.is_ascii_digit()) || sound == "R";
    let button = after == ["AH0", "N"];
    before.is_some_and(vowel) && after[0].ends_with('0') && !button
}

fn plain(name: &str) -> &'static str {
    match name {
        "AA" => "ɑ",
        "AE" => "æ",
        "AO" => "ɔ",
        "AW" => "W",
        "AY" => "I",
        "EH" => "ɛ",
        "EY" => "A",
        "IH" => "ɪ",
        "IY" => "i",
        "OW" => "O",
        "OY" => "Y",
        "UH" => "ʊ",
        "UW" => "u",
        "B" => "b",
        "CH" => "ʧ",
        "D" => "d",
        "DH" => "ð",
        "F" => "f",
        "G" => "ɡ",
        "HH" => "h",
        "JH" => "ʤ",
        "K" => "k",
        "L" => "l",
        "M" => "m",
        "N" => "n",
        "NG" => "ŋ",
        "P" => "p",
        "R" => "ɹ",
        "S" => "s",
        "SH" => "ʃ",
        "T" => "t",
        "TH" => "θ",
        "V" => "v",
        "W" => "w",
        "Y" => "j",
        "Z" => "z",
        "ZH" => "ʒ",
        _ => "",
    }
}

/// Whether the word is in the dictionary or among ours.
pub(super) fn is_known(word: &str) -> bool {
    known(word).is_some()
}

fn known(word: &str) -> Option<String> {
    if let Some((_, own)) = OWN.iter().find(|(known, _)| *known == word) {
        return Some((*own).to_owned());
    }
    let sounds = dictionary().get(word)?;
    Some(from_arpabet(word, sounds))
}

fn is_vowel(c: char) -> bool {
    VOWELS.contains(c)
}

fn plural(stem: &str) -> String {
    let end = match stem.chars().last() {
        Some(last) if HISSING.contains(&last) => "ᵻz",
        Some(last) if QUIET.contains(&last) => "s",
        _ => "z",
    };
    format!("{stem}{end}")
}

fn past(stem: &str) -> String {
    let end = match stem.chars().last() {
        Some('t' | 'd') => return format!("{}ᵻd", softened(stem)),
        Some(last) if QUIET.contains(&last) || HISSING[..1].contains(&last) => "t",
        Some('ʃ' | 'ʧ') => "t",
        _ => "d",
    };
    format!("{stem}{end}")
}

/// `write`, `writer`: the T gets soft before a vowel.
fn softened(stem: &str) -> String {
    let mut sounds = stem.chars().rev();
    match (sounds.next(), sounds.next()) {
        (Some('t'), Some(before)) if is_vowel(before) => {
            format!("{}T", stem.trim_end_matches('t'))
        }
        _ => stem.to_owned(),
    }
}

/// The word an ending was put to: `mak-ing` is `make`, `stopp-ed` is `stop`.
fn stem(word: &str) -> Option<String> {
    let bytes = word.as_bytes();
    let doubled = bytes.len() > 3 && bytes[bytes.len() - 1] == bytes[bytes.len() - 2];
    let single = doubled.then(|| known(&word[..word.len() - 1])).flatten();
    known(&format!("{word}e"))
        .or_else(|| known(word))
        .or(single)
}

fn ended(word: &str) -> Option<String> {
    let cut = |end: &str| word.strip_suffix(end).filter(|stem| stem.len() > 1);
    if let Some(stem) = cut("'s").or_else(|| cut("s'")) {
        return Some(plural(&sounds(stem)));
    }
    if let Some(found) = cut("ies").and_then(|stem| known(&format!("{stem}y"))) {
        return Some(plural(&found));
    }
    let of = |end: &str| cut(end).filter(|stem| stem.is_ascii()).and_then(stem);
    let found = cut("s")
        .and_then(known)
        .or_else(|| cut("es").and_then(known));
    None.or_else(|| found.map(|stem| plural(&stem)))
        .or_else(|| of("ed").map(|stem| past(&stem)))
        .or_else(|| of("ing").map(|stem| softened(&stem) + "ɪŋ"))
        .or_else(|| of("ers").map(|stem| softened(&stem) + "əɹz"))
        .or_else(|| of("er").map(|stem| softened(&stem) + "əɹ"))
        .or_else(|| cut("ly").and_then(known).map(|stem| stem + "li"))
        .or_else(|| cut("ness").and_then(known).map(|stem| stem + "nəs"))
        .or_else(|| cut("less").and_then(known).map(|stem| stem + "ləs"))
        .or_else(|| {
            cut("able")
                .and_then(stem)
                .map(|stem| softened(&stem) + "əbᵊl")
        })
}

fn begun(word: &str) -> Option<String> {
    let begins = [
        ("un", "ˌʌn"),
        ("re", "ɹˌi"),
        ("pre", "pɹˌi"),
        ("non", "nˌɑn"),
        ("auto", "ˌɔTO"),
        ("multi", "mˌʌlti"),
        ("micro", "mˌIkɹO"),
        ("super", "sˌupəɹ"),
        ("cyber", "sˌIbəɹ"),
    ];
    begins.iter().find_map(|(begin, sound)| {
        let rest = word.strip_prefix(begin).filter(|rest| rest.len() > 2)?;
        Some(format!("{sound}{}", known(rest).or_else(|| ended(rest))?))
    })
}

/// Two words in one, such as `timelapse`. The first keeps its stress.
fn joined(word: &str) -> Option<String> {
    const LEAST: usize = 3;
    if !word.is_ascii() || word.len() < 2 * LEAST {
        return None;
    }
    // The longest first word, which is the better guess.
    (LEAST..=word.len() - LEAST).rev().find_map(|at| {
        let first = known(&word[..at])?;
        let second = known(&word[at..]).or_else(|| ended(&word[at..]))?;
        Some(first + &second.replace('ˌ', "").replace('ˈ', "ˌ"))
    })
}

/// Plain letters for those with marks.
fn bare(c: char) -> &'static str {
    match c {
        'à' | 'á' | 'â' | 'ä' | 'å' | 'ã' => "a",
        'æ' => "ae",
        'ç' => "s",
        'è' | 'é' | 'ê' | 'ë' => "e",
        'ì' | 'í' | 'î' | 'ï' => "i",
        'ñ' => "n",
        'ò' | 'ó' | 'ô' | 'ö' | 'õ' | 'ø' => "o",
        'œ' => "oe",
        'ß' => "ss",
        'ù' | 'ú' | 'û' | 'ü' => "u",
        'ý' | 'ÿ' => "y",
        _ => "",
    }
}

fn by_rule(word: &str) -> String {
    let mut out = String::new();
    let mut rest = word;
    // An E at the end is silent and makes the vowel before it long.
    let bytes = word.as_bytes();
    let vowel = |at: usize| b"aeiouy".contains(&bytes[at]);
    let long = bytes.len() > 3
        && bytes.ends_with(b"e")
        && !vowel(bytes.len() - 2)
        && vowel(bytes.len() - 3);
    while !rest.is_empty() {
        let left = rest.len();
        if let Some((letters, sound)) = RULES.iter().find(|(l, _)| rest.starts_with(l)) {
            out.push_str(sound);
            rest = &rest[letters.len()..];
            continue;
        }
        let next = rest.as_bytes().get(1).copied();
        let soft = matches!(next, Some(b'e' | b'i' | b'y'));
        // The last vowel of a word that ends in one, or before the silent E.
        let open = (long && left == 3) || left == 1;
        out.push_str(match rest.as_bytes()[0] {
            b'a' if long && left == 3 => "A",
            b'a' if left == 1 => "ə",
            b'a' => "æ",
            b'e' if left == 1 && bytes.len() > 2 => "",
            b'e' if open => "i",
            b'e' => "ɛ",
            b'i' if long && left == 3 => "I",
            b'i' if left == 1 => "i",
            b'i' => "ɪ",
            b'o' if open => "O",
            b'o' => "ɑ",
            b'u' if open => "u",
            b'u' => "ʌ",
            b'y' if left == bytes.len() => "j",
            b'y' if left == 1 => "i",
            b'y' => "ɪ",
            b'c' if soft => "s",
            b'c' => "k",
            b'g' if soft && left == 2 => "ʤ",
            b'g' => "ɡ",
            b'j' => "ʤ",
            b'q' => "k",
            b'r' => "ɹ",
            b'x' if left == bytes.len() => "z",
            b'x' => "ks",
            _ => &rest[..1],
        });
        rest = &rest[1..];
    }
    stressed(&out)
}

/// With the stress on the first vowel.
fn stressed(sounds: &str) -> String {
    match sounds.find(|c| is_vowel(c) && c != 'ɹ') {
        Some(at) => format!("{}ˈ{}", &sounds[..at], &sounds[at..]),
        None => sounds.to_owned(),
    }
}

fn sounds(word: &str) -> String {
    let found = known(word)
        .or_else(|| ended(word))
        .or_else(|| begun(word))
        .or_else(|| joined(word));
    found.unwrap_or_else(|| {
        let mut plain = String::new();
        for c in word.chars() {
            match c.is_ascii_lowercase() {
                true => plain.push(c),
                false => plain.push_str(bare(c)),
            }
        }
        match plain == word || plain.is_empty() {
            true => by_rule(&plain),
            false => sounds(&plain),
        }
    })
}

fn spelled(letters: &str) -> String {
    let letters: Vec<usize> = letters
        .bytes()
        .filter(u8::is_ascii_lowercase)
        .map(|letter| usize::from(letter - b'a'))
        .collect();
    let last = letters.len().saturating_sub(1);
    let sounds = letters.iter().enumerate();
    let sounds = sounds.map(|(at, letter)| match at == last {
        true => LETTERS[*letter].to_owned(),
        // The last one is the strongest: ˌjuˌɛsˈA.
        false => LETTERS[*letter].replace('ˈ', "ˌ"),
    });
    sounds.collect()
}

/// The sounds of a word before `next`.
pub(super) fn word(token: &Token, next: Option<&str>) -> String {
    let before_vowel = next.and_then(|next| next.trim_start_matches(['ˈ', 'ˌ']).chars().next());
    let before_vowel = before_vowel.map(is_vowel);
    match token {
        Token::Sign(sign) => sign.to_string(),
        Token::Letters(letters) => spelled(letters),
        Token::Word(word) => match word.as_str() {
            "the" if before_vowel == Some(true) => "ði".to_owned(),
            "the" => "ðə".to_owned(),
            "to" => match before_vowel {
                None => "tu",
                Some(true) => "tʊ",
                Some(false) => "tə",
            }
            .to_owned(),
            word if WEAK.contains(&word) => sounds(word).replace(['ˈ', 'ˌ'], ""),
            word if HALF_WEAK.contains(&word) => sounds(word).replace('ˈ', "ˌ"),
            word => sounds(word),
        },
    }
}

/// Whether these are sounds and not a sign that makes a pause.
pub(super) fn is_word(sounds: &str) -> bool {
    !sounds.starts_with([';', ':', ',', '.', '!', '?', '—', '…'])
}

/// The number the model knows a sign by.
pub(super) fn symbol(sign: char) -> Option<u32> {
    const SIGNS: &[(&str, u32)] = &[
        (";:,.!?", 1),
        ("—…", 9),
        (" ", 16),
        ("AI", 24),
        ("O", 31),
        ("T", 36),
        ("W", 39),
        ("Y", 41),
        ("ᵊabcdef", 42),
        ("hijklmnopqrstuvwxyzɑɐ", 50),
        ("æ", 72),
        ("ɔ", 76),
        ("ð", 81),
        ("ʤə", 82),
        ("ɛɜ", 86),
        ("ɡ", 92),
        ("ɪ", 102),
        ("ŋ", 112),
        ("θ", 119),
        ("ɹ", 123),
        ("ʃ", 131),
        ("ʧ", 133),
        ("ʊ", 135),
        ("ʌ", 138),
        ("ʒ", 147),
        ("ˈˌ", 156),
        ("ᵻ", 177),
    ];
    SIGNS.iter().find_map(|(signs, first)| {
        let at = signs.chars().position(|known| known == sign)?;
        Some(first + u32::try_from(at).ok()?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(word: &str) -> String {
        super::word(&Token::Word(word.to_owned()), Some("t"))
    }

    #[test]
    fn common_words_sound_as_the_model_learned_them() {
        for (word, sounds) in [
            ("hello", "həlˈO"),
            ("world", "wˈɜɹld"),
            ("water", "wˈɔTəɹ"),
            ("little", "lˈɪTᵊl"),
            ("button", "bˈʌtᵊn"),
            ("nation", "nˈAʃən"),
            ("wanted", "wˈɔntᵻd"),
            ("boxes", "bˈɑksᵻz"),
            ("near", "nˈɪɹ"),
            ("jump", "ʤˈʌmp"),
            ("thin", "θˈɪn"),
            ("of", "ʌv"),
            ("with", "wɪð"),
        ] {
            assert_eq!(say(word), sounds, "{word}");
        }
    }

    #[test]
    fn words_the_dictionary_lacks_are_still_spoken() {
        for (word, sounds) in [
            ("reframe", "ɹˌifɹˈAm"),
            ("reframe's", "ɹˌifɹˈAmz"),
            ("timelapse", "tˈImlˌæps"),
            ("vlogging", "vlˈɑɡɪŋ"),
            ("café", "kəfˈA"),
        ] {
            assert_eq!(say(word), sounds, "{word}");
        }
        for word in ["zorbiq", "naïve", "xylotrope", "grüße"] {
            assert!(say(word).contains('ˈ'), "{word} {}", say(word));
        }
        assert_eq!(
            super::word(&Token::Letters("usa".to_owned()), None),
            "jˌuˌɛsˈA"
        );
    }

    #[test]
    fn small_words_follow_the_next_one() {
        let the = |next| word(&Token::Word("the".to_owned()), next);
        assert_eq!(
            (the(Some("ˈæpᵊl")).as_str(), the(Some("dˈɔɡ")).as_str()),
            ("ði", "ðə")
        );
    }

    #[test]
    fn the_model_knows_every_sign_that_can_come_out() {
        for (word, sounds) in dictionary() {
            let sounds = from_arpabet(word, sounds);
            assert!(
                sounds.chars().all(|sign| symbol(sign).is_some()),
                "{word} {sounds}"
            );
        }
        assert!(dictionary().len() > 120_000);
        let table: Vec<_> = "ˈᵻzTɹ;—ʤəˌ".chars().filter_map(symbol).collect();
        assert_eq!(table, [156, 177, 68, 36, 123, 1, 9, 82, 83, 157]);
    }
}
