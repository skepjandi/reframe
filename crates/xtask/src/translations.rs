//! `cargo xtask translations`: every text in the interface goes through `qsTr`, so that it can be
//! translated. The check is a test; `--wrap` converts what is new.
//!
//! What counts as text: a string with a capital letter at the start, or with a space. Ids, colours and
//! addresses have neither. A string that looks like text and is none gets the comment `// not text`
//! on its line; a longer part stands between `// not text below` and `// text again`.

use std::path::{Path, PathBuf};

use crate::error::XtaskError;

pub const QML: &str = "crates/app/qml";
/// The patterns of the messages from Rust; see `crates/app/src/messages.rs`.
pub const MESSAGES: &str = "crates/app/i18n/messages.txt";
/// The crates whose errors the interface can show.
const CRATES: &[&str] = &[
    "core",
    "frame",
    "engine",
    "fx",
    "audio",
    "ai",
    "media",
    "neural",
    "render",
    "session",
    "update",
    "agent",
    "assistant",
    "generate",
    "outside",
    "skills",
    "html",
    "page",
];
const NOT_TEXT: &str = "// not text";
const TEXT_AGAIN: &str = "// text again";

/// Properties and keys whose strings are ids, names of keys or patterns, however they look.
const IDS: &[&str] = &[
    "id",
    "icon",
    "kind",
    "tone",
    "variant",
    "source",
    "family",
    "fontFamily",
    "monoFamily",
    "objectName",
    "format",
];

/// Everything inside of these names keys. Translated, `Delete` would no longer delete.
const KEYS: &[&str] = &["sequence", "sequences", "keySequences"];

/// A string that the user sees and that is not translatable yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub line: usize,
    /// Byte range in the file, with the quotes.
    start: usize,
    end: usize,
    pub text: String,
    /// It is joined with something. A translator needs the whole sentence, so a person has to turn
    /// it into one with `%1`.
    pub joined: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Word(usize, usize),
    Text(usize, usize),
    Sign(u8),
}

/// The words, strings and signs of a QML file, without comments and regular expressions.
fn tokens(source: &str) -> Vec<Token> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        let rest = &bytes[at..];
        if rest.starts_with(b"//") {
            at += rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len());
        } else if rest.starts_with(b"/*") {
            let end = rest.windows(2).position(|two| two == b"*/");
            at += end.map_or(rest.len(), |end| end + 2);
        } else if matches!(byte, b'"' | b'\'' | b'`')
            || (byte == b'/' && pattern_may_start(&tokens))
        {
            let (mut end, mut class) = (at + 1, false);
            // A `/` in the brackets of a regular expression does not end it.
            while end < bytes.len() && (class || bytes[end] != byte) {
                match bytes[end] {
                    b'\\' => end += 1,
                    b'[' => class = byte == b'/',
                    b']' => class = false,
                    _ => {}
                }
                end += 1;
            }
            let end = (end + 1).min(bytes.len());
            if byte != b'/' {
                tokens.push(Token::Text(at, end));
            }
            at = end;
        } else if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') {
            let word = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$');
            let end = at + rest.iter().take_while(|b| word(b)).count();
            tokens.push(Token::Word(at, end));
            at = end;
        } else {
            if !byte.is_ascii_whitespace() {
                tokens.push(Token::Sign(byte));
            }
            at += 1;
        }
    }
    tokens
}

/// Whether a `/` after these tokens starts a regular expression and is not a division.
fn pattern_may_start(before: &[Token]) -> bool {
    match before.last() {
        Some(Token::Sign(sign)) => !matches!(sign, b')' | b']' | b'}'),
        Some(_) => false,
        None => true,
    }
}

fn looks_like_text(text: &str) -> bool {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    let spaced = text.trim().contains(' ');
    // `Ctrl+Z`, `Qt.rect` and `UTF-8` are no sentences.
    let code = !spaced && text.contains(['+', '.', '_', '/', ':', '#', '-', '(']);
    letters >= 2 && !code && (spaced || text.chars().next().is_some_and(char::is_uppercase))
}

/// The key or function that the token at `index` belongs to: `text` in `text: a ? "B" : "C"`,
/// `qsTr` in `qsTr("B")`.
fn owner<'a>(source: &'a str, tokens: &[Token], index: usize) -> &'a str {
    let mut depth = 0usize;
    let mut choices = 0usize;
    for at in (0..index).rev() {
        match tokens[at] {
            Token::Sign(b')' | b']' | b'}') => depth += 1,
            Token::Sign(b'(' | b'[' | b'{') if depth > 0 => depth -= 1,
            Token::Sign(b'(') => {
                // The function called, or a bracket of the expression itself.
                if let Some(Token::Word(from, to)) = at.checked_sub(1).map(|at| tokens[at]) {
                    return &source[from..to];
                }
            }
            Token::Sign(b'{' | b';' | b',') if depth == 0 => return "",
            // The colon of `a ? b : c` has a question mark before it.
            Token::Sign(b':') if depth == 0 => {
                let Some(Token::Word(from, to)) = at.checked_sub(1).map(|at| tokens[at]) else {
                    choices += 1;
                    continue;
                };
                let key = at < 2 || !in_choice(&tokens[..at]);
                if key && choices == 0 {
                    return &source[from..to];
                }
            }
            _ => {}
        }
    }
    ""
}

