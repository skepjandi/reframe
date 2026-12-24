//! Tool schemas in the part of JSON Schema that every provider reads: plain objects, `enum`,
//! `anyOf`, no references, and no null (an argument that is not needed is left out).

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value, json};

pub fn of<T: JsonSchema>() -> Value {
    let settings = SchemaSettings::draft2020_12().with(|settings| {
        settings.meta_schema = None;
        settings.inline_subschemas = true;
    });
    let schema = settings.into_generator().into_root_schema_for::<T>();
    let mut schema = simple(schema.to_value());
    if let Some(fields) = schema.as_object_mut() {
        fields.remove("description");
        fields.entry("properties").or_insert_with(|| json!({}));
    }
    // The same text on every platform, whatever else is built in.
    schema.sort_all_objects();
    schema
}

fn simple(schema: Value) -> Value {
    let Value::Object(fields) = schema else {
        return schema;
    };
    let mut out = Map::new();
    for (name, value) in fields {
        match name.as_str() {
            "title" | "format" | "$schema" | "default" => {}
            "const" => {
                out.insert("enum".into(), json!([value]));
            }
            "oneOf" | "anyOf" => {
                let Value::Array(choices) = value else {
                    continue;
                };
                let null = |choice: &Value| choice.get("type") == Some(&json!("null"));
                let choices = choices.into_iter().filter(|choice| !null(choice));
                let choices: Vec<Value> = choices.map(simple).collect();
                match <[Value; 1]>::try_from(choices) {
                    Ok([only]) => out.extend(only.as_object().cloned().unwrap_or_default()),
                    Err(choices) => {
                        out.insert("anyOf".into(), choices.into());
                    }
                }
            }
            "type" => {
                let not_null = |kinds: Vec<Value>| kinds.into_iter().find(|k| k != "null");
                let value = match value {
                    Value::Array(kinds) => not_null(kinds).unwrap_or_default(),
                    other => other,
                };
                out.insert(name, value);
            }
            "properties" => {
                let Value::Object(fields) = value else {
                    continue;
                };
                let fields = fields
                    .into_iter()
                    .map(|(name, schema)| (name, simple(schema)));
                out.insert(name, Value::Object(fields.collect()));
            }
            "items" => {
                out.insert(name, simple(value));
            }
            "description" => {
                // Lines of a doc comment are one sentence.
                let text = value.as_str().unwrap_or_default().replace('\n', " ");
                out.insert(name, text.into());
            }
            "enum" => {
                let Value::Array(values) = value else {
                    continue;
                };
                let values = values.into_iter().filter(|value| !value.is_null());
                out.insert(name, values.collect());
            }
            _ => {
                out.insert(name, value);
            }
        }
    }
    named_choices(out)
}

/// `anyOf` of single words is an `enum` whose words are explained in its description.
fn named_choices(mut schema: Map<String, Value>) -> Value {
    let Some(Value::Array(choices)) = schema.get("anyOf") else {
        return Value::Object(schema);
    };
    let word = |choice: &Value| {
        let values = choice.get("enum")?.as_array()?;
        choice.get("properties").is_none().then(|| values.clone())
    };
    let Some(words) = choices.iter().map(word).collect::<Option<Vec<_>>>() else {
        return Value::Object(schema);
    };
    let meant = choices.iter().zip(&words).filter_map(|(choice, words)| {
        let meaning = choice.get("description")?.as_str()?;
        let [Value::String(word)] = words.as_slice() else {
            return None;
        };
        Some(format!("{word}: {meaning}"))
    });
    let meant: Vec<String> = meant.collect();
    schema.remove("anyOf");
    schema.insert("type".into(), "string".into());
    schema.insert("enum".into(), words.into_iter().flatten().collect());
    if !meant.is_empty() {
        let before = schema.get("description").and_then(Value::as_str);
        let before = before.map(|text| format!("{text}. ")).unwrap_or_default();
        let text = format!("{before}{}", meant.join("; "));
        schema.insert("description".into(), text.into());
    }
    Value::Object(schema)
}
