//! Checks a value against a JSON Schema: the part of the language that every provider reads, which
//! the tools use too.

use serde_json::Value;

const MAX_DEPTH: usize = 12;
const KNOWN: [&str; 13] = [
    "type",
    "description",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "enum",
    "anyOf",
    "minimum",
    "maximum",
    "minItems",
    "maxItems",
    "maxLength",
];

/// Whether a result can be described with it.
pub fn is_usable(schema: &Value) -> Result<(), String> {
    if schema["type"] != "object" {
        return Err("a result is an object".to_owned());
    }
    usable(schema, 0)
}

fn usable(schema: &Value, depth: usize) -> Result<(), String> {
    let fields = schema.as_object().ok_or("a schema is an object")?;
    if depth > MAX_DEPTH {
        return Err("it is too deep".to_owned());
    }
    if let Some(other) = fields.keys().find(|name| !KNOWN.contains(&name.as_str())) {
        return Err(format!("{other:?} is not supported"));
    }
    if let Some(kind) = fields.get("type") {
        let kinds = ["object", "array", "string", "integer", "number", "boolean"];
        if !kind.as_str().is_some_and(|kind| kinds.contains(&kind)) {
            return Err(format!("{kind} is no type"));
        }
    }
    let inner = fields.get("properties").and_then(Value::as_object);
    let choices = fields.get("anyOf").and_then(Value::as_array);
    let inner = inner.into_iter().flat_map(|fields| fields.values());
    let inner = inner
        .chain(choices.into_iter().flatten())
        .chain(fields.get("items"));
    for schema in inner {
        usable(schema, depth + 1)?;
    }
    Ok(())
}

/// Says where `value` differs from `schema`, in words for a model.
pub fn check(schema: &Value, value: &Value) -> Result<(), String> {
    at(schema, value, "result")
}

fn at(schema: &Value, value: &Value, place: &str) -> Result<(), String> {
    if let Some(choices) = schema["anyOf"].as_array() {
        let fits = choices
            .iter()
            .any(|choice| at(choice, value, place).is_ok());
        return fits
            .then_some(())
            .ok_or(format!("{place} fits none of its shapes"));
    }
    if let Some(choices) = schema["enum"].as_array()
        && !choices.contains(value)
    {
        return Err(format!("{place} must be one of {}", schema["enum"]));
    }
    let Some(kind) = schema["type"].as_str() else {
        return Ok(());
    };
    let fits = match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        _ => false,
    };
    if !fits {
        return Err(format!("{place} must be of type {kind}"));
    }
    if let Some(number) = value.as_f64() {
        let least = schema["minimum"]
            .as_f64()
            .is_none_or(|least| number >= least);
        let most = schema["maximum"].as_f64().is_none_or(|most| number <= most);
        if !least || !most {
            return Err(format!("{place} is out of range"));
        }
    }
    let within = |count: usize, least: &str, most: &str| {
        let count = count as u64;
        schema[least].as_u64().is_none_or(|least| count >= least)
            && schema[most].as_u64().is_none_or(|most| count <= most)
    };
    if let Some(text) = value.as_str()
        && !within(text.chars().count(), "", "maxLength")
    {
        return Err(format!(
            "{place} is longer than {} letters",
            schema["maxLength"]
        ));
    }
    if let Some(items) = value.as_array() {
        if !within(items.len(), "minItems", "maxItems") {
            return Err(format!(
                "{place} has {} entries, which is not allowed",
                items.len()
            ));
        }
        for (index, item) in items.iter().enumerate() {
            if let Some(schema) = schema.get("items") {
                at(schema, item, &format!("{place}[{index}]"))?;
            }
        }
    }
    if let Some(fields) = value.as_object() {
        let needed = schema["required"].as_array().into_iter().flatten();
        for name in needed.filter_map(Value::as_str) {
            if !fields.contains_key(name) {
                return Err(format!("{place}.{name} is missing"));
            }
        }
        for (name, value) in fields {
            match schema["properties"].get(name) {
                Some(schema) => at(schema, value, &format!("{place}.{name}"))?,
                None if schema["additionalProperties"] == false => {
                    return Err(format!("{place} has no field {name:?}"));
                }
                None => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_wrong_value_is_told_where_it_is_wrong() {
        let schema = json!({
            "type": "object",
            "properties": {
                "moments": { "type": "array", "maxItems": 2, "items": {
                    "type": "object",
                    "properties": {
                        "media": { "type": "integer", "minimum": 1 },
                        "why": { "type": "string", "maxLength": 5 },
                        "kind": { "enum": ["good", "bad"] },
                        "at": { "anyOf": [{ "type": "string" }, { "type": "number" }] }
                    },
                    "required": ["media"],
                    "additionalProperties": false
                } }
            },
            "required": ["moments"]
        });
        assert_eq!(is_usable(&schema), Ok(()));
        let one = |moment: Value| check(&schema, &json!({ "moments": [moment] }));
        assert_eq!(
            one(json!({ "media": 1, "why": "áéíóú", "kind": "bad", "at": 1.5 })),
            Ok(())
        );
        for (moment, reason) in [
            (json!({}), "result.moments[0].media is missing"),
            (
                json!({ "media": 0 }),
                "result.moments[0].media is out of range",
            ),
            (
                json!({ "media": 1.5 }),
                "result.moments[0].media must be of type integer",
            ),
            (
                json!({ "media": 1, "why": "longer" }),
                "result.moments[0].why is longer than 5 letters",
            ),
            (
                json!({ "media": 1, "kind": "x" }),
                "result.moments[0].kind must be one of [\"good\",\"bad\"]",
            ),
            (
                json!({ "media": 1, "at": true }),
                "result.moments[0].at fits none of its shapes",
            ),
            (
                json!({ "media": 1, "path": "/" }),
                "result.moments[0] has no field \"path\"",
            ),
        ] {
            assert_eq!(one(moment), Err(reason.to_owned()));
        }
        assert!(check(&schema, &json!({ "moments": [{}, {}, {}] })).is_err());
        assert!(check(&schema, &json!([])).is_err());
    }

    #[test]
    fn a_schema_we_cannot_check_is_refused() {
        for schema in [
            json!({ "type": "array" }),
            json!({ "type": "object", "$ref": "x" }),
            json!({ "type": "object", "properties": { "a": { "type": "text" } } }),
            json!({ "type": "object", "properties": { "a": { "oneOf": [] } } }),
            json!("object"),
        ] {
            assert!(is_usable(&schema).is_err(), "{schema}");
        }
    }
}
