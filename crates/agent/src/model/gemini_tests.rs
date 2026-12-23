use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::super::testing::{Script, Server, collect, request};
use super::super::{MAX_TOOL_CALLS, Media, ToolCall, ToolResult, ToolSpec};
use super::*;

const SECRET: &str = "SECRET-IN-BODY";

const TEXT_A: &str =
    r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"Schön 🎬 "}]}}]}"#;
const TEXT_B: &str = r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"日本語"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":12,"candidatesTokenCount":5,"cachedContentTokenCount":8,"totalTokenCount":17}}"#;
const PARALLEL: &str = r#"{"candidates":[{"content":{"role":"model","parts":[{"functionCall":{"id":"call-a","name":"look","args":{"clip":1}},"thoughtSignature":"SIG-A"},{"functionCall":{"id":"call-b","name":"cut","args":{"at":2}}}]},"finishReason":"STOP"}]}"#;
const BROKEN_ARGUMENTS: &str = r#"{"candidates":[{"content":{"role":"model","parts":[{"functionCall":{"id":"call-a","name":"look","args":"{\"clip\":"}}]},"finishReason":"STOP"}]}"#;
const THOUGHT: &str = r#"{"candidates":[{"content":{"role":"model","parts":[{"thought":true,"text":"plan it","thoughtSignature":"SIG-W"}]}}]}"#;
const ANSWER: &str = r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"Answer.","thoughtSignature":"SIG-T"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":3,"candidatesTokenCount":2,"thoughtsTokenCount":7}}"#;
const NO_ID: &str = r#"{"candidates":[{"content":{"role":"model","parts":[{"functionCall":{"name":"look","args":{}}}]},"finishReason":"STOP"}]}"#;
const EMPTY: &str =
    r#"{"candidates":[{"content":{"role":"model","parts":[]},"finishReason":"STOP"}]}"#;
const SAFETY: &str = r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"Partial "}]},"finishReason":"SAFETY"}]}"#;
const BLOCKED: &str = r#"{"promptFeedback":{"blockReason":"SAFETY"}}"#;
const LENGTH: &str = r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"Partial answer"}]},"finishReason":"MAX_TOKENS"}]}"#;
const MALFORMED: &str = r#"{"candidates":[{"content":{"role":"model","parts":[]},"finishReason":"MALFORMED_FUNCTION_CALL"}]}"#;
const OVERLOADED: &str = r#"{"error":{"code":503,"message":"The model is overloaded. SECRET-IN-BODY","status":"UNAVAILABLE"}}"#;
const UNKNOWN_FIELDS: &str = r#"{"futureField":{"x":1},"candidates":[{"content":{"role":"model","parts":[{"text":"ok","novel":true}]},"finishReason":"STOP","safetyRatings":[]}],"usageMetadata":{"promptTokenCount":1,"candidatesTokenCount":1,"toolUsePromptTokenCount":0}}"#;

fn provider(server: &Server) -> Gemini {
    Gemini::new(server.endpoint(), ApiKey::new("sk-test").unwrap())
}

fn run(events: &[&str]) -> (Result<Answer>, Vec<ModelEvent>) {
    let server = Server::start(vec![Script::events_in_pieces(events, 4096)]);
    collect(&provider(&server), &request("hi"))
}

