use std::sync::Arc;

use serde_json::json;

use super::super::testing::{Script, Server, collect, request};
use super::super::{
    Block, Capabilities, Effort, Media, Request, Role, ToolCall, ToolResult, ToolSpec, Turn,
};
use super::*;

const COMPLETED: &str = r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":1,"output_tokens":1}}}"#;
const RAW_REASONING: &str =
    r#"{"type":"reasoning",  "id":"rs_1", "encrypted_content":"enc_1","summary":[]}"#;
const REASONING_DONE: &str = r#"{"type":"response.output_item.done","item":{"type":"reasoning",  "id":"rs_1", "encrypted_content":"enc_1","summary":[]}}"#;
const MESSAGE_OK_DONE: &str = r#"{"type":"response.output_item.done","item":{"type":"message","id":"msg_1","role":"assistant","status":"completed","content":[{"type":"output_text","text":"ok"}]}}"#;
const REFUSAL_DONE: &str = r#"{"type":"response.output_item.done","item":{"type":"message","id":"msg_1","role":"assistant","status":"completed","content":[{"type":"refusal","refusal":"no"}]}}"#;

fn provider(server: &Server) -> OpenAi {
    OpenAi::new(server.endpoint(), ApiKey::new("sk-secret").unwrap())
}

fn answer(events: &[&str]) -> (Result<Answer>, Vec<ModelEvent>) {
    let server = Server::start(vec![Script::events_in_pieces(events, 4096)]);
    collect(&provider(&server), &request("hi"))
}

fn text(answer: &Answer) -> String {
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

fn photo() -> Media {
    Media {
        mime: "image/jpeg".into(),
        data: Arc::from(vec![0xff_u8, 0xd8]),
    }
}

/// The body of a second request that replays the first answer, sent to `model`.
fn follow_up(events: &[&str], model: &str) -> String {
    let turn = answer(events).0.unwrap().turn;
    let server = Server::start(vec![Script::events_in_pieces(&[COMPLETED], 4096)]);
    let mut next = request("hi");
    next.model = model.into();
    next.turns = vec![Turn::user("hi"), turn, Turn::user("again")];
    let _ = collect(&provider(&server), &next);
    server.requests()[0].body.clone()
}

fn fails(status: u16, body: &str) -> ModelError {
    let server = Server::start(vec![Script::json(status, body)]);
    let (result, _) = collect(&provider(&server), &request("hi"));
    let error = result.unwrap_err();
    assert!(!format!("{error}").contains("sk-secret"));
    assert!(!format!("{error:?}").contains("sk-secret"));
    error
}

#[test]
fn text_streams_whole_however_the_bytes_are_cut() {
    let events = [
        r#"{"type":"response.created","sequence_number":1,"response":{"id":"resp_1"}}"#,
        r#"{"type":"response.output_text.delta","delta":"Schön 𠀋"}"#,
        r#"{"type":"response.output_text.delta","delta":" 日本"}"#,
        r#"{"type":"response.output_item.done","item":{"type":"message","id":"msg_1","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Schön 𠀋 日本"}]}}"#,
        r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":12,"input_tokens_details":{"cached_tokens":8},"output_tokens":5}}}"#,
    ];
    for size in [1, 2, 3, 7, 4096] {
        let server = Server::start(vec![Script::events_in_pieces(&events, size)]);
        let (result, seen) = collect(&provider(&server), &request("hi"));
        let result = result.unwrap();
        assert_eq!(text(&result), "Schön 𠀋 日本");
        assert_eq!(result.stop, StopReason::End);
        assert_eq!(
            result.usage,
            Usage {
                input: 12,
                cached_input: 8,
                cache_write: 0,
                output: 5
            }
        );
        assert_eq!(
            seen,
            [
                ModelEvent::Text("Schön 𠀋".into()),
                ModelEvent::Text(" 日本".into())
            ]
        );
    }
}

#[test]
fn parallel_calls_are_put_together_by_item() {
    let (result, seen) = answer(&[
        r#"{"type":"response.output_item.added","item":{"type":"function_call","id":"fc_1","call_id":"call_a","name":"look","arguments":""}}"#,
        r#"{"type":"response.output_item.added","item":{"type":"function_call","id":"fc_2","call_id":"call_b","name":"cut","arguments":""}}"#,
        r#"{"type":"response.function_call_arguments.delta","item_id":"fc_1","delta":"{\"clip\":"}"#,
        r#"{"type":"response.function_call_arguments.delta","item_id":"fc_2","delta":"{\"at\":"}"#,
        r#"{"type":"response.function_call_arguments.delta","item_id":"fc_1","delta":"1}"}"#,
        r#"{"type":"response.function_call_arguments.delta","item_id":"fc_2","delta":"2}"}"#,
        r#"{"type":"response.output_item.done","item":{"type":"function_call","id":"fc_1","call_id":"call_a","name":"look","arguments":"{\"clip\":1}"}}"#,
        r#"{"type":"response.output_item.done","item":{"type":"function_call","id":"fc_2","call_id":"call_b","name":"cut","arguments":"{\"at\":2}"}}"#,
        COMPLETED,
    ]);
    let result = result.unwrap();
    assert_eq!(result.stop, StopReason::ToolCalls);
    let calls: Vec<ToolCall> = result.tool_calls().cloned().collect();
    assert_eq!(
        calls,
        [
            ToolCall {
                id: "call_a".into(),
                name: "look".into(),
                arguments: json!({"clip": 1}),
            },
            ToolCall {
                id: "call_b".into(),
                name: "cut".into(),
                arguments: json!({"at": 2}),
            },
        ]
    );
    assert_eq!(
        seen,
        [
            ModelEvent::ToolCallStarted {
                id: "call_a".into(),
                name: "look".into()
            },
            ModelEvent::ToolCallStarted {
                id: "call_b".into(),
                name: "cut".into()
            },
        ]
    );
}

#[test]
fn broken_arguments_are_kept_as_text_not_an_error() {
    let (result, _) = answer(&[
        r#"{"type":"response.output_item.done","item":{"type":"function_call","id":"fc_1","call_id":"call_a","name":"weather","arguments":"{\"city\":"}}"#,
        COMPLETED,
    ]);
    let result = result.unwrap();
    assert_eq!(
        result.tool_calls().next().unwrap().arguments,
        json!({"invalid_json": "{\"city\":"})
    );
}

#[test]
fn reasoning_comes_back_byte_for_byte_to_its_model_only() {
    let (result, _) = answer(&[REASONING_DONE, MESSAGE_OK_DONE, COMPLETED]);
    let result = result.unwrap();
    let raw: Vec<&str> = result
        .turn
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Provider(item) => Some(item.json.get()),
            _ => None,
        })
        .collect();
    assert_eq!(raw[0], RAW_REASONING);

    let same = follow_up(&[REASONING_DONE, MESSAGE_OK_DONE, COMPLETED], "test-model");
    assert!(same.contains(RAW_REASONING));

    let other = follow_up(&[REASONING_DONE, MESSAGE_OK_DONE, COMPLETED], "other-model");
    assert!(!other.contains("rs_1"));
    assert!(!other.contains("enc_1"));
    // Whether keys are sorted depends on what else is built into the program.
    let other: Value = serde_json::from_str(&other).unwrap();
    let words = json!({ "role": "assistant", "content": "ok" });
    assert!(other["input"].as_array().unwrap().contains(&words));
}

