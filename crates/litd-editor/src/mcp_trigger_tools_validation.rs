use std::collections::{BTreeMap, BTreeSet};

use litd_engine::EngineError;

use super::{
    EcaGraph, EcaNode, LuaEscape, RuntimeCue, TriggerValueType, TriggerVariable,
    invalid_mcp_trigger, mcp_trigger_tools_store::McpTriggerRuntimeState,
};

const MAX_SYMBOL_LEN: usize = 96;
const MAX_TEXT_LEN: usize = 2048;
const MAX_LUA_BYTES: usize = 4096;
const MAX_NODES_PER_GROUP: usize = 128;

pub(super) fn validate_trigger_variable(variable: &TriggerVariable) -> Result<(), EngineError> {
    validate_symbol("variable.name", &variable.name)?;
    if let Some(value) = &variable.initial_value {
        validate_value("variable.initial_value", variable.value_type, value)?;
    }
    Ok(())
}

pub(super) fn validate_eca_graph(
    state: &McpTriggerRuntimeState,
    graph: &EcaGraph,
) -> Result<(), EngineError> {
    validate_symbol("graph.trigger_id", &graph.trigger_id)?;
    validate_single_line("graph.display_name", &graph.display_name)?;
    if let Some(folder) = &graph.folder_path {
        validate_single_line("graph.folder_path", folder)?;
    }
    if graph.events.is_empty() || graph.actions.is_empty() {
        return Err(invalid_mcp_trigger(
            "graph.nodes",
            "at least one event and one action are required",
        ));
    }
    let variable_names = state
        .variables
        .iter()
        .map(|variable| variable.name.as_str())
        .collect::<BTreeSet<_>>();
    let mut node_ids = BTreeSet::new();
    validate_nodes("events", &graph.events, &variable_names, &mut node_ids)?;
    validate_nodes(
        "conditions",
        &graph.conditions,
        &variable_names,
        &mut node_ids,
    )?;
    validate_nodes("actions", &graph.actions, &variable_names, &mut node_ids)?;
    if let Some(lua) = &graph.lua_escape {
        validate_lua_escape(lua)?;
    }
    Ok(())
}

pub(super) fn validate_runtime_cue(
    state: &McpTriggerRuntimeState,
    cue: &RuntimeCue,
) -> Result<(), EngineError> {
    validate_symbol("runtime_cue.cue_id", &cue.cue_id)?;
    validate_symbol("runtime_cue.trigger_id", &cue.trigger_id)?;
    if !state
        .graphs
        .iter()
        .any(|graph| graph.trigger_id == cue.trigger_id)
    {
        return Err(invalid_mcp_trigger(
            "runtime_cue.trigger_id",
            format!("missing trigger graph {}", cue.trigger_id),
        ));
    }
    validate_property_map("runtime_cue.properties", &cue.properties)?;
    if cue.properties.is_empty() {
        return Err(invalid_mcp_trigger(
            "runtime_cue.properties",
            "runtime cues require at least one concrete property",
        ));
    }
    Ok(())
}

pub(super) fn validate_request_identity(
    request_id: &str,
    requested_by: &str,
) -> Result<(), EngineError> {
    validate_single_line("request_id", request_id)?;
    validate_single_line("requested_by", requested_by)
}

pub(super) fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.len() > MAX_TEXT_LEN || value.contains(['\n', '\r', '\t']) {
        return Err(invalid_mcp_trigger(
            field,
            "value must be non-empty bounded single-line text",
        ));
    }
    Ok(())
}

pub(super) fn validate_symbol(field: &str, value: &str) -> Result<(), EngineError> {
    if value.len() > MAX_SYMBOL_LEN {
        return Err(invalid_mcp_trigger(
            field,
            format!("symbol must be at most {MAX_SYMBOL_LEN} bytes"),
        ));
    }
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return Err(invalid_mcp_trigger(field, "symbol cannot be empty"));
    };
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return Err(invalid_mcp_trigger(
            field,
            "symbol must be an ASCII identifier",
        ));
    }
    Ok(())
}

