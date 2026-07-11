use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use litd_engine::{EngineError, math::Vec3};
use litd_hash::{sha256_hex, stable_fingerprint};
use serde::{Deserialize, Serialize};

use crate::{
    history::to_stable_ron,
    mcp_trigger_tools::{EcaGraph, EcaNode},
    trigger_condition_library::{evaluate_condition, validate_condition_args},
    trigger_event_catalog::validate_event_args,
};

#[path = "trigger_editor_support.rs"]
mod support;
use support::{
    condition_context, node, ordered, parse_u32, parse_vec3, required_arg, trigger_editor_error,
    trigger_editor_error_value, unit_from_action, unit_type, validate_single_line, validate_symbol,
    validate_unit,
};

pub const TRIGGER_EDITOR_SCHEMA: &str = "litd.editor.trigger_editor.v2";
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerEditorProject {
    pub schema: String,
    pub project_id: String,
    pub unit_types: BTreeMap<String, TriggerEditorUnitType>,
    pub regions: BTreeMap<String, TriggerEditorRegion>,
    pub variables: BTreeMap<String, TriggerEditorVariable>,
    pub initial_units: BTreeMap<String, TriggerEditorUnit>,
    pub graphs: Vec<EcaGraph>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerEditorUnitType {
    pub unit_type_id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerEditorRegion {
    pub region_id: String,
    pub center: Vec3,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerEditorVariable {
    pub name: String,
    pub initial_value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerEditorUnit {
    pub unit_id: String,
    pub unit_type_id: String,
    pub owner_player_id: String,
    pub region_id: String,
    pub alive: bool,
    pub position: Vec3,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerFireReport {
    pub trigger_id: String,
    pub event_operation: String,
    pub fired: bool,
    pub condition_results: Vec<bool>,
    pub actions_executed: Vec<String>,
    pub created_unit_ids: Vec<String>,
    pub sleep_actions_ms: Vec<u32>,
    pub before_unit_count: usize,
    pub after_unit_count: usize,
    pub world_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerEditorReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub project_fingerprint: String,
    pub graph_count: usize,
    pub event_count: usize,
    pub condition_count: usize,
    pub action_count: usize,
    pub project: TriggerEditorProject,
}

impl TriggerEditorProject {
    pub fn validate(&self) -> Result<(), EngineError> {
        if self.schema != TRIGGER_EDITOR_SCHEMA {
            return trigger_editor_error("schema", "unexpected trigger editor schema");
        }
        validate_symbol("project_id", &self.project_id)?;
        for (id, unit_type) in &self.unit_types {
            validate_symbol("unit_type.key", id)?;
            if id != &unit_type.unit_type_id {
                return trigger_editor_error("unit_type.key", "unit type key mismatch");
            }
            validate_single_line("unit_type.display_name", &unit_type.display_name)?;
        }
        for (id, region) in &self.regions {
            validate_symbol("region.key", id)?;
            if id != &region.region_id || !region.center.is_finite() {
                return trigger_editor_error("region", "region id and center must be valid");
            }
        }
        for (name, variable) in &self.variables {
            validate_symbol("variable.key", name)?;
            if name != &variable.name {
                return trigger_editor_error("variable.key", "variable key mismatch");
            }
            validate_single_line("variable.initial_value", &variable.initial_value)?;
        }
        for (id, unit) in &self.initial_units {
            validate_symbol("unit.key", id)?;
            validate_unit(self, unit)?;
        }
        if self.graphs.is_empty() {
            return trigger_editor_error("graphs", "at least one trigger graph is required");
        }
        for graph in &self.graphs {
            validate_graph(self, graph)?;
        }
        Ok(())
    }

    pub fn stable_fingerprint(&self) -> Result<String, EngineError> {
        stable_fingerprint(self).map_err(|error| EngineError::SerializationFailed {
            format: "ron",
            reason: error.to_string(),
        })
    }
}

pub fn issue733_sample_project() -> Result<TriggerEditorProject, EngineError> {
    let mut unit_types = BTreeMap::new();
    unit_types.insert(
        "unit_scout_type".to_string(),
        unit_type("unit_scout_type", "Scout"),
    );
    unit_types.insert(
        "unit_guard_type".to_string(),
        unit_type("unit_guard_type", "Guard"),
    );
    let mut regions = BTreeMap::new();
    regions.insert(
        "reinforcement_point".to_string(),
        TriggerEditorRegion {
            region_id: "reinforcement_point".to_string(),
            center: Vec3::new(12.0, 0.0, 8.0),
        },
    );
    let mut variables = BTreeMap::new();
    variables.insert(
        "reinforcements_enabled".to_string(),
        TriggerEditorVariable {
            name: "reinforcements_enabled".to_string(),
            initial_value: "true".to_string(),
        },
    );
    let mut initial_units = BTreeMap::new();
    initial_units.insert(
        "unit_scout".to_string(),
        TriggerEditorUnit {
            unit_id: "unit_scout".to_string(),
            unit_type_id: "unit_scout_type".to_string(),
            owner_player_id: "player_one".to_string(),
            region_id: "reinforcement_point".to_string(),
            alive: true,
            position: Vec3::new(2.0, 0.0, 2.0),
        },
    );
    let project = TriggerEditorProject {
        schema: TRIGGER_EDITOR_SCHEMA.to_string(),
        project_id: "issue733_trigger_editor".to_string(),
        unit_types,
        regions,
        variables,
        initial_units,
        graphs: vec![unit_dies_create_unit_graph(true, true)],
    };
    project.validate()?;
    Ok(project)
}

pub fn unit_dies_create_unit_graph(_condition_true: bool, include_sleep: bool) -> EcaGraph {
    let mut conditions = vec![node(
        "cond_reinforcements_enabled",
        "game_flag_true",
        1,
        [("flag", "reinforcements_enabled")],
        ["reinforcements_enabled"],
    )];
    if include_sleep {
        conditions[0].order = 1;
    }
    let mut actions = Vec::new();
    if include_sleep {
        actions.push(node(
            "act_wait_for_death_animation",
            "sleep",
            1,
            [("duration_ms", "250"), ("reason", "death animation settle")],
            [],
        ));
    }
    actions.push(node(
        "act_create_guard",
        "create_unit_at_point",
        if include_sleep { 2 } else { 1 },
        [
            ("unit_id", "unit_reinforcement_guard"),
            ("unit_type_id", "unit_guard_type"),
            ("owner_player_id", "player_one"),
            ("region_id", "reinforcement_point"),
            ("x", "12"),
            ("y", "0"),
            ("z", "8"),
        ],
        [],
    ));
    EcaGraph {
        trigger_id: "trg_unit_death_reinforcement".to_string(),
        display_name: "Unit Death Reinforcement".to_string(),
        enabled: true,
        folder_path: Some("Combat/Reinforcements".to_string()),
        events: vec![node(
            "evt_unit_dies",
            "unit_dies",
            1,
            [("unit_id", "unit_scout")],
            [],
        )],
        conditions,
        actions,
        wasm_escape: None,
    }
}

pub fn save_trigger_editor_project(
    path: &Path,
    project: &TriggerEditorProject,
) -> Result<TriggerEditorReadback, EngineError> {
    project.validate()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.trigger_editor.write.mkdir".to_string(),
            reason: format!("failed to create {}: {error}", parent.display()),
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(project).map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: error.to_string(),
        })?;
    fs::write(path, &bytes).map_err(|error| EngineError::UiRenderInvalidConfig {
        field: "editor.trigger_editor.write".to_string(),
        reason: format!("failed to write {}: {error}", path.display()),
    })?;
    let readback = read_trigger_editor_project(path)?;
    if readback.project != *project {
        return trigger_editor_error("readback", "project readback mismatch");
    }
    Ok(readback)
}

pub fn read_trigger_editor_project(path: &Path) -> Result<TriggerEditorReadback, EngineError> {
    let bytes = fs::read(path).map_err(|error| EngineError::UiRenderInvalidConfig {
        field: "editor.trigger_editor.read".to_string(),
        reason: format!("failed to read {}: {error}", path.display()),
    })?;
    let project: TriggerEditorProject =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: error.to_string(),
        })?;
    project.validate()?;
    Ok(TriggerEditorReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        project_fingerprint: project.stable_fingerprint()?,
        graph_count: project.graphs.len(),
        event_count: project.graphs.iter().map(|graph| graph.events.len()).sum(),
        condition_count: project
            .graphs
            .iter()
            .map(|graph| graph.conditions.len())
            .sum(),
        action_count: project.graphs.iter().map(|graph| graph.actions.len()).sum(),
        project,
    })
}

