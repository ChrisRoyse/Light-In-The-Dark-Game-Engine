use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, FixedClock, Panel, SlotId, SlotVector, StructuredRecord,
    StructuredValue, VaultId, VaultStore,
};
use calyx_registry::{
    IngestMicrobatchController, game_quest_default, ingest_structured_records, list_panel,
    load_vault_panel_state, materialize_panel_template, persist_vault_panel_state,
};
use serde_json::json;
use sha2::{Digest, Sha256};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_382;
const CREATED_AT: u64 = 1_382_000;

#[test]
fn issue1382_game_quest_panel_materializes_and_ingests_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1382 fsv root");

    let happy = happy_path(&root.join("happy"));
    let missing_updated = edge_missing_updated_time(&root.join("edge-missing-updated-time"));
    let unknown_entity_type = edge_unknown_entity_type(&root.join("edge-unknown-entity-type"));
    let unknown_tag = edge_unknown_tag(&root.join("edge-unknown-tag"));
    let empty_dialogue = edge_empty_dialogue_line(&root.join("edge-empty-dialogue-line"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "game-quest-default PanelTemplate materialized into frozen registry lenses, persisted vault panel/registry assets, Aster durable Base CF rows, Ledger CF rows, Slot CF rows, decoded slot vectors, and loaded CxId readback",
        "happy": happy,
        "edges": {
            "missing_updated_time": missing_updated,
            "unknown_entity_type": unknown_entity_type,
            "unknown_tag": unknown_tag,
            "empty_dialogue_line": empty_dialogue,
        },
    });
    fs::write(
        root.join("issue1382-game-quest-panel-readback.json"),
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    assert_eq!(readback["happy"]["after"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["after"]["slot_rows"], 50);
    assert_eq!(readback["happy"]["content_slot_count"], 22);
    assert_eq!(readback["happy"]["temporal_slot_count"], 3);
    assert_eq!(
        readback["edges"]["missing_updated_time"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["unknown_entity_type"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["unknown_tag"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["empty_dialogue_line"]["error_code"],
        "CALYX_LENS_UNREACHABLE"
    );
    assert_edge_preserved_empty_vault(&readback["edges"]["missing_updated_time"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_entity_type"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_tag"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["empty_dialogue_line"]);

    println!("ISSUE1382_FSV_ROOT={}", root.display());
    println!(
        "ISSUE1382_READBACK={}",
        root.join("issue1382-game-quest-panel-readback.json")
            .display()
    );
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault_dir = root.join("vault");
    let vault = create_vault(&vault_dir);
    let template = game_quest_default();
    let materialized = materialize_panel_template(&template, CREATED_AT).unwrap();
    assert!(materialized.inactive_unmaterialized_slots.is_empty());
    assert_eq!(materialized.panel.slots.len(), template.slots.len());
    assert_eq!(materialized.registered_lenses_added, template.slots.len());

    let panel_write =
        persist_vault_panel_state(&vault_dir, &materialized.panel, &materialized.registry).unwrap();
    let loaded = load_vault_panel_state(&vault_dir).unwrap();
    let listing = list_panel(&loaded.panel, &loaded.registry);
    let slot_ids = slot_ids(&loaded.panel);
    let before = aggregate_state(&vault, &slot_ids);
    let records = sample_story_records();
    let commit = ingest_structured_records(
        &vault,
        &loaded.panel,
        &loaded.registry,
        &records,
        &IngestMicrobatchController::default(),
        CREATED_AT + 10,
    )
    .unwrap();
    let after = aggregate_state(&vault, &slot_ids);

    assert_eq!(commit.input_count, records.len());
    assert_eq!(commit.measured_slot_count, loaded.panel.slots.len());
    assert_eq!(after.base_rows, before.base_rows + records.len());
    assert_eq!(after.ledger_rows, before.ledger_rows + 1);
    assert_eq!(
        after.slot_rows,
        before.slot_rows + loaded.panel.slots.len() * records.len()
    );

    let name_to_slot = name_to_slot(&loaded.panel);
    let mut persisted = Vec::new();
    for (record_index, cx_id) in commit.ids.iter().enumerate() {
        let snapshot = vault.latest_seq();
        let base_row = vault
            .read_cf_at(snapshot, ColumnFamily::Base, &base_key(*cx_id))
            .unwrap()
            .expect("issue1382 base row");
        let decoded = encode::decode_constellation_base(&base_row).unwrap();
        let loaded_constellation = vault.get(*cx_id, snapshot).unwrap();
        assert_eq!(decoded.cx_id, *cx_id);
        assert_eq!(loaded_constellation.cx_id, *cx_id);
        assert_eq!(decoded.metadata["structured.entity_type"], "gameplay.story");
        assert_eq!(loaded_constellation.slots.len(), loaded.panel.slots.len());
        assert_eq!(decoded.slots.len(), loaded.panel.slots.len());

        let expected = expected_story_vectors(record_index);
        assert_sparse_slot_entries(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.title.text_embedding",
            &expected.title_terms,
        );
        assert_sparse_slot_entries(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.dialogue_line.text_embedding",
            &expected.dialogue_terms,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.story_entity_type.categorical_one_hot",
            &expected.story_entity_type,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.quest_stage.categorical_one_hot",
            &expected.quest_stage,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.faction_standing.ordinal_position",
            &[expected.faction_standing],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.dialogue_role.categorical_one_hot",
            &expected.dialogue_role,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.objective_count.scalar_min_max",
            &[expected.objective_count],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.reward_count.scalar_min_max",
            &[expected.reward_count],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.dialogue_node_count.scalar_min_max",
            &[expected.dialogue_node_count],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.choice_count.scalar_min_max",
            &[expected.choice_count],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.reputation_delta.scalar_min_max",
            &[expected.reputation_delta],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.has_branching.boolean_scalar",
            &[expected.has_branching],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.is_main_arc.boolean_scalar",
            &[expected.is_main_arc],
        );
        assert_sparse_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.story_tags.set_bag",
            &expected.story_tags,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.story_vector.record_vector",
            &expected.story_vector,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.branching_pressure.linear_feature",
            &[expected.branching_pressure],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_quest.reward_pressure.linear_feature",
            &[expected.reward_pressure],
        );

        let mut selected_slot_hashes = BTreeMap::new();
        for name in [
            "game_quest.title.text_embedding",
            "game_quest.dialogue_line.text_embedding",
            "game_quest.story_entity_type.categorical_one_hot",
            "game_quest.quest_stage.categorical_one_hot",
            "game_quest.faction_standing.ordinal_position",
            "game_quest.dialogue_role.categorical_one_hot",
            "game_quest.story_tags.set_bag",
            "game_quest.updated_time.temporal_recency",
            "game_quest.updated_time.temporal_periodic",
            "game_quest.updated_time.temporal_position",
        ] {
            let slot_id = name_to_slot[name];
            let slot_row = vault
                .read_cf_at(snapshot, ColumnFamily::slot(slot_id), &slot_key(*cx_id))
                .unwrap()
                .expect("issue1382 slot row");
            selected_slot_hashes.insert(
                name.to_string(),
                json!({
                    "slot_id": slot_id.get(),
                    "slot_cf_value_sha256": sha256_hex(&slot_row),
                    "decoded": vector_json(&encode::decode_slot_vector(&slot_row).unwrap()),
                }),
            );
        }

        persisted.push(json!({
            "cx_id": cx_id.to_string(),
            "entity_id": entity_id(&records[record_index]),
            "base_cf_value_sha256": sha256_hex(&base_row),
            "decoded_slot_count": decoded.slots.len(),
            "loaded_slot_count": loaded_constellation.slots.len(),
            "selected_slot_hashes": selected_slot_hashes,
        }));
    }

    json!({
        "template": template.name,
        "slot_count": template.slots.len(),
        "content_slot_count": template.slots.len() - template.temporal_specs().count(),
        "temporal_slot_count": template.temporal_specs().count(),
        "registered_lenses_added": materialized.registered_lenses_added,
        "inactive_unmaterialized_slots": materialized.inactive_unmaterialized_slots,
        "slot_names": template.slots.iter().map(|slot| slot.name.clone()).collect::<Vec<_>>(),
        "before": aggregate_json(&before),
        "after": aggregate_json(&after),
        "commit_ids": commit.ids.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "measured_slot_count": commit.measured_slot_count,
        "ledger_payload_blake3": commit.ledger_payload_blake3,
        "panel_ref": panel_write.panel_ref.logical_path,
        "registry_ref": panel_write.registry_ref.logical_path,
        "registry_snapshot_lens_count": loaded.registry_snapshot.as_ref().map(|snapshot| snapshot.lenses.len()).unwrap_or(0),
        "listing_count": listing.len(),
        "persisted": persisted,
        "vault_dir": vault_dir.display().to_string(),
    })
}

fn edge_missing_updated_time(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_quest_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[story_record(
            "quest_missing_time",
            "quest_gate_signal",
            "faction_dawnward",
            "dlg_gate_intro",
            "dlg_gate_intro",
            "Open the Gate",
            "The gate opens when the signal fire rises",
            "quest",
            "active",
            "friendly",
            "quest_giver",
            2.0,
            2.0,
            3.0,
            2.0,
            25.0,
            true,
            true,
            "main|faction|dialogue|exploration|diplomacy",
            None,
        )],
        &IngestMicrobatchController::default(),
        CREATED_AT,
    )
    .unwrap_err();
    let after = aggregate_state(&vault, &slots);
    edge_report(before, after, error)
}

fn edge_unknown_entity_type(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_quest_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_story_records().remove(0);
    record.fields.insert(
        "story_entity_type".to_string(),
        StructuredValue::Text("rumor".to_string()),
    );
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[record],
        &IngestMicrobatchController::default(),
        CREATED_AT,
    )
    .unwrap_err();
    let after = aggregate_state(&vault, &slots);
    edge_report(before, after, error)
}

fn edge_unknown_tag(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_quest_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_story_records().remove(0);
    record.fields.insert(
        "story_tags".to_string(),
        StructuredValue::Text("main|curse".to_string()),
    );
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[record],
        &IngestMicrobatchController::default(),
        CREATED_AT,
    )
    .unwrap_err();
    let after = aggregate_state(&vault, &slots);
    edge_report(before, after, error)
}

fn edge_empty_dialogue_line(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_quest_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_story_records().remove(0);
    record.fields.insert(
        "dialogue_line".to_string(),
        StructuredValue::Text(" ".to_string()),
    );
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[record],
        &IngestMicrobatchController::default(),
        CREATED_AT,
    )
    .unwrap_err();
    let after = aggregate_state(&vault, &slots);
    edge_report(before, after, error)
}

