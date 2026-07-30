use std::collections::BTreeMap;

use litd_engine::{
    calyx_content::{
        EngineCalyxContentStore, EngineContentKind, EngineContentRecord, EngineContentSource,
    },
    calyx_content_measurement_absent::addon_absent_content_measurement,
    calyx_editor_intelligence::read_editor_intelligence,
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    calyx_semantic::{build_engine_calyx_semantic_index, store_engine_calyx_semantic_index},
    math::Vec3,
};
use serde_json::json;

use super::*;
use crate::{
    mcp_trigger_tools::EcaNode,
    trigger_editor::{
        TRIGGER_EDITOR_SCHEMA, TriggerEditorRegion, TriggerEditorUnit, TriggerEditorUnitType,
    },
};

#[test]
fn grounded_trigger_payload_adapts_to_valid_preview_without_committing() {
    let (database, index_id, source_input_sha256) =
        seeded_trigger_content("happy", valid_source_graph());
    let project = project();
    let before = project.stable_fingerprint().unwrap();
    let suggestion = suggest_grounded_trigger_draft(
        &database,
        &project,
        &GroundedTriggerDraftRequest {
            action_id: "issue728_suggest_footman_skeleton".to_string(),
            semantic_index_id: index_id,
            prompt: "when a footman dies, spawn a skeleton".to_string(),
            draft_id: "trg_footman_dies_spawn_skeleton_draft".to_string(),
        },
    )
    .unwrap();

    assert_eq!(project.graphs.len(), 1);
    assert_eq!(project.stable_fingerprint().unwrap(), before);
    assert_eq!(
        suggestion.commit_semantics,
        TriggerDraftCommitSemantics::PreviewOnly
    );
    assert!(!suggestion.committed);
    assert_eq!(suggestion.commit_policy, TRIGGER_DRAFT_COMMIT_POLICY);
    assert_eq!(
        suggestion.graph.trigger_id,
        "trg_footman_dies_spawn_skeleton_draft"
    );
    assert_eq!(suggestion.graph.events[0].operation, "unit_dies");
    assert_eq!(
        suggestion.graph.actions[0].operation,
        "create_unit_at_point"
    );
    assert_eq!(
        suggestion.provenance.source_input_sha256,
        source_input_sha256
    );
    assert!(!suggestion.provenance.semantic_provenance_refs.is_empty());
    assert!(!suggestion.suggestion_fingerprint.is_empty());
    validate_grounded_trigger_draft_suggestion(&project, &suggestion).unwrap();

    let ledger = read_editor_intelligence(&database, "issue728_suggest_footman_skeleton").unwrap();
    assert_eq!(
        ledger.ledger.result_fingerprint,
        suggestion.provenance.intelligence_ledger_fingerprint
    );

    let mut falsely_committed = suggestion.clone();
    falsely_committed.committed = true;
    let error = validate_grounded_trigger_draft_suggestion(&project, &falsely_committed)
        .unwrap_err()
        .to_string();
    assert!(error.contains("preview-only"));

    let mut accepted_project = project.clone();
    let accepted = accept_grounded_trigger_draft(&mut accepted_project, &suggestion).unwrap();
    assert_eq!(accepted, suggestion.graph);
    assert_eq!(accepted_project.graphs.len(), 2);
    assert_eq!(
        accepted_project.stable_fingerprint().unwrap(),
        suggestion.candidate_project_fingerprint
    );
}

#[test]
fn unknown_handler_is_rejected_and_source_project_stays_unchanged() {
    let mut graph = valid_source_graph();
    graph.actions[0].operation = "unknown_spawn_handler".to_string();
    let (database, index_id, _) = seeded_trigger_content("unknown-handler", graph);
    let project = project();
    let before = project.stable_fingerprint().unwrap();

    let error = suggest_grounded_trigger_draft(
        &database,
        &project,
        &GroundedTriggerDraftRequest {
            action_id: "issue728_reject_unknown_handler".to_string(),
            semantic_index_id: index_id,
            prompt: "when a footman dies, spawn a skeleton".to_string(),
            draft_id: "trg_unknown_handler_draft".to_string(),
        },
    )
    .unwrap_err()
    .to_string();

    assert!(error.contains("unknown action"));
    assert_eq!(project.graphs.len(), 1);
    assert_eq!(project.stable_fingerprint().unwrap(), before);
}