pub fn fire_unit_dies(
    project: &TriggerEditorProject,
    dead_unit_id: &str,
) -> Result<TriggerFireReport, EngineError> {
    project.validate()?;
    let graph = project
        .graphs
        .iter()
        .find(|graph| {
            graph.enabled
                && graph
                    .events
                    .iter()
                    .any(|node| node.operation == "unit_dies")
        })
        .ok_or_else(|| {
            trigger_editor_error_value("fire.graph", "missing enabled unit_dies graph")
        })?;
    let event = graph
        .events
        .iter()
        .find(|node| node.operation == "unit_dies")
        .unwrap();
    if event.args.get("unit_id").map(String::as_str) != Some(dead_unit_id) {
        return trigger_editor_error("fire.event", "unit_dies event did not match dead unit");
    }
    let mut units = project.initial_units.clone();
    let before_unit_count = units.len();
    let dead = units
        .get_mut(dead_unit_id)
        .ok_or_else(|| trigger_editor_error_value("fire.unit", "dead unit not found"))?;
    dead.alive = false;
    let context = condition_context(&units, &project.variables);
    let mut condition_results = Vec::new();
    for condition in graph.conditions.iter().collect::<Vec<_>>() {
        condition_results.push(evaluate_condition(
            &condition.operation,
            &condition.args,
            &context,
        )?);
    }
    let mut actions_executed = Vec::new();
    let mut created_unit_ids = Vec::new();
    let mut sleep_actions_ms = Vec::new();
    if condition_results.iter().all(|value| *value) {
        for action in ordered(&graph.actions) {
            match action.operation.as_str() {
                "sleep" => {
                    let ms = parse_u32(action, "duration_ms")?;
                    sleep_actions_ms.push(ms);
                    actions_executed.push(action.node_id.clone());
                }
                "create_unit_at_point" => {
                    let unit = unit_from_action(action)?;
                    created_unit_ids.push(unit.unit_id.clone());
                    units.insert(unit.unit_id.clone(), unit);
                    actions_executed.push(action.node_id.clone());
                }
                other => {
                    return trigger_editor_error(
                        "action.operation",
                        format!("unknown action {other}"),
                    );
                }
            }
        }
    }
    Ok(TriggerFireReport {
        trigger_id: graph.trigger_id.clone(),
        event_operation: event.operation.clone(),
        fired: !actions_executed.is_empty(),
        condition_results,
        actions_executed,
        created_unit_ids,
        sleep_actions_ms,
        before_unit_count,
        after_unit_count: units.len(),
        world_fingerprint: stable_fingerprint(&units).map_err(|error| {
            EngineError::SerializationFailed {
                format: "ron",
                reason: error.to_string(),
            }
        })?,
    })
}

