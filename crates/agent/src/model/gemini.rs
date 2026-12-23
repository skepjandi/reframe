//! The Gemini API (`generateContent`, streamed with `alt=sse`).
//!
//! Interactions is the newer API that Google recommends for new work, but it stores each
//! interaction on the server by default. This adapter sends the whole conversation every turn and
//! asks the server to keep nothing, so it uses `streamGenerateContent`, which Google documents as
//! fully supported. [INFERENCE] The thought-signature page calls this API "Legacy"; confirm it
//! still works with a real key before relying on it.
//!
//! Tool parameters are sent unchanged as `parametersJsonSchema`, so the schema the caller wrote is
//! the one the model sees: `additionalProperties`, `$defs` and `$ref`, `anyOf` and `oneOf` are not
//! translated. [INFERENCE] The server accepts these in `parametersJsonSchema`; the `parameters`
//! field takes only an OpenAPI subset, which this adapter does not use.
//!
//! Thought signatures: a part that carries `thoughtSignature` is returned exactly as it arrived.
//! A signature on a text or function-call part becomes a [`Block::Provider`] item holding only the
//! signature string, placed right after that block, and is written back onto the same part. A
//! signature on a thought summary keeps the whole part as one item. Items are sent only to the same
//! provider and model; for any other model they are dropped.
//!
//! Function calls without an `id` from the server get an invented `gemini_local_{n}` id. That id is
//! never sent back, so the server matches the result by name as it does without ids.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};

use super::calls::{PartialCall, check_count};
use super::http::{Auth, Call, Source, send};
use super::sse::Events;
use super::{
    Answer, ApiKey, Block, Cancel, Capabilities, Effort, Endpoint, MAX_ANSWER_BYTES, ModelError,
    ModelEvent, ModelInfo, Provider, ProviderItem, ProviderKind, Request, Result, Role, StopReason,
    ToolCall, ToolResult, Turn, Usage,
};

/// Gemini's inline video limit; larger videos must be uploaded through the File API, which this
/// adapter does not use.
const INLINE_VIDEO_LIMIT: usize = 100 * 1024 * 1024;
/// Prefix of the ids the adapter invents for function calls the server did not number.
const INVENTED_ID: &str = "gemini_local_";
/// The most pages of models read before giving up.
const MAX_MODEL_PAGES: usize = 50;

/// The Gemini API base address, version included.
pub const GEMINI_ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta";

/// Gemini, through the key the user gave.
pub struct Gemini {
    endpoint: Endpoint,
    key: ApiKey,
}

impl Gemini {
    #[must_use]
    pub fn new(endpoint: Endpoint, key: ApiKey) -> Gemini {
        Gemini { endpoint, key }
    }

    fn auth(&self) -> Auth<'_> {
        Auth::Header("x-goog-api-key", &self.key)
    }

    /// The request body. Built the same way every turn, so a longer conversation starts with the
    /// same bytes as a shorter one.
    fn body(&self, request: &Request) -> Result<Vec<u8>> {
        let mut contents = Vec::with_capacity(request.turns.len());
        for turn in &request.turns {
            contents.push(content(turn, request)?);
        }
        let system = (!request.system.is_empty()).then(|| Instruction {
            parts: vec![OutPart::text(&request.system)],
        });
        let tools = (!request.tools.is_empty()).then(|| {
            vec![Tools {
                function_declarations: request
                    .tools
                    .iter()
                    .map(|tool| Declaration {
                        name: &tool.name,
                        description: &tool.description,
                        parameters_json_schema: &tool.parameters,
                    })
                    .collect(),
            }]
        });
        let thinking = request
            .effort
            .and_then(|effort| effort.fit(&request.capabilities.efforts))
            .map(|effort| Thinking {
                thinking_level: level(effort),
                include_thoughts: true,
            });
        let body = Body {
            system_instruction: system,
            contents,
            tools,
            generation_config: GenerationConfig {
                max_output_tokens: request.max_output,
                thinking_config: thinking,
            },
        };
        serde_json::to_vec(&body).map_err(|_| ModelError::Protocol("the request is not JSON"))
    }
}

