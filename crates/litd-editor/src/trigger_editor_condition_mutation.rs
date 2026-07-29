use std::collections::{BTreeMap, BTreeSet};

use litd_engine::EngineError;

use super::{
    TriggerEditorProject, TriggerEditorVariableType,
    support::{trigger_editor_error, trigger_editor_error_value},
};
use crate::mcp_trigger_tools::EcaNode;

/// Append a `game_flag_true` condition using the first stable Boolean variable.
pub fn append_default_game_flag_condition(
    project: &mut TriggerEditorProject,
    trigger_id: &str,
) -> Result<EcaNode, EngineError> {
    project.validate()?;
    let variable_name = project
        .variables
        .values()
        .find(|variable| {
            variable.value_type == TriggerEditorVariableType::Boolean
                && variable.array_values.is_empty()
        })
        .map(|variable| variable.name.clone())
        .ok_or_else(|| {
            trigger_editor_error_value(
                "append_condition.defaults.variable",
                "no Boolean variable is available for Game flag is true",
            )
        })?;
    let graph_index = project
        .graphs
        .iter()
        .position(|graph| graph.trigger_id == trigger_id)
        .ok_or_else(|| {
            trigger_editor_error_value(
                "append_condition.trigger_id",
                format!("unknown trigger graph {trigger_id}"),
            )
        })?;
    let graph = &project.graphs[graph_index];
    let mut seen_orders = BTreeSet::new();
    for condition in &graph.conditions {
        if !seen_orders.insert(condition.order) {
            return trigger_editor_error(
                "append_condition.order",
                format!("duplicate condition order {}", condition.order),
            );
        }
    }
    let order = graph
        .conditions
        .iter()
        .map(|condition| condition.order)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| {
            trigger_editor_error_value("append_condition.order", "condition order exhausted")
        })?;
    let node_id = next_condition_node_id(graph)?;
    let condition = EcaNode {
        node_id,
        operation: "game_flag_true".to_string(),
        order,
        args: BTreeMap::from([("flag".to_string(), variable_name.clone())]),
        variable_refs: vec![variable_name],
    };
    let before = project.clone();
    project.graphs[graph_index]
        .conditions
        .push(condition.clone());
    if let Err(error) = project.validate() {
        *project = before;
        return Err(error);
    }
    Ok(condition)
}

fn next_condition_node_id(
    graph: &crate::mcp_trigger_tools::EcaGraph,
) -> Result<String, EngineError> {
    const PREFIX: &str = "cond_game_flag_";
    let next_suffix = graph
        .events
        .iter()
        .chain(graph.conditions.iter())
        .chain(graph.actions.iter())
        .filter_map(|node| node.node_id.strip_prefix(PREFIX))
        .filter_map(|suffix| suffix.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| {
            trigger_editor_error_value(
                "append_condition.node_id",
                "condition node id suffix exhausted",
            )
        })?;
    let node_id = format!("{PREFIX}{next_suffix}");
    let duplicate = graph
        .events
        .iter()
        .chain(graph.conditions.iter())
        .chain(graph.actions.iter())
        .any(|node| node.node_id == node_id);
    if duplicate {
        return trigger_editor_error(
            "append_condition.node_id",
            format!("duplicate node id {node_id}"),
        );
    }
    Ok(node_id)
}
