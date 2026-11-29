//! Caption file parsers and writers: SRT, WebVTT, LRC and a documented ASS subset.
//!
//! Parsing is for untrusted files: input is size-bounded, every failure is a typed
//! [`CaptionIoError`] naming the line, and nothing panics. Parsers return cues with `Id(0)`;
//! the `ImportCaptions` operation assigns real ids. Cues come back sorted by start time.
//!
//! Subset notes:
//! * SRT/VTT: timing lines, multi-line text, VTT cue identifiers/settings/`NOTE`/`STYLE`/
//!   `REGION` blocks (skipped), `<v Speaker>` voice tags (kept as `speaker`), other markup tags
//!   stripped. Precision is milliseconds.
//! * LRC: `[mm:ss.xx]` lines (several stamps per line allowed), metadata tags such as `[ar:..]`
//!   ignored, a cue ends where the next begins and the last lasts [`LRC_LAST_CUE_SECONDS`].
//!   Precision is centiseconds.
//! * ASS: the `[Events]` section's `Dialogue:` lines through its `Format:` line; override blocks
//!   are removed except `\k`/`\kf`/`\ko` karaoke durations, which become word timings, and
//!   `\b1`/`\b0` spans, which become `highlight_words`. SRT, VTT and LRC deterministically drop
//!   emphasis because those formats cannot express inline overrides; `\N`/`\n` are line breaks.

use std::fmt::Write as _;

use crate::caption::{Captions, Cue, MAX_CUES, Word};
use crate::time::{TICKS_PER_SECOND, Ticks};

/// Largest caption file accepted.
pub const MAX_CAPTION_BYTES: usize = 32 * 1024 * 1024;
/// How long the final LRC line lasts (LRC has no end times).
pub const LRC_LAST_CUE_SECONDS: i64 = 5;

const TICKS_PER_MS: i64 = TICKS_PER_SECOND / 1000;
const TICKS_PER_CS: i64 = TICKS_PER_SECOND / 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CaptionFormat {
    Srt,
    Vtt,
    Lrc,
    Ass,
}