fn answer_text(answer: &Answer) -> String {
    answer
        .turn
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn picture() -> Block {
    Block::Image(Media {
        mime: "image/png".to_owned(),
        data: Arc::from(&b"abc"[..]),
    })
}

/// An answer with a thought summary, a signed text part and usage with thinking tokens.
fn reasoned_answer() -> (Answer, Vec<ModelEvent>) {
    let (answer, seen) = run(&[THOUGHT, ANSWER]);
    (answer.unwrap(), seen)
}

/// The body of a follow-up request whose history holds `blocks` from an earlier answer.
fn body_after(blocks: Vec<Block>, model: &str) -> String {
    let server = Server::start(vec![Script::events_in_pieces(&[TEXT_B], 4096)]);
    let mut req = request("hi");
    req.model = model.to_owned();
    req.turns = vec![
        Turn::user("hi"),
        Turn {
            role: Role::Assistant,
            blocks,
        },
        Turn::user("again"),
    ];
    collect(&provider(&server), &req).0.unwrap();
    server.requests().remove(0).body
}

#[test]
fn text_arrives_whole_however_the_bytes_are_cut() {
    for size in [1, 2, 3, 7, 4096] {
        let server = Server::start(vec![Script::events_in_pieces(&[TEXT_A, TEXT_B], size)]);
        let (result, seen) = collect(&provider(&server), &request("hi"));
        let answer = result.unwrap();
        assert_eq!(answer_text(&answer), "Schön 🎬 日本語", "piece size {size}");
        assert_eq!(answer.stop, StopReason::End);
        assert_eq!(
            seen,
            vec![
                ModelEvent::Text("Schön 🎬 ".to_owned()),
                ModelEvent::Text("日本語".to_owned()),
            ]
        );
    }
}

#[test]
fn usage_counts_cached_input_inside_input() {
    let answer = run(&[TEXT_B]).0.unwrap();
    assert_eq!(
        answer.usage,
        Usage {
            input: 12,
            cached_input: 8,
            cache_write: 0,
            output: 5,
        }
    );
}

#[test]
fn usage_counts_thinking_inside_output() {
    let (answer, _) = reasoned_answer();
    assert_eq!(answer.usage.input, 3);
    assert_eq!(answer.usage.output, 9);
}

#[test]
fn thought_summary_is_streamed_as_a_thought() {
    let (_, seen) = reasoned_answer();
    assert!(seen.contains(&ModelEvent::Thought("plan it".to_owned())));
}

#[test]
fn parallel_calls_keep_their_order_and_the_signature_between_them() {
    let answer = run(&[PARALLEL]).0.unwrap();
    let calls: Vec<(&str, &str)> = answer
        .tool_calls()
        .map(|call| (call.id.as_str(), call.name.as_str()))
        .collect();
    assert_eq!(calls, [("call-a", "look"), ("call-b", "cut")]);
    assert_eq!(answer.stop, StopReason::ToolCalls);
    assert!(matches!(
        answer.turn.blocks.as_slice(),
        [Block::ToolCall(_), Block::Provider(_), Block::ToolCall(_)]
    ));
}

#[test]
fn broken_argument_text_is_kept_for_the_caller() {
    let answer = run(&[BROKEN_ARGUMENTS]).0.unwrap();
    let call = answer.tool_calls().next().unwrap();
    let values: Vec<&Value> = call.arguments.as_object().unwrap().values().collect();
    assert_eq!(values, [&json!("{\"clip\":")]);
}

#[test]
fn invented_call_ids_are_not_sent_back() {
    let (answer, _) = run(&[NO_ID]);
    let answer = answer.unwrap();
    assert!(
        answer
            .tool_calls()
            .next()
            .unwrap()
            .id
            .starts_with("gemini_local_")
    );
    let body = body_after(answer.turn.blocks, "test-model");
    assert!(body.contains(r#"{"functionCall":{"name":"look","args":{}}}"#));
}

#[test]
fn reasoning_is_sent_back_byte_for_byte_to_the_same_model() {
    let (answer, _) = reasoned_answer();
    let body = body_after(answer.turn.blocks, "test-model");
    assert!(body.contains(r#"{"thought":true,"text":"plan it","thoughtSignature":"SIG-W"}"#));
    assert!(body.contains(r#"{"text":"Answer.","thoughtSignature":"SIG-T"}"#));
}

#[test]
fn reasoning_is_dropped_for_another_model() {
    let (answer, _) = reasoned_answer();
    let body = body_after(answer.turn.blocks, "other-model");
    assert!(!body.contains("SIG-"));
    assert!(!body.contains("plan it"));
    assert!(body.contains(r#"{"text":"Answer."}"#));
}

#[test]
fn connection_broken_mid_event_is_interrupted() {
    let cut = r#"data: {"candidates":[{"content":{"role":"model","parts":[{"text":"hal"#;
    let server = Server::start(vec![Script::stream(&[cut]).and_break()]);
    let (result, _) = collect(&provider(&server), &request("hi"));
    assert_eq!(result.unwrap_err(), ModelError::Interrupted);
}

#[test]
fn stream_that_ends_without_its_final_event_is_interrupted() {
    let (result, _) = run(&[TEXT_A]);
    assert_eq!(result.unwrap_err(), ModelError::Interrupted);
}

#[test]
fn an_empty_answer_is_empty() {
    assert_eq!(run(&[EMPTY]).0.unwrap_err(), ModelError::Empty);
}

#[test]
fn a_safety_stop_is_refused() {
    assert_eq!(run(&[SAFETY]).0.unwrap_err(), ModelError::Refused);
}

#[test]
fn a_blocked_prompt_is_refused() {
    assert_eq!(run(&[BLOCKED]).0.unwrap_err(), ModelError::Refused);
}

#[test]
fn a_malformed_function_call_is_a_protocol_error() {
    assert!(matches!(
        run(&[MALFORMED]).0.unwrap_err(),
        ModelError::Protocol(_)
    ));
}

#[test]
fn a_stop_at_the_length_limit_keeps_the_text() {
    let answer = run(&[LENGTH]).0.unwrap();
    assert_eq!(answer.stop, StopReason::Length);
    assert_eq!(answer_text(&answer), "Partial answer");
}

#[test]
fn an_error_event_in_the_middle_of_a_stream_is_overloaded() {
    let (result, _) = run(&[TEXT_A, OVERLOADED]);
    let err = result.unwrap_err();
    assert_eq!(err, ModelError::Overloaded);
    assert!(!format!("{err}").contains(SECRET));
    assert!(!format!("{err:?}").contains(SECRET));
}

#[test]
fn http_errors_map_to_typed_errors_without_leaking_the_body() {
    let cases: [(u16, &str, ModelError); 7] = [
        (
            400,
            r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key. SECRET-IN-BODY","status":"INVALID_ARGUMENT"}}"#,
            ModelError::BadKey,
        ),
        (
            403,
            r#"{"error":{"code":403,"message":"Permission denied. SECRET-IN-BODY","status":"PERMISSION_DENIED"}}"#,
            ModelError::BadKey,
        ),
        (
            402,
            r#"{"error":{"code":402,"message":"The account has no credit. SECRET-IN-BODY","status":"FAILED_PRECONDITION"}}"#,
            ModelError::NoCredit,
        ),
        (
            429,
            r#"{"error":{"code":429,"message":"Quota exceeded. SECRET-IN-BODY","status":"RESOURCE_EXHAUSTED","details":[{"retryDelay":"7s"}]}}"#,
            ModelError::RateLimited {
                retry_after: Some(Duration::from_secs(7)),
            },
        ),
        (
            503,
            r#"{"error":{"code":503,"message":"Overloaded. SECRET-IN-BODY","status":"UNAVAILABLE"}}"#,
            ModelError::Overloaded,
        ),
        (
            404,
            r#"{"error":{"code":404,"message":"models/test-model is not found. SECRET-IN-BODY","status":"NOT_FOUND"}}"#,
            ModelError::UnknownModel,
        ),
        (
            400,
            r#"{"error":{"code":400,"message":"The input token count exceeds the maximum number of tokens allowed. SECRET-IN-BODY","status":"INVALID_ARGUMENT"}}"#,
            ModelError::ContextTooLong,
        ),
    ];
    for (status, body, expected) in cases {
        let server = Server::start(vec![Script::json(status, body)]);
        let err = collect(&provider(&server), &request("hi")).0.unwrap_err();
        assert_eq!(err, expected, "status {status}");
        assert!(!format!("{err}").contains(SECRET), "status {status}");
        assert!(!format!("{err:?}").contains(SECRET), "status {status}");
    }
}

#[test]
fn too_many_tool_calls_in_one_answer_are_refused() {
    let parts: Vec<Value> = (0..=MAX_TOOL_CALLS)
        .map(|n| json!({ "functionCall": { "id": format!("call-{n}"), "name": "look", "args": {} } }))
        .collect();
    let chunk = json!({
        "candidates": [{ "content": { "role": "model", "parts": parts }, "finishReason": "STOP" }]
    })
    .to_string();
    assert_eq!(
        run(&[chunk.as_str()]).0.unwrap_err(),
        ModelError::TooLarge("the number of tool calls")
    );
}

#[test]
fn unknown_events_and_fields_are_ignored() {
    assert_eq!(answer_text(&run(&[UNKNOWN_FIELDS]).0.unwrap()), "ok");
}

#[test]
fn full_request_body_matches_the_wire_format() {
    let server = Server::start(vec![Script::events_in_pieces(&[TEXT_B], 4096)]);
    let mut req = request("look at this");
    req.capabilities = Capabilities {
        efforts: vec![Effort::Low, Effort::High],
        ..Capabilities::default()
    };
    req.effort = Some(Effort::High);
    req.turns = vec![
        Turn {
            role: Role::User,
            blocks: vec![Block::Text("look at this".to_owned()), picture()],
        },
        Turn {
            role: Role::Assistant,
            blocks: vec![Block::ToolCall(ToolCall {
                id: "call-1".to_owned(),
                name: "look".to_owned(),
                arguments: json!({ "clip": 1 }),
            })],
        },
        Turn {
            role: Role::User,
            blocks: vec![Block::ToolResult(ToolResult {
                call_id: "call-1".to_owned(),
                name: "look".to_owned(),
                content: vec![Block::Text("done".to_owned()), picture()],
                is_error: false,
            })],
        },
    ];
    req.tools = vec![ToolSpec {
        name: "look".to_owned(),
        description: "Look at a clip.".to_owned(),
        parameters: json!({ "type": "object", "properties": { "clip": { "type": "integer" } } }),
    }];
    collect(&provider(&server), &req).0.unwrap();

    let requests = server.requests();
    assert_eq!(requests[0].header("x-goog-api-key"), Some("sk-test"));
    assert_eq!(
        requests[0].json(),
        json!({
            "systemInstruction": { "parts": [{ "text": "Be brief." }] },
            "contents": [
                {
                    "role": "user",
                    "parts": [
                        { "text": "look at this" },
                        { "inlineData": { "mimeType": "image/png", "data": "YWJj" } }
                    ]
                },
                {
                    "role": "model",
                    "parts": [{ "functionCall": { "id": "call-1", "name": "look", "args": { "clip": 1 } } }]
                },
                {
                    "role": "user",
                    "parts": [{
                        "functionResponse": {
                            "id": "call-1",
                            "name": "look",
                            "response": { "output": "done", "images": [{ "$ref": "result_0" }] },
                            "parts": [{ "inlineData": { "mimeType": "image/png", "data": "YWJj", "displayName": "result_0" } }]
                        }
                    }]
                }
            ],
            "tools": [{
                "functionDeclarations": [{
                    "name": "look",
                    "description": "Look at a clip.",
                    "parametersJsonSchema": { "type": "object", "properties": { "clip": { "type": "integer" } } }
                }]
            }],
            "generationConfig": {
                "maxOutputTokens": req.max_output,
                "thinkingConfig": { "thinkingLevel": "HIGH", "includeThoughts": true }
            }
        })
    );
}

#[test]
fn a_longer_conversation_starts_with_the_same_bytes() {
    let server = Server::start(vec![
        Script::events_in_pieces(&[TEXT_B], 4096),
        Script::events_in_pieces(&[TEXT_B], 4096),
    ]);
    let short = request("hi");
    collect(&provider(&server), &short).0.unwrap();

    let mut long = request("hi");
    long.turns.push(Turn {
        role: Role::Assistant,
        blocks: vec![Block::Text("Hello.".to_owned())],
    });
    long.turns.push(Turn::user("more"));
    collect(&provider(&server), &long).0.unwrap();

    let requests = server.requests();
    let (before, after) = (&requests[0].body, &requests[1].body);
    let cut = before.find("],\"generationConfig\"").unwrap();
    assert!(after.starts_with(&before[..cut]));
}

#[test]
fn model_list_follows_pages_and_keeps_only_generating_models() {
    let first = json!({
        "models": [
            {
                "name": "models/gemini-test-a",
                "displayName": "Test A",
                "supportedGenerationMethods": ["generateContent", "countTokens"],
                "thinking": true,
                "inputTokenLimit": 1000,
                "outputTokenLimit": 100
            },
            {
                "name": "models/text-embedding",
                "displayName": "Embed",
                "supportedGenerationMethods": ["embedContent"]
            }
        ],
        "nextPageToken": "pageTwo"
    })
    .to_string();
    let second = json!({
        "models": [{
            "name": "models/gemini-test-b",
            "supportedGenerationMethods": ["generateContent"]
        }]
    })
    .to_string();
    let server = Server::start(vec![Script::json(200, &first), Script::json(200, &second)]);

    let models = provider(&server).models(&Cancel::new()).unwrap();
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["gemini-test-a", "gemini-test-b"]);
    assert_eq!(models[0].name, "Test A");
    assert_eq!(models[0].capabilities.context, Some(1000));
    assert_eq!(models[0].capabilities.efforts.len(), 3);

    let requests = server.requests();
    assert!(!requests[0].head.contains("pageToken"));
    assert!(requests[1].head.contains("pageToken=pageTwo"));
}

#[test]
fn the_deepest_level_is_only_asked_of_models_that_have_it() {
    for (model, asked) in [
        ("gemini-4-neon", "XHIGH"),
        ("gemini-helium", "XHIGH"),
        ("gemini-4-carbon", "HIGH"),
        ("gemini-3-pro-preview", "HIGH"),
        ("gemini-of-tomorrow", "HIGH"),
    ] {
        assert_eq!(level(Effort::Max.fit(&efforts(model)).unwrap()), asked);
    }
    let medium = Effort::Medium.fit(&efforts("gemini-3-pro-preview"));
    assert_eq!(medium, Some(Effort::Low));
}
