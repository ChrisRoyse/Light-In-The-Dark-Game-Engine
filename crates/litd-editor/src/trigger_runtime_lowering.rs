//! #1851: lower authored ECA trigger graphs to the RUNTIME-EXECUTABLE
//! [`LoweredTriggerGraph`] the packaged `.litdgame` carries.
//!
//! This closes the root-cause gap the issue names: the pre-#1851
//! `lower_trigger_state` (organization lowering, #833/#835) dropped every
//! event/condition/action, so no authored trigger could ever fire in a packaged
//! game. This valve maps the authored `EcaGraph` nodes to the TYPED engine enums.
//! Doctrine: any authored construct outside the #1851 first-cut runtime scope is
//! rejected FAIL-LOUD with a typed error naming the construct and the tracking
//! issue -- NEVER silently dropped. `unit_enters_region` / region constructs are
//! #1856 scope and get their own explicit rejection message.
//!
//! First-cut scope executed by the session evaluator:
//! - events: map_initialization, elapsed_game_time (integer seconds -> ticks),
//!   countdown_timer_expires, unit_dies
//! - conditions: unit_alive, integer_equal/greater_than/greater_equal,
//!   boolean_equal (operands: literal or declared variable)
//! - actions: kill_unit, move_unit, order_unit (cell targets), set_variable
//!   (+ the typed set_*_variable forms), fire_trigger
//! - variables: global Integer/Boolean/String scalars
//!
//! Unit references are AUTHORED OBJECT IDS, resolved here against the same
//! object-id -> runtime-handle map `lower_runtime_datasets` assigns to placed
//! units, so a trigger naming a unit that is not placed on the map fails loud at
//! lowering, never at runtime.

use std::collections::BTreeMap;

use litd_engine::EngineError;
use litd_engine::game_runtime::{
    CompareOp, FlagOperand, IntOperand, LoweredTrigger, LoweredTriggerGraph, TriggerAction,
    TriggerCondition, TriggerEvent, TriggerValue, TriggerVarInit, lower_trigger_graph,
};

use crate::mcp_trigger_tools::{
    EcaGraph, EcaNode, McpTriggerRuntimeState, TriggerValueType, TriggerVariable,
};

fn scope_error<T>(field: &str, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::GamePackageInvalidConfig {
        field: format!("litd_editor.trigger_runtime_lowering.{field}"),
        reason: reason.into(),
    })
}

/// Lower the persisted trigger state into the runtime-executable graph. `tick_rate`
/// converts authored elapsed SECONDS to deterministic ticks; `unit_handles` maps
/// authored placed-unit object ids to runtime unit handles.
pub fn lower_trigger_graphs_for_runtime(
    state: &McpTriggerRuntimeState,
    tick_rate: u32,
    unit_handles: &BTreeMap<String, u32>,
) -> Result<LoweredTriggerGraph, EngineError> {
    if tick_rate == 0 {
        return scope_error("tick_rate", "tick_rate must be non-zero");
    }
    let mut variables = Vec::with_capacity(state.variables.len());
    for variable in &state.variables {
        variables.push(lower_variable(variable)?);
    }
    let mut triggers = Vec::with_capacity(state.graphs.len());
    for graph in &state.graphs {
        triggers.push(lower_graph(graph, state, tick_rate, unit_handles)?);
    }
    lower_trigger_graph(variables, triggers)
}

fn lower_variable(variable: &TriggerVariable) -> Result<TriggerVarInit, EngineError> {
    let name = variable.name.as_str();
    if variable.is_array {
        return scope_error(
            name,
            format!(
                "array variable {name} is outside the #1851 first-cut runtime scope \
                 (scalar integer/boolean/string only); arrays stay authoring-only for now"
            ),
        );
    }
    let initial = variable.initial_value.as_deref();
    let value = match variable.value_type {
        TriggerValueType::Integer => TriggerValue::Integer(match initial {
            Some(text) => text.trim().parse::<i64>().map_err(|error| {
                EngineError::GamePackageInvalidConfig {
                    field: format!("litd_editor.trigger_runtime_lowering.{name}"),
                    reason: format!("initial value {text:?} is not an integer: {error}"),
                }
            })?,
            None => 0,
        }),
        TriggerValueType::Boolean => TriggerValue::Flag(match initial {
            Some("true") => true,
            Some("false") | None => false,
            Some(other) => {
                return scope_error(name, format!("initial value {other:?} is not a boolean"));
            }
        }),
        TriggerValueType::String => TriggerValue::Text(initial.unwrap_or_default().to_string()),
        other => {
            return scope_error(
                name,
                format!(
                    "variable {name} has type {other:?}, outside the #1851 first-cut runtime \
                     scope (integer/boolean/string); region-typed data is #1856"
                ),
            );
        }
    };
    Ok(TriggerVarInit {
        name: name.to_string(),
        value,
    })
}