/// The name of an effort in the API. A model is only asked for a level in its [`efforts`].
fn level(effort: Effort) -> &'static str {
    match effort {
        Effort::Low => "LOW",
        Effort::Medium => "MEDIUM",
        Effort::High => "HIGH",
        Effort::Max => "XHIGH",
    }
}

/// The levels a thinking model offers, from the table in Google's thinking guide. The model list
/// does not carry them, and a level the model lacks is an error, so a model that is not named here
/// gets the three that nearly all share.
fn efforts(id: &str) -> Vec<Effort> {
    use Effort::{High, Low, Max, Medium};
    let is = |family: &str| id.starts_with(family);
    if is("gemini-4-neon") || is("gemini-4-hydrogen") || is("gemini-helium") {
        vec![Low, Medium, High, Max]
    } else if is("gemini-3-pro") {
        vec![Low, High]
    } else {
        vec![Low, Medium, High]
    }
}

/// The content of one turn: `user` or `model`, with its parts in order.
fn content<'a>(turn: &'a Turn, request: &'a Request) -> Result<Content<'a>> {
    let mut parts: Vec<OutPart<'a>> = Vec::with_capacity(turn.blocks.len());
    for block in &turn.blocks {
        match block {
            Block::Text(text) => parts.push(OutPart::text(text)),
            Block::Image(media) | Block::Video(media) => {
                if matches!(block, Block::Video(_)) && media.data.len() > INLINE_VIDEO_LIMIT {
                    return Err(ModelError::TooLarge("a video"));
                }
                parts.push(OutPart::inline(&media.mime, media.base64()));
            }
            Block::ToolCall(call) => parts.push(OutPart::call(call)),
            Block::ToolResult(result) => parts.push(OutPart::result(result)?),
            Block::Provider(item) => replay(&mut parts, item, request),
        }
    }
    let role = match turn.role {
        Role::User => "user",
        Role::Assistant => "model",
    };
    Ok(Content { role, parts })
}

/// Writes an opaque item back where it came from, or drops it if it belongs to another model.
fn replay<'a>(parts: &mut Vec<OutPart<'a>>, item: &'a ProviderItem, request: &Request) {
    if item.provider != ProviderKind::Gemini || item.model != request.model {
        return;
    }
    // A signature is a JSON string; a whole part is a JSON object.
    if item.json.get().starts_with('"') {
        if let Some(OutPart::Built(last)) = parts.last_mut()
            && last.signature.is_none()
            && (last.text.is_some() || last.function_call.is_some())
        {
            last.signature = Some(&*item.json);
            return;
        }
        parts.push(OutPart::signature_only(&item.json));
    } else {
        parts.push(OutPart::raw(&item.json));
    }
}

#[derive(Serialize)]
struct Body<'a> {
    #[serde(rename = "systemInstruction", skip_serializing_if = "Option::is_none")]
    system_instruction: Option<Instruction<'a>>,
    contents: Vec<Content<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<Tools<'a>>>,
    #[serde(rename = "generationConfig")]
    generation_config: GenerationConfig<'a>,
}

#[derive(Serialize)]
struct Instruction<'a> {
    parts: Vec<OutPart<'a>>,
}

#[derive(Serialize)]
struct Content<'a> {
    role: &'static str,
    parts: Vec<OutPart<'a>>,
}

#[derive(Serialize)]
struct Tools<'a> {
    #[serde(rename = "functionDeclarations")]
    function_declarations: Vec<Declaration<'a>>,
}

#[derive(Serialize)]
struct Declaration<'a> {
    name: &'a str,
    description: &'a str,
    #[serde(rename = "parametersJsonSchema")]
    parameters_json_schema: &'a Value,
}

#[derive(Serialize)]
struct GenerationConfig<'a> {
    #[serde(rename = "maxOutputTokens")]
    max_output_tokens: u32,
    #[serde(rename = "thinkingConfig", skip_serializing_if = "Option::is_none")]
    thinking_config: Option<Thinking<'a>>,
}

#[derive(Serialize)]
struct Thinking<'a> {
    #[serde(rename = "thinkingLevel")]
    thinking_level: &'a str,
    #[serde(rename = "includeThoughts")]
    include_thoughts: bool,
}