#[test]
fn a_replayed_message_is_not_sent_twice() {
    let events = [MESSAGE_OK_DONE, COMPLETED];
    let body = follow_up(&events, "test-model");
    assert_eq!(body.matches("\"ok\"").count(), 1);
}

#[test]
fn a_connection_broken_mid_answer_is_interrupted_with_the_text_so_far() {
    let part = format!(
        "data: {}\n\n",
        r#"{"type":"response.output_text.delta","delta":"half"}"#
    );
    let server = Server::start(vec![Script::stream(&[&part]).and_break()]);
    let (result, seen) = collect(&provider(&server), &request("hi"));
    assert_eq!(result.unwrap_err(), ModelError::Interrupted);
    assert_eq!(seen, [ModelEvent::Text("half".into())]);
}

#[test]
fn a_stream_without_its_final_event_is_interrupted() {
    let (result, seen) = answer(&[r#"{"type":"response.output_text.delta","delta":"half"}"#]);
    assert_eq!(result.unwrap_err(), ModelError::Interrupted);
    assert_eq!(seen, [ModelEvent::Text("half".into())]);
}

#[test]
fn empty_and_refused_answers_are_errors() {
    assert_eq!(answer(&[COMPLETED]).0.unwrap_err(), ModelError::Empty);
    assert_eq!(
        answer(&[REASONING_DONE, COMPLETED]).0.unwrap_err(),
        ModelError::Empty
    );
    assert_eq!(
        answer(&[REFUSAL_DONE, COMPLETED]).0.unwrap_err(),
        ModelError::Refused
    );
    let filtered = r#"{"type":"response.incomplete","response":{"status":"incomplete","incomplete_details":{"reason":"content_filter"}}}"#;
    assert_eq!(answer(&[filtered]).0.unwrap_err(), ModelError::Refused);
}

#[test]
fn an_answer_cut_off_by_length_is_kept() {
    let cut = r#"{"type":"response.output_item.done","item":{"type":"message","id":"msg_1","role":"assistant","status":"incomplete","content":[{"type":"output_text","text":"cut"}]}}"#;
    let limit = r#"{"type":"response.incomplete","response":{"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"usage":{"input_tokens":3,"output_tokens":16}}}"#;
    let result = answer(&[cut, limit]).0.unwrap();
    assert_eq!(result.stop, StopReason::Length);
    assert_eq!(text(&result), "cut");
}

#[test]
fn an_error_in_the_middle_of_a_stream_keeps_the_text_and_hides_the_secret() {
    let half = r#"{"type":"response.output_text.delta","delta":"half"}"#;
    let cases = [
        ("invalid_api_key", ModelError::BadKey),
        ("insufficient_quota", ModelError::NoCredit),
        ("context_length_exceeded", ModelError::ContextTooLong),
        ("server_error", ModelError::Overloaded),
    ];
    for (code, expected) in cases {
        let error = format!(
            r#"{{"type":"error","code":"{code}","message":"key sk-secret echoed","param":null,"sequence_number":2}}"#
        );
        let (result, seen) = answer(&[half, error.as_str()]);
        let result = result.unwrap_err();
        assert_eq!(result, expected);
        assert!(!format!("{result}").contains("sk-secret"));
        assert!(!format!("{result:?}").contains("sk-secret"));
        assert_eq!(seen, [ModelEvent::Text("half".into())]);
    }
}

#[test]
fn a_failed_response_is_read_like_an_error_event() {
    let failed = r#"{"type":"response.failed","response":{"status":"failed","error":{"code":"server_error","message":"key sk-secret echoed"}}}"#;
    let (result, seen) = answer(&[failed]);
    let result = result.unwrap_err();
    assert_eq!(result, ModelError::Overloaded);
    assert!(!format!("{result:?}").contains("sk-secret"));
    assert!(seen.is_empty());
}

#[test]
fn http_errors_map_to_their_kind_and_never_show_the_secret() {
    let body = |code: &str| {
        format!(
            r#"{{"error":{{"message":"Incorrect key sk-secret","type":"error","code":"{code}"}}}}"#
        )
    };
    assert_eq!(fails(401, &body("invalid_api_key")), ModelError::BadKey);
    assert_eq!(
        fails(429, &body("insufficient_quota")),
        ModelError::NoCredit
    );
    assert_eq!(
        fails(429, &body("rate_limit_exceeded")),
        ModelError::RateLimited { retry_after: None }
    );
    assert_eq!(fails(503, &body("server_error")), ModelError::Overloaded);
    assert_eq!(
        fails(400, &body("context_length_exceeded")),
        ModelError::ContextTooLong
    );
    assert_eq!(
        fails(404, &body("model_not_found")),
        ModelError::UnknownModel
    );
    assert_eq!(
        fails(400, &body("invalid_request_error")),
        ModelError::BadRequest
    );
}

#[test]
fn too_many_tool_calls_are_refused() {
    let events: Vec<String> = (0..=super::super::MAX_TOOL_CALLS)
        .map(|i| {
            format!(
                r#"{{"type":"response.output_item.added","item":{{"type":"function_call","id":"fc_{i}","call_id":"call_{i}","name":"look","arguments":""}}}}"#
            )
        })
        .collect();
    let refs: Vec<&str> = events.iter().map(String::as_str).collect();
    let (result, _) = answer(&refs);
    assert!(matches!(result, Err(ModelError::TooLarge(_))));
}

#[test]
fn the_whole_body_is_sent_in_a_fixed_shape() {
    let request = Request {
        model: "gpt-5".into(),
        capabilities: Capabilities {
            tools: true,
            images: true,
            images_in_results: true,
            video: false,
            context: None,
            output: None,
            efforts: vec![Effort::Low, Effort::Medium, Effort::High],
        },
        system: "Be brief.".into(),
        turns: vec![
            Turn {
                role: Role::User,
                blocks: vec![Block::Text("look".into()), Block::Image(photo())],
            },
            Turn {
                role: Role::Assistant,
                blocks: vec![Block::ToolCall(ToolCall {
                    id: "call_1".into(),
                    name: "weather".into(),
                    arguments: json!({"city": "Oslo"}),
                })],
            },
            Turn {
                role: Role::User,
                blocks: vec![Block::ToolResult(ToolResult {
                    call_id: "call_1".into(),
                    name: "weather".into(),
                    content: vec![Block::Text("sunny".into()), Block::Image(photo())],
                    is_error: false,
                })],
            },
            Turn::user("and then?"),
        ],
        tools: vec![ToolSpec {
            name: "weather".into(),
            description: "Get weather".into(),
            parameters: json!({"type": "object"}),
        }],
        effort: Some(Effort::High),
        max_output: 1000,
    };
    let server = Server::start(vec![Script::events_in_pieces(&[COMPLETED], 4096)]);
    let _ = collect(&provider(&server), &request);
    assert_eq!(
        server.requests()[0].json(),
        json!({
            "model": "gpt-5",
            "instructions": "Be brief.",
            "input": [
                {"role": "user", "content": [
                    {"type": "input_text", "text": "look"},
                    {"type": "input_image", "image_url": "data:image/jpeg;base64,/9g=", "detail": "auto"}
                ]},
                {"type": "function_call", "call_id": "call_1", "name": "weather", "arguments": "{\"city\":\"Oslo\"}"},
                {"type": "function_call_output", "call_id": "call_1", "output": [
                    {"type": "input_text", "text": "sunny"},
                    {"type": "input_image", "image_url": "data:image/jpeg;base64,/9g=", "detail": "auto"}
                ]},
                {"role": "user", "content": [{"type": "input_text", "text": "and then?"}]}
            ],
            "tools": [{
                "type": "function",
                "name": "weather",
                "description": "Get weather",
                "parameters": {"type": "object"},
                "strict": false
            }],
            "parallel_tool_calls": true,
            "max_output_tokens": 1000,
            "reasoning": {"effort": "high", "summary": "auto"},
            "include": ["reasoning.encrypted_content"],
            "store": false,
            "stream": true
        })
    );
}

#[test]
fn a_longer_conversation_starts_with_the_bytes_of_the_shorter_one() {
    let server = Server::start(vec![
        Script::events_in_pieces(&[REASONING_DONE, MESSAGE_OK_DONE, COMPLETED], 4096),
        Script::events_in_pieces(&[COMPLETED], 4096),
    ]);
    let (first, _) = collect(&provider(&server), &request("hi"));
    let mut next = request("hi");
    next.turns.push(first.unwrap().turn);
    next.turns.push(Turn::user("go on"));
    let _ = collect(&provider(&server), &next);

    let requests = server.requests();
    let before = &requests[0].body;
    let after = &requests[1].body;
    let cut = before.find("],\"parallel_tool_calls\"").unwrap();
    assert!(after.starts_with(&before[..cut]));
}

#[test]
fn models_are_the_chat_models_with_their_efforts() {
    let list = r#"{"object":"list","data":[
        {"id":"gpt-5","object":"model"},
        {"id":"gpt-5-chat-latest","object":"model"},
        {"id":"gpt-5.4","object":"model"},
        {"id":"gpt-6.3-astra","object":"model"},
        {"id":"gpt-7","object":"model"},
        {"id":"gpt-3.5-turbo","object":"model"},
        {"id":"o3","object":"model"},
        {"id":"gpt-4.1","object":"model"},
        {"id":"text-embedding-3-small","object":"model"},
        {"id":"gpt-4o-mini-tts","object":"model"},
        {"id":"whisper-1","object":"model"},
        {"id":"dall-e-3","object":"model"},
        {"id":"gpt-image-1","object":"model"},
        {"id":"omni-moderation-latest","object":"model"},
        {"object":"model"}
    ]}"#;
    let server = Server::start(vec![Script::json(200, list)]);
    let models = provider(&server).models(&Cancel::new()).unwrap();
    assert!(server.requests()[0].head.starts_with("GET /v1/models "));

    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "gpt-5",
            "gpt-5-chat-latest",
            "gpt-5.4",
            "gpt-6.3-astra",
            "gpt-7",
            "gpt-3.5-turbo",
            "o3",
            "gpt-4.1"
        ]
    );
    let efforts = |id: &str| {
        models
            .iter()
            .find(|model| model.id == id)
            .unwrap()
            .capabilities
            .efforts
            .clone()
    };
    let three = vec![Effort::Low, Effort::Medium, Effort::High];
    assert_eq!(efforts("gpt-5"), three);
    assert_eq!(efforts("o3"), three);
    let four = [three, vec![Effort::Max]].concat();
    for model in ["gpt-5.4", "gpt-6.3-astra", "gpt-7"] {
        assert_eq!(efforts(model), four, "{model}");
    }
    assert!(efforts("gpt-5-chat-latest").is_empty());
    assert!(efforts("gpt-4.1").is_empty());
    assert!(models.iter().all(|model| model.capabilities.tools));
    for model in &models {
        let sees = model.id != "gpt-3.5-turbo";
        assert_eq!(model.capabilities.images, sees, "{}", model.id);
    }
}

