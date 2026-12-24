//! What a tool answers. It is cut to size before it is first sent: a conversation is sent again
//! with every request, and changing an old answer would make the provider read everything anew.

use serde::Serialize;
use serde_json::Value;

use crate::error::{Code, Result, ToolError};

/// About 6,000 tokens. Tools page long before this; it is a last limit.
pub const MAX_TEXT: usize = 24_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Jpeg(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub parts: Vec<Part>,
    /// It holds words that somebody else wrote or spoke: captions, file names, speech.
    pub untrusted: bool,
}

impl Reply {
    pub fn text(text: impl Into<String>) -> Reply {
        let mut text = text.into();
        if text.len() > MAX_TEXT {
            let end = (0..=MAX_TEXT).rev().find(|at| text.is_char_boundary(*at));
            text.truncate(end.unwrap_or(0));
            text.push_str("\n[cut here; ask for less at once]");
        }
        Reply {
            parts: vec![Part::Text(text)],
            untrusted: false,
        }
    }

    pub fn json(value: &impl Serialize) -> Result<Reply> {
        let text = serde_json::to_string(value);
        let text = text.map_err(|error| ToolError::new(Code::Failed, error.to_string()))?;
        Ok(Reply::text(text))
    }

    #[must_use]
    pub fn from_others(mut self) -> Reply {
        self.untrusted = true;
        self
    }
}

/// Takes as many of `items` as fit into one answer. The second value is what to pass as `skip` for
/// the rest, if anything is left.
pub fn page(items: Vec<Value>, skip: usize, room: usize) -> (Vec<Value>, Option<usize>) {
    let total = items.len();
    let mut used = 0;
    let mut shown = Vec::new();
    for item in items.into_iter().skip(skip) {
        used += item.to_string().len() + 1;
        // One item always fits, so that paging moves on.
        if used > room && !shown.is_empty() {
            break;
        }
        shown.push(item);
    }
    let next = skip + shown.len();
    (shown, (next < total).then_some(next))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn pages_cover_every_item_once() {
        let items: Vec<Value> = (0..100).map(|n| json!({ "n": n })).collect();
        let (mut skip, mut seen) = (0, Vec::new());
        loop {
            let (shown, next) = page(items.clone(), skip, 50);
            assert!(!shown.is_empty());
            seen.extend(shown);
            match next {
                Some(next) => skip = next,
                None => break,
            }
        }
        assert_eq!(seen, items);
        assert_eq!(page(items, 500, 50), (Vec::new(), None));
    }

    #[test]
    fn a_long_answer_is_cut_between_letters() {
        let reply = Reply::text("é".repeat(MAX_TEXT));
        let Part::Text(text) = &reply.parts[0] else {
            panic!("text expected");
        };
        assert!(text.len() < MAX_TEXT + 60 && text.ends_with("at once]"));
    }
}
