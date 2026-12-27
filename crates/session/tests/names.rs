#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `crates/app/i18n/names.txt` lists the names of effects, filters, presets and the like, so that they can be
//! translated. A project stores only ids, so another language changes nothing in it.

use std::collections::BTreeSet;
use std::path::Path;

use reframe_core::still::purpose::PURPOSES;
use reframe_core::template::{template, template_ids};
use reframe_session::page::ready::READY;
use serde_json::Value;

/// Keys whose texts are shown. Lists of plain ids (`animations_loop`) are shown through `Format.label`.
const SHOWN: [&str; 3] = ["name", "label", "category"];

fn label(id: &str) -> String {
    let text = id.replace('_', " ");
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

fn collect(value: &Value, names: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                match value {
                    // `mp4` is no word.
                    _ if key == "import_endings" => {}
                    Value::String(text) if SHOWN.contains(&key.as_str()) => {
                        names.insert(match key.as_str() {
                            "name" if fields.contains_key("kind") && !fields.contains_key("id") => {
                                label(text)
                            }
                            _ => text.clone(),
                        });
                    }
                    _ => collect(value, names),
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                match item {
                    Value::String(id) => {
                        names.insert(label(id));
                    }
                    _ => collect(item, names),
                }
            }
        }
        _ => {}
    }
}

/// After a new effect or preset: `REFRAME_UPDATE=1 cargo test -p reframe-session --test names`.
#[test]
fn the_list_of_names_is_up_to_date() {
    let registries: Value =
        serde_json::from_str(reframe_session::registries::registries_json()).unwrap();
    let mut names = BTreeSet::new();
    collect(&registries, &mut names);
    names.extend(PURPOSES.iter().map(|purpose| purpose.name.to_owned()));
    for template in template_ids().filter_map(template) {
        names.extend([template.name, template.description]);
    }
    for page in READY {
        names.extend([page.name.to_owned(), page.description.to_owned()]);
    }
    // "16:9" and "srt" are the same everywhere.
    names.retain(|name| name.chars().filter(|c| c.is_alphabetic()).count() > 1);
    let list = names.into_iter().collect::<Vec<_>>().join("\n") + "\n";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/i18n/names.txt");
    if std::env::var_os("REFRAME_UPDATE").is_some() {
        std::fs::write(&path, &list).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        list,
        "see the comment above this test"
    );
}