fn sample_story_records() -> Vec<StructuredRecord> {
    vec![
        story_record(
            "quest_gate_signal",
            "quest_gate_signal",
            "faction_dawnward",
            "dlg_gate_intro",
            "dlg_gate_intro",
            "Open the Gate",
            "The gate opens when the signal fire rises",
            "quest",
            "active",
            "friendly",
            "quest_giver",
            2.0,
            2.0,
            3.0,
            2.0,
            25.0,
            true,
            true,
            "main|faction|dialogue|exploration|diplomacy",
            Some(1_381_900),
        ),
        story_record(
            "dlg_venom_truce",
            "quest_venom_truce",
            "faction_venom_circle",
            "dlg_venom_truce",
            "faction_venom_circle",
            "Venom Truce",
            "Choose mercy and the Venom Circle opens trade",
            "dialogue",
            "offered",
            "wary",
            "antagonist",
            1.0,
            3.0,
            5.0,
            4.0,
            -20.0,
            true,
            false,
            "side|faction|dialogue|economy|betrayal",
            Some(1_381_950),
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn story_record(
    entity_id: &str,
    quest_id: &str,
    faction_id: &str,
    dialogue_id: &str,
    primary_ref: &str,
    title: &str,
    dialogue_line: &str,
    story_entity_type: &str,
    quest_stage: &str,
    faction_standing: &str,
    dialogue_role: &str,
    objective_count: f64,
    reward_count: f64,
    dialogue_node_count: f64,
    choice_count: f64,
    reputation_delta: f64,
    has_branching: bool,
    is_main_arc: bool,
    story_tags: &str,
    updated_time: Option<i64>,
) -> StructuredRecord {
    let mut fields = BTreeMap::from([
        (
            "entity_id".to_string(),
            StructuredValue::Text(entity_id.to_string()),
        ),
        (
            "quest_id".to_string(),
            StructuredValue::Text(quest_id.to_string()),
        ),
        (
            "faction_id".to_string(),
            StructuredValue::Text(faction_id.to_string()),
        ),
        (
            "dialogue_id".to_string(),
            StructuredValue::Text(dialogue_id.to_string()),
        ),
        (
            "primary_ref".to_string(),
            StructuredValue::Text(primary_ref.to_string()),
        ),
        (
            "title".to_string(),
            StructuredValue::Text(title.to_string()),
        ),
        (
            "dialogue_line".to_string(),
            StructuredValue::Text(dialogue_line.to_string()),
        ),
        (
            "story_entity_type".to_string(),
            StructuredValue::Text(story_entity_type.to_string()),
        ),
        (
            "quest_stage".to_string(),
            StructuredValue::Text(quest_stage.to_string()),
        ),
        (
            "faction_standing".to_string(),
            StructuredValue::Text(faction_standing.to_string()),
        ),
        (
            "dialogue_role".to_string(),
            StructuredValue::Text(dialogue_role.to_string()),
        ),
        (
            "objective_count".to_string(),
            StructuredValue::F64(objective_count),
        ),
        (
            "reward_count".to_string(),
            StructuredValue::F64(reward_count),
        ),
        (
            "dialogue_node_count".to_string(),
            StructuredValue::F64(dialogue_node_count),
        ),
        (
            "choice_count".to_string(),
            StructuredValue::F64(choice_count),
        ),
        (
            "reputation_delta".to_string(),
            StructuredValue::F64(reputation_delta),
        ),
        (
            "has_branching".to_string(),
            StructuredValue::Bool(has_branching),
        ),
        (
            "is_main_arc".to_string(),
            StructuredValue::Bool(is_main_arc),
        ),
        (
            "story_tags".to_string(),
            StructuredValue::Text(story_tags.to_string()),
        ),
    ]);
    if let Some(updated_time) = updated_time {
        fields.insert(
            "updated_time".to_string(),
            StructuredValue::I64(updated_time),
        );
    }
    StructuredRecord::new("gameplay.story", fields).unwrap()
}

struct ExpectedVectors {
    title_terms: Vec<(u32, f32)>,
    dialogue_terms: Vec<(u32, f32)>,
    story_entity_type: Vec<f32>,
    quest_stage: Vec<f32>,
    faction_standing: f32,
    dialogue_role: Vec<f32>,
    objective_count: f32,
    reward_count: f32,
    dialogue_node_count: f32,
    choice_count: f32,
    reputation_delta: f32,
    has_branching: f32,
    is_main_arc: f32,
    story_tags: Vec<u32>,
    story_vector: Vec<f32>,
    branching_pressure: f32,
    reward_pressure: f32,
}

fn expected_story_vectors(index: usize) -> ExpectedVectors {
    match index {
        0 => ExpectedVectors {
            title_terms: vec![(4977, 1.0 / 3.0), (8494, 1.0 / 3.0), (10447, 1.0 / 3.0)],
            dialogue_terms: vec![
                (2604, 0.125),
                (4708, 0.125),
                (4977, 0.125),
                (6440, 0.125),
                (23538, 0.125),
                (25249, 0.125),
                (25699, 0.125),
                (27986, 0.125),
            ],
            story_entity_type: vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            quest_stage: vec![0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            faction_standing: 0.6,
            dialogue_role: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            objective_count: 2.0 / 32.0,
            reward_count: 2.0 / 32.0,
            dialogue_node_count: 3.0 / 128.0,
            choice_count: 2.0 / 64.0,
            reputation_delta: 125.0 / 200.0,
            has_branching: 1.0,
            is_main_arc: 1.0,
            story_tags: vec![0, 2, 3, 7, 8],
            story_vector: vec![0.28741299, 0.28741299, 0.0862239, 0.14370649, 0.8981656],
            branching_pressure: 3.75,
            reward_pressure: 7.5,
        },
        1 => ExpectedVectors {
            title_terms: vec![(22851, 0.5), (24957, 0.5)],
            dialogue_terms: vec![
                (2007, 0.125),
                (2384, 0.125),
                (2604, 0.125),
                (4977, 0.125),
                (5973, 0.125),
                (18230, 0.125),
                (22851, 0.125),
                (26608, 0.125),
            ],
            story_entity_type: vec![0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            quest_stage: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            faction_standing: 0.2,
            dialogue_role: vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
            objective_count: 1.0 / 32.0,
            reward_count: 3.0 / 32.0,
            dialogue_node_count: 5.0 / 128.0,
            choice_count: 4.0 / 64.0,
            reputation_delta: 80.0 / 200.0,
            has_branching: 1.0,
            is_main_arc: 0.0,
            story_tags: vec![1, 2, 3, 9, 10],
            story_vector: vec![0.1796053, 0.5388159, 0.1796053, 0.3592106, 0.7184212],
            branching_pressure: 5.75,
            reward_pressure: 4.5,
        },
        other => panic!("unexpected sample story index {other}"),
    }
}

fn entity_id(record: &StructuredRecord) -> String {
    match record.fields.get("entity_id") {
        Some(StructuredValue::Text(value)) => value.clone(),
        other => panic!("unexpected entity_id value {other:?}"),
    }
}

#[derive(Clone, Copy)]
struct AggregateState {
    latest_seq: u64,
    base_rows: usize,
    ledger_rows: usize,
    slot_rows: usize,
}

fn aggregate_state(vault: &AsterVault<FixedClock>, slots: &[SlotId]) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        latest_seq: snapshot,
        base_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Base)
            .unwrap()
            .len(),
        ledger_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Ledger)
            .unwrap()
            .len(),
        slot_rows: slots
            .iter()
            .map(|slot| {
                vault
                    .scan_cf_at(snapshot, ColumnFamily::slot(*slot))
                    .unwrap()
                    .len()
            })
            .sum::<usize>(),
    }
}

fn aggregate_json(state: &AggregateState) -> serde_json::Value {
    json!({
        "latest_seq": state.latest_seq,
        "base_rows": state.base_rows,
        "ledger_rows": state.ledger_rows,
        "slot_rows": state.slot_rows,
    })
}

fn edge_report(
    before: AggregateState,
    after: AggregateState,
    error: calyx_core::CalyxError,
) -> serde_json::Value {
    json!({
        "before": aggregate_json(&before),
        "after": aggregate_json(&after),
        "error_code": error.code,
        "error_message": error.message,
    })
}

fn assert_edge_preserved_empty_vault(edge: &serde_json::Value) {
    assert_eq!(edge["before"]["base_rows"], 0);
    assert_eq!(edge["after"]["base_rows"], 0);
    assert_eq!(edge["before"]["ledger_rows"], 0);
    assert_eq!(edge["after"]["ledger_rows"], 0);
    assert_eq!(edge["before"]["slot_rows"], 0);
    assert_eq!(edge["after"]["slot_rows"], 0);
}

fn slot_ids(panel: &Panel) -> Vec<SlotId> {
    panel.slots.iter().map(|slot| slot.slot_id).collect()
}

fn name_to_slot(panel: &Panel) -> BTreeMap<String, SlotId> {
    panel
        .slots
        .iter()
        .map(|slot| (slot.slot_key.key().to_string(), slot.slot_id))
        .collect()
}

fn assert_dense_slot(
    constellation: &calyx_core::Constellation,
    name_to_slot: &BTreeMap<String, SlotId>,
    name: &str,
    expected: &[f32],
) {
    let slot_id = name_to_slot[name];
    let vector = constellation.slots.get(&slot_id).unwrap();
    let actual = dense_values(vector);
    assert_eq!(actual.len(), expected.len(), "{name}");
    for (actual, expected) in actual.iter().zip(expected) {
        assert!(
            (actual - expected).abs() <= 1.0e-5,
            "{name}: {actual} != {expected}"
        );
    }
}

fn assert_sparse_slot(
    constellation: &calyx_core::Constellation,
    name_to_slot: &BTreeMap<String, SlotId>,
    name: &str,
    expected_indices: &[u32],
) {
    let slot_id = name_to_slot[name];
    let vector = constellation.slots.get(&slot_id).unwrap();
    let actual = sparse_indices(vector);
    assert_eq!(actual, expected_indices, "{name}");
}

fn assert_sparse_slot_entries(
    constellation: &calyx_core::Constellation,
    name_to_slot: &BTreeMap<String, SlotId>,
    name: &str,
    expected: &[(u32, f32)],
) {
    let slot_id = name_to_slot[name];
    let vector = constellation.slots.get(&slot_id).unwrap();
    let actual = sparse_entries(vector);
    assert_eq!(actual.len(), expected.len(), "{name}");
    for ((actual_idx, actual_val), (expected_idx, expected_val)) in actual.iter().zip(expected) {
        assert_eq!(actual_idx, expected_idx, "{name} index");
        assert!(
            (actual_val - expected_val).abs() <= 1.0e-5,
            "{name}: {actual_val} != {expected_val}"
        );
    }
}

fn dense_values(vector: &SlotVector) -> Vec<f32> {
    match vector {
        SlotVector::Dense { dim, data } if *dim as usize == data.len() => data.clone(),
        other => panic!("expected dense vector, got {other:?}"),
    }
}

fn sparse_indices(vector: &SlotVector) -> Vec<u32> {
    sparse_entries(vector)
        .into_iter()
        .map(|(idx, _)| idx)
        .collect()
}

fn sparse_entries(vector: &SlotVector) -> Vec<(u32, f32)> {
    match vector {
        SlotVector::Sparse { entries, .. } => {
            entries.iter().map(|entry| (entry.idx, entry.val)).collect()
        }
        other => panic!("expected sparse vector, got {other:?}"),
    }
}

fn vector_json(vector: &SlotVector) -> serde_json::Value {
    match vector {
        SlotVector::Dense { dim, data } => json!({"kind": "dense", "dim": dim, "data": data}),
        SlotVector::Sparse { dim, entries } => json!({
            "kind": "sparse",
            "dim": dim,
            "entries": entries.iter().map(|entry| json!({"idx": entry.idx, "val": entry.val})).collect::<Vec<_>>(),
        }),
        SlotVector::Multi { token_dim, tokens } => json!({
            "kind": "multi",
            "token_dim": token_dim,
            "token_count": tokens.len(),
        }),
        SlotVector::Absent { reason } => {
            json!({"kind": "absent", "reason": format!("{reason:?}")})
        }
    }
}

fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    let _ = fs::remove_dir_all(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1382-game-quest-panel".to_vec(),
        VaultOptions {
            panel: Some(empty_panel()),
            ..VaultOptions::default()
        },
        FixedClock::new(CREATED_AT),
    )
    .unwrap()
}

fn empty_panel() -> Panel {
    Panel {
        version: 1,
        slots: Vec::new(),
        created_at: CREATED_AT,
        kernel_ref: None,
        guard_ref: None,
    }
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FB0".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1382_game_quest_panel").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
