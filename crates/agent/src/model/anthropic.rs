//! The Messages API, for Anthropic's Claude models.
//!
//! Thinking is requested as `{"type":"adaptive"}` and its strength as `output_config.effort`. The
//! thinking blocks of an answer go back in their place, unchanged, to the model that wrote them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};

use super::calls::{PartialCall, check_count};
use super::http::{Auth, Call, Source, send};
use super::sse::Events;
use super::{
    Answer, ApiKey, Block, Cancel, Capabilities, Effort, Endpoint, Media, ModelError, ModelEvent,
    ModelInfo, Provider, ProviderItem, ProviderKind, Request, Result, Role, StopReason, ToolResult,
    Turn, Usage,
};

/// The Messages API base address, `/v1` included.
pub const ANTHROPIC_ENDPOINT: &str = "https://api.anthropic.com/v1";

/// The API version this adapter is written against, the newest one documented.
const API_VERSION: (&str, &str) = ("anthropic-version", "2026-10-21");
const MODEL_PAGE: u16 = 1000;
const MAX_MODEL_PAGES: usize = 100;

/// Claude models through the Messages API. The key goes in the `x-api-key` header.
#[derive(Debug)]
pub struct Anthropic {
    endpoint: Endpoint,
    key: ApiKey,
}

impl Anthropic {
    pub fn new(endpoint: Endpoint, key: ApiKey) -> Anthropic {
        Anthropic { endpoint, key }
    }

    fn auth(&self) -> Auth<'_> {
        Auth::Header("x-api-key", &self.key)
    }
}

#[derive(Serialize)]
struct Body<'a> {
    model: &'a str,
    max_tokens: u32,
    /// Marks the end of the conversation for the cache, so the next step reads it back at a
    /// fraction of the price.
    cache_control: CacheControl,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<[SystemText<'a>; 1]>,
    messages: Vec<Message<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<Tool<'a>>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<Thinking>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_config: Option<OutputConfig>,
}

#[derive(Serialize)]
struct CacheControl {
    #[serde(rename = "type")]
    kind: &'static str,
}

const CACHED: CacheControl = CacheControl { kind: "ephemeral" };

/// The system prompt, with a cache mark of its own: it covers the tools as well, so both stay
/// cached when a long step moves the conversation's mark out of reach of the last one.
#[derive(Serialize)]
struct SystemText<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    text: &'a str,
    cache_control: CacheControl,
}

#[derive(Serialize)]
struct Message<'a> {
    role: &'static str,
    content: Vec<Part<'a>>,
}

/// One content block. Opaque reasoning is written exactly as it was kept.
#[derive(Serialize)]
#[serde(untagged)]
enum Part<'a> {
    Raw(&'a RawValue),
    Json(Value),
}

#[derive(Serialize)]
struct Tool<'a> {
    name: &'a str,
    description: &'a str,
    input_schema: &'a Value,
}

#[derive(Serialize)]
struct Thinking {
    #[serde(rename = "type")]
    kind: &'static str,
    /// Without `summarized` the text of the thinking blocks arrives empty.
    display: &'static str,
}

#[derive(Serialize)]
struct OutputConfig {
    effort: &'static str,
}

/// A thinking block, rebuilt from its streamed parts in the order the API writes them.
#[derive(Serialize)]
struct ThinkingBlock<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    thinking: &'a str,
    signature: &'a str,
}

#[derive(Serialize)]
struct RedactedBlock<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    data: &'a str,
}

