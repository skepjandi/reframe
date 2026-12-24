//! Tool lists and call results from a server, turned into plain data.
//! Everything here is untrusted: sizes are checked and nothing is run.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rmcp::model::{CallToolResult, ContentBlock, ResourceContents, Tool};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::OutsideError;
use crate::limits::{MAX_FILE_BYTES, MAX_TEXT_BYTES, MAX_TOOL_BYTES, MAX_TOOLS};

/// One tool a server offers. The hash changes when the server changes the
/// tool, so the user can review it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutsideTool {
    pub name: String,
    pub description: String,
    pub parameters: Value,
    pub hash: String,
    /// The server says the tool only reads. This is a claim, not a promise.
    pub claims_to_read_only: bool,
}

/// One part of a call result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    File {
        mime: Option<String>,
        name: Option<String>,
        bytes: Vec<u8>,
    },
}

/// The result of one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub pieces: Vec<Piece>,
    pub is_error: bool,
}

const CUT_NOTE: &str = "\n[output cut at the size limit]";

/// Checks a server's tool list. Bad names are dropped. Too many tools, a
/// duplicate name, or an oversized tool is an error, so nothing is silently
/// cut from the list.
pub(crate) fn tools_from(tools: Vec<Tool>) -> Result<Vec<OutsideTool>, OutsideError> {
    if tools.len() > MAX_TOOLS {
        return Err(OutsideError::TooLarge("too many tools"));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(tools.len());
    for tool in tools {
        let name = tool.name.as_ref();
        if !valid_name(name) {
            continue;
        }
        if !seen.insert(name.to_owned()) {
            return Err(OutsideError::Protocol("duplicate tool name"));
        }
        let schema = Value::Object(tool.input_schema.as_ref().clone());
        if schema.get("type").and_then(Value::as_str) != Some("object") {
            continue;
        }
        let description = tool.description.as_deref().unwrap_or_default();
        let schema = canonical(&schema);
        let schema_json = serde_json::to_string(&schema)
            .map_err(|_| OutsideError::Protocol("tool schema cannot be read"))?;
        if description.len() + schema_json.len() > MAX_TOOL_BYTES {
            return Err(OutsideError::TooLarge("tool"));
        }
        out.push(OutsideTool {
            name: name.to_owned(),
            description: description.to_owned(),
            hash: digest(name, description, &schema_json),
            parameters: schema,
            claims_to_read_only: tool
                .annotations
                .as_ref()
                .is_some_and(|a| a.read_only_hint == Some(true)),
        });
    }
    Ok(out)
}

/// Turns a call result into pieces. Text is cut at a character boundary once
/// it passes the text budget. Files past the file budget are an error.
pub(crate) fn outcome_from(result: CallToolResult) -> Result<Outcome, OutsideError> {
    let mut collector = Collector::new();
    for block in result.content {
        match block {
            ContentBlock::Text(text) => collector.text(&text.text),
            ContentBlock::ResourceLink(link) => collector.text(&link.uri),
            ContentBlock::Resource(embedded) => match embedded.resource {
                ResourceContents::TextResourceContents { text, .. } => collector.text(&text),
                ResourceContents::BlobResourceContents {
                    mime_type, blob, ..
                } => collector.file(mime_type, &blob)?,
                _ => {
                    return Err(OutsideError::Protocol(
                        "the server sent an unknown resource",
                    ));
                }
            },
            ContentBlock::Image(image) => collector.file(Some(image.mime_type), &image.data)?,
            ContentBlock::Audio(audio) => collector.file(Some(audio.mime_type), &audio.data)?,
            _ => return Err(OutsideError::Protocol("the server sent unknown content")),
        }
    }
    Ok(Outcome {
        pieces: collector.pieces,
        is_error: result.is_error.unwrap_or(false),
    })
}

fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// Sorts object keys so the same schema always gives the same hash and text.
fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<&String, Value> =
                map.iter().map(|(k, v)| (k, canonical(v))).collect();
            Value::Object(sorted.into_iter().map(|(k, v)| (k.clone(), v)).collect())
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

/// Zero bytes separate the fields so that moving text between them changes the hash.
fn digest(name: &str, description: &str, schema_json: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(name.as_bytes());
    hasher.update([0]);
    hasher.update(description.as_bytes());
    hasher.update([0]);
    hasher.update(schema_json.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

struct Collector {
    pieces: Vec<Piece>,
    text_left: usize,
    file_left: usize,
    text_cut: bool,
}

impl Collector {
    fn new() -> Self {
        Self {
            pieces: Vec::new(),
            text_left: MAX_TEXT_BYTES,
            file_left: MAX_FILE_BYTES,
            text_cut: false,
        }
    }

    fn text(&mut self, text: &str) {
        if self.text_cut {
            return;
        }
        if text.len() <= self.text_left {
            self.text_left -= text.len();
            self.pieces.push(Piece::Text(text.to_owned()));
            return;
        }
        let mut end = self.text_left;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.pieces
            .push(Piece::Text(format!("{}{CUT_NOTE}", &text[..end])));
        self.text_left = 0;
        self.text_cut = true;
    }

    fn file(&mut self, mime: Option<String>, data: &str) -> Result<(), OutsideError> {
        // Base64 grows a file by about a third, so a longer string cannot fit.
        if data.len() > MAX_FILE_BYTES / 3 * 4 + 4 {
            return Err(OutsideError::TooLarge("file"));
        }
        let bytes = STANDARD
            .decode(data)
            .map_err(|_| OutsideError::Protocol("file data is not valid base64"))?;
        if bytes.len() > self.file_left {
            return Err(OutsideError::TooLarge("result files"));
        }
        self.file_left -= bytes.len();
        self.pieces.push(Piece::File {
            mime,
            name: None,
            bytes,
        });
        Ok(())
    }
}
