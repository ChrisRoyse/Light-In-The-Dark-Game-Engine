use std::collections::BTreeMap;

use litd_engine::{
    game_runtime::{TriggerAction, TriggerEvent},
    math::Vec3,
};

use super::lower_trigger_editor_project_to_runtime_state;
use crate::{
    mcp_trigger_tools::{EcaGraph, EcaNode},
    trigger_editor::{
        TRIGGER_EDITOR_SCHEMA, TriggerEditorProject, TriggerEditorRegion, TriggerEditorUnit,
        TriggerEditorUnitType, TriggerEditorVariable, TriggerEditorVariableType,
    },
    trigger_runtime_lowering::lower_trigger_graphs_for_runtime_with_player_bindings,
};

const TICK_RATE: u32 = 4;

#[test]
fn canonical_footman_wait_skeleton_graph_lowers_deterministically() {
    let project = project();
    let first = lower_trigger_editor_project_to_runtime_state(&project).expect("state lowering");
    let second = lower_trigger_editor_project_to_runtime_state(&project).expect("repeat lowering");
    assert_eq!(first, second);
    assert_eq!(
        first.source_project_fingerprint,
        project.stable_fingerprint().expect("project fingerprint")
    );

    let unit_handles = BTreeMap::from([("footman_01".to_string(), 10)]);
    let player_handles = BTreeMap::from([("player_undead".to_string(), 1)]);
    let lowered = lower_trigger_graphs_for_runtime_with_player_bindings(
        &first.state,
        TICK_RATE,
        &unit_handles,
        &BTreeMap::new(),
        &player_handles,
    )
    .expect("typed graph lowering");
    lowered.validate().expect("typed graph validates");
    let trigger = &lowered.triggers[0];
    assert_eq!(trigger.events, vec![TriggerEvent::UnitDies { unit: 10 }]);
    assert_eq!(
        trigger.actions,
        vec![
            TriggerAction::Wait { duration_ticks: 1 },
            TriggerAction::SpawnFieldUnit {
                authored_unit_id: "skeleton_01".to_string(),
                authored_region_id: "graveyard_spawn".to_string(),
                unit_key: "skeleton_type".to_string(),
                owner: 1,
                cell_x: 8,
                cell_z: 4,
            },
        ]
    );
}

