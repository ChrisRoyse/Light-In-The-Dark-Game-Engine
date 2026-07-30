use std::{collections::BTreeMap, fs};

use litd_engine::{
    game_package::load_runtime_locked_package,
    game_runtime::{MatchRuntimeSession, SessionOrder, TriggerEvent},
    math::{Transform, Vec3},
};

use super::{
    TriggerRuntimePackagingInput, build_runtime_litdgame_with_trigger_editor,
    validate_trigger_runtime_package,
};
use crate::{
    asset_products::assign_vault_model_to_unit,
    asset_vault::AssetVaultCatalog,
    history::{EditorDocument, EditorObject, EditorRegion},
    quick_share::{
        QuickShareBuildRequest, QuickShareEndpoint, parse_quick_share_package,
        write_quick_share_package,
    },
    trigger_editor::{
        TRIGGER_EDITOR_SCHEMA, TriggerEditorProject, TriggerEditorRegion, TriggerEditorUnit,
        TriggerEditorUnitType, lower_trigger_editor_project_to_runtime_state,
    },
};
use crate::{mcp_trigger_tools::EcaGraph, mcp_trigger_tools::EcaNode};

const MAX_PACKAGE_BYTES: usize = 4 * 1024 * 1024;

#[test]
fn package_roundtrip_preserves_provenance_and_fires_delayed_spawn() {
    let document = runtime_document();
    let project = trigger_project();
    let lowering =
        lower_trigger_editor_project_to_runtime_state(&project).expect("trigger lowering");
    let bindings = BTreeMap::from([("player_undead".to_string(), 1)]);
    let input = TriggerRuntimePackagingInput {
        project: &project,
        lowering: &lowering,
        player_bindings: &bindings,
    };
    let request = QuickShareBuildRequest::new(
        "issue728-trigger-package",
        "issue728-tests",
        QuickShareEndpoint::loopback("issue728-trigger-package", 8728),
        MAX_PACKAGE_BYTES,
    );
    let package =
        build_runtime_litdgame_with_trigger_editor(&document, &request, &input).expect("package");
    validate_trigger_runtime_package(&package, &lowering).expect("package provenance");
    let provenance = package
        .trigger_provenance
        .as_ref()
        .expect("trigger provenance");
    assert_eq!(
        provenance.source_project_fingerprint,
        lowering.source_project_fingerprint
    );
    assert_eq!(
        provenance.runtime_state_fingerprint,
        lowering.runtime_state_fingerprint
    );

    let bytes = serde_json::to_vec_pretty(&package).expect("package bytes");
    let parsed = parse_quick_share_package(&bytes).expect("editor package roundtrip");
    validate_trigger_runtime_package(&parsed, &lowering).expect("roundtrip provenance");
    let raw: serde_json::Value = serde_json::from_slice(&bytes).expect("raw package");
    let provenance_keys = raw["trigger_provenance"]
        .as_object()
        .expect("provenance object")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        provenance_keys,
        [
            "lowered_graph_fingerprint",
            "runtime_state_fingerprint",
            "schema",
            "source_project_fingerprint",
        ]
    );
    assert!(raw.get("trigger_editor_project").is_none());
    assert!(raw.get("prompt_input").is_none());
    assert!(raw.get("generation").is_none());

    let root = crate::test_scratch::issue_scratch_dir("issue728", "trigger-package-roundtrip");
    fs::create_dir_all(&root).expect("scratch");
    let path = root.join("issue728-trigger-package.litdgame.json");
    write_quick_share_package(&path, &parsed, MAX_PACKAGE_BYTES).expect("write package");
    let readback =
        load_runtime_locked_package(&path, "issue728-runtime-test").expect("runtime load");
    let loaded_provenance = readback
        .trigger_provenance
        .as_ref()
        .expect("runtime provenance readback");
    assert_eq!(
        loaded_provenance.source_project_fingerprint,
        lowering.source_project_fingerprint
    );
    let runtime = readback.runtime.as_ref().expect("runtime datasets");
    let graph = runtime.triggers.as_ref().expect("lowered trigger graph");
    assert_eq!(
        loaded_provenance.lowered_graph_fingerprint,
        graph.graph_fingerprint
    );
    let footman = graph.triggers[0]
        .events
        .iter()
        .find_map(|event| match event {
            TriggerEvent::UnitDies { unit } => Some(*unit),
            _ => None,
        })
        .expect("footman death event");
    let blueprint = runtime.lowered_match.verify().expect("blueprint");
    let spawn_id = blueprint
        .units
        .iter()
        .map(|unit| unit.unit)
        .max()
        .expect("placed units")
        + 1;
    let mut session = MatchRuntimeSession::from_manifest(runtime).expect("session");
    session
        .apply(SessionOrder::DestroyUnit { unit: footman })
        .expect("kill footman");
    session.apply(SessionOrder::Tick).expect("death event tick");
    assert!(session.field_unit(spawn_id).is_none());
    assert_eq!(session.triggers().pending_action_count(), 1);
    session.apply(SessionOrder::Tick).expect("wait due tick");
    let skeleton = session.field_unit(spawn_id).expect("spawned skeleton");
    assert_eq!(
        (skeleton.owner, skeleton.cell_x, skeleton.cell_z),
        (1, 8, 4)
    );
}