/// Whether a colon after these tokens belongs to an open `?`.
fn in_choice(before: &[Token]) -> bool {
    let (mut depth, mut colons) = (0usize, 0usize);
    for token in before.iter().rev() {
        match token {
            Token::Sign(b')' | b']' | b'}') => depth += 1,
            Token::Sign(b'(' | b'[' | b'{') if depth > 0 => depth -= 1,
            Token::Sign(b'(' | b'[' | b'{' | b';' | b',') => return false,
            Token::Sign(b':') if depth == 0 => colons += 1,
            Token::Sign(b'?') if depth == 0 && colons == 0 => return true,
            Token::Sign(b'?') if depth == 0 => colons -= 1,
            _ => {}
        }
    }
    false
}

/// Whether the token at `index` stands in `KEYS`, however deep.
fn names_a_key(source: &str, tokens: &[Token], index: usize) -> bool {
    let mut depth = 0usize;
    KEYS.contains(&owner(source, tokens, index))
        || (0..index).rev().any(|at| match tokens[at] {
            Token::Sign(b')' | b']' | b'}') => {
                depth += 1;
                false
            }
            Token::Sign(b'(' | b'[' | b'{') if depth > 0 => {
                depth -= 1;
                false
            }
            Token::Sign(b'(' | b'[' | b'{') => KEYS.contains(&owner(source, tokens, at)),
            _ => false,
        })
}

/// Every text in `source` that does not go through `qsTr`.
pub fn untranslated(source: &str) -> Vec<Finding> {
    let tokens = tokens(source);
    let mut found = Vec::new();
    let skipped: Vec<_> = source
        .match_indices("// not text below")
        .map(|(from, _)| {
            let end = source[from..].find(TEXT_AGAIN);
            from..end.map_or(source.len(), |end| from + end)
        })
        .collect();
    for (index, token) in tokens.iter().enumerate() {
        let Token::Text(start, end) = *token else {
            continue;
        };
        let text = source.get(start + 1..end - 1).unwrap_or_default();
        if !looks_like_text(text) || skipped.iter().any(|part| part.contains(&start)) {
            continue;
        }
        let from = source[..start].rfind('\n').map_or(0, |at| at + 1);
        let line = source[from..].lines().next().unwrap_or_default();
        if line.contains(NOT_TEXT) || line.trim_start().starts_with("import ") {
            continue;
        }
        let (before, after) = (
            index.checked_sub(1).map(|i| tokens[i]),
            tokens.get(index + 1),
        );
        let compared = |token: Option<Token>| matches!(token, Some(Token::Sign(b'=')));
        // `x === "Some Id"`, `object["Some Id"]` and `{ "Some Id": 1 }` use it as an id.
        let twice = index >= 2 && compared(before) && compared(Some(tokens[index - 2]));
        let key = matches!(after, Some(Token::Sign(b':'))) && !in_choice(&tokens[..index]);
        let looked_up = index >= 2
            && before == Some(Token::Sign(b'['))
            && matches!(
                tokens[index - 2],
                Token::Word(..) | Token::Sign(b')' | b']')
            );
        let owner = owner(source, &tokens, index);
        let done = owner.starts_with("qsTr") || owner.starts_with("QT_TR") || owner == "console";
        if twice || compared(after.copied()) || key || looked_up || done || IDS.contains(&owner) {
            continue;
        }
        if names_a_key(source, &tokens, index) {
            continue;
        }
        let plus = |token: Option<Token>| token == Some(Token::Sign(b'+'));
        found.push(Finding {
            line: source[..start].matches('\n').count() + 1,
            start,
            end,
            text: text.to_owned(),
            joined: plus(before) || plus(after.copied()),
        });
    }
    found
}

/// `source` with `qsTr` around every text that stands alone.
pub fn wrap(source: &str) -> String {
    let mut out = String::with_capacity(source.len() + source.len() / 16);
    let mut from = 0;
    for finding in untranslated(source)
        .iter()
        .filter(|finding| !finding.joined)
    {
        out.push_str(&source[from..finding.start]);
        out.push_str("qsTr(");
        out.push_str(&source[finding.start..finding.end]);
        out.push(')');
        from = finding.end;
    }
    out.push_str(&source[from..]);
    out
}