fn seeded_trigger_content(label: &str, graph: EcaGraph) -> (EngineCalyxDatabase, String, String) {
    let vault_dir = crate::test_scratch::issue_scratch_dir("issue728_trigger_draft", label);
    let database =
        EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();
    let store = EngineCalyxContentStore::with_measurement_config(
        database.clone(),
        addon_absent_content_measurement(format!("issue728-{label}-addon-absent")),
    );
    let payload = json!({
        "schema": TRIGGER_DRAFT_CONTENT_SCHEMA,
        "draft_kind": "trigger",
        "graph": graph,
    });
    let source_hash = litd_hash::sha256_hex(payload.to_string().as_bytes());
    let readback = store
        .put_content(&EngineContentRecord {
            kind: EngineContentKind::Trigger,
            id: format!("issue728-trigger-{label}"),
            display_name: "Footman Death Skeleton".to_string(),
            payload,
            source: EngineContentSource {
                path: format!("test://issue728/{label}/trigger"),
                author: "issue728-trigger-draft-test".to_string(),
                source_hash,
            },
            anchors: Vec::new(),
        })
        .unwrap();
    let source_input_sha256 = readback.input_sha256.clone();
    let index_id = format!("issue728-trigger-index-{label}");
    let index = build_engine_calyx_semantic_index(&index_id, &[readback]).unwrap();
    store_engine_calyx_semantic_index(&database, &index).unwrap();
    (database, index_id, source_input_sha256)
}

fn project() -> TriggerEditorProject {
    let unit_types = BTreeMap::from([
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
    ]);
    let regions = BTreeMap::from([(
        "graveyard_spawn".to_string(),
        TriggerEditorRegion {
            region_id: "graveyard_spawn".to_string(),
            center: Vec3::new(8.0, 0.0, 4.0),
        },
    )]);
    let initial_units = BTreeMap::from([(
        "footman_01".to_string(),
        TriggerEditorUnit {
            unit_id: "footman_01".to_string(),
            unit_type_id: "footman_type".to_string(),
            owner_player_id: "player_human".to_string(),
            region_id: "graveyard_spawn".to_string(),
            alive: true,
            position: Vec3::new(2.0, 0.0, 2.0),
        },
    )]);
    TriggerEditorProject {
        schema: TRIGGER_EDITOR_SCHEMA.to_string(),
        project_id: "issue728_trigger_project".to_string(),
        unit_types,
        regions,
        variables: BTreeMap::new(),
        initial_units,
        graphs: vec![existing_graph()],
    }
}

fn existing_graph() -> EcaGraph {
    EcaGraph {
        trigger_id: "trg_existing_map_setup".to_string(),
        display_name: "Existing Map Setup".to_string(),
        enabled: true,
        folder_path: Some("Map".to_string()),
        initially_on: true,
        comment: None,
        events: vec![node("evt_map_initialization", "map_initialization", 1, [])],
        conditions: Vec::new(),
        actions: vec![create_unit_node(
            "act_existing_skeleton",
            "existing_skeleton",
        )],
        wasm_escape: None,
    }
}

fn valid_source_graph() -> EcaGraph {
    EcaGraph {
        trigger_id: "trg_footman_dies_spawn_skeleton_source".to_string(),
        display_name: "Footman Death Skeleton".to_string(),
        enabled: true,
        folder_path: Some("AI Suggestions".to_string()),
        initially_on: true,
        comment: Some("When a footman dies, spawn a skeleton.".to_string()),
        events: vec![node(
            "evt_footman_dies",
            "unit_dies",
            1,
            [("unit_id", "footman_01")],
        )],
        conditions: Vec::new(),
        actions: vec![create_unit_node("act_spawn_skeleton", "skeleton_01")],
        wasm_escape: None,
    }
}

fn create_unit_node(node_id: &str, unit_id: &str) -> EcaNode {
    node(
        node_id,
        "create_unit_at_point",
        1,
        [
            ("unit_id", unit_id),
            ("unit_type_id", "skeleton_type"),
            ("owner_player_id", "player_undead"),
            ("region_id", "graveyard_spawn"),
            ("x", "8"),
            ("y", "0"),
            ("z", "4"),
        ],
    )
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
