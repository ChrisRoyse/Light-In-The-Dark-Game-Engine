//! Fail-loud `TriggerEditorProject` -> runtime trigger-state lowering valve (#728).

use std::collections::{BTreeMap, BTreeSet};

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};

use super::support::{
    required_arg, trigger_editor_error, trigger_editor_error_value, validate_symbol,
};
use super::{TriggerEditorProject, TriggerEditorVariableType};
use crate::mcp_trigger_tools::{
    EcaGraph, EcaNode, MCP_TRIGGER_STATE_SCHEMA, McpTriggerRuntimeState, TriggerValueType,
    TriggerVariable, TriggerVariableScope, validate_mcp_trigger_state,
};

pub const TRIGGER_EDITOR_RUNTIME_STATE_SCHEMA: &str =
    "litd.editor.trigger_editor.runtime_state_lowering.v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerEditorRuntimeStateLowering {
    pub schema: String,
    pub source_project_fingerprint: String,
    pub runtime_state_fingerprint: String,
    pub state: McpTriggerRuntimeState,
}

impl TriggerEditorRuntimeStateLowering {
    /// Re-derive the full artifact from the current source project before packaging.
    pub fn validate_for_project(
        &self,
        project: &TriggerEditorProject,
    ) -> Result<(), EngineError> {
        let expected = lower_trigger_editor_project_to_runtime_state(project)?;
        if self != &expected {
            return trigger_editor_error(
                "runtime_state.lowering",
                "lowering artifact does not match the current TriggerEditorProject",
            );
        }
        Ok(())
    }
}

pub fn lower_trigger_editor_project_to_runtime_state(
    project: &TriggerEditorProject,
) -> Result<TriggerEditorRuntimeStateLowering, EngineError> {
    project.validate()?;
    let variables = lower_variables(project)?;
    let mut spawned_ids = project.initial_units.keys().cloned().collect();
    let graphs = project
        .graphs
        .iter()
        .map(|graph| lower_graph(project, graph, &mut spawned_ids))
        .collect::<Result<Vec<_>, _>>()?;
    let state = McpTriggerRuntimeState {
        schema: MCP_TRIGGER_STATE_SCHEMA.to_string(),
        issue: 920,
        state_id: project.project_id.clone(),
        source_of_truth: "validated TriggerEditorProject runtime-state lowering valve".to_string(),
        update_count: 0,
        variables,
        graphs,
        runtime_cues: Vec::new(),
    };
    validate_mcp_trigger_state(&state)?;
    Ok(TriggerEditorRuntimeStateLowering {
        schema: TRIGGER_EDITOR_RUNTIME_STATE_SCHEMA.to_string(),
        source_project_fingerprint: project.stable_fingerprint()?,
        runtime_state_fingerprint: fingerprint("runtime_state", &state)?,
        state,
    })
}

fn lower_variables(project: &TriggerEditorProject) -> Result<Vec<TriggerVariable>, EngineError> {
    project
        .variables
        .values()
        .map(|variable| {
            if !variable.array_values.is_empty() {
                return trigger_editor_error(
                    format!("runtime_state.variable.{}", variable.name),
                    "array variables are not supported by the deterministic trigger runtime",
                );
            }
            let value_type = match variable.value_type {
                TriggerEditorVariableType::Boolean => TriggerValueType::Boolean,
                TriggerEditorVariableType::Integer => TriggerValueType::Integer,
                TriggerEditorVariableType::String => TriggerValueType::String,
                TriggerEditorVariableType::Real => {
                    return trigger_editor_error(
                        format!("runtime_state.variable.{}", variable.name),
                        "Real variables are not supported by the deterministic trigger runtime",
                    );
                }
            };
            Ok(TriggerVariable {
                name: variable.name.clone(),
                value_type,
                scope: TriggerVariableScope::Global,
                is_array: false,
                initial_value: Some(variable.initial_value.clone()),
                array_size: None,
                array_initial_values: Vec::new(),
            })
        })
        .collect()
}

fn lower_graph(
    project: &TriggerEditorProject,
    graph: &EcaGraph,
    spawned_ids: &mut BTreeSet<String>,
) -> Result<EcaGraph, EngineError> {
    if graph.wasm_escape.is_some() {
        return trigger_editor_error(
            format!("runtime_state.graph.{}.wasm_escape", graph.trigger_id),
            "wasm escape graphs are outside the typed TriggerEditor runtime valve",
        );
    }
    let mut lowered = graph.clone();
    lowered.events = graph
        .events
        .iter()
        .map(|node| lower_event(project, graph, node))
        .collect::<Result<_, _>>()?;
    lowered.conditions = graph
        .conditions
        .iter()
        .map(|node| lower_condition(project, graph, node))
        .collect::<Result<_, _>>()?;
    lowered.actions = graph
        .actions
        .iter()
        .map(|node| lower_action(project, graph, node, spawned_ids))
        .collect::<Result<_, _>>()?;
    Ok(lowered)
}

