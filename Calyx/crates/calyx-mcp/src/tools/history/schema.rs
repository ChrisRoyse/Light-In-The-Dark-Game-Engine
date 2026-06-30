use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::protocol::ToolDef;
use crate::schema::integer_schema;
use crate::server::{ToolError, ToolResult};

pub(super) fn version_fields() -> Vec<(&'static str, Value, bool)> {
    vec![
        ("snapshot_seq", integer_schema(), false),
        ("as_of_millis", integer_schema(), false),
    ]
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