#[test]
fn stale_unsupported_and_tampered_inputs_fail_before_runtime() {
    let document = runtime_document();
    let mut project = trigger_project();
    let lowering =
        lower_trigger_editor_project_to_runtime_state(&project).expect("trigger lowering");
    let bindings = BTreeMap::from([("player_undead".to_string(), 1)]);
    project.graphs[0].comment = Some("changed after lowering".to_string());
    let input = TriggerRuntimePackagingInput {
        project: &project,
        lowering: &lowering,
        player_bindings: &bindings,
    };
    let request = QuickShareBuildRequest::new(
        "issue728-stale-trigger",
        "issue728-tests",
        QuickShareEndpoint::loopback("issue728-stale-trigger", 8729),
        MAX_PACKAGE_BYTES,
    );
    let error = build_runtime_litdgame_with_trigger_editor(&document, &request, &input)
        .expect_err("stale lowering must reject");
    assert!(error.to_string().contains("does not match the current TriggerEditorProject"));

    let mut unsupported = trigger_project();
    unsupported.graphs[0].events[0] = node(
        "evt_periodic",
        "periodic_timer",
        1,
        [("period_seconds", "1")],
    );
    unsupported.validate().expect("editor-valid periodic event");
    let error = lower_trigger_editor_project_to_runtime_state(&unsupported)
        .expect_err("unsupported runtime event must reject");
    assert!(error.to_string().contains("periodic_timer"));

    let project = trigger_project();
    let lowering =
        lower_trigger_editor_project_to_runtime_state(&project).expect("trigger lowering");
    let input = TriggerRuntimePackagingInput {
        project: &project,
        lowering: &lowering,
        player_bindings: &bindings,
    };
    let mut package =
        build_runtime_litdgame_with_trigger_editor(&document, &request, &input).expect("package");
    package
        .trigger_provenance
        .as_mut()
        .unwrap()
        .source_project_fingerprint = "0000000000000000".to_string();
    let bytes = serde_json::to_vec(&package).expect("tampered bytes");
    let error = parse_quick_share_package(&bytes).expect_err("tampered provenance must reject");
    assert!(error.to_string().contains("manifest fingerprint"));
}

