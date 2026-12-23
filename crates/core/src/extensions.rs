//! Data that another program, or a later reframe, keeps in a project. Nothing here reads it: it
//! is kept through every edit and written back as it was.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::effects::valid_identifier;
use crate::visual::{FieldResult, check};

pub const MAX_EXTENSIONS: usize = 64;
pub const MAX_EXTENSION_DEPTH: usize = 16;
/// The most all extensions of a project may take as compact JSON.
pub const MAX_EXTENSION_BYTES: usize = 1024 * 1024;

/// Values by namespaced name, for example `com.example.rating`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct Extensions(pub BTreeMap<String, Value>);

impl Extensions {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn validate(&self) -> FieldResult {
        check(self.0.len() <= MAX_EXTENSIONS, "extensions")?;
        for (name, value) in &self.0 {
            check(
                valid_identifier(name) && name.contains('.'),
                "extensions.name",
            )?;
            check(depth_within(value, MAX_EXTENSION_DEPTH), "extensions.depth")?;
        }
        Ok(())
    }

    /// How much this takes as compact JSON; more than any limit when it cannot be written.
    pub(crate) fn bytes(&self) -> usize {
        if self.is_empty() {
            return 0;
        }
        serde_json::to_vec(self).map_or(usize::MAX, |json| json.len())
    }
}

fn depth_within(value: &Value, left: usize) -> bool {
    let Some(next) = left.checked_sub(1) else {
        return false;
    };
    match value {
        Value::Array(items) => items.iter().all(|item| depth_within(item, next)),
        Value::Object(fields) => fields.values().all(|item| depth_within(item, next)),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(name: &str, value: Value) -> Extensions {
        Extensions(BTreeMap::from([(name.to_owned(), value)]))
    }

    #[test]
    fn names_carry_a_namespace_and_values_are_bounded() {
        assert!(
            one("com.example.rating", json!({"stars": 4}))
                .validate()
                .is_ok()
        );
        for name in ["rating", "", "com example.x", ".x"] {
            assert!(one(name, json!(1)).validate().is_err(), "{name:?}");
        }
        let mut deep = json!(1);
        for _ in 0..MAX_EXTENSION_DEPTH - 1 {
            deep = json!([deep]);
        }
        assert!(one("a.b", deep.clone()).validate().is_ok());
        assert!(one("a.b", json!([deep])).validate().is_err());
        let many = (0..=MAX_EXTENSIONS).map(|n| (format!("a.b{n}"), json!(n)));
        assert!(Extensions(many.collect()).validate().is_err());
    }
}