impl CaptionFormat {
    pub fn from_name(name: &str) -> Option<CaptionFormat> {
        match name.to_ascii_lowercase().trim_start_matches('.') {
            "srt" => Some(CaptionFormat::Srt),
            "vtt" | "webvtt" => Some(CaptionFormat::Vtt),
            "lrc" => Some(CaptionFormat::Lrc),
            "ass" | "ssa" => Some(CaptionFormat::Ass),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            CaptionFormat::Srt => "srt",
            CaptionFormat::Vtt => "vtt",
            CaptionFormat::Lrc => "lrc",
            CaptionFormat::Ass => "ass",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CaptionIoError {
    #[error("caption file is {0} bytes; the limit is {MAX_CAPTION_BYTES}")]
    TooLarge(usize),
    #[error("more than {MAX_CUES} cues")]
    TooMany,
    #[error("line {line}: {message}")]
    Syntax { line: usize, message: &'static str },
    #[error("no cues found")]
    Empty,
    #[error("cue times overflow")]
    Overflow,
}

fn syntax(line: usize, message: &'static str) -> CaptionIoError {
    CaptionIoError::Syntax { line, message }
}

fn finish(mut cues: Vec<Cue>) -> Result<Captions, CaptionIoError> {
    if cues.len() > MAX_CUES {
        return Err(CaptionIoError::TooMany);
    }
    if cues.is_empty() {
        return Err(CaptionIoError::Empty);
    }
    cues.sort_by_key(|c| c.start);
    Ok(Captions { cues })
}

/// Parse `text` as `format`.
pub fn parse(format: CaptionFormat, text: &str) -> Result<Captions, CaptionIoError> {
    if text.len() > MAX_CAPTION_BYTES {
        return Err(CaptionIoError::TooLarge(text.len()));
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match format {
        CaptionFormat::Srt => parse_blocks(text, false),
        CaptionFormat::Vtt => parse_blocks(text, true),
        CaptionFormat::Lrc => parse_lrc(text),
        CaptionFormat::Ass => parse_ass(text),
    }
}

/// Write `captions` as `format`.
pub fn write(format: CaptionFormat, captions: &Captions) -> String {
    match format {
        CaptionFormat::Srt => write_blocks(captions, false),
        CaptionFormat::Vtt => write_blocks(captions, true),
        CaptionFormat::Lrc => write_lrc(captions),
        CaptionFormat::Ass => write_ass(captions),
    }
}

// ---- time text -------------------------------------------------------------------------------

fn digits(part: &str, max_len: usize) -> Option<i64> {
    if part.is_empty() || part.len() > max_len || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

/// `[HH:]MM:SS<sep>fraction` with a 1 to 3 digit fraction (milliseconds in SRT/VTT).
fn parse_clock(text: &str, separators: &[char]) -> Option<Ticks> {
    let text = text.trim();
    let (clock, fraction) = text.rsplit_once(separators)?;
    let mut parts = clock.split(':');
    let first = parts.next()?;
    let second = parts.next()?;
    let (hours, minutes, seconds) = match parts.next() {
        Some(third) => {
            if parts.next().is_some() {
                return None;
            }
            (digits(first, 4)?, digits(second, 2)?, digits(third, 2)?)
        }
        None => (0, digits(first, 4)?, digits(second, 2)?),
    };
    if minutes > 59 || seconds > 59 || fraction.is_empty() || fraction.len() > 3 {
        return None;
    }
    let frac_value = digits(fraction, 3)?;
    let scale = 10i64.pow(3 - fraction.len() as u32);
    let millis = frac_value * scale;
    let total_ms = ((hours * 60 + minutes) * 60 + seconds) * 1000 + millis;
    total_ms.checked_mul(TICKS_PER_MS).map(Ticks)
}

fn to_units(t: Ticks, unit: i64) -> i64 {
    t.0.max(0).saturating_add(unit / 2).div_euclid(unit)
}

fn clock_text(t: Ticks, fraction_separator: char) -> String {
    let ms = to_units(t, TICKS_PER_MS);
    let (s, ms) = (ms / 1000, ms % 1000);
    format!(
        "{:02}:{:02}:{:02}{fraction_separator}{ms:03}",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

// ---- SRT and WebVTT --------------------------------------------------------------------------

fn parse_timing_line(line: &str, number: usize) -> Result<(Ticks, Ticks), CaptionIoError> {
    let (left, right) = line
        .split_once("-->")
        .ok_or_else(|| syntax(number, "expected a `start --> end` timing line"))?;
    let start = parse_clock(left, &[',', '.']).ok_or_else(|| syntax(number, "bad start time"))?;
    // VTT cue settings follow the end time after whitespace.
    let end_text = right.split_whitespace().next().unwrap_or("");
    let end = parse_clock(end_text, &[',', '.']).ok_or_else(|| syntax(number, "bad end time"))?;
    if end <= start {
        return Err(syntax(number, "end time must be after start time"));
    }
    Ok((start, end))
}

/// Remove `<...>` markup; returns the cleaned text and a leading `<v Name>` voice if present.
fn strip_markup(text: &str) -> (String, Option<String>) {
    let mut out = String::with_capacity(text.len());
    let mut voice = None;
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('>') {
            Some(close) => {
                let tag = &after[..close];
                if voice.is_none()
                    && let Some(name) = tag.strip_prefix("v ").or_else(|| tag.strip_prefix("v."))
                {
                    let name = name.trim();
                    if !name.is_empty() && name.chars().count() <= 100 {
                        voice = Some(name.to_owned());
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (out, voice)
}

fn unescape_vtt(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", "\u{a0}")
        .replace("&amp;", "&")
}

fn parse_blocks(text: &str, vtt: bool) -> Result<Captions, CaptionIoError> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = normalized.split('\n').enumerate().peekable();
    if vtt {
        match lines.next() {
            Some((_, header)) if header.trim_end().starts_with("WEBVTT") => {}
            _ => return Err(syntax(1, "WebVTT files start with `WEBVTT`")),
        }
    }
    let mut cues = Vec::new();
    while let Some((index, line)) = lines.next() {
        let number = index + 1;
        if line.trim().is_empty() {
            continue;
        }
        let mut timing = (line, number);
        if !line.contains("-->") {
            let head = line.trim();
            if vtt
                && (head.starts_with("NOTE")
                    || head.starts_with("STYLE")
                    || head.starts_with("REGION"))
            {
                for (_, skipped) in lines.by_ref() {
                    if skipped.trim().is_empty() {
                        break;
                    }
                }
                continue;
            }
            // An SRT sequence number or a VTT cue identifier.
            if !vtt && digits(head, 18).is_none() {
                return Err(syntax(number, "expected a cue number"));
            }
            match lines.next() {
                Some((i, next)) if next.contains("-->") => timing = (next, i + 1),
                _ => {
                    return Err(syntax(
                        number,
                        "expected a timing line after the cue identifier",
                    ));
                }
            }
        }
        let (start, end) = parse_timing_line(timing.0, timing.1)?;
        let mut body = Vec::new();
        while let Some((_, text_line)) = lines.peek() {
            if text_line.trim().is_empty() {
                break;
            }
            if let Some((_, taken)) = lines.next() {
                body.push(taken);
            }
        }
        let joined = body.join("\n");
        let (mut cleaned, voice) = if vtt {
            let (stripped, voice) = strip_markup(&joined);
            (unescape_vtt(&stripped), voice)
        } else {
            (strip_markup(&joined).0, None)
        };
        cleaned = cleaned.trim().to_owned();
        if cleaned.is_empty() {
            continue;
        }
        let mut cue = Cue::new(start, end, &cleaned);
        cue.speaker = voice;
        cues.push(cue);
        if cues.len() > MAX_CUES {
            return Err(CaptionIoError::TooMany);
        }
    }
    finish(cues)
}

fn escape_vtt(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn write_blocks(captions: &Captions, vtt: bool) -> String {
    let separator = if vtt { '.' } else { ',' };
    let mut out = String::new();
    if vtt {
        out.push_str("WEBVTT\n\n");
    }
    for (index, cue) in captions.cues.iter().enumerate() {
        if !vtt {
            let _ = writeln!(out, "{}", index + 1);
        }
        let _ = writeln!(
            out,
            "{} --> {}",
            clock_text(cue.start, separator),
            clock_text(cue.end, separator)
        );
        let body = if vtt {
            let text = escape_vtt(&cue.text);
            match &cue.speaker {
                Some(speaker) => format!("<v {speaker}>{text}"),
                None => text,
            }
        } else {
            cue.text.clone()
        };
        // A blank line would end the cue early; blank-only lines are dropped.
        for line in body.lines().filter(|l| !l.trim().is_empty()) {
            out.push_str(line);
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

// ---- LRC -------------------------------------------------------------------------------------

fn parse_lrc_stamp(tag: &str) -> Option<Ticks> {
    let (minutes, rest) = tag.split_once(':')?;
    let minutes = digits(minutes, 4)?;
    let (seconds, fraction) = match rest.split_once(['.', ':']) {
        Some((s, f)) => (s, Some(f)),
        None => (rest, None),
    };
    let seconds = digits(seconds, 2)?;
    if seconds > 59 {
        return None;
    }
    let centis = match fraction {
        None => 0,
        Some(f) if (1..=3).contains(&f.len()) => {
            let value = digits(f, 3)?;
            match f.len() {
                1 => value * 10,
                2 => value,
                _ => value / 10,
            }
        }
        Some(_) => return None,
    };
    (minutes * 60 + seconds)
        .checked_mul(100)?
        .checked_add(centis)?
        .checked_mul(TICKS_PER_CS)
        .map(Ticks)
}

fn parse_lrc(text: &str) -> Result<Captions, CaptionIoError> {
    let mut entries: Vec<(Ticks, String)> = Vec::new();
    let mut offset_ms = 0i64;
    for (index, raw) in text.lines().enumerate() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some(after) = rest.strip_prefix('[') {
            let Some(close) = after.find(']') else {
                return Err(syntax(index + 1, "unterminated `[` tag"));
            };
            let tag = &after[..close];
            rest = after[close + 1..].trim_start();
            if let Some(stamp) = parse_lrc_stamp(tag) {
                stamps.push(stamp);
            } else if let Some(value) = tag.strip_prefix("offset:") {
                offset_ms = value
                    .trim()
                    .parse::<i64>()
                    .unwrap_or(0)
                    .clamp(-3_600_000, 3_600_000);
            } else if !tag.contains(':') {
                return Err(syntax(index + 1, "unrecognized `[` tag"));
            }
        }
        if stamps.is_empty() || rest.is_empty() {
            continue;
        }
        let line_text = rest.to_owned();
        for stamp in stamps {
            entries.push((stamp, line_text.clone()));
        }
    }
    entries.sort_by_key(|(t, _)| *t);
    let shift = offset_ms.saturating_mul(TICKS_PER_MS);
    let mut cues = Vec::with_capacity(entries.len());
    for (i, (start, line_text)) in entries.iter().enumerate() {
        let shifted = |t: Ticks| Ticks((t.0.saturating_sub(shift)).max(0));
        let start = shifted(*start);
        let end = match entries.get(i + 1) {
            Some((next, _)) => shifted(*next),
            None => Ticks(
                start
                    .0
                    .saturating_add(LRC_LAST_CUE_SECONDS * TICKS_PER_SECOND),
            ),
        };
        // Identical stamps would make an empty cue; give it the minimum visible length.
        let end = if end > start {
            end
        } else {
            Ticks(start.0.saturating_add(TICKS_PER_CS))
        };
        cues.push(Cue::new(start, end, line_text));
    }
    finish(cues)
}

fn lrc_stamp(t: Ticks) -> String {
    let cs = to_units(t, TICKS_PER_CS);
    format!("[{:02}:{:02}.{:02}]", cs / 6000, cs / 100 % 60, cs % 100)
}

fn write_lrc(captions: &Captions) -> String {
    let mut out = String::new();
    for cue in &captions.cues {
        // LRC is line-based: a multi-line cue becomes one line.
        let line = cue
            .text
            .split('\n')
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let _ = writeln!(out, "{}{line}", lrc_stamp(cue.start));
    }
    out
}

// ---- ASS -------------------------------------------------------------------------------------

fn parse_ass_time(text: &str) -> Option<Ticks> {
    let text = text.trim();
    let (clock, fraction) = text.split_once('.')?;
    let mut parts = clock.split(':');
    let hours = digits(parts.next()?, 2)?;
    let minutes = digits(parts.next()?, 2)?;
    let seconds = digits(parts.next()?, 2)?;
    if parts.next().is_some() || minutes > 59 || seconds > 59 || fraction.len() != 2 {
        return None;
    }
    let cs = digits(fraction, 2)?;
    (((hours * 60 + minutes) * 60 + seconds) * 100 + cs)
        .checked_mul(TICKS_PER_CS)
        .map(Ticks)
}

/// Strip override blocks, converting karaoke tags to word timings and bold spans to highlights.
fn ass_text(raw: &str, start: Ticks) -> (String, Vec<Word>, Vec<String>) {
    let mut text = String::new();
    let mut words: Vec<Word> = Vec::new();
    let mut highlights = Vec::new();
    let mut cursor = start;
    let mut pending: Option<(Ticks, usize, bool)> = None;
    let mut highlighted = false;
    let mut highlight_start: Option<usize> = None;
    let flush = |text: &str,
                 pending: &mut Option<(Ticks, usize, bool)>,
                 cursor: &mut Ticks,
                 words: &mut Vec<Word>,
                 highlights: &mut Vec<String>| {
        if let Some((duration, begin, emphasize)) = pending.take() {
            let syllable = text.get(begin..).unwrap_or("").trim();
            let end = Ticks(cursor.0.saturating_add(duration.0));
            if !syllable.is_empty() {
                words.push(Word {
                    start: *cursor,
                    end,
                    text: syllable.to_owned(),
                });
                if emphasize {
                    highlights.push(syllable.to_owned());
                }
            }
            *cursor = end;
        }
    };
    let mut rest = raw;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('{') {
            let Some(close) = after.find('}') else {
                text.push('{');
                rest = after;
                continue;
            };
            for tag in after[..close].split('\\').skip(1) {
                let tag = tag.trim();
                if tag == "b1" {
                    flush(
                        &text,
                        &mut pending,
                        &mut cursor,
                        &mut words,
                        &mut highlights,
                    );
                    highlighted = true;
                    highlight_start = Some(text.len());
                } else if tag == "b0" {
                    flush(
                        &text,
                        &mut pending,
                        &mut cursor,
                        &mut words,
                        &mut highlights,
                    );
                    if let Some(begin) = highlight_start.take() {
                        highlights.extend(
                            text.get(begin..)
                                .unwrap_or("")
                                .split_whitespace()
                                .map(str::to_owned),
                        );
                    }
                    highlighted = false;
                }
                let value = ["kf", "ko", "k", "K"]
                    .iter()
                    .find_map(|p| tag.strip_prefix(p));
                if let Some(value) = value
                    && let Some(cs) = digits(value.trim(), 6)
                {
                    flush(
                        &text,
                        &mut pending,
                        &mut cursor,
                        &mut words,
                        &mut highlights,
                    );
                    pending = Some((Ticks(cs * TICKS_PER_CS), text.len(), highlighted));
                }
            }
            rest = &after[close + 1..];
        } else if let Some(after) = rest
            .strip_prefix("\\N")
            .or_else(|| rest.strip_prefix("\\n"))
        {
            text.push('\n');
            rest = after;
        } else if let Some(after) = rest.strip_prefix("\\h") {
            text.push(' ');
            rest = after;
        } else {
            let mut chars = rest.chars();
            if let Some(c) = chars.next() {
                text.push(c);
            }
            rest = chars.as_str();
        }
    }
    flush(
        &text,
        &mut pending,
        &mut cursor,
        &mut words,
        &mut highlights,
    );
    if let Some(begin) = highlight_start {
        highlights.extend(
            text.get(begin..)
                .unwrap_or("")
                .split_whitespace()
                .map(str::to_owned),
        );
    }
    highlights.sort();
    highlights.dedup();
    (text.trim().to_owned(), words, highlights)
}

fn parse_ass(text: &str) -> Result<Captions, CaptionIoError> {
    let mut in_events = false;
    let mut format: Option<Vec<String>> = None;
    let mut cues = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_events = line.eq_ignore_ascii_case("[Events]");
            continue;
        }
        if !in_events {
            continue;
        }
        if let Some(spec) = line.strip_prefix("Format:") {
            format = Some(
                spec.split(',')
                    .map(|f| f.trim().to_ascii_lowercase())
                    .collect(),
            );
        } else if let Some(body) = line.strip_prefix("Dialogue:") {
            let columns = format
                .as_ref()
                .ok_or_else(|| syntax(number, "Dialogue before the Events Format line"))?;
            let fields: Vec<&str> = body.trim_start().splitn(columns.len(), ',').collect();
            if fields.len() != columns.len() {
                return Err(syntax(number, "wrong number of Dialogue fields"));
            }
            let field = |name: &str| columns.iter().position(|c| c == name).map(|i| fields[i]);
            let start = field("start")
                .and_then(parse_ass_time)
                .ok_or_else(|| syntax(number, "bad start time"))?;
            let end = field("end")
                .and_then(parse_ass_time)
                .ok_or_else(|| syntax(number, "bad end time"))?;
            if end <= start {
                return Err(syntax(number, "end time must be after start time"));
            }
            let raw_text =
                field("text").ok_or_else(|| syntax(number, "Format has no Text column"))?;
            let (cleaned, mut words, highlights) = ass_text(raw_text, start);
            if cleaned.is_empty() {
                continue;
            }
            words.retain(|w| w.end <= end && w.start >= start);
            let mut cue = Cue::new(start, end, &cleaned);
            cue.words = words;
            if !highlights.is_empty() {
                cue.style = Some(crate::caption::CaptionStyle {
                    highlight_words: highlights,
                    ..crate::caption::CaptionStyle::default()
                });
            }
            cue.speaker = field("name")
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned);
            cues.push(cue);
            if cues.len() > MAX_CUES {
                return Err(CaptionIoError::TooMany);
            }
        }
    }
    finish(cues)
}

fn ass_clock(t: Ticks) -> String {
    let cs = to_units(t, TICKS_PER_CS);
    let s = cs / 100;
    format!(
        "{}:{:02}:{:02}.{:02}",
        s / 3600,
        s / 60 % 60,
        s % 60,
        cs % 100
    )
}

fn ass_escape(text: &str) -> String {
    text.replace('{', "(")
        .replace('}', ")")
        .replace('\n', "\\N")
}

fn write_ass(captions: &Captions) -> String {
    let mut out = String::new();
    out.push_str("[Script Info]\nScriptType: v4.00+\nWrapStyle: 0\nScaledBorderAndShadow: yes\n\n");
    out.push_str("[V4+ Styles]\n");
    out.push_str("Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n");
    out.push_str("Style: Default,sans-serif,48,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,2,10,10,10,1\n\n");
    out.push_str("[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
    for cue in &captions.cues {
        let speaker = cue.speaker.as_deref().unwrap_or("").replace(',', " ");
        let body = if cue.words.is_empty() {
            let mut body = String::new();
            for part in cue.text.split_inclusive(char::is_whitespace) {
                let word = part.trim_matches(char::is_whitespace);
                let emphasized = cue.style.as_ref().is_some_and(|style| {
                    style
                        .highlight_words
                        .iter()
                        .any(|highlight| highlight.eq_ignore_ascii_case(word))
                });
                if emphasized {
                    body.push_str("{\\b1}");
                }
                body.push_str(&ass_escape(part));
                if emphasized {
                    body.push_str("{\\b0}");
                }
            }
            body
        } else {
            let mut body = String::new();
            let mut cursor = cue.start;
            for word in &cue.words {
                let gap = to_units(Ticks((word.start.0 - cursor.0).max(0)), TICKS_PER_CS);
                if gap > 0 {
                    let _ = write!(body, "{{\\k{gap}}}");
                }
                let emphasized = cue.style.as_ref().is_some_and(|style| {
                    style
                        .highlight_words
                        .iter()
                        .any(|highlight| highlight.eq_ignore_ascii_case(&word.text))
                });
                if emphasized {
                    body.push_str("{\\b1}");
                }
                let len = to_units(Ticks((word.end.0 - word.start.0).max(0)), TICKS_PER_CS);
                let _ = write!(body, "{{\\k{len}}}{} ", ass_escape(&word.text));
                if emphasized {
                    body.push_str("{\\b0}");
                }
                cursor = word.end;
            }
            body.trim_end().to_owned()
        };
        let _ = writeln!(
            out,
            "Dialogue: 0,{},{},Default,{speaker},0,0,0,,{body}",
            ass_clock(cue.start),
            ass_clock(cue.end)
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const MS: i64 = TICKS_PER_MS;

    fn cue(start_ms: i64, end_ms: i64, text: &str) -> Cue {
        Cue::new(Ticks(start_ms * MS), Ticks(end_ms * MS), text)
    }

    fn captions(cues: Vec<Cue>) -> Captions {
        Captions { cues }
    }

    #[test]
    fn format_names() {
        assert_eq!(CaptionFormat::from_name("SRT"), Some(CaptionFormat::Srt));
        assert_eq!(CaptionFormat::from_name(".vtt"), Some(CaptionFormat::Vtt));
        assert_eq!(CaptionFormat::from_name("webvtt"), Some(CaptionFormat::Vtt));
        assert_eq!(CaptionFormat::from_name("lrc"), Some(CaptionFormat::Lrc));
        assert_eq!(CaptionFormat::from_name("ssa"), Some(CaptionFormat::Ass));
        assert_eq!(CaptionFormat::from_name("doc"), None);
        for f in [
            CaptionFormat::Srt,
            CaptionFormat::Vtt,
            CaptionFormat::Lrc,
            CaptionFormat::Ass,
        ] {
            assert_eq!(CaptionFormat::from_name(f.extension()), Some(f));
        }
    }

    #[test]
    fn srt_parses_and_round_trips() {
        let source = "\u{feff}1\r\n00:00:01,500 --> 00:00:03,000\r\nHello <i>world</i>\r\nline two\r\n\r\n2\r\n01:02:03,004 --> 01:02:04,000\r\nBye\r\n";
        let parsed = parse(CaptionFormat::Srt, source).unwrap();
        assert_eq!(parsed.cues.len(), 2);
        assert_eq!(parsed.cues[0].start, Ticks(1500 * MS));
        assert_eq!(parsed.cues[0].text, "Hello world\nline two");
        assert_eq!(parsed.cues[1].start, Ticks((3_723_004) * MS));
        let written = write(CaptionFormat::Srt, &parsed);
        assert!(
            written.starts_with("1\n00:00:01,500 --> 00:00:03,000\nHello world\nline two\n\n2\n")
        );
        assert_eq!(parse(CaptionFormat::Srt, &written).unwrap(), parsed);
    }

    #[test]
    fn srt_errors_are_typed() {
        let bad = |text: &str| parse(CaptionFormat::Srt, text).unwrap_err();
        assert_eq!(bad(""), CaptionIoError::Empty);
        assert_eq!(
            bad("abc\n00:00:01,000 --> 00:00:02,000\nx\n"),
            syntax(1, "expected a cue number")
        );
        assert_eq!(
            bad("1\nnonsense\nx\n"),
            syntax(1, "expected a timing line after the cue identifier")
        );
        assert_eq!(
            bad("1\n00:00:xx,000 --> 00:00:02,000\nx\n"),
            syntax(2, "bad start time")
        );
        assert_eq!(
            bad("1\n00:00:01,000 --> 00:00:99,000\nx\n"),
            syntax(2, "bad end time")
        );
        assert_eq!(
            bad("1\n00:00:02,000 --> 00:00:01,000\nx\n"),
            syntax(2, "end time must be after start time")
        );
        assert_eq!(
            bad("1\n00:00:01,000 --> 00:00:01,000\nx\n"),
            syntax(2, "end time must be after start time")
        );
        assert_eq!(
            bad("1\n"),
            syntax(1, "expected a timing line after the cue identifier")
        );
        assert_eq!(
            bad("1\n00:00:01,000 --> 00:00:02,000\n\n"),
            CaptionIoError::Empty
        );
        assert!(CaptionIoError::Empty.to_string().contains("no cues"));
    }

    #[test]
    fn clock_parsing_boundaries() {
        assert_eq!(parse_clock("00:00:00,000", &[',']), Some(Ticks(0)));
        assert_eq!(parse_clock("1:02,5", &[',']), Some(Ticks((62_500) * MS)));
        assert_eq!(parse_clock("00:00:01.25", &['.']), Some(Ticks(1250 * MS)));
        for bad in [
            "",
            "00:00",
            "00:60:00,000",
            "00:00:60,000",
            "00:00:01,",
            "00:00:01,1234",
            "1:2:3:4,000",
            "a:b:c,d",
            "00:00:01",
        ] {
            assert_eq!(parse_clock(bad, &[',', '.']), None, "{bad:?}");
        }
        assert!(parse_clock("9999:59:59,999", &[',']).is_some());
    }

    #[test]
    fn vtt_parses_voices_settings_and_skips_notes() {
        let source = "WEBVTT - title\n\nNOTE a comment\nspanning lines\n\nSTYLE\n::cue { color: red }\n\nintro\n00:01.000 --> 00:02.500 align:start position:10%\n<v Ann>Hi &amp; <b>bye</b> &lt;3\n\n00:00:03.000 --> 00:00:04.000\nSecond\n";
        let parsed = parse(CaptionFormat::Vtt, source).unwrap();
        assert_eq!(parsed.cues.len(), 2);
        assert_eq!(parsed.cues[0].speaker.as_deref(), Some("Ann"));
        assert_eq!(parsed.cues[0].text, "Hi & bye <3");
        assert_eq!(parsed.cues[0].end, Ticks(2500 * MS));
        let written = write(CaptionFormat::Vtt, &parsed);
        assert!(
            written.starts_with(
                "WEBVTT\n\n00:00:01.000 --> 00:00:02.500\n<v Ann>Hi &amp; bye &lt;3\n"
            )
        );
        assert_eq!(parse(CaptionFormat::Vtt, &written).unwrap(), parsed);
        assert_eq!(
            parse(CaptionFormat::Vtt, "nope").unwrap_err(),
            syntax(1, "WebVTT files start with `WEBVTT`")
        );
        assert_eq!(
            parse(CaptionFormat::Vtt, "").unwrap_err(),
            syntax(1, "WebVTT files start with `WEBVTT`")
        );
        assert_eq!(
            parse(CaptionFormat::Vtt, "WEBVTT\n\nid only\n").unwrap_err(),
            syntax(3, "expected a timing line after the cue identifier")
        );
        assert_eq!(
            parse(CaptionFormat::Vtt, "WEBVTT\n").unwrap_err(),
            CaptionIoError::Empty
        );
        // Unclosed tag and an unnamed voice survive as text.
        let odd = parse(
            CaptionFormat::Vtt,
            "WEBVTT\n\n00:01.000 --> 00:02.000\na < b\n",
        )
        .unwrap();
        assert_eq!(odd.cues[0].speaker, None);
        assert_eq!(odd.cues[0].text, "a < b");
    }

    #[test]
    fn writers_drop_blank_lines_and_flatten_lrc() {
        let c = captions(vec![cue(0, 1000, "a\n\nb")]);
        assert_eq!(
            write(CaptionFormat::Srt, &c),
            "1\n00:00:00,000 --> 00:00:01,000\na\nb\n\n"
        );
        assert_eq!(write(CaptionFormat::Lrc, &c), "[00:00.00]a b\n");
    }

    #[test]
    fn lrc_parses_multi_stamps_offset_and_metadata() {
        let source = "[ar:Someone]\n[ti:Song]\n[offset:500]\n[00:02.00][00:10.50] chorus\n[00:05.123]line\n[00:07.1]tenth\n[00:08]bare\ntext without stamp\n[00:20.00]\n";
        let parsed = parse(CaptionFormat::Lrc, source).unwrap();
        let starts: Vec<i64> = parsed.cues.iter().map(|c| c.start.0 / MS).collect();
        assert_eq!(starts, vec![1500, 4620, 6600, 7500, 10000]);
        assert_eq!(parsed.cues[0].end, parsed.cues[1].start);
        assert_eq!(
            parsed.cues[4].end.0 - parsed.cues[4].start.0,
            LRC_LAST_CUE_SECONDS * TICKS_PER_SECOND
        );
        assert_eq!(parsed.cues[0].text, "chorus");
        let rewritten = write(CaptionFormat::Lrc, &parsed);
        assert!(rewritten.starts_with("[00:01.50]chorus\n"));
        let again = parse(CaptionFormat::Lrc, &rewritten).unwrap();
        assert_eq!(again.cues.len(), parsed.cues.len());
        // Equal stamps still make a visible cue.
        let same = parse(CaptionFormat::Lrc, "[00:01.00]a\n[00:01.00]b\n").unwrap();
        assert!(same.cues.iter().all(|c| c.end > c.start));
        assert_eq!(
            parse(CaptionFormat::Lrc, "[00:01.00]x[")
                .unwrap()
                .cues
                .len(),
            1
        );
        assert_eq!(
            parse(CaptionFormat::Lrc, "[00:01.00").unwrap_err(),
            syntax(1, "unterminated `[` tag")
        );
        assert_eq!(
            parse(CaptionFormat::Lrc, "[junk]x").unwrap_err(),
            syntax(1, "unrecognized `[` tag")
        );
        assert_eq!(
            parse(CaptionFormat::Lrc, "[ar:x]").unwrap_err(),
            CaptionIoError::Empty
        );
        assert!(parse_lrc_stamp("99:99.00").is_none());
        assert!(parse_lrc_stamp("1:02.1234").is_none());
        assert!(parse_lrc_stamp("x").is_none());
    }

    #[test]
    fn ass_parses_karaoke_escapes_and_names() {
        let source = "[Script Info]\nTitle: x\n\n[V4+ Styles]\nFormat: Name\nStyle: Default\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:03.50,Default,Bob,0,0,0,,{\\an8}{\\k50}Hello {\\k100}wor{\\k50}ld\\Nnext, line\nDialogue: 0,0:00:04.00,0:00:05.00,Default,,0,0,0,,{\\b1}plain\\hspace{\nComment: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,ignored\n";
        let parsed = parse(CaptionFormat::Ass, source).unwrap();
        assert_eq!(parsed.cues.len(), 2);
        let first = &parsed.cues[0];
        assert_eq!(first.speaker.as_deref(), Some("Bob"));
        assert_eq!(first.text, "Hello world\nnext, line");
        assert_eq!(first.words.len(), 3);
        assert_eq!(first.words[0].text, "Hello");
        assert_eq!(first.words[0].start, Ticks(TICKS_PER_SECOND));
        assert_eq!(
            first.words[0].end,
            Ticks(TICKS_PER_SECOND + TICKS_PER_SECOND / 2)
        );
        assert_eq!(parsed.cues[1].text, "plain space{");
        assert_eq!(parsed.cues[1].speaker, None);
        let written = write(CaptionFormat::Ass, &parsed);
        let again = parse(CaptionFormat::Ass, &written).unwrap();
        assert_eq!(again.cues.len(), 2);
        assert_eq!(again.cues[0].words.len(), 3);
        assert_eq!(again.cues[0].start, first.start);
        assert_eq!(again.cues[0].speaker.as_deref(), Some("Bob"));
    }

    #[test]
    fn ass_inline_bold_highlights_round_trip() {
        let source = "[Events]\nFormat: Start, End, Text\nDialogue: 0:00:00.00,0:00:01.00,{\\b1}{\\k50}world{\\b0}{\\k50} off\n";
        let parsed = parse(CaptionFormat::Ass, source).unwrap();
        assert_eq!(
            parsed.cues[0].style.as_ref().unwrap().highlight_words,
            vec!["world"]
        );
        let again = parse(CaptionFormat::Ass, &write(CaptionFormat::Ass, &parsed)).unwrap();
        assert_eq!(
            again.cues[0].style.as_ref().unwrap().highlight_words,
            vec!["world"]
        );
        let mut plain = cue(0, 1000, "say hello");
        plain.style = Some(crate::caption::CaptionStyle {
            highlight_words: vec!["hello".into()],
            ..crate::caption::CaptionStyle::default()
        });
        let no_timings = captions(vec![plain]);
        let parsed = parse(CaptionFormat::Ass, &write(CaptionFormat::Ass, &no_timings)).unwrap();
        assert_eq!(
            parsed.cues[0].style.as_ref().unwrap().highlight_words,
            vec!["hello"]
        );
    }

    #[test]
    fn non_ass_formats_drop_highlight_metadata() {
        let mut cue = cue(0, 1000, "hello");
        cue.style = Some(crate::caption::CaptionStyle {
            highlight_words: vec!["hello".into()],
            ..crate::caption::CaptionStyle::default()
        });
        let original = captions(vec![cue]);
        for format in [CaptionFormat::Srt, CaptionFormat::Vtt, CaptionFormat::Lrc] {
            let text = write(format, &original);
            let round_trip = parse(format, &text).unwrap();
            assert_eq!(round_trip.cues[0].text, "hello");
            assert!(round_trip.cues[0].style.is_none());
        }
    }

    #[test]
    fn ass_errors_are_typed() {
        let head = "[Events]\nFormat: Start, End, Text\n";
        let bad = |body: &str| parse(CaptionFormat::Ass, &format!("{head}{body}")).unwrap_err();
        assert_eq!(
            parse(
                CaptionFormat::Ass,
                "[Events]\nDialogue: 0:00:01.00,0:00:02.00,x\n"
            )
            .unwrap_err(),
            syntax(2, "Dialogue before the Events Format line")
        );
        assert_eq!(
            bad("Dialogue: 0:00:01.00,0:00:02.00\n"),
            syntax(3, "wrong number of Dialogue fields")
        );
        assert_eq!(
            bad("Dialogue: x,0:00:02.00,t\n"),
            syntax(3, "bad start time")
        );
        assert_eq!(bad("Dialogue: 0:00:01.00,x,t\n"), syntax(3, "bad end time"));
        assert_eq!(
            bad("Dialogue: 0:00:02.00,0:00:01.00,t\n"),
            syntax(3, "end time must be after start time")
        );
        assert_eq!(
            bad("Dialogue: 0:00:01.00,0:00:02.00,{\\b1}\n"),
            CaptionIoError::Empty
        );
        assert_eq!(
            parse(
                CaptionFormat::Ass,
                "[Events]\nFormat: Start, End\nDialogue: 0:00:01.00,0:00:02.00\n"
            )
            .unwrap_err(),
            syntax(3, "Format has no Text column")
        );
        assert_eq!(
            parse(CaptionFormat::Ass, "").unwrap_err(),
            CaptionIoError::Empty
        );
    }

    #[test]
    fn ass_hostile_karaoke_stays_inside_the_cue() {
        let source = "[Events]\nFormat: Start, End, Text\nDialogue: 0:00:00.00,0:00:01.00,{\\k99999}long{\\k5}x\n";
        let parsed = parse(CaptionFormat::Ass, source).unwrap();
        assert!(parsed.cues[0].words.is_empty());
        assert!(parsed.cues[0].validate().is_ok());
    }

    #[test]
    fn size_and_count_limits() {
        let huge = "x".repeat(MAX_CAPTION_BYTES + 1);
        assert_eq!(
            parse(CaptionFormat::Srt, &huge).unwrap_err(),
            CaptionIoError::TooLarge(MAX_CAPTION_BYTES + 1)
        );
        assert!(CaptionIoError::TooLarge(1).to_string().contains("bytes"));
        assert!(CaptionIoError::TooMany.to_string().contains("cues"));
        assert!(CaptionIoError::Overflow.to_string().contains("overflow"));
        let mut many = String::from("WEBVTT\n\n");
        for i in 0..=MAX_CUES {
            let _ = writeln!(many, "00:00:00.000 --> 00:00:01.000\nc{i}\n");
        }
        assert_eq!(
            parse(CaptionFormat::Vtt, &many).unwrap_err(),
            CaptionIoError::TooMany
        );
    }

    #[test]
    fn rounding_is_to_nearest_unit() {
        assert_eq!(clock_text(Ticks(MS / 2), ','), "00:00:00,001");
        assert_eq!(clock_text(Ticks(MS / 2 - 1), ','), "00:00:00,000");
        assert_eq!(clock_text(Ticks(-5), ','), "00:00:00,000");
        assert_eq!(lrc_stamp(Ticks(TICKS_PER_CS / 2)), "[00:00.01]");
        assert_eq!(ass_clock(Ticks(3_661 * TICKS_PER_SECOND)), "1:01:01.00");
    }

    proptest! {
        #[test]
        fn garbage_never_panics(text in ".{0,300}") {
            for format in [CaptionFormat::Srt, CaptionFormat::Vtt, CaptionFormat::Lrc, CaptionFormat::Ass] {
                let _ = parse(format, &text);
                let _ = parse(format, &format!("WEBVTT\n\n{text}"));
                let _ = parse(format, &format!("[Events]\nFormat: Start, End, Text\nDialogue: {text}"));
            }
        }

        #[test]
        fn srt_and_vtt_round_trip(
            items in proptest::collection::vec((0i64..100_000, 1i64..10_000, "[a-zA-Z0-9 ,.!?]{1,30}"), 1..12)
        ) {
            let mut cues: Vec<Cue> = items
                .iter()
                .map(|(s, d, t)| cue(*s, s + d, t.trim()))
                .filter(|c| !c.text.is_empty())
                .collect();
            cues.sort_by_key(|c| c.start);
            prop_assume!(!cues.is_empty());
            let original = captions(cues);
            for format in [CaptionFormat::Srt, CaptionFormat::Vtt] {
                let text = write(format, &original);
                prop_assert_eq!(&parse(format, &text).unwrap(), &original);
            }
        }

        #[test]
        fn ass_round_trip_to_centiseconds(
            items in proptest::collection::vec((0i64..10_000, 1i64..1_000, "[a-zA-Z0-9]{1,12}"), 1..10)
        ) {
            let mut cues: Vec<Cue> = items
                .iter()
                .map(|(s, d, t)| Cue::new(Ticks(s * TICKS_PER_CS), Ticks((s + d) * TICKS_PER_CS), t))
                .collect();
            cues.sort_by_key(|c| c.start);
            let original = captions(cues);
            let again = parse(CaptionFormat::Ass, &write(CaptionFormat::Ass, &original)).unwrap();
            prop_assert_eq!(again, original);
        }
    }
}
