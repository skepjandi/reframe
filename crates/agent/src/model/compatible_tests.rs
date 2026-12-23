use std::sync::Arc;

use serde_json::json;

use super::super::testing::{Script, Server, collect, request};
use super::super::{Media, ToolCall, ToolResult, ToolSpec};
use super::*;

const DONE: &str = "[DONE]";

fn provider(server: &Server) -> OpenAiCompatible {
    OpenAiCompatible::new(server.endpoint(), Some(ApiKey::new("sk-secret").unwrap()))
}

/// The adapter for a real host's quirks, talking to the test server.
fn like(host: &'static str, server: &Server) -> OpenAiCompatible {
    OpenAiCompatible {
        quirks: quirks::for_host(host),
        ..provider(server)
    }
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

#[test]
fn text_streams_whole_however_the_bytes_are_cut() {
    let events = [
        r#"{"choices":[{"delta":{"role":"assistant","content":""}}]}"#,
        r#"{"choices":[{"delta":{"content":"Schön 🎬"}}]}"#,
        r#"{"choices":[{"delta":{"content":" 日本"},"finish_reason":"stop"}]}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":8}}}"#,
        DONE,
    ];
    for size in [1, 2, 3, 7, 4096] {
        let server = Server::start(vec![Script::events_in_pieces(&events, size)]);
        let (result, seen) = collect(&provider(&server), &request("hi"));
        let result = result.unwrap();
        assert_eq!(text(&result), "Schön 🎬 日本");
        assert_eq!(result.stop, StopReason::End);
        // The usage arrives after the end of the answer.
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
                ModelEvent::Text("Schön 🎬".into()),
                ModelEvent::Text(" 日本".into())
            ]
        );
    }
}

#[test]
fn parallel_tool_calls_are_put_together_by_index() {
    let (result, seen) = answer(&[
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"look","arguments":""}}]}}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"index":1,"id":"b","function":{"name":"cut","arguments":"{\"at\""}}]}}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"clip\":1}"}},{"index":1,"function":{"arguments":":2}"}}]}}]}"#,
        r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        DONE,
    ]);
    let result = result.unwrap();
    assert_eq!(result.stop, StopReason::ToolCalls);
    let calls: Vec<ToolCall> = result.tool_calls().cloned().collect();
    let call = |id: &str, name: &str, arguments| ToolCall {
        id: id.into(),
        name: name.into(),
        arguments,
    };
    assert_eq!(
        calls,
        [
            call("a", "look", json!({"clip": 1})),
            call("b", "cut", json!({"at": 2}))
        ]
    );
    assert_eq!(seen.len(), 2);
}

#[test]
fn servers_that_bend_the_format_are_understood() {
    // Finished with `stop` although a tool was called, arguments as an object, no index, no id.
    let (result, _) = answer(&[
        r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"look","arguments":{"clip":7}}}]},"finish_reason":"stop"}]}"#,
        DONE,
    ]);
    let result = result.unwrap();
    assert_eq!(result.stop, StopReason::ToolCalls);
    let call = result.tool_calls().next().unwrap();
    assert_eq!(
        (call.id.as_str(), &call.arguments),
        ("call_0", &json!({"clip": 7}))
    );

    // Two calls that both claim index 0.
    let (result, _) = answer(&[
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"x","arguments":"{}"}}]}}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"b","function":{"name":"y","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#,
        DONE,
    ]);
    let names: Vec<String> = result
        .unwrap()
        .tool_calls()
        .map(|c| c.name.clone())
        .collect();
    assert_eq!(names, ["x", "y"]);

    // No [DONE] at the end.
    let (result, _) =
        answer(&[r#"{"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}"#]);
    assert_eq!(text(&result.unwrap()), "ok");
}

#[test]
fn broken_arguments_reach_the_tool_as_a_refusable_object() {
    let (result, _) = answer(&[
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"x","arguments":"{\"a\":"}}]},"finish_reason":"tool_calls"}]}"#,
        DONE,
    ]);
    let result = result.unwrap();
    assert_eq!(
        result.tool_calls().next().unwrap().arguments,
        json!({"invalid_json": "{\"a\":"})
    );
}

