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
    IngestMicrobatchController, game_event_default, ingest_structured_records, list_panel,
    load_vault_panel_state, materialize_panel_template, persist_vault_panel_state,
};
use serde_json::json;
use sha2::{Digest, Sha256};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_381;
const CREATED_AT: u64 = 1_381_000;

#[test]
fn issue1381_game_event_panel_materializes_and_ingests_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1381 fsv root");

    let happy = happy_path(&root.join("happy"));
    let missing_event_time = edge_missing_event_time(&root.join("edge-missing-event-time"));
    let unknown_event_type = edge_unknown_event_type(&root.join("edge-unknown-event-type"));
    let unknown_tag = edge_unknown_tag(&root.join("edge-unknown-tag"));
    let missing_priority = edge_missing_priority(&root.join("edge-missing-priority"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "game-event-default PanelTemplate materialized into frozen registry lenses, persisted vault panel/registry assets, Aster durable Base CF rows, Ledger CF rows, Slot CF rows, decoded slot vectors, and loaded CxId readback",
        "happy": happy,
        "edges": {
            "missing_event_time": missing_event_time,
            "unknown_event_type": unknown_event_type,
            "unknown_tag": unknown_tag,
            "missing_priority": missing_priority,
        },
    });
    fs::write(
        root.join("issue1381-game-event-panel-readback.json"),
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    assert_eq!(readback["happy"]["after"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["after"]["slot_rows"], 44);
    assert_eq!(readback["happy"]["content_slot_count"], 19);
    assert_eq!(readback["happy"]["temporal_slot_count"], 3);
    assert_eq!(
        readback["edges"]["missing_event_time"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["unknown_event_type"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["unknown_tag"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["missing_priority"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_edge_preserved_empty_vault(&readback["edges"]["missing_event_time"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_event_type"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_tag"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["missing_priority"]);

    println!("ISSUE1381_FSV_ROOT={}", root.display());
    println!(
        "ISSUE1381_READBACK={}",
        root.join("issue1381-game-event-panel-readback.json")
            .display()
    );
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault_dir = root.join("vault");
    let vault = create_vault(&vault_dir);
    let template = game_event_default();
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
    let records = sample_events();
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
            .expect("issue1381 base row");
        let decoded = encode::decode_constellation_base(&base_row).unwrap();
        let loaded_constellation = vault.get(*cx_id, snapshot).unwrap();
        assert_eq!(decoded.cx_id, *cx_id);
        assert_eq!(loaded_constellation.cx_id, *cx_id);
        assert_eq!(decoded.metadata["structured.entity_type"], "gameplay.event");
        assert_eq!(loaded_constellation.slots.len(), loaded.panel.slots.len());
        assert_eq!(decoded.slots.len(), loaded.panel.slots.len());

        let expected = expected_event_vectors(record_index);
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.event_type.categorical_one_hot",
            &expected.event_type,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.condition_type.categorical_one_hot",
            &expected.condition_type,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.action_type.categorical_one_hot",
            &expected.action_type,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.scope.categorical_one_hot",
            &expected.scope,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.priority.scalar_min_max",
            &[expected.priority],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.cooldown_ms.scalar_min_max",
            &[expected.cooldown_ms],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.condition_count.scalar_min_max",
            &[expected.condition_count],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.action_count.scalar_min_max",
            &[expected.action_count],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.delay_ms.scalar_min_max",
            &[expected.delay_ms],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.success_probability.scalar_min_max",
            &[expected.success_probability],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.requires_authority.boolean_scalar",
            &[expected.requires_authority],
        );
        assert_sparse_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.tags.set_bag",
            &expected.tags,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.rule_vector.record_vector",
            &expected.rule_vector,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.urgency_score.linear_feature",
            &[expected.urgency_score],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_event.complexity_score.linear_feature",
            &[expected.complexity_score],
        );

        let mut selected_slot_hashes = BTreeMap::new();
        for name in [
            "game_event.event_type.categorical_one_hot",
            "game_event.condition_type.categorical_one_hot",
            "game_event.action_type.categorical_one_hot",
            "game_event.scope.categorical_one_hot",
            "game_event.tags.set_bag",
            "game_event.event_time.temporal_recency",
            "game_event.event_time.temporal_periodic",
            "game_event.event_time.temporal_position",
        ] {
            let slot_id = name_to_slot[name];
            let slot_row = vault
                .read_cf_at(snapshot, ColumnFamily::slot(slot_id), &slot_key(*cx_id))
                .unwrap()
                .expect("issue1381 slot row");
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

fn edge_missing_event_time(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_event_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[event_record(
            "event_missing_time",
            "trigger_boss_reward",
            "unit_boss_ember",
            "action_grant_sun_blade",
            "unit_death",
            "threshold",
            "grant_item",
            "encounter",
            80.0,
            30_000.0,
            3.0,
            2.0,
            500.0,
            0.95,
            true,
            "combat|quest|one_shot|balance",
            None,
        )],
        &IngestMicrobatchController::default(),
        CREATED_AT,
    )
    .unwrap_err();
    let after = aggregate_state(&vault, &slots);
    edge_report(before, after, error)
}

fn edge_unknown_event_type(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_event_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_events().remove(0);
    record.fields.insert(
        "event_type".to_string(),
        StructuredValue::Text("unit_resurrected".to_string()),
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
    let materialized = materialize_panel_template(&game_event_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_events().remove(0);
    record.fields.insert(
        "tags".to_string(),
        StructuredValue::Text("combat|cheat".to_string()),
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

fn edge_missing_priority(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_event_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_events().remove(0);
    record.fields.remove("priority");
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

fn sample_events() -> Vec<StructuredRecord> {
    vec![
        event_record(
            "event_unit_death_reward",
            "trigger_boss_reward",
            "unit_boss_ember",
            "action_grant_sun_blade",
            "unit_death",
            "threshold",
            "grant_item",
            "encounter",
            80.0,
            30_000.0,
            3.0,
            2.0,
            500.0,
            0.95,
            true,
            "combat|quest|one_shot|balance",
            Some(1_380_900),
        ),
        event_record(
            "event_zone_timer_spawn",
            "trigger_wave_timer",
            "zone_north_gate",
            "action_spawn_wave",
            "timer",
            "composite",
            "spawn",
            "zone",
            45.0,
            120_000.0,
            2.0,
            1.0,
            5_000.0,
            1.0,
            false,
            "spawn|timer|zone|ai",
            Some(1_380_950),
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn event_record(
    event_id: &str,
    trigger_id: &str,
    subject_id: &str,
    action_id: &str,
    event_type: &str,
    condition_type: &str,
    action_type: &str,
    scope: &str,
    priority: f64,
    cooldown_ms: f64,
    condition_count: f64,
    action_count: f64,
    delay_ms: f64,
    success_probability: f64,
    requires_authority: bool,
    tags: &str,
    event_time: Option<i64>,
) -> StructuredRecord {
    let mut fields = BTreeMap::from([
        (
            "event_id".to_string(),
            StructuredValue::Text(event_id.to_string()),
        ),
        (
            "trigger_id".to_string(),
            StructuredValue::Text(trigger_id.to_string()),
        ),
        (
            "subject_id".to_string(),
            StructuredValue::Text(subject_id.to_string()),
        ),
        (
            "action_id".to_string(),
            StructuredValue::Text(action_id.to_string()),
        ),
        (
            "event_type".to_string(),
            StructuredValue::Text(event_type.to_string()),
        ),
        (
            "condition_type".to_string(),
            StructuredValue::Text(condition_type.to_string()),
        ),
        (
            "action_type".to_string(),
            StructuredValue::Text(action_type.to_string()),
        ),
        (
            "scope".to_string(),
            StructuredValue::Text(scope.to_string()),
        ),
        ("priority".to_string(), StructuredValue::F64(priority)),
        ("cooldown_ms".to_string(), StructuredValue::F64(cooldown_ms)),
        (
            "condition_count".to_string(),
            StructuredValue::F64(condition_count),
        ),
        (
            "action_count".to_string(),
            StructuredValue::F64(action_count),
        ),
        ("delay_ms".to_string(), StructuredValue::F64(delay_ms)),
        (
            "success_probability".to_string(),
            StructuredValue::F64(success_probability),
        ),
        (
            "requires_authority".to_string(),
            StructuredValue::Bool(requires_authority),
        ),
        ("tags".to_string(), StructuredValue::Text(tags.to_string())),
    ]);
    if let Some(event_time) = event_time {
        fields.insert("event_time".to_string(), StructuredValue::I64(event_time));
    }
    StructuredRecord::new("gameplay.event", fields).unwrap()
}

struct ExpectedVectors {
    event_type: Vec<f32>,
    condition_type: Vec<f32>,
    action_type: Vec<f32>,
    scope: Vec<f32>,
    priority: f32,
    cooldown_ms: f32,
    condition_count: f32,
    action_count: f32,
    delay_ms: f32,
    success_probability: f32,
    requires_authority: f32,
    tags: Vec<u32>,
    rule_vector: Vec<f32>,
    urgency_score: f32,
    complexity_score: f32,
}

fn expected_event_vectors(index: usize) -> ExpectedVectors {
    match index {
        0 => ExpectedVectors {
            event_type: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            condition_type: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            action_type: vec![0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            scope: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            priority: 0.8,
            cooldown_ms: 0.05,
            condition_count: 3.0 / 32.0,
            action_count: 2.0 / 32.0,
            delay_ms: 500.0 / 600_000.0,
            success_probability: 0.95,
            requires_authority: 1.0,
            tags: vec![0, 2, 10, 13],
            rule_vector: vec![
                0.6025906,
                0.22597147,
                0.0037661912,
                0.22597147,
                0.15064765,
                0.71557635,
            ],
            urgency_score: 78.95,
            complexity_score: 6.3,
        },
        1 => ExpectedVectors {
            event_type: vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            condition_type: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            action_type: vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            scope: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            priority: 0.45,
            cooldown_ms: 0.2,
            condition_count: 2.0 / 32.0,
            action_count: 1.0 / 32.0,
            delay_ms: 5_000.0 / 600_000.0,
            success_probability: 1.0,
            requires_authority: 0.0,
            tags: vec![3, 5, 6, 7],
            rule_vector: vec![
                0.27411494,
                0.7309732,
                0.030457215,
                0.12182886,
                0.06091443,
                0.60914433,
            ],
            urgency_score: 33.5,
            complexity_score: 4.7,
        },
        other => panic!("unexpected sample event index {other}"),
    }
}

fn entity_id(record: &StructuredRecord) -> String {
    match record.fields.get("event_id") {
        Some(StructuredValue::Text(value)) => value.clone(),
        other => panic!("unexpected event_id value {other:?}"),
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

fn dense_values(vector: &SlotVector) -> Vec<f32> {
    match vector {
        SlotVector::Dense { dim, data } if *dim as usize == data.len() => data.clone(),
        other => panic!("expected dense vector, got {other:?}"),
    }
}

fn sparse_indices(vector: &SlotVector) -> Vec<u32> {
    match vector {
        SlotVector::Sparse { entries, .. } => entries.iter().map(|entry| entry.idx).collect(),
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
        b"issue1381-game-event-panel".to_vec(),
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
    "01ARZ3NDEKTSV4RRFFQ69G5FAZ".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1381_game_event_panel").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