pub fn trigger_graph_summary(graph: &EcaGraph) -> String {
    format!(
        "{}:{} events={} conditions={} actions={}",
        graph.trigger_id,
        graph.display_name,
        graph.events.len(),
        graph.conditions.len(),
        graph.actions.len()
    )
}

pub fn trigger_graph_stable_ron(graph: &EcaGraph) -> Result<String, EngineError> {
    to_stable_ron(graph)
}

fn validate_graph(project: &TriggerEditorProject, graph: &EcaGraph) -> Result<(), EngineError> {
    validate_symbol("graph.trigger_id", &graph.trigger_id)?;
    validate_single_line("graph.display_name", &graph.display_name)?;
    if graph.events.is_empty() || graph.actions.is_empty() {
        return trigger_editor_error("graph.nodes", "event and action are required");
    }
    let vars = project
        .variables
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let mut node_ids = BTreeSet::new();
    for node in graph
        .events
        .iter()
        .chain(graph.conditions.iter())
        .chain(graph.actions.iter())
    {
        validate_node(node, &vars, &mut node_ids)?;
    }
    for event in &graph.events {
        validate_event_args(&event.operation, &event.args)?;
        validate_event_refs(project, event)?;
    }
    for condition in &graph.conditions {
        validate_condition_args(&condition.operation, &condition.args)?;
    }
    for action in &graph.actions {
        validate_action(project, action)?;
    }
    crate::trigger_wasm_authoring::validate_graph_wasm_escape(graph)?;
    Ok(())
}

fn validate_event_refs(project: &TriggerEditorProject, event: &EcaNode) -> Result<(), EngineError> {
    if event.operation == "unit_dies" {
        let unit = required_arg(event, "unit_id")?;
        if !project.initial_units.contains_key(unit) {
            return trigger_editor_error("event.unit_id", format!("unknown unit {unit}"));
        }
    }
    Ok(())
}

fn validate_action(project: &TriggerEditorProject, action: &EcaNode) -> Result<(), EngineError> {
    match action.operation.as_str() {
        "create_unit_at_point" => {
            for key in [
                "unit_id",
                "unit_type_id",
                "owner_player_id",
                "region_id",
                "x",
                "y",
                "z",
            ] {
                required_arg(action, key)?;
            }
            let ty = required_arg(action, "unit_type_id")?;
            let region = required_arg(action, "region_id")?;
            if !project.unit_types.contains_key(ty) {
                return trigger_editor_error(
                    "action.unit_type_id",
                    format!("unknown unit type {ty}"),
                );
            }
            if !project.regions.contains_key(region) {
                return trigger_editor_error(
                    "action.region_id",
                    format!("unknown region {region}"),
                );
            }
            let _ = parse_vec3(action)?;
        }
        "sleep" => {
            let ms = parse_u32(action, "duration_ms")?;
            if ms == 0 || ms > 60_000 {
                return trigger_editor_error("action.sleep", "sleep must be 1..=60000 ms");
            }
        }
        other => {
            return trigger_editor_error("action.operation", format!("unknown action {other}"));
        }
    }
    Ok(())
}

fn validate_node(
    node: &EcaNode,
    vars: &BTreeSet<&str>,
    node_ids: &mut BTreeSet<String>,
) -> Result<(), EngineError> {
    validate_symbol("node.node_id", &node.node_id)?;
    validate_symbol("node.operation", &node.operation)?;
    if !node_ids.insert(node.node_id.clone()) {
        return trigger_editor_error("node.node_id", format!("duplicate {}", node.node_id));
    }
    for (key, value) in &node.args {
        validate_symbol("node.args.key", key)?;
        validate_single_line("node.args.value", value)?;
    }
    for variable in &node.variable_refs {
        validate_symbol("node.variable_refs", variable)?;
        if !vars.contains(variable.as_str()) {
            return trigger_editor_error(
                "node.variable_refs",
                format!("unknown variable {variable}"),
            );
        }
    }
    Ok(())
}