#[test]
fn the_highest_effort_has_the_name_the_model_knows() {
    for (model, name) in [
        ("gpt-5.4", "xhigh"),
        ("gpt-5.6-sol", "max"),
        ("gpt-6-luna", "max"),
        ("gpt-6.3-astra", "max"),
        ("gpt-10", "max"),
    ] {
        assert_eq!(effort_name(Effort::Max, model), name, "{model}");
    }
}

#[test]
fn a_model_list_that_is_not_a_list_is_a_protocol_error() {
    let server = Server::start(vec![Script::json(200, "[]")]);
    let error = provider(&server).models(&Cancel::new()).unwrap_err();
    assert!(matches!(error, ModelError::Protocol(_)));
}

#[test]
fn the_debug_text_hides_the_key() {
    let server = Server::start(vec![]);
    assert!(!format!("{:?}", provider(&server)).contains("sk-secret"));
}

fn planned(server: &Server) -> OpenAi {
    OpenAi::with_plan(server.endpoint(), ApiKey::new("at-secret").unwrap())
}

#[test]
fn a_plan_takes_the_tools_as_an_item_and_no_output_limit() {
    let server = Server::start(vec![Script::events_in_pieces(
        &[REASONING_DONE, MESSAGE_OK_DONE, COMPLETED],
        4096,
    )]);
    let mut asked = request("hi");
    asked.tools = vec![ToolSpec {
        name: "trim".into(),
        description: "Trims".into(),
        parameters: json!({"type": "object"}),
    }];
    let answer = collect(&planned(&server), &asked).0.unwrap();
    let sent = server.requests().remove(0);
    assert_eq!(sent.header("authorization"), Some("Bearer at-secret"));
    let body = sent.json();
    assert_eq!(body["store"], false);
    assert_eq!(body["stream"], true);
    assert!(body.get("max_output_tokens").is_none() && body.get("tools").is_none());
    assert_eq!(body["input"][0]["type"], "additional_tools");
    assert_eq!(body["input"][0]["role"], "developer");
    assert_eq!(body["input"][0]["tools"][0]["name"], "trim");
    // Its reasoning belongs to that account and is not replayed with an API key.
    let kinds: Vec<_> = answer
        .turn
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Provider(item) => Some(item.provider),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, [ProviderKind::ChatGpt, ProviderKind::ChatGpt]);
}

