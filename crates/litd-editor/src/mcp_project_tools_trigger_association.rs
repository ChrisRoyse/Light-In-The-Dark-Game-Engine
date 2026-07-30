use std::collections::BTreeMap;

use litd_engine::EngineError;
use serde::Serialize;
use serde_json::Value;

use super::{
    LitdWorldProject, MCP_LITDWORLD_LEGACY_SCHEMA, MCP_LITDWORLD_SCHEMA, invalid_mcp_project,
    mcp_project_tools_validation::validate_id,
};
use crate::{history::stable_fingerprint, trigger_editor::TriggerEditorProject};

const TRIGGER_ASSOCIATION_SCHEMA: &str = "litd.project.trigger-association.v1";
const TRIGGER_PROJECT_FIELD: &str = "trigger_editor_project";
const TRIGGER_BINDINGS_FIELD: &str = "trigger_player_bindings";
const TRIGGER_FINGERPRINT_FIELD: &str = "trigger_association_fingerprint";

#[derive(Serialize)]
struct TriggerAssociationFingerprintInput<'a> {
    schema: &'static str,
    trigger_editor_project: &'a TriggerEditorProject,
    trigger_player_bindings: &'a BTreeMap<String, u8>,
}

pub fn trigger_association_fingerprint(
    trigger_editor_project: &TriggerEditorProject,
    trigger_player_bindings: &BTreeMap<String, u8>,
) -> Result<String, EngineError> {
    stable_fingerprint(&TriggerAssociationFingerprintInput {
        schema: TRIGGER_ASSOCIATION_SCHEMA,
        trigger_editor_project,
        trigger_player_bindings,
    })
}

pub fn replace_project_trigger_association(
    project: &mut LitdWorldProject,
    trigger_editor_project: Option<TriggerEditorProject>,
    trigger_player_bindings: BTreeMap<String, u8>,
) -> Result<(), EngineError> {
    let fingerprint = match trigger_editor_project.as_ref() {
        Some(trigger_project) => {
            validate_trigger_association_values(trigger_project, &trigger_player_bindings)?;
            Some(trigger_association_fingerprint(
                trigger_project,
                &trigger_player_bindings,
            )?)
        }
        None => {
            if !trigger_player_bindings.is_empty() {
                return Err(invalid_mcp_project(
                    TRIGGER_BINDINGS_FIELD,
                    "player bindings require an owned trigger editor project",
                ));
            }
            None
        }
    };
    project.trigger_editor_project = trigger_editor_project;
    project.trigger_player_bindings = trigger_player_bindings;
    project.trigger_association_fingerprint = fingerprint;
    Ok(())
}

pub(super) fn validate_project_trigger_association(
    project: &LitdWorldProject,
) -> Result<(), EngineError> {
    match (
        project.trigger_editor_project.as_ref(),
        project.trigger_association_fingerprint.as_ref(),
    ) {
        (Some(trigger_project), Some(fingerprint)) => {
            validate_trigger_association_values(trigger_project, &project.trigger_player_bindings)?;
            let expected =
                trigger_association_fingerprint(trigger_project, &project.trigger_player_bindings)?;
            if fingerprint != &expected {
                return Err(invalid_mcp_project(
                    TRIGGER_FINGERPRINT_FIELD,
                    "fingerprint does not match the owned trigger project and player bindings",
                ));
            }
        }
        (None, None) if project.trigger_player_bindings.is_empty() => {}
        (None, _) => {
            return Err(invalid_mcp_project(
                TRIGGER_PROJECT_FIELD,
                "trigger fingerprint or player bindings exist without an owned trigger project",
            ));
        }
        (Some(_), None) => {
            return Err(invalid_mcp_project(
                TRIGGER_FINGERPRINT_FIELD,
                "owned trigger project requires an association fingerprint",
            ));
        }
    }
    Ok(())
}

fn validate_trigger_association_values(
    trigger_project: &TriggerEditorProject,
    trigger_player_bindings: &BTreeMap<String, u8>,
) -> Result<(), EngineError> {
    trigger_project.validate()?;
    for player_id in trigger_player_bindings.keys() {
        validate_id("trigger_player_bindings.player_id", player_id)?;
    }
    Ok(())
}

pub(super) fn deserialize_litdworld_project(
    project_bytes: &[u8],
) -> Result<LitdWorldProject, EngineError> {
    let mut value: Value = serde_json::from_slice(project_bytes)
        .map_err(|error| project_json_error(format!("parse archive project entry: {error}")))?;
    let schema = value
        .get("schema")
        .and_then(Value::as_str)
        .ok_or_else(|| project_json_error("project schema must be a string"))?;
    if schema == MCP_LITDWORLD_LEGACY_SCHEMA {
        migrate_legacy_project(&mut value)?;
    }
    serde_json::from_value(value)
        .map_err(|error| project_json_error(format!("parse archive project entry: {error}")))
}

fn migrate_legacy_project(value: &mut Value) -> Result<(), EngineError> {
    let object = value
        .as_object_mut()
        .ok_or_else(|| project_json_error("project entry must be an object"))?;
    for field in [
        TRIGGER_PROJECT_FIELD,
        TRIGGER_BINDINGS_FIELD,
        TRIGGER_FINGERPRINT_FIELD,
    ] {
        if object.contains_key(field) {
            return Err(project_json_error(format!(
                "legacy project must not contain v2 field {field}"
            )));
        }
    }
    object.insert(
        "schema".to_string(),
        Value::String(MCP_LITDWORLD_SCHEMA.to_string()),
    );
    object.insert(TRIGGER_PROJECT_FIELD.to_string(), Value::Null);
    object.insert(
        TRIGGER_BINDINGS_FIELD.to_string(),
        Value::Object(Default::default()),
    );
    object.insert(TRIGGER_FINGERPRINT_FIELD.to_string(), Value::Null);
    Ok(())
}

fn project_json_error(reason: impl ToString) -> EngineError {
    EngineError::SerializationFailed {
        format: "litdworld-project-json",
        reason: reason.to_string(),
    }
}
