//! Chat Completions, for OpenRouter, Ollama, LM Studio, vLLM and any server that speaks the same.
//! What differs between them is in [`super::quirks`].

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};

use super::calls::{PartialCall, check_count};
use super::http::{Auth, Call, Source, send};
use super::quirks::{self, EffortField, Quirks, Replay};
use super::sse::Events;
use super::{
    Answer, ApiKey, Block, Cancel, Capabilities, Effort, Endpoint, ModelError, ModelEvent,
    ModelInfo, Provider, ProviderItem, ProviderKind, Request, Result, Role, StopReason, Turn,
    Usage,
};

/// A server that speaks Chat Completions. The key is optional: local servers have none.
#[derive(Debug)]
pub struct OpenAiCompatible {
    endpoint: Endpoint,
    key: Option<ApiKey>,
    quirks: &'static Quirks,
}

impl OpenAiCompatible {
    pub fn new(endpoint: Endpoint, key: Option<ApiKey>) -> OpenAiCompatible {
        let quirks = quirks::for_host(endpoint.host());
        OpenAiCompatible {
            endpoint,
            key,
            quirks,
        }
    }

    fn auth(&self) -> Auth<'_> {
        self.key.as_ref().map_or(Auth::None, Auth::Bearer)
    }

    fn body(&self, request: &Request) -> Result<Vec<u8>> {
        let mut messages = Vec::new();
        if !request.system.is_empty() {
            messages.push(Message {
                role: "system",
                content: Some(json!(request.system)),
                ..Message::default()
            });
        }
        for turn in &request.turns {
            match turn.role {
                Role::User => self.user(turn, &mut messages),
                Role::Assistant => messages.push(self.assistant(turn, &request.model)),
            }
        }
        let effort = request
            .effort
            .and_then(|effort| effort.fit(&request.capabilities.efforts))
            .map(effort_name);
        let by_object = self.quirks.effort == EffortField::ReasoningObject;
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|tool| {
                json!({"type": "function", "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                }})
            })
            .collect();
        let body = Body {
            model: &request.model,
            messages,
            tools,
            stream: true,
            stream_options: json!({"include_usage": true}),
            reasoning_effort: effort.filter(|_| !by_object),
            reasoning: effort
                .filter(|_| by_object)
                .map(|effort| json!({"effort": effort})),
            max_tokens: (self.quirks.limit == "max_tokens").then_some(request.max_output),
            max_completion_tokens: (self.quirks.limit != "max_tokens")
                .then_some(request.max_output),
        };
        serde_json::to_vec(&body).map_err(|_| ModelError::BadRequest)
    }

    /// Tool results become messages of their own. Pictures in them follow in one user message,
    /// because this format takes text only there.
    fn user(&self, turn: &Turn, messages: &mut Vec<Message<'_>>) {
        let mut parts = Vec::new();
        for block in &turn.blocks {
            let Block::ToolResult(result) = block else {
                parts.extend(content_part(block));
                continue;
            };
            let texts: Vec<&str> = result
                .content
                .iter()
                .filter_map(|block| match block {
                    Block::Text(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            messages.push(Message {
                role: "tool",
                content: Some(json!(texts.join("\n"))),
                tool_call_id: Some(result.call_id.clone()),
                ..Message::default()
            });
            let pictures: Vec<Value> = result
                .content
                .iter()
                .filter(|block| !matches!(block, Block::Text(_)))
                .filter_map(content_part)
                .collect();
            if !pictures.is_empty() {
                parts.push(text_part(&format!("From the tool {}:", result.name)));
                parts.extend(pictures);
            }
        }
        if !parts.is_empty() {
            messages.push(Message {
                role: "user",
                content: Some(Value::Array(parts)),
                ..Message::default()
            });
        }
    }

    fn assistant<'a>(&self, turn: &'a Turn, model: &str) -> Message<'a> {
        let mut text = String::new();
        let mut message = Message {
            role: "assistant",
            ..Message::default()
        };
        for block in &turn.blocks {
            match block {
                Block::Text(part) => text.push_str(part),
                Block::ToolCall(call) => message.tool_calls.push(json!({
                    "id": call.id,
                    "type": "function",
                    "function": {"name": call.name, "arguments": call.arguments.to_string()},
                })),
                Block::Provider(item)
                    if item.provider == ProviderKind::Compatible && item.model == model =>
                {
                    match self.quirks.replay {
                        Replay::Nothing => {}
                        Replay::Details => message.reasoning_details.push(&item.json),
                        Replay::Content => message.reasoning_content = Some(&item.json),
                    }
                }
                _ => {}
            }
        }
        if !text.is_empty() {
            message.content = Some(json!(text));
        }
        message
    }
}

fn effort_name(effort: Effort) -> &'static str {
    match effort {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Max => "xhigh",
    }
}