fn lower_graph(
    graph: &EcaGraph,
    state: &McpTriggerRuntimeState,
    tick_rate: u32,
    unit_handles: &BTreeMap<String, u32>,
) -> Result<LoweredTrigger, EngineError> {
    let id = graph.trigger_id.as_str();
    if graph.wasm_escape.is_some() {
        return scope_error(
            id,
            format!(
                "trigger {id} carries a wasm escape, outside the #1851 first-cut runtime \
                 scope (typed ECA nodes only)"
            ),
        );
    }
    let mut events = Vec::new();
    for node in ordered(&graph.events) {
        events.push(lower_event(id, node, tick_rate, unit_handles)?);
    }
    let mut conditions = Vec::new();
    for node in ordered(&graph.conditions) {
        conditions.push(lower_condition(id, node, state, unit_handles)?);
    }
    let mut actions = Vec::new();
    for node in ordered(&graph.actions) {
        actions.push(lower_action(id, node, state, unit_handles)?);
    }
    Ok(LoweredTrigger {
        trigger_id: id.to_string(),
        enabled: graph.enabled,
        initially_on: graph.initially_on,
        events,
        conditions,
        actions,
    })
}

/// Authored nodes in ascending `order` -- the deterministic evaluation order.
fn ordered(nodes: &[EcaNode]) -> Vec<&EcaNode> {
    let mut sorted: Vec<&EcaNode> = nodes.iter().collect();
    sorted.sort_by_key(|node| node.order);
    sorted
}

fn arg<'a>(trigger: &str, node: &'a EcaNode, key: &str) -> Result<&'a str, EngineError> {
    node.args
        .get(key)
        .map(String::as_str)
        .ok_or_else(|| EngineError::GamePackageInvalidConfig {
            field: format!(
                "litd_editor.trigger_runtime_lowering.{trigger}.{}",
                node.node_id
            ),
            reason: format!("{} node needs a {key:?} arg", node.operation),
        })
}

fn parse_u32(trigger: &str, node: &EcaNode, key: &str) -> Result<u32, EngineError> {
    let text = arg(trigger, node, key)?;
    text.trim()
        .parse::<u32>()
        .map_err(|error| EngineError::GamePackageInvalidConfig {
            field: format!(
                "litd_editor.trigger_runtime_lowering.{trigger}.{}",
                node.node_id
            ),
            reason: format!("{key} {text:?} is not a u32: {error}"),
        })
}

fn parse_i32(trigger: &str, node: &EcaNode, key: &str) -> Result<i32, EngineError> {
    let text = arg(trigger, node, key)?;
    text.trim()
        .parse::<i32>()
        .map_err(|error| EngineError::GamePackageInvalidConfig {
            field: format!(
                "litd_editor.trigger_runtime_lowering.{trigger}.{}",
                node.node_id
            ),
            reason: format!("{key} {text:?} is not an i32: {error}"),
        })
}

fn resolve_unit(
    trigger: &str,
    node: &EcaNode,
    unit_handles: &BTreeMap<String, u32>,
) -> Result<u32, EngineError> {
    let name = arg(trigger, node, "unit_id")?;
    unit_handles
        .get(name)
        .copied()
        .ok_or_else(|| EngineError::GamePackageInvalidConfig {
            field: format!(
                "litd_editor.trigger_runtime_lowering.{trigger}.{}",
                node.node_id
            ),
            reason: format!(
                "unit_id {name:?} does not name a placed unit object (no runtime handle)"
            ),
        })
}

