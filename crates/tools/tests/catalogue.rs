#![allow(clippy::unwrap_used, clippy::panic)]
//! What every tool promises, checked over the whole catalogue.

use std::collections::BTreeSet;

use reframe_session::dispatch::ACTIONS;
use reframe_tools::{Covered, catalogue, coverage, reference};
use serde_json::Value;

/// Calls `see` with the name and the schema of every argument, however deep.
fn arguments(schema: &Value, see: &mut impl FnMut(&str, &Value)) {
    match schema {
        Value::Object(fields) => {
            if let Some(Value::Object(properties)) = fields.get("properties") {
                properties
                    .iter()
                    .for_each(|(name, schema)| see(name, schema));
            }
            fields.values().for_each(|value| arguments(value, see));
        }
        Value::Array(items) => items.iter().for_each(|item| arguments(item, see)),
        _ => {}
    }
}

#[test]
fn every_action_of_the_editor_is_covered_or_left_out_for_a_reason() {
    let covered: Vec<&str> = coverage().iter().map(|(action, _)| *action).collect();
    let once: BTreeSet<&str> = covered.iter().copied().collect();
    assert_eq!(once.len(), covered.len(), "an action is listed twice");
    let actions: BTreeSet<&str> = ACTIONS.iter().copied().collect();
    let new: Vec<_> = actions.difference(&once).collect();
    let gone: Vec<_> = once.difference(&actions).collect();
    assert!(new.is_empty(), "decide how an agent does these: {new:?}");
    assert!(gone.is_empty(), "no such actions any more: {gone:?}");
}

#[test]
fn what_covers_an_action_exists() {
    let tools = catalogue();
    for (action, covered) in coverage() {
        let Covered::By(place) = covered else {
            continue;
        };
        let (tool, edit) = place.split_once(' ').unwrap_or((place, ""));
        let tool = tools.iter().find(|known| known.name == tool);
        let tool = tool.unwrap_or_else(|| panic!("{action}: no tool {place}"));
        let mut words = BTreeSet::from([String::new()]);
        arguments(&tool.parameters, &mut |name, schema| {
            if name == "do" {
                words.insert(schema["enum"][0].as_str().unwrap().to_owned());
            }
        });
        assert!(words.contains(edit), "{action}: no edit {place}");
    }
}

#[test]
fn no_tool_takes_a_path_or_an_address() {
    for tool in catalogue() {
        arguments(&tool.parameters, &mut |name, schema| {
            let about = schema["description"].as_str().unwrap_or_default();
            let words = format!("{name} {about}").to_lowercase();
            for word in ["path", "folder", "directory", "url", "http"] {
                // `export` says that its name is none.
                let denied = words.contains("without folder");
                assert!(
                    denied || !words.contains(word),
                    "{}.{name}: {word}",
                    tool.name
                );
            }
        });
    }
}

#[test]
fn schemas_use_only_what_every_provider_reads() {
    fn check(tool: &str, schema: &Value) {
        let fields = schema
            .as_object()
            .unwrap_or_else(|| panic!("{tool}: {schema}"));
        for (name, value) in fields {
            match name.as_str() {
                "type" => {
                    let kind = value.as_str().unwrap_or_else(|| panic!("{tool}: {value}"));
                    let known = ["object", "array", "string", "integer", "number", "boolean"];
                    assert!(known.contains(&kind), "{tool}: {kind}");
                }
                "properties" => {
                    let fields = value.as_object().unwrap();
                    fields.values().for_each(|field| check(tool, field));
                }
                "anyOf" => {
                    let choices = value.as_array().unwrap();
                    assert!(choices.len() > 1);
                    choices.iter().for_each(|choice| check(tool, choice));
                }
                "items" => check(tool, value),
                "enum" => assert!(value.as_array().unwrap().iter().all(Value::is_string)),
                "additionalProperties" => assert_eq!(value, false),
                "required" | "description" | "minimum" | "maximum" => {}
                other => panic!("{tool}: {other} is not in the common part"),
            }
        }
        if schema["type"] == "object" {
            assert_eq!(schema["additionalProperties"], false, "{tool}: {schema}");
        }
    }
    let tools = catalogue();
    for tool in &tools {
        assert_eq!(tool.parameters["type"], "object", "{}", tool.name);
        check(tool.name, &tool.parameters);
    }
    // It is sent with every request, though providers keep it. About 4 letters make a token, so this
    // is 11,000. Before raising it, look for words that can go. Few models get `watch`.
    let all = tools
        .iter()
        .filter(|t| t.name != "watch")
        .map(|t| t.parameters.to_string().len() + t.description.len());
    let all: usize = all.sum();
    assert!(all < 45_000, "the catalogue has grown to {all} letters");
}

#[test]
fn the_list_is_the_same_every_time() {
    let text = |tools: &[reframe_tools::Tool]| format!("{tools:?}");
    assert_eq!(text(&catalogue()), text(&catalogue()));
}

#[test]
fn the_reference_in_the_wiki_is_up_to_date() {
    let page = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/wiki/agent-tools.md"
    );
    let now = reference();
    if std::env::var_os("UPDATE_REFERENCE").is_some() {
        std::fs::write(page, &now).unwrap();
    }
    let written = std::fs::read_to_string(page).unwrap_or_default();
    assert!(
        written.replace("\r\n", "\n") == now,
        "run UPDATE_REFERENCE=1 cargo test -p reframe-tools --test catalogue"
    );
}