fn text_part(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

fn content_part(block: &Block) -> Option<Value> {
    let url = |media: &super::Media| format!("data:{};base64,{}", media.mime, media.base64());
    match block {
        Block::Text(text) => Some(text_part(text)),
        Block::Image(media) => Some(json!({"type": "image_url", "image_url": {"url": url(media)}})),
        Block::Video(media) => Some(json!({"type": "video_url", "video_url": {"url": url(media)}})),
        _ => None,
    }
}

#[derive(Serialize)]
struct Body<'a> {
    model: &'a str,
    messages: Vec<Message<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<Value>,
    stream: bool,
    stream_options: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_completion_tokens: Option<u32>,
}

#[derive(Default, Serialize)]
struct Message<'a> {
    role: &'static str,
    content: Option<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tool_calls: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reasoning_details: Vec<&'a RawValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_content: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Chunk {
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    usage: Option<WireUsage>,
    #[serde(default)]
    error: Option<Value>,
}

#[derive(Deserialize)]
struct Choice {
    #[serde(default)]
    delta: Delta,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct Delta {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    reasoning: Option<String>,
    #[serde(default)]
    reasoning_content: Option<String>,
    #[serde(default)]
    reasoning_details: Option<Vec<Box<RawValue>>>,
    #[serde(default)]
    tool_calls: Option<Vec<ToolDelta>>,
}

#[derive(Deserialize)]
struct ToolDelta {
    #[serde(default)]
    index: Option<usize>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    function: Option<FunctionDelta>,
}

#[derive(Deserialize)]
struct FunctionDelta {
    #[serde(default)]
    name: Option<String>,
    /// Text in pieces; some servers send the finished object instead.
    #[serde(default)]
    arguments: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WireUsage {
    prompt_tokens: u64,
    completion_tokens: u64,
    prompt_tokens_details: Option<CachedTokens>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CachedTokens {
    cached_tokens: Option<u64>,
    cache_write_tokens: Option<u64>,
}

/// The answer as far as it has arrived.
#[derive(Default)]
struct Assembly {
    text: String,
    reasoning: String,
    details: Vec<Box<RawValue>>,
    /// The index the server gave each call, beside it.
    calls: Vec<(Option<usize>, PartialCall)>,
    finish: Option<String>,
    usage: Usage,
}

impl Assembly {
    fn take(&mut self, chunk: Chunk, on_event: &mut dyn FnMut(ModelEvent)) -> Result<()> {
        if let Some(error) = &chunk.error {
            let code = error.get("code").and_then(Value::as_u64);
            let status = code.and_then(|c| u16::try_from(c).ok()).unwrap_or(500);
            return Err(explain(status, &json!({ "error": error }))
                .unwrap_or_else(|| ModelError::from_status(status, None)));
        }
        if let Some(usage) = chunk.usage {
            let cached = usage.prompt_tokens_details.unwrap_or_default();
            self.usage = Usage {
                input: usage.prompt_tokens,
                cached_input: cached.cached_tokens.unwrap_or(0),
                cache_write: cached.cache_write_tokens.unwrap_or(0),
                output: usage.completion_tokens,
            };
        }
        let Some(choice) = chunk.choices.into_iter().next() else {
            return Ok(());
        };
        let delta = choice.delta;
        if let Some(thought) = delta.reasoning.or(delta.reasoning_content)
            && !thought.is_empty()
        {
            self.reasoning.push_str(&thought);
            on_event(ModelEvent::Thought(thought));
        }
        self.details
            .extend(delta.reasoning_details.unwrap_or_default());
        if let Some(text) = delta.content
            && !text.is_empty()
        {
            self.text.push_str(&text);
            on_event(ModelEvent::Text(text));
        }
        for part in delta.tool_calls.unwrap_or_default() {
            self.tool(part, on_event)?;
        }
        if choice.finish_reason.is_some() {
            self.finish = choice.finish_reason;
        }
        Ok(())
    }

    fn tool(&mut self, part: ToolDelta, on_event: &mut dyn FnMut(ModelEvent)) -> Result<()> {
        let id = part.id.filter(|id| !id.is_empty());
        // Some servers number every call 0, or not at all: a new id is a new call.
        let known = self.calls.iter().rposition(|(index, call)| match &id {
            Some(id) => call.id == *id,
            None => *index == part.index,
        });
        let at = match known {
            Some(at) => at,
            None => {
                check_count(self.calls.len() + 1)?;
                let id = id.unwrap_or_else(|| format!("call_{}", self.calls.len()));
                let call = PartialCall {
                    id,
                    ..PartialCall::default()
                };
                self.calls.push((part.index, call));
                self.calls.len() - 1
            }
        };
        let call = &mut self.calls[at].1;
        let Some(function) = part.function else {
            return Ok(());
        };
        if let Some(name) = function.name
            && call.name.is_empty()
            && !name.is_empty()
        {
            on_event(ModelEvent::ToolCallStarted {
                id: call.id.clone(),
                name: name.clone(),
            });
            call.name = name;
        }
        match function.arguments {
            None | Some(Value::Null) => Ok(()),
            Some(Value::String(text)) => call.push_arguments(&text),
            Some(object) => call.push_arguments(&object.to_string()),
        }
    }

    fn finish(self, model: &str, replay: Replay) -> Result<Answer> {
        let reason = self.finish.ok_or(ModelError::Interrupted)?;
        if reason == "content_filter" {
            return Err(ModelError::Refused);
        }
        let item = |json| {
            Block::Provider(ProviderItem {
                provider: ProviderKind::Compatible,
                model: model.to_owned(),
                json,
            })
        };
        let mut blocks: Vec<Block> = Vec::new();
        match replay {
            Replay::Nothing => {}
            Replay::Details => blocks.extend(self.details.into_iter().map(item)),
            Replay::Content if self.reasoning.is_empty() => {}
            Replay::Content => {
                let text = serde_json::value::to_raw_value(&self.reasoning)
                    .map_err(|_| ModelError::Protocol("its reasoning is not text"))?;
                blocks.push(item(text));
            }
        }
        if !self.text.is_empty() {
            blocks.push(Block::Text(self.text));
        }
        let called = !self.calls.is_empty();
        for (_, call) in self.calls {
            blocks.push(Block::ToolCall(call.finish()?));
        }
        let stop = match reason.as_str() {
            "length" => StopReason::Length,
            // Some servers say `stop` although they called a tool.
            _ if called => StopReason::ToolCalls,
            _ => StopReason::End,
        };
        let says_nothing = blocks.iter().all(|b| matches!(b, Block::Provider(_)));
        if says_nothing && stop == StopReason::End {
            return Err(ModelError::Empty);
        }
        Ok(Answer {
            turn: Turn {
                role: Role::Assistant,
                blocks,
            },
            stop,
            usage: self.usage,
        })
    }
}

/// What the error object of these servers means. Only its code, type and a few known words are
/// looked at, and none of it is passed on.
pub(crate) fn explain(status: u16, body: &Value) -> Option<ModelError> {
    let error = body.get("error")?;
    let field = |name| error.get(name).and_then(Value::as_str).unwrap_or_default();
    let message = error.as_str().unwrap_or_else(|| field("message"));
    let message = message.to_ascii_lowercase();
    match (field("code"), field("type")) {
        ("context_length_exceeded", _) => return Some(ModelError::ContextTooLong),
        ("insufficient_quota", _) | (_, "insufficient_quota") => return Some(ModelError::NoCredit),
        ("invalid_api_key", _) => return Some(ModelError::BadKey),
        ("model_not_found", _) => return Some(ModelError::UnknownModel),
        ("subscription_sharing_usage_limit_exceeded", _) => return Some(ModelError::PlanLimit),
        ("subscription_sharing_user_not_eligible", _) => {
            return Some(ModelError::PlanUnavailable);
        }
        ("subscription_sharing_invalid_user", _) => return Some(ModelError::SignedOut),
        ("subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable", _) => {
            return Some(ModelError::Overloaded);
        }
        _ => {}
    }
    let too_long = [
        "context length",
        "context window",
        "maximum context",
        "too many tokens",
    ];
    if (status == 400 || status == 413) && too_long.iter().any(|words| message.contains(words)) {
        return Some(ModelError::ContextTooLong);
    }
    None
}

impl Provider for OpenAiCompatible {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Compatible
    }

    fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Result<Answer> {
        let call = Call {
            endpoint: &self.endpoint,
            path: "/chat/completions",
            auth: self.auth(),
            headers: &[("accept", "text/event-stream")],
            body: Some(self.body(request)?),
        };
        let reply = send(call, cancel, explain)?;
        read(reply, on_event)?.finish(&request.model, self.quirks.replay)
    }

    fn models(&self, cancel: &Cancel) -> Result<Vec<ModelInfo>> {
        let call = Call {
            endpoint: &self.endpoint,
            path: "/models",
            auth: self.auth(),
            headers: &[],
            body: None,
        };
        let list = send(call, cancel, explain)?.json()?;
        let list = list
            .get("data")
            .and_then(Value::as_array)
            .ok_or(ModelError::Protocol("it is not a list of models"))?;
        Ok(list.iter().filter_map(model_info).collect())
    }
}

fn read(reply: impl Source, on_event: &mut dyn FnMut(ModelEvent)) -> Result<Assembly> {
    let mut events = Events::new(reply);
    let mut assembly = Assembly::default();
    // The usage can follow the finish reason, so the stream is read to its end.
    while let Some(event) = events.next()? {
        if event.data.trim() == "[DONE]" {
            break;
        }
        let chunk = serde_json::from_str(&event.data)
            .map_err(|_| ModelError::Protocol("an event is not in the expected form"))?;
        assembly.take(chunk, on_event)?;
    }
    Ok(assembly)
}

fn model_info(model: &Value) -> Option<ModelInfo> {
    let id = model.get("id")?.as_str()?.to_owned();
    let number = |value: Option<&Value>| {
        value
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
    };
    let lists = |value: Option<&Value>, name: &str| {
        value
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().any(|item| item == name))
    };
    let modalities = model.pointer("/architecture/input_modalities");
    let parameters = model.get("supported_parameters");
    let mut capabilities = Capabilities {
        // Servers that do not say are given the benefit of the doubt.
        tools: parameters.is_none() || lists(parameters, "tools"),
        images: lists(modalities, "image"),
        images_in_results: false,
        video: lists(modalities, "video"),
        context: number(model.get("context_length")),
        output: number(model.pointer("/top_provider/max_completion_tokens")),
        efforts: Vec::new(),
    };
    if lists(parameters, "reasoning") {
        capabilities.efforts = vec![Effort::Low, Effort::Medium, Effort::High];
    }
    let name = model.get("name").and_then(Value::as_str).unwrap_or(&id);
    Some(ModelInfo {
        name: name.to_owned(),
        id,
        capabilities,
    })
}

#[cfg(test)]
#[path = "compatible_tests.rs"]
mod tests;
