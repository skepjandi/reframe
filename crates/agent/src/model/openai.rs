//! The Responses API of OpenAI: a streamed `POST /responses`. Its reasoning items are opaque and go
//! back byte for byte, so the model keeps its thinking across turns.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};

use super::calls::{PartialCall, check_count};
use super::compatible::explain;
use super::http::{Auth, Call, Explain, Source, send};
use super::sse::Events;
use super::{
    Answer, ApiKey, Block, Cancel, Capabilities, Effort, Endpoint, Media, ModelError, ModelEvent,
    ModelInfo, Provider, ProviderItem, ProviderKind, Request, Result, Role, StopReason, ToolResult,
    ToolSpec, Turn, Usage,
};

/// The default endpoint of OpenAI, with its version prefix.
pub const OPENAI_ENDPOINT: &str = "https://api.openai.com/v1";

/// The fewest tokens a request may ask for.
const MIN_OUTPUT: u32 = 16;

/// Words that mark a model id as something other than a chat model.
const NOT_CHAT: [&str; 6] = [
    "embedding",
    "tts",
    "whisper",
    "dall-e",
    "moderation",
    "image",
];

/// OpenAI through its Responses API.
#[derive(Debug)]
pub struct OpenAi {
    endpoint: Endpoint,
    key: ApiKey,
    /// The key is the access token of a ChatGPT plan, which takes a narrower request and lists
    /// its models in another form.
    plan: bool,
}

impl OpenAi {
    pub fn new(endpoint: Endpoint, key: ApiKey) -> OpenAi {
        OpenAi {
            endpoint,
            key,
            plan: false,
        }
    }

    /// The same API, paid by the user's ChatGPT plan (Sign in with ChatGPT).
    pub fn with_plan(endpoint: Endpoint, token: ApiKey) -> OpenAi {
        OpenAi {
            endpoint,
            key: token,
            plan: true,
        }
    }

    fn auth(&self) -> Auth<'_> {
        Auth::Bearer(&self.key)
    }

    fn body(&self, request: &Request) -> Result<Vec<u8>> {
        let mut input = Vec::new();
        let mut tools: Vec<Value> = request.tools.iter().map(tool_spec).collect();
        // A plan takes no `tools` of its own; they are given as the first item, where they stay.
        if self.plan && !tools.is_empty() {
            input.push(Input::Json(json!({
                "type": "additional_tools",
                "role": "developer",
                "tools": std::mem::take(&mut tools),
            })));
        }
        for turn in &request.turns {
            match turn.role {
                Role::User => user(turn, &mut input)?,
                Role::Assistant => assistant(turn, self.kind(), &request.model, &mut input),
            }
        }
        let effort = request
            .effort
            .and_then(|effort| effort.fit(&request.capabilities.efforts))
            .map(|effort| effort_name(effort, &request.model));
        let body = Body {
            model: &request.model,
            instructions: (!request.system.is_empty()).then_some(request.system.as_str()),
            input,
            tools,
            parallel_tool_calls: true,
            max_output_tokens: (!self.plan).then(|| request.max_output.max(MIN_OUTPUT)),
            reasoning: effort.map(|effort| Reasoning {
                effort,
                summary: "auto",
            }),
            include: ["reasoning.encrypted_content"],
            store: false,
            stream: true,
        };
        serde_json::to_vec(&body).map_err(|_| ModelError::BadRequest)
    }
}

impl Provider for OpenAi {
    fn kind(&self) -> ProviderKind {
        if self.plan {
            ProviderKind::ChatGpt
        } else {
            ProviderKind::OpenAi
        }
    }

    fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Result<Answer> {
        let call = Call {
            endpoint: &self.endpoint,
            path: "/responses",
            auth: self.auth(),
            headers: &[("accept", "text/event-stream")],
            body: Some(self.body(request)?),
        };
        let reply = send(call, cancel, self.explain())?;
        read(reply, self.kind(), &request.model, on_event)?.finish()
    }