fn request_body(request: &Request) -> Result<Vec<u8>> {
    let mut messages = Vec::new();
    for turn in &request.turns {
        let (role, content) = match turn.role {
            Role::User => ("user", user_parts(turn)?),
            Role::Assistant => ("assistant", assistant_parts(turn, &request.model)?),
        };
        if !content.is_empty() {
            messages.push(Message { role, content });
        }
    }
    // Only models that take adaptive thinking list efforts (see `model_info`), so thinking is on
    // exactly where the model offers it. The request's effort only picks the level.
    let efforts = &request.capabilities.efforts;
    let effort = request.effort.and_then(|effort| effort.fit(efforts));
    let tools = request
        .tools
        .iter()
        .map(|tool| Tool {
            name: &tool.name,
            description: &tool.description,
            input_schema: &tool.parameters,
        })
        .collect();
    let body = Body {
        model: &request.model,
        max_tokens: request.max_output,
        cache_control: CACHED,
        system: (!request.system.is_empty()).then_some([SystemText {
            kind: "text",
            text: &request.system,
            cache_control: CACHED,
        }]),
        messages,
        tools,
        stream: true,
        thinking: (!efforts.is_empty()).then_some(Thinking {
            kind: "adaptive",
            display: "summarized",
        }),
        output_config: effort.map(|effort| OutputConfig {
            effort: effort_name(effort),
        }),
    };
    serde_json::to_vec(&body).map_err(|_| ModelError::BadRequest)
}

fn user_parts(turn: &Turn) -> Result<Vec<Part<'_>>> {
    let mut parts = Vec::new();
    for block in &turn.blocks {
        match block {
            Block::ToolResult(result) => parts.push(Part::Json(tool_result(result)?)),
            other => parts.extend(block_part(other)?.map(Part::Json)),
        }
    }
    Ok(parts)
}

/// Reasoning is replayed only to the model that wrote it. Other providers' items are skipped.
fn assistant_parts<'a>(turn: &'a Turn, model: &str) -> Result<Vec<Part<'a>>> {
    let mut parts = Vec::new();
    for block in &turn.blocks {
        match block {
            Block::ToolCall(call) => parts.push(Part::Json(json!({
                "type": "tool_use",
                "id": call.id,
                "name": call.name,
                "input": call.arguments,
            }))),
            Block::Provider(item)
                if item.provider == ProviderKind::Anthropic && item.model == model =>
            {
                parts.push(Part::Raw(&item.json));
            }
            other => parts.extend(block_part(other)?.map(Part::Json)),
        }
    }
    Ok(parts)
}

fn tool_result(result: &ToolResult) -> Result<Value> {
    let mut content = Vec::new();
    for block in &result.content {
        content.extend(block_part(block)?);
    }
    let mut value = json!({
        "type": "tool_result",
        "tool_use_id": result.call_id,
        "is_error": result.is_error,
    });
    if !content.is_empty() {
        value["content"] = Value::Array(content);
    }
    Ok(value)
}

/// A block as the Messages API takes it. Empty text is dropped: the API refuses empty text blocks.
fn block_part(block: &Block) -> Result<Option<Value>> {
    match block {
        Block::Text(text) => Ok((!text.is_empty()).then(|| json!({"type": "text", "text": text}))),
        Block::Image(media) => Ok(Some(image(media))),
        Block::Video(_) => Err(ModelError::BadRequest),
        Block::ToolCall(_) | Block::ToolResult(_) | Block::Provider(_) => Ok(None),
    }
}

fn image(media: &Media) -> Value {
    json!({
        "type": "image",
        "source": {"type": "base64", "media_type": media.mime, "data": media.base64()},
    })
}

fn effort_name(effort: Effort) -> &'static str {
    match effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Max => "max",
    }
}

impl Provider for Anthropic {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Anthropic
    }

    fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Result<Answer> {
        let call = Call {
            endpoint: &self.endpoint,
            path: "/messages",
            auth: self.auth(),
            headers: &[("accept", "text/event-stream"), API_VERSION],
            body: Some(request_body(request)?),
        };
        let reply = send(call, cancel, explain)?;
        read(reply, on_event)?.finish(&request.model)
    }

    fn models(&self, cancel: &Cancel) -> Result<Vec<ModelInfo>> {
        let mut models = Vec::new();
        let mut after: Option<String> = None;
        for _ in 0..MAX_MODEL_PAGES {
            let path = match &after {
                Some(id) => format!("/models?limit={MODEL_PAGE}&after_id={id}"),
                None => format!("/models?limit={MODEL_PAGE}"),
            };
            let call = Call {
                endpoint: &self.endpoint,
                path: path.as_str(),
                auth: self.auth(),
                headers: &[API_VERSION],
                body: None,
            };
            let page = send(call, cancel, explain)?.json()?;
            let list = page
                .get("data")
                .and_then(Value::as_array)
                .ok_or(ModelError::Protocol("it is not a list of models"))?;
            models.extend(list.iter().filter_map(model_info));
            if !page
                .get("has_more")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return Ok(models);
            }
            let last = page
                .get("last_id")
                .and_then(Value::as_str)
                .filter(|id| is_plain_id(id))
                .ok_or(ModelError::Protocol("the list of models has no next page"))?;
            after = Some(last.to_owned());
        }
        Err(ModelError::TooLarge("the list of models"))
    }
}