/// One part as it goes out. A raw part is sent unchanged.
#[derive(Serialize)]
#[serde(untagged)]
enum OutPart<'a> {
    Built(Box<Built<'a>>),
    Raw(&'a RawValue),
}

#[derive(Serialize, Default)]
struct Built<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
    #[serde(rename = "inlineData", skip_serializing_if = "Option::is_none")]
    inline_data: Option<Inline>,
    #[serde(rename = "functionCall", skip_serializing_if = "Option::is_none")]
    function_call: Option<FunctionCall<'a>>,
    #[serde(rename = "functionResponse", skip_serializing_if = "Option::is_none")]
    function_response: Option<FunctionResponse<'a>>,
    #[serde(rename = "thoughtSignature", skip_serializing_if = "Option::is_none")]
    signature: Option<&'a RawValue>,
}

impl<'a> OutPart<'a> {
    fn text(text: &'a str) -> OutPart<'a> {
        OutPart::Built(Box::new(Built {
            text: Some(text),
            ..Built::default()
        }))
    }

    fn inline(mime: &str, data: String) -> OutPart<'a> {
        OutPart::Built(Box::new(Built {
            inline_data: Some(Inline {
                mime_type: mime.to_owned(),
                data,
                display_name: None,
            }),
            ..Built::default()
        }))
    }