#[test]
fn a_plan_lists_the_models_it_shows() {
    let list = r#"{"models":[
        {"slug":"gpt-6.2-sol","display_name":"GPT-6.2 Sol","visibility":"list"},
        {"slug":"gpt-6.2-hidden","display_name":"Hidden","visibility":"hide"}]}"#;
    let server = Server::start(vec![Script::json(200, list)]);
    let models = planned(&server).models(&Cancel::new()).unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(
        (&*models[0].id, &*models[0].name),
        ("gpt-6.2-sol", "GPT-6.2 Sol")
    );
}

#[test]
fn a_plan_says_why_it_refuses() {
    let coded = |code: &str| format!(r#"{{"error":{{"code":"{code}"}}}}"#);
    for (status, body, expected) in [
        (401, r#"{"detail":"no"}"#.to_owned(), ModelError::SignedOut),
        (
            403,
            coded("subscription_sharing_user_not_eligible"),
            ModelError::PlanUnavailable,
        ),
        (
            429,
            coded("subscription_sharing_usage_limit_exceeded"),
            ModelError::PlanLimit,
        ),
    ] {
        let server = Server::start(vec![Script::json(status, &body)]);
        let error = collect(&planned(&server), &request("hi")).0.unwrap_err();
        assert_eq!(error, expected);
        assert!(!error.is_temporary());
    }
    // The limit can also be reached after the answer began.
    let failed = r#"{"type":"response.failed","response":{"error":{"code":"subscription_sharing_usage_limit_exceeded"}}}"#;
    let server = Server::start(vec![Script::events_in_pieces(&[failed], 4096)]);
    let error = collect(&planned(&server), &request("hi")).0.unwrap_err();
    assert_eq!(error, ModelError::PlanLimit);
}