fn runtime_document() -> EditorDocument {
    let mut document =
        EditorDocument::new("calyx://world/issue728-trigger-package", "rev-1").unwrap();
    document
        .upsert_object(EditorObject::new(
            "world",
            "World",
            None,
            Transform::IDENTITY,
        ))
        .unwrap();
    document
        .upsert_object(object(
            "runtime_config",
            "GameplayConstant",
            &[
                ("runtime.tick_rate", "4"),
                ("runtime.worker_cells_per_sec", "8"),
                ("runtime.deposit_ticks", "1"),
                ("runtime.start_gold", "1000"),
                ("runtime.start_lumber", "1000"),
                ("runtime.upkeep_food_cap", "80"),
                ("runtime.day_length_ticks", "200"),
                ("runtime.base_sight_radius_mm", "6000"),
                ("runtime.night_sight_penalty_permille", "500"),
                ("runtime.fog_cell_size_mm", "1000"),
                ("runtime.fog_grid_width", "16"),
                ("runtime.fog_grid_height", "16"),
                ("runtime.match_seed", "728"),
            ],
        ))
        .unwrap();
    for (id, kind, props) in [
        (
            "footman_type",
            "Unit",
            vec![("runtime.role", "soldier"), ("economy.gold_cost", "50")],
        ),
        (
            "skeleton_type",
            "Unit",
            vec![("runtime.role", "soldier"), ("economy.gold_cost", "25")],
        ),
        (
            "footman_01",
            "Unit",
            vec![
                ("runtime.role", "soldier"),
                ("template.owner_player_id", "player_one"),
            ],
        ),
        (
            "hall_human",
            "Unit",
            vec![
                ("runtime.role", "structure"),
                ("template.owner_player_id", "player_one"),
            ],
        ),
        (
            "hall_undead",
            "Unit",
            vec![
                ("runtime.role", "structure"),
                ("template.owner_player_id", "player_two"),
            ],
        ),
    ] {
        document.upsert_object(object(id, kind, &props)).unwrap();
    }
    document
        .upsert_object(
            object(
                "gold_mine",
                "ResourceNode",
                &[
                    ("resource.key", "gold"),
                    ("resource.amount_total", "5000"),
                    ("resource.yield_per_trip", "10"),
                ],
            )
            .with_transform(Transform::from_translation(Vec3::new(5.0, 0.0, 3.0))),
        )
        .unwrap();
    document
        .upsert_region(EditorRegion::new(
            "graveyard_spawn",
            "graveyard_spawn",
            Vec3::new(8.0, 0.0, 4.0),
            Vec3::new(1.0, 1.0, 1.0),
        ))
        .unwrap();
    let record = AssetVaultCatalog::load_default_cached()
        .unwrap()
        .records()
        .iter()
        .find(|record| {
            record.relative_path
                == "sources/quaternius/game-kit/animatedmech/Flat_Colors/glTF/Stan.gltf"
        })
        .cloned()
        .unwrap();
    for id in [
        "footman_type",
        "skeleton_type",
        "footman_01",
        "hall_human",
        "hall_undead",
    ] {
        assign_vault_model_to_unit(&mut document, id, &record).unwrap();
    }
    document
}

fn object(id: &str, kind: &str, props: &[(&str, &str)]) -> EditorObject {
    let mut object = EditorObject::new(
        id,
        kind,
        Some("world".to_string()),
        Transform::IDENTITY,
    );
    for (key, value) in props {
        object = object.with_property(*key, *value);
    }
    object
}

trait ObjectTransform {
    fn with_transform(self, transform: Transform) -> Self;
}

impl ObjectTransform for EditorObject {
    fn with_transform(mut self, transform: Transform) -> Self {
        self.transform = transform;
        self
    }
}

fn trigger_project() -> TriggerEditorProject {
    TriggerEditorProject {
        schema: TRIGGER_EDITOR_SCHEMA.to_string(),
        project_id: "issue728_trigger_project".to_string(),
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
        graphs: vec![EcaGraph {
            trigger_id: "trg_footman_dies_spawn_skeleton".to_string(),
            display_name: "Footman dies, spawn skeleton".to_string(),
            enabled: true,
            folder_path: None,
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
                    [
                        ("duration_ms", "250"),
                        ("reason", "death animation settle"),
                    ],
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
        }],
    }
}

fn node<const N: usize>(
    id: &str,
    operation: &str,
    order: u32,
    args: [(&str, &str); N],
) -> EcaNode {
    EcaNode {
        node_id: id.to_string(),
        operation: operation.to_string(),
        order,
        args: args
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        variable_refs: Vec::new(),
    }
}
