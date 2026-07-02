use serde_json::{Value, json};

use crate::protocol::ToolDef;
pub(super) use crate::schema::{
    array_schema, boolean_schema, integer_schema, number_schema, object_schema, string_schema,
};

pub(super) fn def(name: &str, description: &str, use_when: &str, input_schema: Value) -> ToolDef {
    ToolDef {
        name: name.to_string(),
        description: description.to_string(),
        use_when: use_when.to_string(),
        input_schema,
    }
}

pub(super) fn lifecycle_def(name: &str, description: &str, use_when: &str) -> ToolDef {
    def(
        name,
        description,
        use_when,
        object_schema(&[
            ("vault", string_schema(), true),
            ("slot", integer_schema(), true),
        ]),
    )
}

pub(super) fn consensus_def(name: &str, description: &str, use_when: &str) -> ToolDef {
    def(
        name,
        description,
        use_when,
        object_schema(&[
            ("vault", string_schema(), true),
            ("cx_id", string_schema(), true),
            ("slot", integer_schema(), false),
        ]),
    )
}

pub(super) fn modality_schema() -> Value {
    enum_string(&[
        "text",
        "code",
        "image",
        "audio",
        "video",
        "structured",
        "mixed",
    ])
}

pub(super) fn enum_string(values: &[&str]) -> Value {
    json!({ "type": "string", "enum": values })
}

pub(super) fn integer_range(min: usize, max: usize) -> Value {
    json!({ "type": "integer", "minimum": min, "maximum": max })
}

pub(super) fn value_schema() -> Value {
    json!({ "oneOf": [boolean_schema(), number_schema()] })
}
