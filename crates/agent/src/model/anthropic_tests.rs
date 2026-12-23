use std::sync::Arc;

use serde_json::json;
use serde_json::value::RawValue;

use super::super::testing::{Script, Server, collect, request};
use super::super::{Media, ProviderItem, Role, ToolCall, ToolResult, ToolSpec, Turn};
use super::*;

const START: &str = r#"{"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":"test-model","content":[],"stop_reason":null,"usage":{"input_tokens":12,"cache_creation_input_tokens":3,"cache_read_input_tokens":8,"output_tokens":1}}}"#;

fn provider(server: &Server) -> Anthropic {
    Anthropic::new(server.endpoint(), ApiKey::new("sk-ant-secret").unwrap())
}

fn block_start(index: usize, block: &str) -> String {
    format!(r#"{{"type":"content_block_start","index":{index},"content_block":{block}}}"#)
}

fn block_delta(index: usize, delta: &str) -> String {
    format!(r#"{{"type":"content_block_delta","index":{index},"delta":{delta}}}"#)
}

fn block_stop(index: usize) -> String {
    format!(r#"{{"type":"content_block_stop","index":{index}}}"#)
}

fn text_delta(index: usize, part: &str) -> String {
    block_delta(
        index,
        &format!(r#"{{"type":"text_delta","text":"{part}"}}"#),
    )
}

/// A text block that is opened, filled and closed.
fn text_block(index: usize, parts: &[&str]) -> Vec<String> {
    let mut events = vec![block_start(index, r#"{"type":"text","text":""}"#)];
    events.extend(parts.iter().map(|part| text_delta(index, part)));
    events.push(block_stop(index));
    events
}

/// A whole answer: the opening event, the blocks, the stop reason when there is one, and the
/// final event when it is sent.
fn answer_events(body: &[String], stop: Option<&str>) -> Vec<String> {
    let mut events = vec![START.to_owned()];
    events.extend(body.iter().cloned());
    if let Some(reason) = stop {
        events.push(format!(
            r#"{{"type":"message_delta","delta":{{"stop_reason":"{reason}","stop_sequence":null}},"usage":{{"output_tokens":5}}}}"#
        ));
    }
    events.push(r#"{"type":"message_stop"}"#.to_owned());
    events
}

fn script(events: &[String], size: usize) -> Script {
    let parts: Vec<&str> = events.iter().map(String::as_str).collect();
    Script::events_in_pieces(&parts, size)
}

fn run(events: &[String], size: usize) -> (Result<Answer>, Vec<ModelEvent>) {
    let server = Server::start(vec![script(events, size)]);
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

#[test]
fn text_streams_whole_however_the_bytes_are_cut() {
    let mut body = vec![r#"{"type":"ping"}"#.to_owned()];
    body.extend(text_block(0, &["Schön ", "🎬", " 日本"]));
    let events = answer_events(&body, Some("end_turn"));
    for size in [1, 2, 3, 7, 4096] {
        let (result, seen) = run(&events, size);
        let answer = result.unwrap();
        assert_eq!(text(&answer), "Schön 🎬 日本", "size {size}");
        assert_eq!(answer.stop, StopReason::End);
        assert_eq!(
            answer.usage,
            Usage {
                input: 23,
                cached_input: 8,
                cache_write: 3,
                output: 5,
            }
        );
        assert_eq!(
            seen,
            [
                ModelEvent::Text("Schön ".into()),
                ModelEvent::Text("🎬".into()),
                ModelEvent::Text(" 日本".into()),
            ]
        );
    }
}

#[test]
fn parallel_tool_calls_are_put_together_by_index() {
    let body = vec![
        block_start(
            0,
            r#"{"type":"tool_use","id":"toolu_1","name":"weather","input":{}}"#,
        ),
        block_start(
            1,
            r#"{"type":"tool_use","id":"toolu_2","name":"time","input":{}}"#,
        ),
        block_delta(
            1,
            r#"{"type":"input_json_delta","partial_json":"{\"zone\":"}"#,
        ),
        block_delta(
            0,
            r#"{"type":"input_json_delta","partial_json":"{\"city\":"}"#,
        ),
        block_delta(
            0,
            r#"{"type":"input_json_delta","partial_json":"\"Paris\"}"}"#,
        ),
        block_delta(
            1,
            r#"{"type":"input_json_delta","partial_json":"\"CET\"}"}"#,
        ),
        block_stop(0),
        block_stop(1),
    ];
    let events = answer_events(&body, Some("tool_use"));
    for size in [1, 7, 4096] {
        let (result, seen) = run(&events, size);
        let answer = result.unwrap();
        assert_eq!(answer.stop, StopReason::ToolCalls);
        let calls: Vec<&ToolCall> = answer
            .turn
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::ToolCall(call) => Some(call),
                _ => None,
            })
            .collect();
        assert_eq!(calls.len(), 2, "size {size}");
        assert_eq!(calls[0].id, "toolu_1");
        assert_eq!(calls[0].name, "weather");
        assert_eq!(calls[0].arguments, json!({"city": "Paris"}));
        assert_eq!(calls[1].id, "toolu_2");
        assert_eq!(calls[1].name, "time");
        assert_eq!(calls[1].arguments, json!({"zone": "CET"}));
        assert_eq!(
            seen,
            [
                ModelEvent::ToolCallStarted {
                    id: "toolu_1".into(),
                    name: "weather".into(),
                },
                ModelEvent::ToolCallStarted {
                    id: "toolu_2".into(),
                    name: "time".into(),
                },
            ]
        );
    }
}

#[test]
fn broken_arguments_reach_the_tool_as_a_refusable_object() {
    let body = vec![
        block_start(
            0,
            r#"{"type":"tool_use","id":"toolu_1","name":"weather","input":{}}"#,
        ),
        block_delta(
            0,
            r#"{"type":"input_json_delta","partial_json":"{\"city\":"}"#,
        ),
        block_stop(0),
    ];
    let (result, _) = run(&answer_events(&body, Some("tool_use")), 4096);
    let answer = result.unwrap();
    let Block::ToolCall(call) = &answer.turn.blocks[0] else {
        panic!("the first block is not a tool call");
    };
    assert!(call.arguments.is_object());
    assert!(call.arguments.get("invalid_json").is_some());
}

#[test]
fn reasoning_goes_back_byte_for_byte_where_the_server_wants_it() {
    let mut body = vec![
        block_start(0, r#"{"type":"thinking","thinking":"","signature":""}"#),
        block_delta(0, r#"{"type":"thinking_delta","thinking":"hm, "}"#),
        block_delta(0, r#"{"type":"thinking_delta","thinking":"ok"}"#),
        block_delta(0, r#"{"type":"signature_delta","signature":"sig=="}"#),
        block_stop(0),
        block_start(1, r#"{"type":"redacted_thinking","data":"enc=="}"#),
        block_stop(1),
    ];
    body.extend(text_block(2, &["a"]));
    let events = answer_events(&body, Some("end_turn"));
    let server = Server::start(vec![script(&events, 7); 3]);
    let provider = provider(&server);

    let mut asked = request("hi");
    let (result, seen) = collect(&provider, &asked);
    assert_eq!(
        seen,
        [
            ModelEvent::Thought("hm, ".into()),
            ModelEvent::Thought("ok".into()),
            ModelEvent::Text("a".into()),
        ]
    );
    asked.turns.push(result.unwrap().turn);
    asked.turns.push(Turn::user("go on"));
    collect(&provider, &asked).0.unwrap();
    let sent = server.requests()[1].body.clone();
    let thinking = sent
        .find(r#"{"type":"thinking","thinking":"hm, ok","signature":"sig=="}"#)
        .unwrap();
    let redacted = sent
        .find(r#"{"type":"redacted_thinking","data":"enc=="}"#)
        .unwrap();
    let plain = sent.find(r#""text":"a""#).unwrap();
    assert!(thinking < redacted && redacted < plain);

    asked.model = "other-model".into();
    collect(&provider, &asked).0.unwrap();
    let other = server.requests()[2].body.clone();
    assert!(!other.contains("hm, ok"));
    assert!(!other.contains("enc=="));
}

#[test]
fn stored_reasoning_is_sent_as_it_was_kept_and_only_to_its_model() {
    let odd = r#"{ "type" : "thinking",  "thinking":"x\u00e9", "signature":"s" }"#;
    let mut asked = request("hi");
    asked.turns.push(Turn {
        role: Role::Assistant,
        blocks: vec![
            Block::Provider(ProviderItem {
                provider: ProviderKind::Anthropic,
                model: "test-model".into(),
                json: RawValue::from_string(odd.into()).unwrap(),
            }),
            Block::Text("a".into()),
        ],
    });
    asked.turns.push(Turn::user("go on"));
    let body = String::from_utf8(request_body(&asked).unwrap()).unwrap();
    assert!(body.contains(odd));

    asked.model = "other-model".into();
    let body = String::from_utf8(request_body(&asked).unwrap()).unwrap();
    assert!(!body.contains("\"type\":\"thinking\""));

    asked.model = "test-model".into();
    asked.turns[1].blocks[0] = Block::Provider(ProviderItem {
        provider: ProviderKind::OpenAi,
        model: "test-model".into(),
        json: RawValue::from_string(odd.into()).unwrap(),
    });
    let body = String::from_utf8(request_body(&asked).unwrap()).unwrap();
    assert!(!body.contains("\"type\":\"thinking\""));
}

#[test]
fn a_connection_broken_mid_answer_is_interrupted() {
    let mut events = vec![START.to_owned()];
    events.push(block_start(0, r#"{"type":"text","text":""}"#));
    events.push(text_delta(0, "half"));
    let server = Server::start(vec![script(&events, 4096).and_break()]);
    let (result, seen) = collect(&provider(&server), &request("hi"));
    assert_eq!(result.unwrap_err(), ModelError::Interrupted);
    assert_eq!(seen, [ModelEvent::Text("half".into())]);
}

#[test]
fn a_stream_without_its_final_event_is_interrupted() {
    let mut events = answer_events(&text_block(0, &["half"]), Some("end_turn"));
    events.pop();
    assert_eq!(run(&events, 4096).0.unwrap_err(), ModelError::Interrupted);
    let events = answer_events(&text_block(0, &["half"]), None);
    assert_eq!(run(&events, 4096).0.unwrap_err(), ModelError::Interrupted);
}

#[test]
fn empty_refused_and_cut_off_answers_are_told_apart() {
    let empty = answer_events(&[], Some("end_turn"));
    assert_eq!(run(&empty, 4096).0.unwrap_err(), ModelError::Empty);

    let refused = answer_events(&text_block(0, &["no"]), Some("refusal"));
    assert_eq!(run(&refused, 4096).0.unwrap_err(), ModelError::Refused);

    let cut = answer_events(&text_block(0, &["cut"]), Some("max_tokens"));
    let answer = run(&cut, 4096).0.unwrap();
    assert_eq!(answer.stop, StopReason::Length);
    assert_eq!(text(&answer), "cut");

    let window = answer_events(
        &text_block(0, &["cut"]),
        Some("model_context_window_exceeded"),
    );
    assert_eq!(run(&window, 4096).0.unwrap().stop, StopReason::Length);

    let paused = answer_events(&text_block(0, &["wait"]), Some("pause_turn"));
    assert_eq!(run(&paused, 4096).0.unwrap().stop, StopReason::Paused);

    let unknown = answer_events(&text_block(0, &["?"]), Some("something_new"));
    assert!(matches!(
        run(&unknown, 4096).0.unwrap_err(),
        ModelError::Protocol(_)
    ));
}

#[test]
fn an_error_event_inside_an_answer_ends_it_with_its_type() {
    let error = |kind: &str| {
        format!(r#"{{"type":"error","error":{{"type":"{kind}","message":"bad sk-ant-secret"}}}}"#)
    };
    let cases = [
        ("overloaded_error", ModelError::Overloaded),
        ("api_error", ModelError::Overloaded),
        ("timeout_error", ModelError::Overloaded),
        (
            "rate_limit_error",
            ModelError::RateLimited { retry_after: None },
        ),
        ("authentication_error", ModelError::BadKey),
        ("billing_error", ModelError::NoCredit),
        ("not_found_error", ModelError::UnknownModel),
        ("something_new", ModelError::Interrupted),
    ];
    for (kind, expected) in cases {
        let events = vec![
            START.to_owned(),
            block_start(0, r#"{"type":"text","text":""}"#),
            text_delta(0, "half"),
            error(kind),
        ];
        let (result, seen) = run(&events, 4096);
        let failure = result.unwrap_err();
        assert_eq!(failure, expected, "{kind}");
        assert_eq!(seen, [ModelEvent::Text("half".into())]);
        assert!(!format!("{failure} {failure:?}").contains("sk-ant-secret"));
    }
    let too_long = vec![
        START.to_owned(),
        r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: sk-ant-secret"}}"#.to_owned(),
    ];
    assert_eq!(
        run(&too_long, 4096).0.unwrap_err(),
        ModelError::ContextTooLong
    );
}

#[test]
fn http_errors_are_typed_and_repeat_nothing_the_server_said() {
    let body = |kind: &str, message: &str| {
        format!(
            r#"{{"type":"error","error":{{"type":"{kind}","message":"{message}"}},"request_id":"req_1"}}"#
        )
    };
    let cases = [
        (
            401,
            body("authentication_error", "invalid x-api-key sk-ant-secret"),
            ModelError::BadKey,
        ),
        (
            403,
            body("permission_error", "no access sk-ant-secret"),
            ModelError::BadKey,
        ),
        (
            402,
            body("billing_error", "no credit sk-ant-secret"),
            ModelError::NoCredit,
        ),
        (
            429,
            body("rate_limit_error", "slow down sk-ant-secret"),
            ModelError::RateLimited { retry_after: None },
        ),
        (
            529,
            body("overloaded_error", "busy sk-ant-secret"),
            ModelError::Overloaded,
        ),
        (
            500,
            body("api_error", "oops sk-ant-secret"),
            ModelError::Overloaded,
        ),
        (
            504,
            body("timeout_error", "late sk-ant-secret"),
            ModelError::Overloaded,
        ),
        (
            400,
            body(
                "invalid_request_error",
                "prompt is too long: 201000 tokens > 200000 maximum sk-ant-secret",
            ),
            ModelError::ContextTooLong,
        ),
        (
            413,
            body("request_too_large", "too big sk-ant-secret"),
            ModelError::ContextTooLong,
        ),
        (
            404,
            body("not_found_error", "model: sk-ant-secret"),
            ModelError::UnknownModel,
        ),
        (
            400,
            body("invalid_request_error", "messages: sk-ant-secret"),
            ModelError::BadRequest,
        ),
        (
            400,
            "<html>sk-ant-secret</html>".to_owned(),
            ModelError::BadRequest,
        ),
    ];
    for (status, body, expected) in cases {
        let server = Server::start(vec![Script::json(status, &body)]);
        let error = collect(&provider(&server), &request("hi")).0.unwrap_err();
        assert_eq!(error, expected, "{status} {body}");
        assert!(!format!("{error} {error:?}").contains("sk-ant-secret"));
    }
    let server = Server::start(vec![]);
    assert!(!format!("{:?}", provider(&server)).contains("sk-ant-secret"));
}

#[test]
fn too_many_tool_calls_end_the_answer() {
    let call = |n: usize| {
        vec![
            block_start(
                n,
                &format!(r#"{{"type":"tool_use","id":"t{n}","name":"x","input":{{}}}}"#),
            ),
            block_delta(n, r#"{"type":"input_json_delta","partial_json":"{}"}"#),
            block_stop(n),
        ]
    };
    let within: Vec<String> = (0..super::super::MAX_TOOL_CALLS).flat_map(call).collect();
    let answer = run(&answer_events(&within, Some("tool_use")), 4096)
        .0
        .unwrap();
    assert_eq!(answer.turn.blocks.len(), super::super::MAX_TOOL_CALLS);

    let over: Vec<String> = (0..=super::super::MAX_TOOL_CALLS).flat_map(call).collect();
    assert!(matches!(
        run(&answer_events(&over, Some("tool_use")), 4096)
            .0
            .unwrap_err(),
        ModelError::TooLarge(_)
    ));
}

#[test]
fn a_whole_conversation_is_written_the_way_the_api_reads_it() {
    let picture = Media {
        mime: "image/jpeg".into(),
        data: Arc::from(&b"jpg"[..]),
    };
    let mut asked = request("look at this");
    asked.turns[0].blocks.push(Block::Image(picture.clone()));
    asked.turns.push(Turn {
        role: Role::Assistant,
        blocks: vec![Block::ToolCall(ToolCall {
            id: "a".into(),
            name: "look".into(),
            arguments: json!({"clip": 1}),
        })],
    });
    asked.turns.push(Turn {
        role: Role::User,
        blocks: vec![Block::ToolResult(ToolResult {
            call_id: "a".into(),
            name: "look".into(),
            content: vec![Block::Text("one frame".into()), Block::Image(picture)],
            is_error: false,
        })],
    });
    asked.tools.push(ToolSpec {
        name: "look".into(),
        description: "See frames".into(),
        parameters: json!({"type": "object"}),
    });
    asked.capabilities.efforts = vec![Effort::Low, Effort::High];
    asked.effort = Some(Effort::Max);

    let server = Server::start(vec![script(
        &answer_events(&text_block(0, &["ok"]), Some("end_turn")),
        4096,
    )]);
    collect(&provider(&server), &asked).0.unwrap();
    let requests = server.requests();
    let sent = &requests[0];
    assert!(sent.head.starts_with("POST /v1/messages "));
    assert_eq!(sent.header("x-api-key"), Some("sk-ant-secret"));
    assert_eq!(sent.header("anthropic-version"), Some("2026-10-21"));

    let image = json!({
        "type": "image",
        "source": {"type": "base64", "media_type": "image/jpeg", "data": "anBn"},
    });
    assert_eq!(
        sent.json(),
        json!({
            "model": "test-model",
            "max_tokens": 1000,
            "cache_control": {"type": "ephemeral"},
            "system": [{"type": "text", "text": "Be brief.",
                "cache_control": {"type": "ephemeral"}}],
            "messages": [
                {"role": "user", "content": [
                    {"type": "text", "text": "look at this"}, image.clone()]},
                {"role": "assistant", "content": [
                    {"type": "tool_use", "id": "a", "name": "look", "input": {"clip": 1}}]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "a", "is_error": false,
                     "content": [{"type": "text", "text": "one frame"}, image]}]},
            ],
            "tools": [
                {"name": "look", "description": "See frames", "input_schema": {"type": "object"}},
            ],
            "stream": true,
            "thinking": {"type": "adaptive", "display": "summarized"},
            "output_config": {"effort": "high"},
        })
    );
}

fn conversation(turns: usize) -> Request {
    let mut asked = request("first");
    asked.tools.push(ToolSpec {
        name: "look".into(),
        description: "See frames".into(),
        parameters: json!({"type": "object"}),
    });
    asked.capabilities.efforts = vec![Effort::High];
    asked.effort = Some(Effort::High);
    if turns >= 2 {
        asked.turns.push(Turn {
            role: Role::Assistant,
            blocks: vec![
                Block::Provider(ProviderItem {
                    provider: ProviderKind::Anthropic,
                    model: "test-model".into(),
                    json: RawValue::from_string(
                        r#"{"type":"thinking","thinking":"t","signature":"s"}"#.into(),
                    )
                    .unwrap(),
                }),
                Block::Text("second".into()),
            ],
        });
    }
    if turns >= 3 {
        asked.turns.push(Turn::user("third"));
    }
    asked
}

#[test]
fn a_longer_conversation_starts_with_the_bytes_of_a_shorter_one() {
    let body = |turns| String::from_utf8(request_body(&conversation(turns)).unwrap()).unwrap();
    let (one, two, three) = (body(1), body(2), body(3));
    let marker = "],\"tools\":";
    let prefix = |text: &str| text[..text.find(marker).unwrap()].to_owned();
    assert!(two.starts_with(&prefix(&one)));
    assert!(three.starts_with(&prefix(&two)));
    assert!(three.starts_with(&prefix(&one)));
    assert_eq!(body(3), three);
}

#[test]
fn models_are_listed_across_pages_with_what_they_can_do() {
    let first = r#"{"data":[{"type":"model","id":"claude-a","display_name":"A","max_input_tokens":200000,"max_tokens":64000,"capabilities":{"image_input":{"supported":true},"thinking":{"supported":true,"types":{"adaptive":{"supported":true},"enabled":{"supported":false}}},"effort":{"low":{"supported":true},"medium":{"supported":true},"high":{"supported":true},"max":{"supported":false}}}}],"has_more":true,"first_id":"claude-a","last_id":"claude-a"}"#;
    let second = r#"{"data":[{"type":"model","id":"claude-b","display_name":"B","capabilities":{"thinking":{"supported":false}}}],"has_more":false,"first_id":"claude-b","last_id":"claude-b"}"#;
    let server = Server::start(vec![Script::json(200, first), Script::json(200, second)]);
    let models = provider(&server).models(&Cancel::new()).unwrap();

    assert_eq!(models.len(), 2);
    assert_eq!(
        (models[0].id.as_str(), models[0].name.as_str()),
        ("claude-a", "A")
    );
    let capable = &models[0].capabilities;
    assert_eq!(capable.efforts, [Effort::Low, Effort::Medium, Effort::High]);
    assert!(capable.tools && capable.images && !capable.video);
    assert_eq!(
        (capable.context, capable.output),
        (Some(200000), Some(64000))
    );
    let plain = &models[1].capabilities;
    assert_eq!(
        (
            models[1].name.as_str(),
            plain.efforts.is_empty(),
            plain.images
        ),
        ("B", true, false)
    );

    let requests = server.requests();
    assert!(requests[0].head.contains("/v1/models?limit=1000"));
    assert!(requests[1].head.contains("after_id=claude-a"));
    assert_eq!(requests[0].header("x-api-key"), Some("sk-ant-secret"));
}
