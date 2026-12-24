#![allow(clippy::unwrap_used, clippy::panic)]
//! Arguments nobody should send. Whatever comes, the answer is an error or a valid project.

mod common;

use common::Bench;
use proptest::prelude::*;
use reframe_tools::{Call, catalogue};
use serde_json::{Map, Value, json};

fn odd_text() -> impl Strategy<Value = String> {
    prop_oneof![
        // Mostly times and names that exist, or nothing gets past the first check.
        6 => proptest::sample::select(vec!["0", "1.5", "3", "7", "45f", "4", "10"]).prop_map(str::to_owned),
        2 => proptest::sample::select(vec!["opacity", "#ff0000", "circle", "fade", "$a"]).prop_map(str::to_owned),
        1 => Just(String::new()),
        1 => Just("../../etc/passwd".to_owned()),
        1 => Just("NaN".to_owned()),
        1 => Just("-1".to_owned()),
        1 => Just("99999999999999999999999".to_owned()),
        1 => Just("x".repeat(5000)),
        1 => ".{0,12}",
    ]
}

fn odd_number() -> impl Strategy<Value = Value> {
    prop_oneof![
        12 => (0..8_i64).prop_map(Value::from),
        1 => Just(json!(-1)),
        1 => Just(json!(u64::MAX)),
        1 => Just(json!(i64::MIN)),
        1 => Just(json!(1e308)),
        2 => Just(json!(0.1)),
        1 => any::<f64>().prop_map(|n| json!(n)),
    ]
}

/// Values that fit `schema`, but not each other.
fn fitting(schema: &Value) -> BoxedStrategy<Value> {
    if let Some(words) = schema["enum"].as_array() {
        return proptest::sample::select(words.clone()).boxed();
    }
    if let Some(choices) = schema["anyOf"].as_array() {
        let choices: Vec<_> = choices.iter().map(fitting).collect();
        return proptest::strategy::Union::new(choices).boxed();
    }
    match schema["type"].as_str().unwrap() {
        "object" => {
            let required = schema["required"].as_array().cloned().unwrap_or_default();
            let fields = schema["properties"].as_object().unwrap().iter();
            let fields: Vec<_> = fields
                .map(|(name, schema)| {
                    let name = name.clone();
                    let always = required.iter().any(|r| r == name.as_str());
                    let value = prop::option::weighted(0.4, fitting(schema));
                    let value = if always {
                        fitting(schema).prop_map(Some).boxed()
                    } else {
                        value.boxed()
                    };
                    value.prop_map(move |value| value.map(|value| (name.clone(), value)))
                })
                .collect();
            fields
                .prop_map(|fields| {
                    Value::Object(fields.into_iter().flatten().collect::<Map<_, _>>())
                })
                .boxed()
        }
        "array" => prop::collection::vec(fitting(&schema["items"]), 0..3)
            .prop_map(Value::from)
            .boxed(),
        "string" => odd_text().prop_map(Value::from).boxed(),
        "boolean" => any::<bool>().prop_map(Value::from).boxed(),
        _ => odd_number().boxed(),
    }
}

fn anything() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        odd_number(),
        odd_text().prop_map(Value::from),
    ];
    leaf.prop_recursive(6, 40, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::from),
            prop::collection::vec(("[a-z_]{1,10}", inner), 0..6)
                .prop_map(|fields| Value::Object(fields.into_iter().collect())),
        ]
    })
}

#[test]
fn odd_edits_leave_a_valid_project() {
    let mut bench = Bench::new();
    let video = bench.video.0;
    bench.edit(json!([
        { "do": "add_media", "media": video },
        { "do": "add_text", "text": "Hi", "at": "1", "duration": "2" },
        { "do": "add_caption", "text": "Said", "from": "1", "to": "3" }
    ]));
    // What was made so far is not part of what each case takes back.
    bench.turn = bench.state.begin_turn("Reframe", "Odd");
    let tools = catalogue();
    let edits = tools
        .iter()
        .find(|tool| tool.name == "apply_edits")
        .unwrap();
    let edit = fitting(&edits.parameters["properties"]["edits"]["items"]);
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 1500,
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let bench = std::cell::RefCell::new(bench);
    let accepted = std::cell::Cell::new(0);
    runner
        .run(&prop::collection::vec(edit, 1..3), |edits| {
            let bench = &mut *bench.borrow_mut();
            let before = bench.state.project().clone();
            let revision = bench.state.revision();
            let arguments = json!({ "label": "odd", "base_revision": revision, "edits": edits });
            if bench.call("apply_edits", arguments).is_ok() {
                bench.state.project().validate().unwrap();
                accepted.set(accepted.get() + 1);
                // Always from the same project, or it fills up.
                if bench.state.revision() != revision {
                    let turn = bench.turn.clone();
                    bench.state.undo_own_turn(&turn).unwrap();
                    prop_assert_eq!(bench.state.project(), &before);
                }
            } else {
                prop_assert_eq!(bench.state.project(), &before);
            }
            Ok(())
        })
        .unwrap();
    assert!(
        accepted.get() > 50,
        "only {} batches were carried out",
        accepted.get()
    );
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 400, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn no_arguments_break_a_tool(tool in 0..13_usize, arguments in anything()) {
        let name = catalogue()[tool].name;
        let _ = Call::parse(name, &arguments);
    }
}

#[test]
fn a_huge_or_deep_request_is_refused() {
    let mut bench = Bench::new();
    let marker = json!({ "do": "add_marker", "at": "1" });
    let error = bench.edit_fails(vec![marker; 201].into());
    assert_eq!(error.field.as_deref(), Some("edits"));
    let long = json!({ "query": "x".repeat(2 << 20) });
    assert!(bench.call("find_media", long).is_err());
    let mut deep = json!(1);
    for _ in 0..100 {
        deep = json!([deep]);
    }
    assert!(bench.call("get_clips", json!({ "clips": deep })).is_err());
    let not_a_number: Result<Value, _> = serde_json::from_str("{\"intensity\": NaN}");
    assert!(not_a_number.is_err());
}
