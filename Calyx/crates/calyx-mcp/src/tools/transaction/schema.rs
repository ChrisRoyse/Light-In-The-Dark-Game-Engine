use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::protocol::ToolDef;
use crate::schema::{object_schema, string_schema};
use crate::server::{ToolError, ToolResult};

pub(super) fn operation_schema() -> Value {
    json!({
        "oneOf": [
            object_schema(&[
                ("op", enum_string(&["put"]), true),
                ("key", string_schema(), true),
                ("value", json!({}), true),
            ]),
            object_schema(&[
                ("op", enum_string(&["delete"]), true),
                ("key", string_schema(), true),
            ]),
        ]
    })
}

pub(super) fn decode<T: DeserializeOwned>(tool: &str, params: Value) -> ToolResult<T> {
    serde_json::from_value(params)
        .map_err(|err| ToolError::invalid_params(format!("{tool} invalid arguments: {err}")))
}

pub(super) fn def(name: &str, description: &str, use_when: &str, input_schema: Value) -> ToolDef {
    ToolDef {
        name: name.to_string(),
        description: description.to_string(),
        use_when: use_when.to_string(),
        input_schema,
    }
}

fn enum_string(values: &[&str]) -> Value {
    json!({ "type": "string", "enum": values })
}
