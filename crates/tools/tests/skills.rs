#![allow(clippy::unwrap_used, clippy::panic)]
//! The built-in skills speak of the tools as they are.

mod common;

use std::collections::BTreeSet;

use common::Bench;
use reframe_skills::{Library, Source};
use reframe_tools::catalogue;
use serde_json::{Value, json};

/// Every text in a value: names, choices, ids, and the names a description lists.
fn words(value: &Value, into: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            into.insert(text.clone());
            let parts = text.split(|letter: char| !letter.is_ascii_lowercase() && letter != '_');
            into.extend(parts.filter(|part| part.contains('_')).map(str::to_owned));
        }
        Value::Array(items) => items.iter().for_each(|item| words(item, into)),
        Value::Object(fields) => {
            for (name, value) in fields {
                into.insert(name.clone());
                words(value, into);
            }
        }
        _ => {}
    }
}

#[test]
fn every_name_in_a_skill_exists() {
    let mut bench = Bench::new();
    let mut known = BTreeSet::new();
    for tool in catalogue() {
        known.insert(tool.name.to_owned());
        words(&tool.parameters, &mut known);
    }
    for of in ["properties", "graphic_properties", "export_presets"] {
        words(&bench.ok("list_catalog", json!({ "of": of })), &mut known);
    }
    // What `listen` measures.
    bench.edit(json!([{ "do": "add_media", "media": bench.video.0 }]));
    words(&bench.ok("listen", json!({})), &mut known);

    let library = Library::built_in();
    known.extend(library.all().iter().map(|skill| skill.name.clone()));
    // Those that others wrote speak of other programs.
    let ours = library
        .all()
        .iter()
        .filter(|skill| skill.source == Source::BuiltIn);
    for skill in ours {
        let text = library.open(skill).unwrap().text;
        let named: Vec<&str> = text.split('`').skip(1).step_by(2).collect();
        assert!(named.len() > 3, "{} names no tools", skill.name);
        for name in named {
            // This one also quotes HTML and CSS, where no name has a `_`.
            if skill.name == "web-scenes" && !name.contains('_') {
                continue;
            }
            assert!(known.contains(name), "{}: there is no {name}", skill.name);
        }
    }
}
