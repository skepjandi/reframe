//! Tool calls that arrive in pieces, shared by the adapters.

use serde_json::{Map, Value, json};

use super::{MAX_ARGUMENT_BYTES, MAX_TOOL_CALLS, ModelError, Result, ToolCall};

/// The only key of the arguments of a call whose JSON was broken. No tool has such a parameter, so
/// the tool refuses the call and the model reads what it wrote.
pub(crate) const BROKEN_ARGUMENTS: &str = "invalid_json";

/// One call being written.
#[derive(Debug, Default)]
pub(crate) struct PartialCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

impl PartialCall {
    pub fn push_arguments(&mut self, text: &str) -> Result<()> {
        if self.arguments.len() + text.len() > MAX_ARGUMENT_BYTES {
            return Err(ModelError::TooLarge("the arguments of a tool call"));
        }
        self.arguments.push_str(text);
        Ok(())
    }

    pub fn finish(self) -> Result<ToolCall> {
        if self.name.is_empty() {
            return Err(ModelError::Protocol("a tool call has no name"));
        }
        let arguments = parse_arguments(&self.arguments);
        Ok(ToolCall {
            id: self.id,
            name: self.name,
            arguments,
        })
    }
}

/// Arguments as an object. Nothing at all means no arguments.
pub(crate) fn parse_arguments(text: &str) -> Value {
    if text.trim().is_empty() {
        return Value::Object(Map::new());
    }
    match serde_json::from_str(text) {
        Ok(value @ Value::Object(_)) => value,
        _ => json!({ BROKEN_ARGUMENTS: text }),
    }
}

/// Fails when an answer asks for more tool calls than anyone should run at once.
pub(crate) fn check_count(calls: usize) -> Result<()> {
    if calls > MAX_TOOL_CALLS {
        return Err(ModelError::TooLarge("the number of tool calls"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_always_an_object() {
        assert_eq!(parse_arguments(" "), json!({}));
        assert_eq!(parse_arguments(r#"{"a":1}"#), json!({"a": 1}));
        for broken in ["{\"a\":", "[1]", "\"text\"", "null"] {
            assert_eq!(parse_arguments(broken), json!({"invalid_json": broken}));
        }
    }

    #[test]
    fn limits_hold() {
        let mut call = PartialCall {
            name: "t".into(),
            ..PartialCall::default()
        };
        call.push_arguments(&"x".repeat(MAX_ARGUMENT_BYTES))
            .unwrap();
        assert!(matches!(
            call.push_arguments("x"),
            Err(ModelError::TooLarge(_))
        ));
        assert!(check_count(MAX_TOOL_CALLS).is_ok());
        assert!(check_count(MAX_TOOL_CALLS + 1).is_err());
        assert!(PartialCall::default().finish().is_err());
    }
}