    fn models(&self, cancel: &Cancel) -> Result<Vec<ModelInfo>> {
        let call = Call {
            endpoint: &self.endpoint,
            path: "/models",
            auth: self.auth(),
            headers: &[],
            body: None,
        };
        let list = send(call, cancel, self.explain())?.json()?;
        let list = list
            .get(if self.plan { "models" } else { "data" })
            .and_then(Value::as_array)
            .ok_or(ModelError::Protocol("it is not a list of models"))?;
        let read = if self.plan { plan_model } else { model_info };
        Ok(list.iter().filter_map(read).collect())
    }
}

impl OpenAi {
    fn explain(&self) -> Explain {
        if self.plan { explain_plan } else { explain }
    }
}

/// A refused token is a sign-in that ended, not a wrong key.
fn explain_plan(status: u16, body: &Value) -> Option<ModelError> {
    explain(status, body).or(match status {
        401 => Some(ModelError::SignedOut),
        403 => Some(ModelError::PlanUnavailable),
        _ => None,
    })
}

/// A model of the plan's list, which says itself which models to show.
fn plan_model(model: &Value) -> Option<ModelInfo> {
    if model.get("visibility")?.as_str()? != "list" {
        return None;
    }
    let slug = model.get("slug")?.as_str()?;
    let mut info = model_info(&json!({ "id": slug }))?;
    if let Some(name) = model.get("display_name").and_then(Value::as_str) {
        name.clone_into(&mut info.name);
    }
    Some(info)
}

fn tool_spec(tool: &ToolSpec) -> Value {
    // `strict` is off: the caller's schemas are arbitrary and OpenAI would reject most of them.
    json!({
        "type": "function",
        "name": tool.name,
        "description": tool.description,
        "parameters": tool.parameters,
        "strict": false,
    })
}

/// Tool results become items of their own. Other parts of a user turn gather into one message,
/// and the message is cut at each result so the order of the turn stays as it was.
fn user<'a>(turn: &'a Turn, input: &mut Vec<Input<'a>>) -> Result<()> {
    let mut parts = Vec::new();
    for block in &turn.blocks {
        match block {
            Block::ToolResult(result) => {
                flush(&mut parts, input);
                input.push(Input::Json(tool_output(result)?));
            }
            _ => parts.extend(content_part(block)?),
        }
    }
    flush(&mut parts, input);
    Ok(())
}

fn flush<'a>(parts: &mut Vec<Value>, input: &mut Vec<Input<'a>>) {
    if !parts.is_empty() {
        input.push(Input::Json(
            json!({"role": "user", "content": std::mem::take(parts)}),
        ));
    }
}

fn tool_output(result: &ToolResult) -> Result<Value> {
    let text_only = result
        .content
        .iter()
        .all(|block| matches!(block, Block::Text(_)));
    let output = if text_only {
        let texts: Vec<&str> = result
            .content
            .iter()
            .filter_map(|block| match block {
                Block::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        json!(texts.join("\n"))
    } else {
        let mut parts = Vec::new();
        for block in &result.content {
            parts.extend(content_part(block)?);
        }
        Value::Array(parts)
    };
    Ok(json!({
        "type": "function_call_output",
        "call_id": result.call_id,
        "output": output,
    }))
}

/// The assistant's turn, in the order it was answered. A replayed message item already carries its
/// text, so the `Text` block that follows it is not sent twice. Opaque items from another model are
/// dropped, because their encrypted contents are for the model that wrote them.
fn assistant<'a>(turn: &'a Turn, kind: ProviderKind, model: &str, input: &mut Vec<Input<'a>>) {
    let mut covered = false;
    for block in &turn.blocks {
        let was_covered = std::mem::take(&mut covered);
        match block {
            Block::Provider(item) if item.provider == kind && item.model == model => {
                covered = is_message(&item.json);
                input.push(Input::Raw(&item.json));
            }
            // [INFERENCE] a plain string is accepted as the content of an assistant message.
            Block::Text(text) if !was_covered => {
                input.push(Input::Json(json!({"role": "assistant", "content": text})));
            }
            Block::ToolCall(call) => input.push(Input::Json(json!({
                "type": "function_call",
                "call_id": call.id,
                "name": call.name,
                // [INFERENCE] the replayed arguments are the parsed value written back, not the
                // original text, so their bytes may differ from what the server sent.
                "arguments": call.arguments.to_string(),
            }))),
            _ => {}
        }
    }
}

fn is_message(raw: &RawValue) -> bool {
    parse_item(Some(raw)).is_ok_and(|item| item.kind == "message")
}

/// The name of an effort for `model`. The highest level is called `xhigh` before GPT-5.6.
fn effort_name(effort: Effort, model: &str) -> &'static str {
    match effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Max if version(model) >= Some((5, 6)) => "max",
        Effort::Max => "xhigh",
    }
}