fn validate_nodes(
    field: &str,
    nodes: &[EcaNode],
    variable_names: &BTreeSet<&str>,
    node_ids: &mut BTreeSet<String>,
) -> Result<(), EngineError> {
    if nodes.len() > MAX_NODES_PER_GROUP {
        return Err(invalid_mcp_trigger(
            field,
            format!("node count must be at most {MAX_NODES_PER_GROUP}"),
        ));
    }
    let mut orders = BTreeSet::new();
    for node in nodes {
        validate_symbol(&format!("{field}.node_id"), &node.node_id)?;
        validate_symbol(&format!("{field}.operation"), &node.operation)?;
        validate_property_map(&format!("{field}.args"), &node.args)?;
        if !node_ids.insert(node.node_id.clone()) {
            return Err(invalid_mcp_trigger(
                field,
                format!("duplicate node id {}", node.node_id),
            ));
        }
        if !orders.insert(node.order) {
            return Err(invalid_mcp_trigger(
                field,
                format!("duplicate node order {}", node.order),
            ));
        }
        for variable in &node.variable_refs {
            validate_symbol(&format!("{field}.variable_refs"), variable)?;
            if !variable_names.contains(variable.as_str()) {
                return Err(invalid_mcp_trigger(
                    field,
                    format!(
                        "node {} references missing variable {variable}",
                        node.node_id
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn validate_lua_escape(lua: &LuaEscape) -> Result<(), EngineError> {
    validate_symbol("lua.script_id", &lua.script_id)?;
    validate_single_line("lua.approved_reason", &lua.approved_reason)?;
    if lua.script_body.trim().is_empty() || lua.script_body.len() > MAX_LUA_BYTES {
        return Err(invalid_mcp_trigger(
            "lua.script_body",
            format!("Lua body must be in 1..={MAX_LUA_BYTES} bytes"),
        ));
    }
    let lower = lua.script_body.to_ascii_lowercase();
    for disallowed in ["os.", "io.", "debug.", "package.", "require(", "dofile("] {
        if lower.contains(disallowed) {
            return Err(invalid_mcp_trigger(
                "lua.script_body",
                format!("disallowed Lua API token {disallowed}"),
            ));
        }
    }
    if lua.allowed_api_scope.is_empty() {
        return Err(invalid_mcp_trigger(
            "lua.allowed_api_scope",
            "Lua escape requires an explicit API scope",
        ));
    }
    let mut scopes = BTreeSet::new();
    for scope in &lua.allowed_api_scope {
        validate_symbol("lua.allowed_api_scope", scope)?;
        if !scopes.insert(scope.as_str()) {
            return Err(invalid_mcp_trigger(
                "lua.allowed_api_scope",
                format!("duplicate API scope {scope}"),
            ));
        }
    }
    Ok(())
}

fn validate_property_map(
    field: &str,
    properties: &BTreeMap<String, String>,
) -> Result<(), EngineError> {
    for (key, value) in properties {
        validate_symbol(field, key)?;
        validate_single_line(field, value)?;
    }
    Ok(())
}

fn validate_value(
    field: &str,
    value_type: TriggerValueType,
    value: &str,
) -> Result<(), EngineError> {
    validate_single_line(field, value)?;
    match value_type {
        TriggerValueType::Integer => value
            .parse::<i64>()
            .map(|_| ())
            .map_err(|_| invalid_mcp_trigger(field, format!("{value:?} is not a valid integer"))),
        TriggerValueType::Real => value
            .parse::<f32>()
            .ok()
            .filter(|value| value.is_finite())
            .map(|_| ())
            .ok_or_else(|| invalid_mcp_trigger(field, format!("{value:?} is not a finite real"))),
        TriggerValueType::Boolean => match value {
            "true" | "false" => Ok(()),
            _ => Err(invalid_mcp_trigger(
                field,
                format!("{value:?} is not true or false"),
            )),
        },
        TriggerValueType::String => Ok(()),
        TriggerValueType::UnitId | TriggerValueType::RegionId | TriggerValueType::SoundVariable => {
            validate_symbol(field, value)
        }
    }
}