fn lower_event(
    trigger: &str,
    node: &EcaNode,
    tick_rate: u32,
    unit_handles: &BTreeMap<String, u32>,
) -> Result<TriggerEvent, EngineError> {
    match node.operation.as_str() {
        "map_initialization" => Ok(TriggerEvent::MapInitialization),
        "elapsed_game_time" => {
            let text = arg(trigger, node, "elapsed_seconds")?;
            let seconds =
                text.trim()
                    .parse::<u64>()
                    .map_err(|_| EngineError::GamePackageInvalidConfig {
                        field: format!(
                            "litd_editor.trigger_runtime_lowering.{trigger}.{}",
                            node.node_id
                        ),
                        reason: format!(
                            "elapsed_seconds {text:?} must be a whole non-negative integer \
                         (fractional seconds are outside the #1851 first-cut scope)"
                        ),
                    })?;
            let elapsed_ticks = seconds
                .checked_mul(u64::from(tick_rate))
                .ok_or_else(|| EngineError::GamePackageInvalidConfig {
                    field: format!("litd_editor.trigger_runtime_lowering.{trigger}"),
                    reason: format!("elapsed_seconds {seconds} overflows the tick clock"),
                })?
                .max(1);
            Ok(TriggerEvent::ElapsedGameTime { elapsed_ticks })
        }
        "countdown_timer_expires" => Ok(TriggerEvent::CountdownTimerExpires {
            timer: parse_u32(trigger, node, "timer_id")?,
        }),
        "unit_dies" => Ok(TriggerEvent::UnitDies {
            unit: resolve_unit(trigger, node, unit_handles)?,
        }),
        "unit_enters_region" | "unit_leaves_region" | "region_becomes_active" => scope_error(
            trigger,
            format!(
                "event {:?} needs the runtime region system, which is #1856 scope; \
                 it cannot be lowered under #1851",
                node.operation
            ),
        ),
        other => scope_error(
            trigger,
            format!(
                "event {other:?} is outside the #1851 first-cut runtime scope \
                 (map_initialization, elapsed_game_time, countdown_timer_expires, unit_dies)"
            ),
        ),
    }
}

/// Resolve an authored operand string: a declared variable name wins; otherwise it
/// must parse as a literal of the required type.
fn int_operand(
    trigger: &str,
    node: &EcaNode,
    state: &McpTriggerRuntimeState,
    key: &str,
) -> Result<IntOperand, EngineError> {
    let text = arg(trigger, node, key)?;
    if let Some(variable) = state.variables.iter().find(|v| v.name == text) {
        if variable.value_type != TriggerValueType::Integer || variable.is_array {
            return scope_error(
                trigger,
                format!("operand {text:?} must be a scalar Integer variable"),
            );
        }
        return Ok(IntOperand::Variable(text.to_string()));
    }
    match text.trim().parse::<i64>() {
        Ok(value) => Ok(IntOperand::Literal(value)),
        Err(_) => scope_error(
            trigger,
            format!("operand {text:?} is neither a declared variable nor an integer literal"),
        ),
    }
}

fn flag_operand(
    trigger: &str,
    node: &EcaNode,
    state: &McpTriggerRuntimeState,
    key: &str,
) -> Result<FlagOperand, EngineError> {
    let text = arg(trigger, node, key)?;
    if let Some(variable) = state.variables.iter().find(|v| v.name == text) {
        if variable.value_type != TriggerValueType::Boolean || variable.is_array {
            return scope_error(
                trigger,
                format!("operand {text:?} must be a scalar Boolean variable"),
            );
        }
        return Ok(FlagOperand::Variable(text.to_string()));
    }
    match text.trim() {
        "true" => Ok(FlagOperand::Literal(true)),
        "false" => Ok(FlagOperand::Literal(false)),
        _ => scope_error(
            trigger,
            format!("operand {text:?} is neither a declared variable nor true/false"),
        ),
    }
}

fn lower_condition(
    trigger: &str,
    node: &EcaNode,
    state: &McpTriggerRuntimeState,
    unit_handles: &BTreeMap<String, u32>,
) -> Result<TriggerCondition, EngineError> {
    let compare = |op: CompareOp| -> Result<TriggerCondition, EngineError> {
        Ok(TriggerCondition::IntegerCompare {
            op,
            left: int_operand(trigger, node, state, "left")?,
            right: int_operand(trigger, node, state, "right")?,
        })
    };
    match node.operation.as_str() {
        "unit_alive" => Ok(TriggerCondition::UnitAlive {
            unit: resolve_unit(trigger, node, unit_handles)?,
        }),
        "integer_equal" => compare(CompareOp::Equal),
        "integer_greater_than" => compare(CompareOp::GreaterThan),
        "integer_greater_equal" => compare(CompareOp::GreaterEqual),
        "boolean_equal" => Ok(TriggerCondition::FlagEquals {
            left: flag_operand(trigger, node, state, "left")?,
            right: flag_operand(trigger, node, state, "right")?,
        }),
        "unit_in_region" => scope_error(
            trigger,
            format!(
                "condition {:?} needs the runtime region system, which is #1856 scope",
                node.operation
            ),
        ),
        other => scope_error(
            trigger,
            format!(
                "condition {other:?} is outside the #1851 first-cut runtime scope \
                 (unit_alive, integer_equal/greater_than/greater_equal, boolean_equal)"
            ),
        ),
    }
}