/// `(6, 2)` for `gpt-6.2-sol`. `None` for ids outside the numbered GPT line.
fn version(id: &str) -> Option<(u32, u32)> {
    let numbers = id.strip_prefix("gpt-")?.split('-').next()?;
    let (major, minor) = numbers.split_once('.').unwrap_or((numbers, "0"));
    Some((major.parse().ok()?, minor.parse().ok()?))
}

fn content_part(block: &Block) -> Result<Option<Value>> {
    let url = |media: &Media| format!("data:{};base64,{}", media.mime, media.base64());
    Ok(match block {
        Block::Text(text) => Some(json!({"type": "input_text", "text": text})),
        // [INFERENCE] `detail` is sent as `auto`; the default was not read off the reference.
        Block::Image(media) => Some(json!({
            "type": "input_image",
            "image_url": url(media),
            "detail": "auto",
        })),
        Block::Video(_) => return Err(ModelError::BadRequest),
        _ => None,
    })
}

/// The request as OpenAI reads it. Fields come in a fixed order, so a turn added at the end of a
/// conversation leaves the bytes before it unchanged, which the provider's prefix cache needs.
#[derive(Serialize)]
struct Body<'a> {
    model: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<&'a str>,
    input: Vec<Input<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<Value>,
    parallel_tool_calls: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<Reasoning>,
    include: [&'static str; 1],
    store: bool,
    stream: bool,
}

#[derive(Serialize)]
struct Reasoning {
    effort: &'static str,
    summary: &'static str,
}

/// One item of the input: a stored output item sent back as it arrived, or a new one.
#[derive(Serialize)]
#[serde(untagged)]
enum Input<'a> {
    Raw(&'a RawValue),
    Json(Value),
}

