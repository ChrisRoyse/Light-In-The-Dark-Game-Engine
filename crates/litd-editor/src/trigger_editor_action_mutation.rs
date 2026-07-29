use std::collections::BTreeSet;

use litd_engine::EngineError;

use super::{
    TriggerEditorProject,
    support::{trigger_editor_error, trigger_editor_error_value},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerActionMove {
    Earlier,
    Later,
}

/// Move one action by one position in its graph's authored execution order.
///
/// The project is validated before and after the edit. Duplicate action orders
/// are rejected because they make "adjacent" ambiguous, and a failed post-edit
/// validation restores the complete pre-edit project.
pub fn move_trigger_action(
    project: &mut TriggerEditorProject,
    trigger_id: &str,
    node_id: &str,
    direction: TriggerActionMove,
) -> Result<bool, EngineError> {
    project.validate()?;
    let graph_index = project
        .graphs
        .iter()
        .position(|graph| graph.trigger_id == trigger_id)
        .ok_or_else(|| {
            trigger_editor_error_value(
                "move_action.trigger_id",
                format!("unknown trigger graph {trigger_id}"),
            )
        })?;
    let graph = &project.graphs[graph_index];
    let mut seen_orders = BTreeSet::new();
    for action in &graph.actions {
        if !seen_orders.insert(action.order) {
            return trigger_editor_error(
                "move_action.order",
                format!("duplicate action order {}", action.order),
            );
        }
    }
    let mut ordered_indices = (0..graph.actions.len()).collect::<Vec<_>>();
    ordered_indices.sort_by_key(|index| graph.actions[*index].order);
    let position = ordered_indices
        .iter()
        .position(|index| graph.actions[*index].node_id == node_id)
        .ok_or_else(|| {
            trigger_editor_error_value(
                "move_action.node_id",
                format!("unknown action node {node_id} in trigger {trigger_id}"),
            )
        })?;
    let adjacent_position = match direction {
        TriggerActionMove::Earlier if position > 0 => position - 1,
        TriggerActionMove::Later if position + 1 < ordered_indices.len() => position + 1,
        TriggerActionMove::Earlier | TriggerActionMove::Later => return Ok(false),
    };
    let action_index = ordered_indices[position];
    let adjacent_index = ordered_indices[adjacent_position];
    let before = project.clone();
    let action_order = project.graphs[graph_index].actions[action_index].order;
    let adjacent_order = project.graphs[graph_index].actions[adjacent_index].order;
    project.graphs[graph_index].actions[action_index].order = adjacent_order;
    project.graphs[graph_index].actions[adjacent_index].order = action_order;
    if let Err(error) = project.validate() {
        *project = before;
        return Err(error);
    }
    Ok(true)
}
