use std::collections::BTreeMap;

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};

use super::{
    TriggerEditorProject, TriggerEditorVariable,
    support::{
        required_arg, trigger_editor_error, trigger_editor_error_value, validate_single_line,
    },
};
use crate::mcp_trigger_tools::EcaNode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerEditorVariableType {
    Boolean,
    Integer,
    Real,
    String,
}

impl Default for TriggerEditorVariableType {
    fn default() -> Self {
        Self::Boolean
    }
}

pub(super) fn validate_trigger_editor_variable_value(
    variable: &TriggerEditorVariable,
    value: &str,
) -> Result<(), EngineError> {
    validate_single_line("variable.value", value)?;
    let valid = match variable.value_type {
        TriggerEditorVariableType::Boolean => matches!(value, "true" | "false"),
        TriggerEditorVariableType::Integer => value.parse::<i64>().is_ok(),
        TriggerEditorVariableType::Real => value
            .parse::<f64>()
            .map(|number| number.is_finite())
            .unwrap_or(false),
        TriggerEditorVariableType::String => true,
    };
    if !valid {
        return trigger_editor_error(
            "variable.value_type",
            format!(
                "value {value:?} does not match {:?} variable {}",
                variable.value_type, variable.name
            ),
        );
    }
    Ok(())
}

pub(super) fn apply_set_variable_action(
    variables: &mut BTreeMap<String, TriggerEditorVariable>,
    action: &EcaNode,
) -> Result<(), EngineError> {
    let name = required_arg(action, "variable")?;
    let value = required_arg(action, "value")?;
    let variable = variables.get_mut(name).ok_or_else(|| {
        trigger_editor_error_value("action.variable", format!("unknown variable {name}"))
    })?;
    validate_trigger_editor_variable_value(variable, value)?;
    variable.initial_value = value.to_string();
    Ok(())
}

pub fn set_trigger_variable_action_value(
    project: &mut TriggerEditorProject,
    trigger_id: &str,
    node_id: &str,
    variable_name: &str,
    value: &str,
) -> Result<bool, EngineError> {
    project.validate()?;
    let variable = project.variables.get(variable_name).ok_or_else(|| {
        trigger_editor_error_value(
            "edit_variable.variable",
            format!("unknown variable {variable_name}"),
        )
    })?;
    validate_trigger_editor_variable_value(variable, value)?;
    let graph_index = project
        .graphs
        .iter()
        .position(|graph| graph.trigger_id == trigger_id)
        .ok_or_else(|| {
            trigger_editor_error_value(
                "edit_variable.trigger_id",
                format!("unknown trigger graph {trigger_id}"),
            )
        })?;
    let action_index = project.graphs[graph_index]
        .actions
        .iter()
        .position(|action| action.node_id == node_id)
        .ok_or_else(|| {
            trigger_editor_error_value(
                "edit_variable.node_id",
                format!("unknown action node {node_id} in trigger {trigger_id}"),
            )
        })?;
    let action = &project.graphs[graph_index].actions[action_index];
    if action.operation != "set_variable" {
        return trigger_editor_error(
            "edit_variable.operation",
            format!(
                "action {node_id} has operation {}; expected set_variable",
                action.operation
            ),
        );
    }
    let same_variable = action.args.get("variable").map(String::as_str) == Some(variable_name);
    let same_value = action.args.get("value").map(String::as_str) == Some(value);
    if same_variable && same_value {
        return Ok(false);
    }
    let before = project.clone();
    let action = &mut project.graphs[graph_index].actions[action_index];
    action
        .args
        .insert("variable".to_string(), variable_name.to_string());
    action.args.insert("value".to_string(), value.to_string());
    action.variable_refs = vec![variable_name.to_string()];
    if let Err(error) = project.validate() {
        *project = before;
        return Err(error);
    }
    Ok(true)
}