/// The events of the stream that the adapter reads. Other fields are ignored.
#[derive(Deserialize)]
struct Wire {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    delta: Option<String>,
    #[serde(default)]
    item_id: Option<String>,
    #[serde(default)]
    item: Option<Box<RawValue>>,
    #[serde(default)]
    response: Option<Response>,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    usage: Option<WireUsage>,
    #[serde(default)]
    incomplete_details: Option<Incomplete>,
    #[serde(default)]
    error: Option<WireError>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WireUsage {
    input_tokens: u64,
    output_tokens: u64,
    input_tokens_details: Option<CachedTokens>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CachedTokens {
    cached_tokens: u64,
}

#[derive(Deserialize)]
struct Incomplete {
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct WireError {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

/// An output item, as far as the adapter reads it.
#[derive(Deserialize)]
struct OutputItem {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    call_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    arguments: Option<String>,
    #[serde(default)]
    content: Vec<Part>,
}

#[derive(Deserialize)]
struct Part {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    text: Option<String>,
}

/// The answer as far as it has arrived.
struct Assembly {
    kind: ProviderKind,
    model: String,
    blocks: Vec<Block>,
    /// Calls whose item has not finished yet, by item id.
    open: HashMap<String, PartialCall>,
    /// Every call seen, for the limit on their number.
    calls: usize,
    refused: bool,
    last: Option<Response>,
}

impl Assembly {
    fn new(kind: ProviderKind, model: &str) -> Assembly {
        Assembly {
            kind,
            model: model.to_owned(),
            blocks: Vec::new(),
            open: HashMap::new(),
            calls: 0,
            refused: false,
            last: None,
        }
    }

    fn take(&mut self, wire: Wire, on_event: &mut dyn FnMut(ModelEvent)) -> Result<()> {
        match wire.kind.as_str() {
            "response.output_text.delta" => report(wire.delta, ModelEvent::Text, on_event),
            "response.reasoning_summary_text.delta" => {
                report(wire.delta, ModelEvent::Thought, on_event);
            }
            "response.output_item.added" => {
                let item = parse_item(wire.item.as_deref())?;
                if item.kind == "function_call" {
                    let key = item_key(&item)?;
                    let call = self.call(&key)?;
                    call.id = item.call_id.unwrap_or_default();
                    call.name = item.name.unwrap_or_default();
                    if !call.name.is_empty() {
                        on_event(ModelEvent::ToolCallStarted {
                            id: call.id.clone(),
                            name: call.name.clone(),
                        });
                    }
                }
            }
            "response.function_call_arguments.delta" => {
                let key = wire
                    .item_id
                    .filter(|id| !id.is_empty())
                    .ok_or(ModelError::Protocol("an argument has no call"))?;
                if let Some(text) = wire.delta {
                    self.call(&key)?.push_arguments(&text)?;
                }
            }
            "response.output_item.done" => {
                let raw = wire.item.ok_or(ModelError::Protocol(
                    "an output item is not in the expected form",
                ))?;
                let item = parse_item(Some(&*raw))?;
                match item.kind.as_str() {
                    "function_call" => self.finish_call(item)?,
                    "message" => self.message(item, raw),
                    // Reasoning, and any item this adapter does not read, go back as they came.
                    _ => self.blocks.push(self.provider_item(raw)),
                }
            }
            "response.completed" | "response.incomplete" => self.last = wire.response,
            "response.failed" => {
                let error = wire
                    .response
                    .and_then(|response| response.error)
                    .unwrap_or_default();
                return Err(stream_error(&error));
            }
            "error" => {
                return Err(stream_error(&WireError {
                    code: wire.code,
                    message: wire.message,
                }));
            }
            _ => {}
        }
        Ok(())
    }

    /// The entry of one call, counted on its first sight.
    fn call(&mut self, key: &str) -> Result<&mut PartialCall> {
        match self.open.entry(key.to_owned()) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                check_count(self.calls + 1)?;
                self.calls += 1;
                Ok(entry.insert(PartialCall::default()))
            }
        }
    }

    fn finish_call(&mut self, item: OutputItem) -> Result<()> {
        let key = item_key(&item)?;
        let mut call = std::mem::take(self.call(&key)?);
        self.open.remove(&key);
        // The finished item holds the whole arguments; the deltas are only a fallback.
        if let Some(arguments) = item.arguments.filter(|text| !text.is_empty()) {
            call.arguments = arguments;
        }
        if let Some(id) = item.call_id {
            call.id = id;
        }
        if call.name.is_empty() {
            call.name = item.name.unwrap_or_default();
        }
        if call.id.is_empty() {
            return Err(ModelError::Protocol("a tool call has no id"));
        }
        self.blocks.push(Block::ToolCall(call.finish()?));
        Ok(())
    }

    /// A message keeps its own bytes, and its text as a block for display and history.
    fn message(&mut self, item: OutputItem, raw: Box<RawValue>) {
        let mut text = String::new();
        for part in item.content {
            match part.kind.as_str() {
                "output_text" => text.push_str(part.text.as_deref().unwrap_or_default()),
                "refusal" => self.refused = true,
                _ => {}
            }
        }
        self.blocks.push(self.provider_item(raw));
        if !text.is_empty() {
            self.blocks.push(Block::Text(text));
        }
    }

    fn provider_item(&self, json: Box<RawValue>) -> Block {
        Block::Provider(ProviderItem {
            provider: self.kind,
            model: self.model.clone(),
            json,
        })
    }

    fn finish(self) -> Result<Answer> {
        let last = self.last.ok_or(ModelError::Interrupted)?;
        if self.refused {
            return Err(ModelError::Refused);
        }
        if !self.open.is_empty() {
            return Err(ModelError::Interrupted);
        }
        let called = self
            .blocks
            .iter()
            .any(|block| matches!(block, Block::ToolCall(_)));
        let stop = match last.status.as_deref() {
            Some("completed") if called => StopReason::ToolCalls,
            Some("completed") => StopReason::End,
            Some("incomplete") => {
                let reason = last.incomplete_details.and_then(|details| details.reason);
                match reason.as_deref() {
                    Some("max_output_tokens") => StopReason::Length,
                    Some("content_filter") => return Err(ModelError::Refused),
                    // [INFERENCE] other reasons are not listed in the reference; treated as a broken answer.
                    _ => return Err(ModelError::Interrupted),
                }
            }
            _ => return Err(ModelError::Interrupted),
        };
        let says_nothing = self
            .blocks
            .iter()
            .all(|block| matches!(block, Block::Provider(_)));
        if says_nothing && stop == StopReason::End {
            return Err(ModelError::Empty);
        }
        Ok(Answer {
            turn: Turn {
                role: Role::Assistant,
                blocks: self.blocks,
            },
            stop,
            usage: usage(last.usage),
        })
    }
}

fn read(
    reply: impl Source,
    kind: ProviderKind,
    model: &str,
    on_event: &mut dyn FnMut(ModelEvent),
) -> Result<Assembly> {
    let mut events = Events::new(reply);
    let mut assembly = Assembly::new(kind, model);
    // The usage comes in the final event, so the stream is read to its end.
    while let Some(event) = events.next()? {
        if event.data.trim() == "[DONE]" {
            break;
        }
        let wire: Wire = serde_json::from_str(&event.data)
            .map_err(|_| ModelError::Protocol("an event is not in the expected form"))?;
        assembly.take(wire, on_event)?;
    }
    Ok(assembly)
}

fn report(
    delta: Option<String>,
    event: fn(String) -> ModelEvent,
    on_event: &mut dyn FnMut(ModelEvent),
) {
    if let Some(text) = delta.filter(|text| !text.is_empty()) {
        on_event(event(text));
    }
}

fn parse_item(raw: Option<&RawValue>) -> Result<OutputItem> {
    let raw = raw.ok_or(ModelError::Protocol(
        "an output item is not in the expected form",
    ))?;
    serde_json::from_str(raw.get())
        .map_err(|_| ModelError::Protocol("an output item is not in the expected form"))
}

fn item_key(item: &OutputItem) -> Result<String> {
    item.id
        .clone()
        .filter(|id| !id.is_empty())
        .ok_or(ModelError::Protocol("a tool call has no id"))
}

/// An error that the stream reports. Its text is read for the code, and never passed on.
fn stream_error(error: &WireError) -> ModelError {
    let code = error.code.as_deref().unwrap_or_default();
    let status = if code == "rate_limit_exceeded" {
        429
    } else {
        500
    };
    let message = error.message.as_deref().unwrap_or_default();
    let body = json!({"error": {"code": code, "message": message}});
    explain(status, &body).unwrap_or_else(|| ModelError::from_status(status, None))
}

fn usage(usage: Option<WireUsage>) -> Usage {
    let usage = usage.unwrap_or_default();
    Usage {
        input: usage.input_tokens,
        cached_input: usage.input_tokens_details.unwrap_or_default().cached_tokens,
        cache_write: 0,
        output: usage.output_tokens,
    }
}

fn model_info(model: &Value) -> Option<ModelInfo> {
    let id = model.get("id")?.as_str()?.to_owned();
    let o_series = id
        .strip_prefix('o')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    if !(id.starts_with("gpt-") || o_series) || NOT_CHAT.iter().any(|word| id.contains(*word)) {
        return None;
    }
    // The list carries nothing but ids. These rules follow the model pages of the documentation (read
    // 2026-12-23), by version, so a newer model is not held back.
    use Effort::{High, Low, Max, Medium};
    let efforts = match version(&id) {
        _ if id.contains("chat") => Vec::new(),
        Some(version) if version >= (5, 2) => vec![Low, Medium, High, Max],
        Some((5, _)) => vec![Low, Medium, High],
        None if o_series => vec![Low, Medium, High],
        _ => Vec::new(),
    };
    let images = version(&id) >= Some((4, 1))
        || ["gpt-4o", "o3", "o4"]
            .iter()
            .any(|family| id.starts_with(family))
            && id != "o3-mini";
    Some(ModelInfo {
        name: id.clone(),
        id,
        capabilities: Capabilities {
            tools: true,
            images,
            images_in_results: images,
            video: false,
            context: None,
            output: None,
            efforts,
        },
    })
}

#[cfg(test)]
#[path = "openai_tests.rs"]
mod tests;