    fn call(call: &'a ToolCall) -> OutPart<'a> {
        OutPart::Built(Box::new(Built {
            function_call: Some(FunctionCall {
                id: wire_id(&call.id),
                name: &call.name,
                args: &call.arguments,
            }),
            ..Built::default()
        }))
    }

    fn result(result: &'a ToolResult) -> Result<OutPart<'a>> {
        let mut images = Vec::new();
        let mut words = String::new();
        for block in &result.content {
            match block {
                Block::Text(text) => {
                    if !words.is_empty() {
                        words.push('\n');
                    }
                    words.push_str(text);
                }
                Block::Image(media) => images.push(Inline {
                    mime_type: media.mime.clone(),
                    data: media.base64(),
                    display_name: Some(format!("result_{}", images.len())),
                }),
                _ => return Err(ModelError::BadRequest),
            }
        }
        let mut response = serde_json::Map::new();
        response.insert(
            if result.is_error { "error" } else { "output" }.to_owned(),
            Value::String(words),
        );
        if !images.is_empty() {
            let refs = (0..images.len())
                .map(|n| json!({ "$ref": format!("result_{n}") }))
                .collect();
            response.insert("images".to_owned(), Value::Array(refs));
        }
        Ok(OutPart::Built(Box::new(Built {
            function_response: Some(FunctionResponse {
                id: wire_id(&result.call_id),
                name: &result.name,
                response: Value::Object(response),
                parts: images
                    .into_iter()
                    .map(|inline| FunctionResponsePart {
                        inline_data: inline,
                    })
                    .collect(),
            }),
            ..Built::default()
        })))
    }

    fn signature_only(signature: &'a RawValue) -> OutPart<'a> {
        OutPart::Built(Box::new(Built {
            signature: Some(signature),
            ..Built::default()
        }))
    }

    fn raw(part: &'a RawValue) -> OutPart<'a> {
        OutPart::Raw(part)
    }
}

/// The id to send, or nothing for an id the adapter invented.
fn wire_id(id: &str) -> Option<&str> {
    (!id.starts_with(INVENTED_ID)).then_some(id)
}

#[derive(Serialize)]
struct Inline {
    #[serde(rename = "mimeType")]
    mime_type: String,
    data: String,
    #[serde(rename = "displayName", skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
}

#[derive(Serialize)]
struct FunctionCall<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'a str>,
    name: &'a str,
    args: &'a Value,
}

#[derive(Serialize)]
struct FunctionResponse<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'a str>,
    name: &'a str,
    response: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    parts: Vec<FunctionResponsePart>,
}

#[derive(Serialize)]
struct FunctionResponsePart {
    #[serde(rename = "inlineData")]
    inline_data: Inline,
}

/// One streamed chunk, with its parts kept as they arrived.
#[derive(Deserialize)]
struct Chunk {
    #[serde(default)]
    candidates: Vec<Candidate>,
    #[serde(rename = "usageMetadata")]
    usage: Option<UsageMetadata>,
    #[serde(rename = "promptFeedback")]
    prompt_feedback: Option<PromptFeedback>,
    error: Option<Value>,
}

#[derive(Deserialize)]
struct Candidate {
    content: Option<ContentIn>,
    #[serde(rename = "finishReason")]
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct ContentIn {
    #[serde(default)]
    parts: Vec<Box<RawValue>>,
}

/// The fields of a part this adapter reads. The raw bytes are kept separately.
#[derive(Deserialize)]
struct PartIn {
    text: Option<String>,
    thought: Option<bool>,
    #[serde(rename = "thoughtSignature")]
    signature: Option<Box<RawValue>>,
    #[serde(rename = "functionCall")]
    function_call: Option<CallIn>,
}

#[derive(Deserialize)]
struct CallIn {
    id: Option<String>,
    name: Option<String>,
    args: Option<Value>,
}

#[derive(Deserialize)]
struct UsageMetadata {
    #[serde(rename = "promptTokenCount", default)]
    prompt: u64,
    #[serde(rename = "candidatesTokenCount", default)]
    candidates: u64,
    #[serde(rename = "thoughtsTokenCount", default)]
    thoughts: u64,
    #[serde(rename = "cachedContentTokenCount", default)]
    cached: u64,
}

#[derive(Deserialize)]
struct PromptFeedback {
    #[serde(rename = "blockReason")]
    block_reason: Option<String>,
}

/// What one streamed answer has built so far, in order.
enum Piece {
    Text(String),
    Call(ToolCall),
    /// A signature, kept as its JSON string, for the piece before it.
    Signature(Box<RawValue>),
    /// A thought summary that carries a signature: the whole part, kept.
    Whole(Box<RawValue>),
}

#[derive(Default)]
struct Assembly {
    pieces: Vec<Piece>,
    /// Calls seen so far, to number invented ids.
    calls: usize,
    finish: Option<String>,
    blocked: bool,
    usage: Option<UsageMetadata>,
}

impl Assembly {
    fn take(&mut self, chunk: Chunk, on_event: &mut dyn FnMut(ModelEvent)) -> Result<()> {
        if let Some(error) = &chunk.error {
            let status = error
                .get("code")
                .and_then(Value::as_u64)
                .and_then(|code| u16::try_from(code).ok())
                .unwrap_or(500);
            return Err(explain(status, &json!({ "error": error }))
                .unwrap_or_else(|| ModelError::from_status(status, None)));
        }
        if let Some(usage) = chunk.usage {
            self.usage = Some(usage);
        }
        if chunk
            .prompt_feedback
            .and_then(|feedback| feedback.block_reason)
            .is_some()
        {
            self.blocked = true;
        }
        let Some(candidate) = chunk.candidates.into_iter().next() else {
            return Ok(());
        };
        if let Some(reason) = candidate.finish_reason {
            self.finish = Some(reason);
        }
        let Some(content) = candidate.content else {
            return Ok(());
        };
        for raw in content.parts {
            let part: PartIn = serde_json::from_str(raw.get())
                .map_err(|_| ModelError::Protocol("a part is not JSON"))?;
            self.part(raw, part, on_event)?;
        }
        Ok(())
    }

    fn part(
        &mut self,
        raw: Box<RawValue>,
        part: PartIn,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Result<()> {
        if part.thought == Some(true) {
            if let Some(text) = part.text.filter(|text| !text.is_empty()) {
                on_event(ModelEvent::Thought(text));
            }
            if part.signature.is_some() {
                self.pieces.push(Piece::Whole(raw));
            }
            return Ok(());
        }
        if let Some(call) = part.function_call {
            let name = call.name.unwrap_or_default();
            if name.is_empty() {
                return Err(ModelError::Protocol("a tool call has no name"));
            }
            check_count(self.calls + 1)?;
            self.calls += 1;
            let id = call
                .id
                .filter(|id| !id.is_empty())
                .unwrap_or_else(|| format!("{INVENTED_ID}{}", self.calls - 1));
            on_event(ModelEvent::ToolCallStarted {
                id: id.clone(),
                name: name.clone(),
            });
            let mut partial = PartialCall {
                id,
                name,
                arguments: String::new(),
            };
            match call.args {
                None | Some(Value::Null) => {}
                Some(Value::String(text)) => partial.push_arguments(&text)?,
                Some(object) => partial.push_arguments(&object.to_string())?,
            }
            self.pieces.push(Piece::Call(partial.finish()?));
        }
        if let Some(text) = part.text.filter(|text| !text.is_empty()) {
            on_event(ModelEvent::Text(text.clone()));
            match self.pieces.last_mut() {
                Some(Piece::Text(open)) => open.push_str(&text),
                _ => self.pieces.push(Piece::Text(text)),
            }
        }
        if let Some(signature) = part.signature {
            self.pieces.push(Piece::Signature(signature));
        }
        Ok(())
    }

    fn finish(self, model: &str) -> Result<Answer> {
        if self.blocked {
            return Err(ModelError::Refused);
        }
        let reason = self.finish.ok_or(ModelError::Interrupted)?;
        if refused(&reason) {
            return Err(ModelError::Refused);
        }
        if reason == "MALFORMED_FUNCTION_CALL" {
            return Err(ModelError::Protocol(
                "the model wrote a malformed tool call",
            ));
        }
        let called = self
            .pieces
            .iter()
            .any(|piece| matches!(piece, Piece::Call(_)));
        let mut blocks: Vec<Block> = Vec::new();
        for piece in self.pieces {
            match piece {
                Piece::Text(text) => blocks.push(Block::Text(text)),
                Piece::Call(call) => blocks.push(Block::ToolCall(call)),
                Piece::Signature(signature) | Piece::Whole(signature) => {
                    blocks.push(item(model, signature));
                }
            }
        }
        let says_nothing = blocks.iter().all(|b| matches!(b, Block::Provider(_)));
        let stop = match reason.as_str() {
            "MAX_TOKENS" => StopReason::Length,
            _ if called => StopReason::ToolCalls,
            _ => StopReason::End,
        };
        if says_nothing && stop == StopReason::End {
            return Err(ModelError::Empty);
        }
        let usage = match self.usage {
            Some(usage) => Usage {
                input: usage.prompt,
                cached_input: usage.cached,
                cache_write: 0,
                output: usage.candidates + usage.thoughts,
            },
            None => Usage::default(),
        };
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

fn item(model: &str, json: Box<RawValue>) -> Block {
    Block::Provider(ProviderItem {
        provider: ProviderKind::Gemini,
        model: model.to_owned(),
        json,
    })
}

/// Finish reasons that mean the model did not answer because of its content policy.
fn refused(reason: &str) -> bool {
    matches!(
        reason,
        "SAFETY"
            | "RECITATION"
            | "BLOCKLIST"
            | "PROHIBITED_CONTENT"
            | "SPII"
            | "IMAGE_SAFETY"
            | "IMAGE_PROHIBITED_CONTENT"
    )
}

/// What the error body of Gemini means. Only its status, code and a few known words are read, and
/// none of it is passed on.
fn explain(status: u16, body: &Value) -> Option<ModelError> {
    let error = body.get("error")?;
    let field = |name| error.get(name).and_then(Value::as_str).unwrap_or_default();
    let message = field("message").to_ascii_lowercase();
    match field("status") {
        "RESOURCE_EXHAUSTED" => {
            return Some(ModelError::RateLimited {
                retry_after: retry_delay(error),
            });
        }
        "UNAVAILABLE" => return Some(ModelError::Overloaded),
        "NOT_FOUND" => return Some(ModelError::UnknownModel),
        "PERMISSION_DENIED" | "UNAUTHENTICATED" => return Some(ModelError::BadKey),
        _ => {}
    }
    if message.contains("api key") {
        return Some(ModelError::BadKey);
    }
    let too_long = [
        "exceeds the maximum number of tokens",
        "input token count",
        "context length",
    ];
    if (status == 400 || status == 413) && too_long.iter().any(|words| message.contains(words)) {
        return Some(ModelError::ContextTooLong);
    }
    None
}

/// The wait the server asks for, from a `RetryInfo` detail such as `"retryDelay": "30s"`.
/// [INFERENCE] The `google.rpc.RetryInfo` shape is the standard one; confirm with a real key.
fn retry_delay(error: &Value) -> Option<Duration> {
    let details = error.get("details")?.as_array()?;
    details.iter().find_map(|detail| {
        let seconds = detail.get("retryDelay")?.as_str()?.strip_suffix('s')?;
        let seconds: f64 = seconds.parse().ok()?;
        (seconds.is_finite() && seconds >= 0.0).then(|| Duration::from_secs_f64(seconds))
    })
}

impl Provider for Gemini {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gemini
    }

    fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Result<Answer> {
        let body = self.body(request)?;
        let path = format!(
            "/models/{}:streamGenerateContent?alt=sse",
            model_name(&request.model)?
        );
        let call = Call {
            endpoint: &self.endpoint,
            path: &path,
            auth: self.auth(),
            headers: &[("accept", "text/event-stream")],
            body: Some(body),
        };
        let reply = send(call, cancel, explain)?;
        read(reply, &request.model, on_event)
    }

    fn models(&self, cancel: &Cancel) -> Result<Vec<ModelInfo>> {
        let mut models = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..MAX_MODEL_PAGES {
            let path = match &token {
                Some(token) => format!("/models?pageToken={token}"),
                None => "/models".to_owned(),
            };
            let call = Call {
                endpoint: &self.endpoint,
                path: &path,
                auth: self.auth(),
                headers: &[],
                body: None,
            };
            let page = send(call, cancel, explain)?.json()?;
            if let Some(list) = page.get("models").and_then(Value::as_array) {
                models.extend(list.iter().filter_map(model_info));
            }
            token = match page
                .get("nextPageToken")
                .and_then(Value::as_str)
                .filter(|token| !token.is_empty())
            {
                Some(token) => {
                    check_token(token)?;
                    Some(token.to_owned())
                }
                None => return Ok(models),
            };
        }
        Err(ModelError::TooLarge("the list of models"))
    }
}

/// A model name as the path takes it, checked so it cannot change the path.
fn model_name(model: &str) -> Result<&str> {
    let ok = !model.is_empty()
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if ok {
        Ok(model)
    } else {
        Err(ModelError::BadRequest)
    }
}

/// A page token from the server, checked so it cannot change the path.
fn check_token(token: &str) -> Result<()> {
    let ok = token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~'));
    if ok {
        Ok(())
    } else {
        Err(ModelError::Protocol("a page token is not usable"))
    }
}

/// Reads the streamed answer. Each event is one JSON chunk; the answer is complete when a chunk
/// carries a finish reason.
fn read(source: impl Source, model: &str, on_event: &mut dyn FnMut(ModelEvent)) -> Result<Answer> {
    let mut events = Events::new(source);
    let mut assembly = Assembly::default();
    let mut read_bytes: u64 = 0;
    while let Some(event) = events.next()? {
        read_bytes += event.data.len() as u64;
        if read_bytes > MAX_ANSWER_BYTES {
            return Err(ModelError::TooLarge("the answer"));
        }
        let chunk: Chunk = serde_json::from_str(&event.data)
            .map_err(|_| ModelError::Protocol("an event is not JSON"))?;
        assembly.take(chunk, on_event)?;
    }
    assembly.finish(model)
}

fn model_info(model: &Value) -> Option<ModelInfo> {
    let methods = model.get("supportedGenerationMethods")?.as_array()?;
    if !methods.iter().any(|m| m == "generateContent") {
        return None;
    }
    let id = model
        .get("name")?
        .as_str()?
        .strip_prefix("models/")?
        .to_owned();
    let number = |name: &str| {
        model
            .get(name)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
    };
    // [INFERENCE] The list does not say which inputs a model takes. Every `gemini-` text model is
    // given the benefit of the doubt; confirm with a real key.
    let gemini = id.starts_with("gemini-");
    let thinking = model
        .get("thinking")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut capabilities = Capabilities {
        tools: gemini,
        images: gemini,
        images_in_results: gemini,
        video: gemini,
        context: number("inputTokenLimit"),
        output: number("outputTokenLimit"),
        efforts: Vec::new(),
    };
    if thinking {
        capabilities.efforts = efforts(&id);
    }
    let name = model
        .get("displayName")
        .and_then(Value::as_str)
        .unwrap_or(&id);
    Some(ModelInfo {
        name: name.to_owned(),
        id,
        capabilities,
    })
}

#[cfg(test)]
#[path = "gemini_tests.rs"]
mod tests;