/// Model ids are letters, digits and `-._:`. Anything else is not put into a query string.
fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b':'))
}

/// The `error` object of a failed request. Only its type and the words of its message are read,
/// and none of it is passed on.
fn explain(status: u16, body: &Value) -> Option<ModelError> {
    let error = body.get("error")?;
    (status == 400 && too_long_request(error)).then_some(ModelError::ContextTooLong)
}

/// The error of an `error` event that arrives inside an answer that had begun.
fn stream_error(error: Option<&Value>) -> ModelError {
    let Some(error) = error else {
        return ModelError::Interrupted;
    };
    match text_of(error, "type") {
        "authentication_error" | "permission_error" => ModelError::BadKey,
        "billing_error" => ModelError::NoCredit,
        "rate_limit_error" => ModelError::RateLimited { retry_after: None },
        "overloaded_error" | "api_error" | "timeout_error" => ModelError::Overloaded,
        "not_found_error" => ModelError::UnknownModel,
        _ if too_long_request(error) => ModelError::ContextTooLong,
        _ => ModelError::Interrupted,
    }
}

/// [INFERENCE] The documentation does not name this error. It is an `invalid_request_error` whose
/// message says the prompt is too long, so the words are checked and nothing else.
fn too_long_request(error: &Value) -> bool {
    text_of(error, "type") == "invalid_request_error" && too_long(text_of(error, "message"))
}

fn too_long(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("prompt is too long") || message.contains("context window")
}

fn text_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// One `content_block_*` event's index. Blocks are kept in the order of their indices.
fn position(index: Option<usize>) -> Result<usize> {
    index.ok_or(ModelError::Protocol("a content block has no index"))
}

#[derive(Default, Deserialize)]
struct WireUsage {
    input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

impl WireUsage {
    /// Counts are cumulative: a later report replaces the earlier figure it gives.
    fn merge(&mut self, newer: WireUsage) {
        self.input_tokens = newer.input_tokens.or(self.input_tokens);
        self.cache_creation_input_tokens = newer
            .cache_creation_input_tokens
            .or(self.cache_creation_input_tokens);
        self.cache_read_input_tokens = newer
            .cache_read_input_tokens
            .or(self.cache_read_input_tokens);
        self.output_tokens = newer.output_tokens.or(self.output_tokens);
    }
}

#[derive(Deserialize)]
struct Chunk {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    message: Option<Started>,
    #[serde(default)]
    content_block: Option<Opening>,
    #[serde(default)]
    delta: Option<Delta>,
    #[serde(default)]
    usage: Option<WireUsage>,
    #[serde(default)]
    error: Option<Value>,
}

#[derive(Deserialize)]
struct Started {
    #[serde(default)]
    usage: Option<WireUsage>,
}

#[derive(Deserialize)]
struct Opening {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    /// Set on `redacted_thinking`, which arrives whole.
    #[serde(default)]
    data: Option<String>,
}

#[derive(Deserialize)]
struct Delta {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    partial_json: Option<String>,
    #[serde(default)]
    thinking: Option<String>,
    #[serde(default)]
    signature: Option<String>,
    /// Set on `message_delta` only.
    #[serde(default)]
    stop_reason: Option<String>,
}

/// One content block as far as it has arrived.
enum Piece {
    Text(String),
    Thinking {
        text: String,
        signature: String,
    },
    Redacted(String),
    Call(PartialCall),
    /// A block kind this adapter does not read. Ignored, as unknown events are.
    Other,
}

/// The answer as far as it has arrived.
#[derive(Default)]
struct Assembly {
    blocks: BTreeMap<usize, Piece>,
    calls: usize,
    stop: Option<String>,
    counts: WireUsage,
    /// The final event has come. Without it the answer is cut off.
    done: bool,
}

impl Assembly {
    fn take(&mut self, chunk: Chunk, on_event: &mut dyn FnMut(ModelEvent)) -> Result<()> {
        match chunk.kind.as_str() {
            "message_start" => {
                if let Some(usage) = chunk.message.and_then(|message| message.usage) {
                    self.counts.merge(usage);
                }
            }
            "content_block_start" => {
                let at = position(chunk.index)?;
                let block = chunk
                    .content_block
                    .ok_or(ModelError::Protocol("a content block has no body"))?;
                self.open(at, block, on_event)?;
            }
            "content_block_delta" => {
                let at = position(chunk.index)?;
                self.delta(at, chunk.delta, on_event)?;
            }
            "message_delta" => {
                if let Some(stop) = chunk.delta.and_then(|delta| delta.stop_reason) {
                    self.stop = Some(stop);
                }
                if let Some(usage) = chunk.usage {
                    self.counts.merge(usage);
                }
            }
            "message_stop" => self.done = true,
            "error" => return Err(stream_error(chunk.error.as_ref())),
            _ => {}
        }
        Ok(())
    }