fn set_variable_action(
    trigger: &str,
    node: &EcaNode,
    state: &McpTriggerRuntimeState,
    name_key: &str,
) -> Result<TriggerAction, EngineError> {
    let name = arg(trigger, node, name_key)?;
    let value_text = arg(trigger, node, "value")?;
    let declared = state
        .variables
        .iter()
        .find(|v| v.name == name)
        .ok_or_else(|| EngineError::GamePackageInvalidConfig {
            field: format!(
                "litd_editor.trigger_runtime_lowering.{trigger}.{}",
                node.node_id
            ),
            reason: format!("set_variable targets undeclared variable {name:?}"),
        })?;
    let value = match declared.value_type {
        TriggerValueType::Integer => {
            TriggerValue::Integer(value_text.trim().parse::<i64>().map_err(|error| {
                EngineError::GamePackageInvalidConfig {
                    field: format!("litd_editor.trigger_runtime_lowering.{trigger}"),
                    reason: format!("value {value_text:?} is not an integer: {error}"),
                }
            })?)
        }
        TriggerValueType::Boolean => match value_text {
            "true" => TriggerValue::Flag(true),
            "false" => TriggerValue::Flag(false),
            other => {
                return scope_error(trigger, format!("value {other:?} is not a boolean"));
            }
        },
        TriggerValueType::String => TriggerValue::Text(value_text.to_string()),
        other => {
            return scope_error(
                trigger,
                format!("set_variable on {other:?}-typed variable is outside the #1851 scope"),
            );
        }
    };
    Ok(TriggerAction::SetVariable {
        name: name.to_string(),
        value,
    })
}

fn lower_action(
    trigger: &str,
    node: &EcaNode,
    state: &McpTriggerRuntimeState,
    unit_handles: &BTreeMap<String, u32>,
) -> Result<TriggerAction, EngineError> {
    let reject_region_target = |key: &str| -> Result<(), EngineError> {
        if node.args.contains_key(key) {
            return scope_error(
                trigger,
                format!(
                    "{} with a {key} target needs the runtime region system (#1856); \
                     author cell_x/cell_z cell targets under #1851",
                    node.operation
                ),
            );
        }
        Ok(())
    };
    match node.operation.as_str() {
        "kill_unit" => Ok(TriggerAction::KillUnit {
            unit: resolve_unit(trigger, node, unit_handles)?,
        }),
        "move_unit" => {
            reject_region_target("region_id")?;
            Ok(TriggerAction::MoveUnit {
                unit: resolve_unit(trigger, node, unit_handles)?,
                cell_x: parse_i32(trigger, node, "cell_x")?,
                cell_z: parse_i32(trigger, node, "cell_z")?,
            })
        }
        "order_unit" => {
            reject_region_target("target_region_id")?;
            if let Some(order) = node.args.get("order_id")
                && order != "move"
            {
                return scope_error(
                    trigger,
                    format!("order_unit order_id {order:?} is outside the #1851 scope (move only)"),
                );
            }
            Ok(TriggerAction::OrderUnitMove {
                unit: resolve_unit(trigger, node, unit_handles)?,
                cell_x: parse_i32(trigger, node, "cell_x")?,
                cell_z: parse_i32(trigger, node, "cell_z")?,
            })
        }
        "set_variable"
        | "set_integer_variable"
        | "set_boolean_variable"
        | "set_string_variable" => {
            let name_key = if node.args.contains_key("variable") {
                "variable"
            } else {
                "variable_name"
            };
            set_variable_action(trigger, node, state, name_key)
        }
        "fire_trigger" => Ok(TriggerAction::FireTrigger {
            trigger: parse_u32(trigger, node, "trigger")?,
        }),
        other => scope_error(
            trigger,
            format!(
                "action {other:?} is outside the #1851 first-cut runtime scope \
                 (kill_unit, move_unit, order_unit, set_variable, fire_trigger)"
            ),
        ),
    }
}

#[cfg(test)]
#[path = "trigger_runtime_lowering_tests.rs"]
mod tests;