/// The patterns of all messages in a Rust file: the texts of `#[error("…")]`, and of what is given to
/// `AppError`. `{name}` becomes `%1`, `%2` in their order.
fn messages(source: &str, found: &mut std::collections::BTreeSet<String>) {
    // Tests make errors too, but nobody sees those.
    let source = source.split("#[cfg(test)]").next().unwrap_or_default();
    for start in ["#[error(", "AppError::"] {
        for (at, _) in source.match_indices(start) {
            let rest = &source[at + start.len()..];
            let Some(open) = (if start.ends_with('(') {
                Some(0)
            } else {
                opened(rest)
            }) else {
                continue;
            };
            let call = &rest[open..];
            for text in texts_of_call(call) {
                let pattern = numbered(&text);
                if looks_like_message(&pattern) {
                    found.insert(pattern);
                }
            }
        }
    }
}

/// Where the arguments of `invalid(…)`, `State(…)` start; nothing for `AppError::Other { … }`.
fn opened(rest: &str) -> Option<usize> {
    let name = rest.find(|c: char| !c.is_alphanumeric() && c != '_')?;
    rest[name..].starts_with('(').then_some(name + 1)
}

/// The string literals up to the closing bracket of a call, put together over `\` line ends.
fn texts_of_call(call: &str) -> Vec<String> {
    let (mut texts, mut depth, mut chars) = (Vec::new(), 1usize, call.chars().peekable());
    while let Some(c) = chars.next() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            '"' => {
                let mut text = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('\n') => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                            Some('n') => text.push('\n'),
                            Some(other) => text.push(other),
                            None => {}
                        },
                        other => text.push(other),
                    }
                }
                texts.push(text);
            }
            _ => {}
        }
    }
    texts
}

fn numbered(text: &str) -> String {
    let (mut out, mut number, mut chars) = (String::new(), 0, text.chars().peekable());
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' if chars.next_if_eq(&c).is_some() => out.push(c),
            '{' => {
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                }
                number += 1;
                out.push_str(&format!("%{number}"));
            }
            other => out.push(other),
        }
    }
    out
}

fn looks_like_message(pattern: &str) -> bool {
    let words = pattern
        .split_whitespace()
        .filter(|word| word.chars().filter(|c| c.is_alphabetic()).count() >= 2);
    words.count() >= 2 && !pattern.contains('\n') && !pattern.contains(['{', '}'])
}

/// The list for `MESSAGES`, from the sources.
pub fn message_list(root: &Path) -> Result<String, XtaskError> {
    fn walk(folder: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                walk(&path, files)?;
            } else if path.extension().is_some_and(|ending| ending == "rs") {
                files.push(path);
            }
        }
        Ok(())
    }
    let mut found = std::collections::BTreeSet::new();
    for name in CRATES {
        let folder = root.join("crates").join(name).join("src");
        let mut files = Vec::new();
        let io = |path: &Path, source| XtaskError::Io {
            path: path.to_owned(),
            source,
        };
        walk(&folder, &mut files).map_err(|e| io(&folder, e))?;
        for file in files {
            messages(
                &std::fs::read_to_string(&file).map_err(|e| io(&file, e))?,
                &mut found,
            );
        }
    }
    let mut list: String = found.into_iter().collect::<Vec<_>>().join("\n");
    list.push('\n');
    Ok(list)
}

