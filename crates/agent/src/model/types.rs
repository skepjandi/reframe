//! The conversation, independent of any provider.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;

/// Which wire format an adapter speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Anthropic,
    OpenAi,
    /// The Responses API with a ChatGPT plan. Its reasoning belongs to that account, so it is not
    /// replayed with an API key.
    ChatGpt,
    Gemini,
    /// Chat Completions: OpenRouter, Ollama, LM Studio, vLLM and custom servers.
    Compatible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

/// One message. Tool results are blocks of a user turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub role: Role,
    pub blocks: Vec<Block>,
}

impl Turn {
    pub fn user(text: impl Into<String>) -> Turn {
        Turn {
            role: Role::User,
            blocks: vec![Block::Text(text.into())],
        }
    }
}

/// Part of a message. Order matters: it is replayed to the provider as it is.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Block {
    Text(String),
    Image(Media),
    Video(Media),
    ToolCall(ToolCall),
    ToolResult(ToolResult),
    /// Something only its own provider understands, such as encrypted reasoning.
    Provider(ProviderItem),
}

/// A picture or clip sent to the model.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Media {
    /// For example `image/jpeg`.
    pub mime: String,
    #[serde(with = "base64_bytes")]
    pub data: Arc<[u8]>,
}

impl Media {
    pub fn base64(&self) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(&self.data)
    }
}

impl fmt::Debug for Media {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Media({}, {} bytes)", self.mime, self.data.len())
    }
}

mod base64_bytes {
    use std::sync::Arc;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(data: &Arc<[u8]>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(data))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Arc<[u8]>, D::Error> {
        let text = String::deserialize(deserializer)?;
        STANDARD
            .decode(text)
            .map(Arc::from)
            .map_err(D::Error::custom)
    }
}

/// The model asks for a tool to be run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolCall {
    /// Pairs the call with its [`ToolResult`].
    pub id: String,
    pub name: String,
    /// Always an object.
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolResult {
    pub call_id: String,
    pub name: String,
    /// Text, images and video only.
    pub content: Vec<Block>,
    pub is_error: bool,
}

/// JSON that is stored and sent back byte for byte.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderItem {
    pub provider: ProviderKind,
    /// The model that produced it: another model may not accept it.
    pub model: String,
    pub json: Box<RawValue>,
}

/// A tool the model may call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolSpec {
    /// Letters, digits, `_` and `-`, at most 64.
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments, an object.
    pub parameters: Value,
}

/// How much the model should think. Each adapter maps it to its provider's own setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    Low,
    Medium,
    High,
    Max,
}

impl Effort {
    /// The most this effort may ask of a model that offers `available`: the same level, else the
    /// next lower one, else the lowest there is. `None` when the model has no setting.
    pub fn fit(self, available: &[Effort]) -> Option<Effort> {
        available
            .iter()
            .copied()
            .filter(|level| *level <= self)
            .max()
            .or_else(|| available.iter().copied().min())
    }
}

/// What a model can do. Read from the provider where it says so; the user can correct it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Capabilities {
    pub tools: bool,
    pub images: bool,
    /// Whether a tool result may hold images. Otherwise they follow in a user message.
    pub images_in_results: bool,
    pub video: bool,
    /// Tokens the model can read; `None` when unknown.
    pub context: Option<u32>,
    /// Tokens the model can write; `None` when unknown.
    pub output: Option<u32>,
    pub efforts: Vec<Effort>,
}

impl Default for Capabilities {
    fn default() -> Self {
        Capabilities {
            tools: true,
            images: false,
            images_in_results: false,
            video: false,
            context: None,
            output: None,
            efforts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub capabilities: Capabilities,
}

/// Everything one call sends.
#[derive(Debug, Clone)]
pub struct Request {
    pub model: String,
    pub capabilities: Capabilities,
    pub system: String,
    pub turns: Vec<Turn>,
    pub tools: Vec<ToolSpec>,
    pub effort: Option<Effort>,
    /// Tokens the answer may take, thinking included.
    pub max_output: u32,
}

/// What arrives while the model answers.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelEvent {
    Text(String),
    /// A readable summary of the model's thinking, where the provider shares one.
    Thought(String),
    /// The model began to write a tool call; its arguments are not complete yet.
    ToolCallStarted {
        id: String,
        name: String,
    },
}

/// Tokens as the provider counts them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Usage {
    /// All input tokens, those served from a cache included.
    pub input: u64,
    pub cached_input: u64,
    /// Input tokens written to a cache, which some providers charge more for.
    pub cache_write: u64,
    /// All output tokens, thinking included.
    pub output: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    /// The answer is finished.
    End,
    /// The model waits for the results of its tool calls.
    ToolCalls,
    /// `max_output` was reached; the answer is cut off.
    Length,
    /// The provider paused a long answer. Send the conversation again to continue it.
    Paused,
}

/// A complete answer.
#[derive(Debug, Clone)]
pub struct Answer {
    /// The assistant turn to append to the conversation as it is.
    pub turn: Turn,
    pub stop: StopReason,
    pub usage: Usage,
}

impl Answer {
    pub fn tool_calls(&self) -> impl Iterator<Item = &ToolCall> {
        self.turn.blocks.iter().filter_map(|block| match block {
            Block::ToolCall(call) => Some(call),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_provider_item_survives_saving_byte_for_byte() {
        let odd = r#"{ "b":1.0,  "a" : "\u00e9", "a":1e2 }"#;
        let turn = Turn {
            role: Role::Assistant,
            blocks: vec![Block::Provider(ProviderItem {
                provider: ProviderKind::OpenAi,
                model: "m".into(),
                json: RawValue::from_string(odd.into()).unwrap(),
            })],
        };
        for text in [
            serde_json::to_string(&turn).unwrap(),
            serde_json::to_string_pretty(&turn).unwrap(),
        ] {
            let back: Turn = serde_json::from_str(&text).unwrap();
            let Block::Provider(item) = &back.blocks[0] else {
                panic!("lost the item");
            };
            assert_eq!(item.json.get(), odd);
        }
    }

    #[test]
    fn effort_fits_what_the_model_offers() {
        use Effort::{High, Low, Max, Medium};
        assert_eq!(High.fit(&[Low, Medium, High]), Some(High));
        assert_eq!(Max.fit(&[Low, High]), Some(High));
        assert_eq!(Low.fit(&[Medium, High]), Some(Medium));
        assert_eq!(Max.fit(&[]), None);
    }

    #[test]
    fn media_is_saved_as_base64_and_never_printed() {
        let media = Media {
            mime: "image/png".into(),
            data: Arc::from(&b"pixels"[..]),
        };
        let text = serde_json::to_string(&media).unwrap();
        assert_eq!(serde_json::from_str::<Media>(&text).unwrap(), media);
        assert_eq!(format!("{media:?}"), "Media(image/png, 6 bytes)");
    }
}