#[test]
fn unfinished_empty_and_refused_answers_are_errors() {
    let half = r#"{"choices":[{"delta":{"content":"half"}}]}"#;
    let (result, seen) = answer(&[half]);
    assert_eq!(result.unwrap_err(), ModelError::Interrupted);
    assert_eq!(seen, [ModelEvent::Text("half".into())]);

    let part = format!("data: {half}\n\n");
    let server = Server::start(vec![Script::stream(&[&part]).and_break()]);
    let (result, _) = collect(&provider(&server), &request("hi"));
    assert_eq!(result.unwrap_err(), ModelError::Interrupted);

    let (result, _) = answer(&[r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#, DONE]);
    assert_eq!(result.unwrap_err(), ModelError::Empty);
    let refused = r#"{"choices":[{"delta":{},"finish_reason":"content_filter"}]}"#;
    assert_eq!(answer(&[refused, DONE]).0.unwrap_err(), ModelError::Refused);
    assert!(matches!(
        answer(&["not json"]).0.unwrap_err(),
        ModelError::Protocol(_)
    ));
    let cut = r#"{"choices":[{"delta":{"content":"cut"},"finish_reason":"length"}]}"#;
    assert_eq!(answer(&[cut, DONE]).0.unwrap().stop, StopReason::Length);
}

#[test]
fn errors_are_typed_and_repeat_nothing_the_server_said() {
    let too_long =
        r#"{"error":{"message":"This endpoint's maximum context length is 1 sk-secret"}}"#;
    for (status, body, expected) in [
        (400, too_long, ModelError::ContextTooLong),
        (
            429,
            r#"{"error":{"code":"insufficient_quota"}}"#,
            ModelError::NoCredit,
        ),
        (
            401,
            r#"{"error":{"code":"invalid_api_key"}}"#,
            ModelError::BadKey,
        ),
        (400, r#"{"error":"sk-secret"}"#, ModelError::BadRequest),
        (400, "<html>sk-secret</html>", ModelError::BadRequest),
    ] {
        let server = Server::start(vec![Script::json(status, body)]);
        let error = collect(&provider(&server), &request("hi")).0.unwrap_err();
        assert_eq!(error, expected, "{body}");
        assert!(!format!("{error} {error:?}").contains("sk-secret"));
    }
    let late = r#"{"error":{"code":502,"message":"sk-secret"},"choices":[]}"#;
    assert_eq!(answer(&[late]).0.unwrap_err(), ModelError::Overloaded);
    let server = Server::start(vec![]);
    assert!(!format!("{:?}", provider(&server)).contains("sk-secret"));
}

#[test]
fn an_answer_that_never_ends_is_cut_off() {
    let call = |n: usize| {
        format!(
            r#"{{"choices":[{{"delta":{{"tool_calls":[{{"index":{n},"id":"c{n}","function":{{"name":"x","arguments":"{{}}"}}}}]}}}}]}}"#
        )
    };
    let calls: Vec<String> = (0..=super::super::MAX_TOOL_CALLS).map(call).collect();
    let calls: Vec<&str> = calls.iter().map(String::as_str).collect();
    assert!(matches!(
        answer(&calls).0.unwrap_err(),
        ModelError::TooLarge(_)
    ));
    let filler = "x".repeat(1024 * 1024);
    let event = format!(r#"{{"choices":[{{"delta":{{"content":"{filler}"}}}}]}}"#);
    let events = vec![event.as_str(); 33];
    let server = Server::start(vec![Script::events_in_pieces(&events, 64 * 1024)]);
    let (result, _) = collect(&provider(&server), &request("hi"));
    assert!(matches!(result.unwrap_err(), ModelError::TooLarge(_)));
}

#[test]
fn reasoning_goes_back_byte_for_byte_where_the_server_wants_it() {
    let odd = r#"{ "type":"reasoning.encrypted",  "data":"\u00e9==", "index":0 }"#;
    let first = format!(
        r#"{{"choices":[{{"delta":{{"reasoning":"hm","reasoning_details":[{odd}],"content":"a"}},"finish_reason":"stop"}}]}}"#
    );
    let script = || Script::events_in_pieces(&[&first, DONE], 5);
    let replayed = |host: &'static str, model: &str| {
        let server = Server::start(vec![script(), script()]);
        let provider = like(host, &server);
        let mut request = request("hi");
        let (result, seen) = collect(&provider, &request);
        assert_eq!(seen[0], ModelEvent::Thought("hm".into()));
        request.turns.push(result.unwrap().turn);
        request.turns.push(Turn::user("go on"));
        request.model = model.into();
        collect(&provider, &request).0.unwrap();
        server.requests()[1].body.clone()
    };
    let same = "test-model";
    assert!(replayed("openrouter.ai", same).contains(&format!(r#""reasoning_details":[{odd}]"#)));
    assert!(replayed("api.deepseek.com", same).contains(r#""reasoning_content":"hm""#));
    assert!(!replayed("localhost", same).contains("reasoning"));
    // Another model cannot read it.
    assert!(!replayed("openrouter.ai", "another").contains("reasoning_details"));
}

#[test]
fn a_whole_conversation_is_written_the_way_these_servers_read_it() {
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

    let ok = r#"{"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}"#;
    let server = Server::start(vec![Script::events_in_pieces(&[ok, DONE], 99); 2]);
    collect(&like("localhost", &server), &asked).0.unwrap();
    collect(&like("openrouter.ai", &server), &asked).0.unwrap();
    let requests = server.requests();
    assert!(requests[0].head.starts_with("POST /v1/chat/completions "));
    let body = requests[0].json();
    let image = json!({"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,anBn"}});
    assert_eq!(
        body["messages"],
        json!([
            {"role": "system", "content": "Be brief."},
            {"role": "user", "content": [{"type": "text", "text": "look at this"}, image]},
            {"role": "assistant", "content": null, "tool_calls": [
                {"id": "a", "type": "function",
                 "function": {"name": "look", "arguments": "{\"clip\":1}"}}]},
            {"role": "tool", "content": "one frame", "tool_call_id": "a"},
            {"role": "user", "content": [{"type": "text", "text": "From the tool look:"}, image]},
        ])
    );
    assert_eq!(body["tools"][0]["function"]["name"], "look");
    assert_eq!(body["reasoning_effort"], "high");
    assert_eq!(body["max_tokens"], 1000);
    assert_eq!(body["stream_options"]["include_usage"], true);
    let body = requests[1].json();
    assert_eq!(body["reasoning"], json!({"effort": "high"}));
    assert!(body.get("reasoning_effort").is_none());
}

#[test]
fn models_are_listed_with_what_the_server_says_about_them() {
    let list = r#"{"data":[
        {"id":"a/b","name":"B","context_length":200000,
         "architecture":{"input_modalities":["text","image","video"]},
         "supported_parameters":["tools","reasoning"],"top_provider":{"max_completion_tokens":64000}},
        {"id":"local"},
        {"id":"no-tools","supported_parameters":["temperature"]},
        {"name":"no id"}]}"#;
    let server = Server::start(vec![Script::json(200, list), Script::json(200, "[]")]);
    let provider = provider(&server);
    let models = provider.models(&Cancel::new()).unwrap();
    assert_eq!(models.len(), 3);
    assert_eq!(
        (models[0].id.as_str(), models[0].name.as_str()),
        ("a/b", "B")
    );
    let first = &models[0].capabilities;
    assert!(first.tools && first.images && first.video && !first.images_in_results);
    assert_eq!((first.context, first.output), (Some(200_000), Some(64_000)));
    assert_eq!(first.efforts, [Effort::Low, Effort::Medium, Effort::High]);
    assert_eq!(models[1].capabilities, Capabilities::default());
    assert!(!models[2].capabilities.tools);
    assert!(server.requests()[0].head.starts_with("GET /v1/models "));
    assert!(matches!(
        provider.models(&Cancel::new()),
        Err(ModelError::Protocol(_))
    ));
}