#[test]
fn symbolic_spawn_owner_requires_explicit_binding() {
    let state = lower_trigger_editor_project_to_runtime_state(&project())
        .expect("state lowering")
        .state;
    let error = lower_trigger_graphs_for_runtime_with_player_bindings(
        &state,
        TICK_RATE,
        &BTreeMap::from([("footman_01".to_string(), 10)]),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
    .expect_err("missing player binding must reject");
    assert!(
        error
            .to_string()
            .contains("owner_player_id \"player_undead\" has no explicit runtime player binding")
    );
}

#[test]
fn fractional_spawn_coordinate_is_not_rounded_to_a_runtime_cell() {
    let mut project = project();
    project.regions.get_mut("graveyard_spawn").unwrap().center.x = 8.5;
    project.graphs[0].actions[1]
        .args
        .insert("x".to_string(), "8.5".to_string());
    project
        .validate()
        .expect("fractional editor point is valid");
    let state = lower_trigger_editor_project_to_runtime_state(&project)
        .expect("state lowering")
        .state;
    let error = lower_trigger_graphs_for_runtime_with_player_bindings(
        &state,
        TICK_RATE,
        &BTreeMap::from([("footman_01".to_string(), 10)]),
        &BTreeMap::new(),
        &BTreeMap::from([("player_undead".to_string(), 1)]),
    )
    .expect_err("fractional cells must reject");
    assert!(error.to_string().contains("x \"8.5\" is not an i32"));
}

#[test]
fn unsupported_variable_and_reference_payloads_fail_loud() {
    let mut real = project();
    let before = real.stable_fingerprint().expect("before");
    real.variables.insert(
        "ratio".to_string(),
        TriggerEditorVariable {
            name: "ratio".to_string(),
            value_type: TriggerEditorVariableType::Real,
            initial_value: "0.5".to_string(),
            array_values: Vec::new(),
        },
    );
    let error = lower_trigger_editor_project_to_runtime_state(&real)
        .expect_err("Real variable must reject");
    assert!(
        error
            .to_string()
            .contains("Real variables are not supported")
    );
    assert_eq!(real.stable_fingerprint().expect("after"), before);

    let mut bad_ref = project();
    let before = bad_ref.stable_fingerprint().expect("before");
    bad_ref.graphs[0].events[0]
        .args
        .insert("unit_id".to_string(), "missing_footman".to_string());
    let error = lower_trigger_editor_project_to_runtime_state(&bad_ref)
        .expect_err("unknown unit reference must reject");
    assert!(error.to_string().contains("unknown unit missing_footman"));
    assert_eq!(bad_ref.stable_fingerprint().expect("after"), before);

    let mut extra_payload = project();
    let before = extra_payload.stable_fingerprint().expect("before");
    extra_payload.graphs[0].actions[1]
        .args
        .insert("cell_x".to_string(), "8".to_string());
    let error = lower_trigger_editor_project_to_runtime_state(&extra_payload)
        .expect_err("unrecognized payload key must reject");
    assert!(error.to_string().contains("expected required keys"));
    assert_eq!(extra_payload.stable_fingerprint().expect("after"), before);
}

#[test]
fn unsupported_editor_event_fails_at_the_valve_without_mutation() {
    let mut project = project();
    project.graphs[0].events[0] = node(
        "evt_periodic",
        "periodic_timer",
        1,
        [("period_seconds", "1")],
    );
    project.validate().expect("periodic timer is editor-valid");
    let before = project.stable_fingerprint().expect("before");
    let error = lower_trigger_editor_project_to_runtime_state(&project)
        .expect_err("unsupported runtime event must reject");
    assert!(
        error
            .to_string()
            .contains("event \"periodic_timer\" is not supported by the typed runtime valve")
    );
    assert_eq!(project.stable_fingerprint().expect("after"), before);
}

fn project() -> TriggerEditorProject {
    TriggerEditorProject {
        schema: TRIGGER_EDITOR_SCHEMA.to_string(),
        project_id: "issue728_runtime_valve".to_string(),
        unit_types: BTreeMap::from([
            (
                "footman_type".to_string(),
                TriggerEditorUnitType {
                    unit_type_id: "footman_type".to_string(),
                    display_name: "Footman".to_string(),
                },
            ),
            (
                "skeleton_type".to_string(),
                TriggerEditorUnitType {
                    unit_type_id: "skeleton_type".to_string(),
                    display_name: "Skeleton".to_string(),
                },
            ),
        ]),
        regions: BTreeMap::from([(
            "graveyard_spawn".to_string(),
            TriggerEditorRegion {
                region_id: "graveyard_spawn".to_string(),
                center: Vec3::new(8.0, 0.0, 4.0),
            },
        )]),
        variables: BTreeMap::new(),
        initial_units: BTreeMap::from([(
            "footman_01".to_string(),
            TriggerEditorUnit {
                unit_id: "footman_01".to_string(),
                unit_type_id: "footman_type".to_string(),
                owner_player_id: "player_human".to_string(),
                region_id: "graveyard_spawn".to_string(),
                alive: true,
                position: Vec3::new(2.0, 0.0, 2.0),
            },
        )]),
        graphs: vec![graph()],
    }
}

fn graph() -> EcaGraph {
    EcaGraph {
        trigger_id: "trg_footman_dies_spawn_skeleton".to_string(),
        display_name: "Footman dies, spawn skeleton".to_string(),
        enabled: true,
        folder_path: Some("AI Suggestions".to_string()),
        initially_on: true,
        comment: None,
        events: vec![node(
            "evt_footman_dies",
            "unit_dies",
            1,
            [("unit_id", "footman_01")],
        )],
        conditions: Vec::new(),
        actions: vec![
            node(
                "act_wait",
                "sleep",
                1,
                [("duration_ms", "250"), ("reason", "death animation settle")],
            ),
            node(
                "act_spawn_skeleton",
                "create_unit_at_point",
                2,
                [
                    ("unit_id", "skeleton_01"),
                    ("unit_type_id", "skeleton_type"),
                    ("owner_player_id", "player_undead"),
                    ("region_id", "graveyard_spawn"),
                    ("x", "8"),
                    ("y", "0"),
                    ("z", "4"),
                ],
            ),
        ],
        wasm_escape: None,
    }
}

fn node<const N: usize>(
    node_id: &str,
    operation: &str,
    order: u32,
    args: [(&str, &str); N],
) -> EcaNode {
    EcaNode {
        node_id: node_id.to_string(),
        operation: operation.to_string(),
        order,
        args: args
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        variable_refs: Vec::new(),
    }
}