fn lower_event(
    project: &TriggerEditorProject,
    graph: &EcaGraph,
    node: &EcaNode,
) -> Result<EcaNode, EngineError> {
    match node.operation.as_str() {
        "map_initialization" => exact_node(graph, node, &[], &[], &[]),
        "elapsed_game_time" => {
            exact_node(graph, node, &["elapsed_seconds"], &[], &[])?;
            required_arg(node, "elapsed_seconds")?
                .parse::<u64>()
                .map_err(|_| {
                    valve_error(
                        graph,
                        node,
                        "elapsed_seconds",
                        "must be a whole non-negative integer",
                    )
                })?;
            Ok(node.clone())
        }
        "countdown_timer_expires" => {
            exact_node(graph, node, &["timer_id"], &[], &[])?;
            required_arg(node, "timer_id")?
                .parse::<u32>()
                .map_err(|_| {
                    valve_error(
                        graph,
                        node,
                        "timer_id",
                        "must be an unsigned 32-bit integer",
                    )
                })?;
            Ok(node.clone())
        }
        "unit_dies" => {
            exact_node(graph, node, &["unit_id"], &[], &[])?;
            require_initial_unit(project, graph, node)?;
            Ok(node.clone())
        }
        other => unsupported(graph, node, "event", other),
    }
}

fn lower_condition(
    project: &TriggerEditorProject,
    graph: &EcaGraph,
    node: &EcaNode,
) -> Result<EcaNode, EngineError> {
    match node.operation.as_str() {
        "integer_equal" | "integer_greater_than" | "integer_greater_equal" => {
            exact_node_with_operand_refs(project, graph, node, TriggerEditorVariableType::Integer)
        }
        "boolean_equal" => {
            exact_node_with_operand_refs(project, graph, node, TriggerEditorVariableType::Boolean)
        }
        "game_flag_true" => {
            exact_node(graph, node, &["flag"], &[], &[required_arg(node, "flag")?])?;
            let flag = required_arg(node, "flag")?;
            require_variable_type(
                project,
                graph,
                node,
                flag,
                TriggerEditorVariableType::Boolean,
            )?;
            let mut lowered = node.clone();
            lowered.operation = "boolean_equal".to_string();
            lowered.args = BTreeMap::from([
                ("left".to_string(), flag.to_string()),
                ("right".to_string(), "true".to_string()),
            ]);
            Ok(lowered)
        }
        "unit_alive" => {
            exact_node(graph, node, &["unit_id"], &[], &[])?;
            require_initial_unit(project, graph, node)?;
            Ok(node.clone())
        }
        "unit_in_region" => {
            exact_node(graph, node, &["unit_id", "region_id"], &[], &[])?;
            require_initial_unit(project, graph, node)?;
            let region = required_arg(node, "region_id")?;
            if !project.regions.contains_key(region) {
                return Err(valve_error(
                    graph,
                    node,
                    "region_id",
                    "references an unknown region",
                ));
            }
            let mut lowered = node.clone();
            lowered.args.remove("region_id");
            lowered
                .args
                .insert("region".to_string(), region.to_string());
            Ok(lowered)
        }
        other => unsupported(graph, node, "condition", other),
    }
}

fn lower_action(
    project: &TriggerEditorProject,
    graph: &EcaGraph,
    node: &EcaNode,
    spawned_ids: &mut BTreeSet<String>,
) -> Result<EcaNode, EngineError> {
    match node.operation.as_str() {
        "set_variable" => {
            let variable = required_arg(node, "variable")?;
            exact_node(graph, node, &["variable", "value"], &[], &[variable])?;
            if !project.variables.contains_key(variable) {
                return Err(valve_error(
                    graph,
                    node,
                    "variable",
                    "references an unknown variable",
                ));
            }
            Ok(node.clone())
        }
        "sleep" => {
            exact_node(graph, node, &["duration_ms"], &["reason"], &[])?;
            Ok(node.clone())
        }
        "create_unit_at_point" => {
            exact_node(
                graph,
                node,
                &[
                    "unit_id",
                    "unit_type_id",
                    "owner_player_id",
                    "region_id",
                    "x",
                    "y",
                    "z",
                ],
                &[],
                &[],
            )?;
            validate_spawn_payload(project, graph, node, spawned_ids)?;
            Ok(node.clone())
        }
        other => unsupported(graph, node, "action", other),
    }
}