    fn open(
        &mut self,
        at: usize,
        block: Opening,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Result<()> {
        let piece = match block.kind.as_str() {
            "text" => Piece::Text(String::new()),
            "thinking" => Piece::Thinking {
                text: String::new(),
                signature: String::new(),
            },
            "redacted_thinking" => Piece::Redacted(block.data.ok_or(ModelError::Protocol(
                "a redacted thinking block has no data",
            ))?),
            "tool_use" => {
                check_count(self.calls + 1)?;
                self.calls += 1;
                let id = block
                    .id
                    .ok_or(ModelError::Protocol("a tool call has no id"))?;
                let name = block.name.unwrap_or_default();
                if !name.is_empty() {
                    on_event(ModelEvent::ToolCallStarted {
                        id: id.clone(),
                        name: name.clone(),
                    });
                }
                Piece::Call(PartialCall {
                    id,
                    name,
                    arguments: String::new(),
                })
            }
            _ => Piece::Other,
        };
        self.blocks.insert(at, piece);
        Ok(())
    }

    fn delta(
        &mut self,
        at: usize,
        delta: Option<Delta>,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Result<()> {
        let Some(delta) = delta else {
            return Ok(());
        };
        match (
            delta.kind.as_deref().unwrap_or_default(),
            self.blocks.get_mut(&at),
        ) {
            ("text_delta", Some(Piece::Text(text))) => {
                if let Some(part) = delta.text.filter(|part| !part.is_empty()) {
                    text.push_str(&part);
                    on_event(ModelEvent::Text(part));
                }
            }
            ("input_json_delta", Some(Piece::Call(call))) => {
                if let Some(part) = delta.partial_json {
                    call.push_arguments(&part)?;
                }
            }
            ("thinking_delta", Some(Piece::Thinking { text, .. })) => {
                if let Some(part) = delta.thinking.filter(|part| !part.is_empty()) {
                    text.push_str(&part);
                    on_event(ModelEvent::Thought(part));
                }
            }
            ("signature_delta", Some(Piece::Thinking { signature, .. })) => {
                if let Some(part) = delta.signature {
                    signature.push_str(&part);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn usage(&self) -> Usage {
        let counts = &self.counts;
        let fresh = counts.input_tokens.unwrap_or(0);
        let written = counts.cache_creation_input_tokens.unwrap_or(0);
        let read = counts.cache_read_input_tokens.unwrap_or(0);
        Usage {
            input: fresh.saturating_add(written).saturating_add(read),
            cached_input: read,
            cache_write: written,
            output: counts.output_tokens.unwrap_or(0),
        }
    }

    fn finish(self, model: &str) -> Result<Answer> {
        if !self.done {
            return Err(ModelError::Interrupted);
        }
        let stop = match self.stop.as_deref() {
            Some("end_turn" | "stop_sequence") => StopReason::End,
            Some("tool_use") => StopReason::ToolCalls,
            Some("max_tokens" | "model_context_window_exceeded") => StopReason::Length,
            Some("pause_turn") => StopReason::Paused,
            Some("refusal") => return Err(ModelError::Refused),
            // [INFERENCE] A server-side timeout cuts the answer off, as an interruption does.
            Some("server_timeout") => return Err(ModelError::Interrupted),
            Some(_) => return Err(ModelError::Protocol("an unknown stop reason")),
            None => return Err(ModelError::Interrupted),
        };
        let usage = self.usage();
        let mut blocks = Vec::new();
        for piece in self.blocks.into_values() {
            match piece {
                Piece::Text(text) if !text.is_empty() => blocks.push(Block::Text(text)),
                Piece::Thinking { text, signature } => blocks.push(reasoning(
                    model,
                    &ThinkingBlock {
                        kind: "thinking",
                        thinking: &text,
                        signature: &signature,
                    },
                )?),
                Piece::Redacted(data) => blocks.push(reasoning(
                    model,
                    &RedactedBlock {
                        kind: "redacted_thinking",
                        data: &data,
                    },
                )?),
                Piece::Call(call) => blocks.push(Block::ToolCall(call.finish()?)),
                Piece::Text(_) | Piece::Other => {}
            }
        }
        if stop == StopReason::End
            && blocks
                .iter()
                .all(|block| matches!(block, Block::Provider(_)))
        {
            return Err(ModelError::Empty);
        }
        Ok(Answer {
            turn: Turn {
                role: Role::Assistant,
                blocks,
            },
            stop,
            usage,
        })
    }
}

fn reasoning(model: &str, block: &impl Serialize) -> Result<Block> {
    let json = serde_json::value::to_raw_value(block)
        .map_err(|_| ModelError::Protocol("a reasoning block could not be kept"))?;
    Ok(Block::Provider(ProviderItem {
        provider: ProviderKind::Anthropic,
        model: model.to_owned(),
        json,
    }))
}

fn read(reply: impl Source, on_event: &mut dyn FnMut(ModelEvent)) -> Result<Assembly> {
    let mut events = Events::new(reply);
    let mut assembly = Assembly::default();
    while let Some(event) = events.next()? {
        if event.data.trim().is_empty() {
            continue;
        }
        let chunk = serde_json::from_str(&event.data)
            .map_err(|_| ModelError::Protocol("an event is not in the expected form"))?;
        assembly.take(chunk, on_event)?;
        if assembly.done {
            break;
        }
    }
    Ok(assembly)
}

/// Capabilities from a model entry. Efforts are listed only for models that take adaptive thinking,
/// the only way this adapter asks for thinking. [INFERENCE] Every listed model accepts `tools`.
fn model_info(model: &Value) -> Option<ModelInfo> {
    let id = model.get("id")?.as_str()?.to_owned();
    let name = model
        .get("display_name")
        .and_then(Value::as_str)
        .unwrap_or(&id)
        .to_owned();
    let supported = |path: &str| {
        model
            .pointer(path)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let number = |key: &str| {
        model
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
    };
    let mut efforts = Vec::new();
    if supported("/capabilities/thinking/types/adaptive/supported") {
        for (level, path) in [
            (Effort::Low, "/capabilities/effort/low/supported"),
            (Effort::Medium, "/capabilities/effort/medium/supported"),
            (Effort::High, "/capabilities/effort/high/supported"),
            (Effort::Max, "/capabilities/effort/max/supported"),
        ] {
            if supported(path) {
                efforts.push(level);
            }
        }
    }
    let images = supported("/capabilities/image_input/supported");
    Some(ModelInfo {
        id,
        name,
        capabilities: Capabilities {
            tools: true,
            images,
            images_in_results: images,
            video: false,
            context: number("max_input_tokens"),
            output: number("max_tokens"),
            efforts,
        },
    })
}

#[cfg(test)]
#[path = "anthropic_tests.rs"]
mod tests;
