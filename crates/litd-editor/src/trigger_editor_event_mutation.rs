use std::collections::BTreeMap;

use litd_engine::EngineError;

use super::{
    TriggerEditorProject,
    support::{trigger_editor_error, trigger_editor_error_value},
};
use crate::mcp_trigger_tools::EcaNode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerEventPaletteKind {
    ElapsedGameTime,
    PeriodicTimer,
    UnitDies,
    UnitEntersRegion,
    MapInitialization,
}

impl TriggerEventPaletteKind {
    pub fn operation(self) -> &'static str {
        match self {
            Self::ElapsedGameTime => "elapsed_game_time",
            Self::PeriodicTimer => "periodic_timer",
            Self::UnitDies => "unit_dies",
            Self::UnitEntersRegion => "unit_enters_region",
            Self::MapInitialization => "map_initialization",
        }
    }
}

pub fn replace_default_trigger_event(
    project: &mut TriggerEditorProject,
    trigger_id: &str,
    kind: TriggerEventPaletteKind,
) -> Result<bool, EngineError> {
    replace_trigger_event_operation(project, trigger_id, kind.operation())
}

/// Replace a graph's event list with one deterministic, validated event.
pub fn replace_trigger_event_operation(
    project: &mut TriggerEditorProject,
    trigger_id: &str,
    operation: &str,
) -> Result<bool, EngineError> {
    project.validate()?;
    let graph_index = project
        .graphs
        .iter()
        .position(|graph| graph.trigger_id == trigger_id)
        .ok_or_else(|| {
            trigger_editor_error_value(
                "replace_event.trigger_id",
                format!("unknown trigger graph {trigger_id}"),
            )
        })?;
    let event = match operation {
        "elapsed_game_time" => {
            scalar_event("evt_elapsed_game_time", operation, "elapsed_seconds", "30")
        }
        "periodic_timer" => scalar_event("evt_periodic_timer", operation, "period_seconds", "1"),
        "unit_dies" => {
            let unit_id = project
                .initial_units
                .keys()
                .next()
                .cloned()
                .ok_or_else(|| {
                    trigger_editor_error_value(
                        "replace_event.defaults.unit_id",
                        "no initial unit is available for Unit dies",
                    )
                })?;
            EcaNode {
                node_id: "evt_unit_dies".to_string(),
                operation: operation.to_string(),
                order: 1,
                args: BTreeMap::from([("unit_id".to_string(), unit_id)]),
                variable_refs: Vec::new(),
            }
        }
        "unit_enters_region" => {
            let unit_id = first_key(
                &project.initial_units,
                "replace_event.defaults.unit_id",
                "no initial unit is available for Unit enters region",
            )?;
            let region_id = first_key(
                &project.regions,
                "replace_event.defaults.region_id",
                "no region is available for Unit enters region",
            )?;
            EcaNode {
                node_id: "evt_unit_enters_region".to_string(),
                operation: operation.to_string(),
                order: 1,
                args: BTreeMap::from([
                    ("region_id".to_string(), region_id),
                    ("unit_id".to_string(), unit_id),
                ]),
                variable_refs: Vec::new(),
            }
        }
        "map_initialization" => EcaNode {
            node_id: "evt_map_initialization".to_string(),
            operation: operation.to_string(),
            order: 1,
            args: BTreeMap::new(),
            variable_refs: Vec::new(),
        },
        other => {
            return trigger_editor_error(
                "replace_event.operation",
                format!("unsupported live event operation {other}"),
            );
        }
    };
    if project.graphs[graph_index].events.as_slice() == [event.clone()] {
        return Ok(false);
    }
    let before = project.clone();
    project.graphs[graph_index].events = vec![event];
    if let Err(error) = project.validate() {
        *project = before;
        return Err(error);
    }
    Ok(true)
}

fn scalar_event(node_id: &str, operation: &str, arg_name: &str, value: &str) -> EcaNode {
    EcaNode {
        node_id: node_id.to_string(),
        operation: operation.to_string(),
        order: 1,
        args: BTreeMap::from([(arg_name.to_string(), value.to_string())]),
        variable_refs: Vec::new(),
    }
}

fn first_key<T>(
    values: &BTreeMap<String, T>,
    field: &str,
    reason: &str,
) -> Result<String, EngineError> {
    values
        .keys()
        .next()
        .cloned()
        .ok_or_else(|| trigger_editor_error_value(field, reason))
}