fn exact_node_with_operand_refs(
    project: &TriggerEditorProject,
    graph: &EcaGraph,
    node: &EcaNode,
    expected_type: TriggerEditorVariableType,
) -> Result<EcaNode, EngineError> {
    let operands = [required_arg(node, "left")?, required_arg(node, "right")?];
    let expected_refs = operands
        .iter()
        .filter(|operand| project.variables.contains_key(**operand))
        .copied()
        .collect::<Vec<_>>();
    exact_node(graph, node, &["left", "right"], &[], &expected_refs)?;
    for operand in operands {
        if project.variables.contains_key(operand) {
            require_variable_type(project, graph, node, operand, expected_type)?;
        } else {
            match expected_type {
                TriggerEditorVariableType::Integer => {
                    operand.parse::<i64>().map_err(|_| {
                        valve_error(
                            graph,
                            node,
                            "operand",
                            "must be an Integer variable or literal",
                        )
                    })?;
                }
                TriggerEditorVariableType::Boolean if !matches!(operand, "true" | "false") => {
                    return Err(valve_error(
                        graph,
                        node,
                        "operand",
                        "must be a Boolean variable or true/false literal",
                    ));
                }
                _ => {}
            }
        }
    }
    Ok(node.clone())
}

fn exact_node(
    graph: &EcaGraph,
    node: &EcaNode,
    required: &[&str],
    optional: &[&str],
    expected_refs: &[&str],
) -> Result<EcaNode, EngineError> {
    let actual = node
        .args
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let required_set = required.iter().copied().collect::<BTreeSet<_>>();
    let allowed = required
        .iter()
        .chain(optional.iter())
        .copied()
        .collect::<BTreeSet<_>>();
    if !required_set.is_subset(&actual) || !actual.is_subset(&allowed) {
        return Err(valve_error(
            graph,
            node,
            "args",
            format!(
                "expected required keys {required:?} and optional keys {optional:?}; got {:?}",
                node.args.keys().collect::<Vec<_>>()
            ),
        ));
    }
    let actual_refs = node
        .variable_refs
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    if actual_refs != expected_refs {
        return Err(valve_error(
            graph,
            node,
            "variable_refs",
            format!("expected {expected_refs:?}; got {actual_refs:?}"),
        ));
    }
    Ok(node.clone())
}

fn validate_spawn_payload(
    project: &TriggerEditorProject,
    graph: &EcaGraph,
    node: &EcaNode,
    spawned_ids: &mut BTreeSet<String>,
) -> Result<(), EngineError> {
    let unit_id = required_arg(node, "unit_id")?;
    validate_symbol("runtime_state.action.unit_id", unit_id)?;
    if !spawned_ids.insert(unit_id.to_string()) {
        return Err(valve_error(
            graph,
            node,
            "unit_id",
            "duplicates an authored unit id",
        ));
    }
    validate_symbol(
        "runtime_state.action.owner_player_id",
        required_arg(node, "owner_player_id")?,
    )?;
    let region_id = required_arg(node, "region_id")?;
    let region = project.regions.get(region_id).ok_or_else(|| {
        valve_error(
            graph,
            node,
            "region_id",
            "references an unknown authored region",
        )
    })?;
    let point = ["x", "y", "z"]
        .map(|key| {
            required_arg(node, key)?
                .parse::<f32>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or_else(|| valve_error(graph, node, key, "must be a finite coordinate"))
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    if point != [region.center.x, region.center.y, region.center.z] {
        return Err(valve_error(
            graph,
            node,
            "position",
            format!("must exactly match region {region_id} center"),
        ));
    }
    Ok(())
}

fn require_initial_unit(
    project: &TriggerEditorProject,
    graph: &EcaGraph,
    node: &EcaNode,
) -> Result<(), EngineError> {
    let unit = required_arg(node, "unit_id")?;
    if !project.initial_units.contains_key(unit) {
        return Err(valve_error(
            graph,
            node,
            "unit_id",
            "references an unknown initial unit",
        ));
    }
    Ok(())
}

fn require_variable_type(
    project: &TriggerEditorProject,
    graph: &EcaGraph,
    node: &EcaNode,
    name: &str,
    expected: TriggerEditorVariableType,
) -> Result<(), EngineError> {
    match project.variables.get(name) {
        Some(variable) if variable.value_type == expected && variable.array_values.is_empty() => {
            Ok(())
        }
        _ => Err(valve_error(
            graph,
            node,
            "variable",
            format!("{name:?} must be a scalar {expected:?} variable"),
        )),
    }
}

fn unsupported<T>(
    graph: &EcaGraph,
    node: &EcaNode,
    kind: &str,
    operation: &str,
) -> Result<T, EngineError> {
    Err(valve_error(
        graph,
        node,
        "operation",
        format!("{kind} {operation:?} is not supported by the typed runtime valve"),
    ))
}

fn valve_error(
    graph: &EcaGraph,
    node: &EcaNode,
    field: &str,
    reason: impl Into<String>,
) -> EngineError {
    trigger_editor_error_value(
        format!(
            "runtime_state.graph.{}.node.{}.{}",
            graph.trigger_id, node.node_id, field
        ),
        reason,
    )
}

fn fingerprint<T: Serialize>(field: &str, value: &T) -> Result<String, EngineError> {
    litd_hash::stable_fingerprint(value).map_err(|error| EngineError::SerializationFailed {
        format: "ron",
        reason: format!("fingerprint trigger editor {field} failed: {error}"),
    })
}

#[cfg(test)]
#[path = "trigger_editor_runtime_state_tests.rs"]
mod tests;