/// The files of the interface. Those for tests and the component gallery are for developers, and icons and
/// the names of keys are no text.
pub fn files(root: &Path) -> Result<Vec<PathBuf>, XtaskError> {
    let folder = root.join(QML);
    let io = |source| XtaskError::Io {
        path: folder.clone(),
        source,
    };
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&folder).map_err(io)? {
        let path = entry.map_err(io)?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let shown = !(name.starts_with("Test")
            || name.contains("Gallery")
            || name == "IconData.qml"
            || name == "KeyMatch.qml"
            || name.contains("SelfTest"));
        if name.ends_with(".qml") && shown {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// Prints what is not translatable, after converting what can be with `convert`. Fails when
/// something is left.
pub fn run(root: &Path, convert: bool) -> Result<(), XtaskError> {
    let path = root.join(MESSAGES);
    let list = message_list(root)?;
    std::fs::write(&path, list).map_err(|source| XtaskError::Io { path, source })?;
    let mut left = 0;
    for path in files(root)? {
        let io = |source| XtaskError::Io {
            path: path.clone(),
            source,
        };
        let mut source = std::fs::read_to_string(&path).map_err(io)?;
        if convert {
            let wrapped = wrap(&source);
            if wrapped != source {
                std::fs::write(&path, &wrapped).map_err(io)?;
                source = wrapped;
            }
        }
        let name = path.strip_prefix(root).unwrap_or(&path).display();
        for finding in untranslated(&source) {
            let why = if finding.joined { "joined " } else { "" };
            println!("{name}:{}: {why}\"{}\"", finding.line, finding.text);
            left += 1;
        }
    }
    if left == 0 {
        return Ok(());
    }
    Err(XtaskError::Untranslated(left))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(source: &str) -> Vec<String> {
        let found = untranslated(source).into_iter();
        found.map(|finding| finding.text).collect()
    }

    #[test]
    fn messages_become_patterns() {
        let source = r##"
#[error("clip {0} is {what:?}")]
return Err(AppError::state(format!(
    "the {} is \
     too long ({} s)", name, seconds(clip))));
AppError::Render(RenderError::Cancelled)
AppError::invalid("fps")
#[cfg(test)]
AppError::invalid("only in a test")
"##;
        let mut found = std::collections::BTreeSet::new();
        messages(source, &mut found);
        let found: Vec<_> = found.iter().map(String::as_str).collect();
        assert_eq!(found, ["clip %1 is %2", "the %1 is too long (%2 s)"]);
    }

    /// After a change of a message: `cargo xtask translations`.
    #[test]
    fn the_list_of_messages_is_up_to_date() {
        let root = crate::repo_root();
        let list = std::fs::read_to_string(root.join(MESSAGES)).unwrap();
        assert_eq!(list, message_list(&root).unwrap());
    }

    /// `cargo xtask translations` lists what is missing.
    #[test]
    fn everything_in_the_interface_can_be_translated() {
        let mut missing = Vec::new();
        for path in files(&crate::repo_root()).unwrap() {
            let source = std::fs::read_to_string(&path).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let left = untranslated(&source).into_iter();
            missing.extend(left.map(|text| format!("{name}:{} {}", text.line, text.text)));
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn text_is_found_and_ids_are_not() {
        assert_eq!(found(r#"Txt { text: "Canvas ratio" }"#), ["Canvas ratio"]);
        assert_eq!(
            found(r#"Btn { text: on ? "Stop" : "Start" }"#),
            ["Stop", "Start"]
        );
        assert_eq!(
            found(r#"model: [{ id: "Blur Main", label: "Blur" }]"#),
            ["Blur"]
        );
        assert_eq!(found(r#"act("set_property", { path: "mask.x" })"#), [""; 0]);
        assert_eq!(
            found(r#"visible: mode === "Some Mode" || x["Some Id"]"#),
            [""; 0]
        );
        assert_eq!(
            found("// text: \"In a comment\"\n/* \"And Here\" */"),
            [""; 0]
        );
        assert_eq!(found(r#"x.replace(/"Not Text"/g, "")"#), [""; 0]);
        assert_eq!(
            found(r#"x.replace(/[/\\:"]/g, "Some Text")"#),
            ["Some Text"]
        );
        assert_eq!(found(r#"family: "Instrument Sans" // not text"#), [""; 0]);
        let keys =
            r#"keySequences: ({ play: ["Space"], delete: ["Delete", "Backspace"] }); text: "Undo""#;
        assert_eq!(found(keys), ["Undo"]);
        assert_eq!(found(r#"sequences: [StandardKey.Close, "Esc"]"#), [""; 0]);
        let part = "// not text below\nreport(\"UI test\")\n// text again\ntext: \"Canvas ratio\"";
        assert_eq!(found(part), ["Canvas ratio"]);
        assert_eq!(found(r#"import "Some Folder""#), [""; 0]);
        assert_eq!(found(r#"({ "Some Key": 1 })"#), [""; 0]);
    }

    #[test]
    fn what_goes_through_qstr_is_done() {
        assert_eq!(found(r#"text: qsTr("Canvas ratio")"#), [""; 0]);
        assert_eq!(
            found(r#"text: qsTr("%n clip(s) here", "", clips.length)"#),
            [""; 0]
        );
        assert_eq!(
            found(r#"text: qsTr("One here").arg("Two here")"#),
            ["Two here"]
        );
    }

    #[test]
    fn converting_leaves_only_joined_text() {
        let source = "Txt {\n  text: on ? \"Stop\" : \"Start\"\n  hint: \"Close \" + name\n}\n";
        let wrapped = wrap(source);
        assert_eq!(
            wrapped,
            "Txt {\n  text: on ? qsTr(\"Stop\") : qsTr(\"Start\")\n  hint: \"Close \" + name\n}\n"
        );
        let left = untranslated(&wrapped);
        assert_eq!(left.len(), 1);
        assert!(left[0].joined && left[0].line == 3);
        assert_eq!(wrap(&wrapped), wrapped);
    }
}
