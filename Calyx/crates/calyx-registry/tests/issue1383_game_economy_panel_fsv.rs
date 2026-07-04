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
    IngestMicrobatchController, game_economy_default, ingest_structured_records, list_panel,
    load_vault_panel_state, materialize_panel_template, persist_vault_panel_state,
};
use serde_json::json;
use sha2::{Digest, Sha256};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_383;
const CREATED_AT: u64 = 1_383_000;

#[test]
fn issue1383_game_economy_panel_materializes_and_ingests_fsv() {
    let root = fsv_root();
    reset_issue1383_path(&root);
    fs::create_dir_all(&root).expect("create issue1383 fsv root");

    let happy = happy_path(&root.join("happy"));
    let missing_updated = edge_missing_updated_time(&root.join("edge-missing-updated-time"));
    let unknown_entity_type = edge_unknown_entity_type(&root.join("edge-unknown-entity-type"));
    let unknown_tag = edge_unknown_tag(&root.join("edge-unknown-tag"));
    let zero_flow = edge_zero_flow_vector(&root.join("edge-zero-flow-vector"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "game-economy-default PanelTemplate materialized into frozen registry lenses, persisted vault panel/registry assets, Aster durable Base CF rows, Ledger CF rows, Slot CF rows, decoded slot vectors, and loaded CxId readback",
        "happy": happy,
        "edges": {
            "missing_updated_time": missing_updated,
            "unknown_entity_type": unknown_entity_type,
            "unknown_tag": unknown_tag,
            "zero_flow_vector": zero_flow,
        },
    });
    fs::write(
        root.join("issue1383-game-economy-panel-readback.json"),
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    assert_eq!(readback["happy"]["after"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["after"]["slot_rows"], 56);
    assert_eq!(readback["happy"]["content_slot_count"], 25);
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
        readback["edges"]["zero_flow_vector"]["error_code"],
        "CALYX_LENS_NUMERICAL_INVARIANT"
    );
    assert_edge_preserved_empty_vault(&readback["edges"]["missing_updated_time"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_entity_type"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_tag"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["zero_flow_vector"]);

    println!("ISSUE1383_FSV_ROOT={}", root.display());
    println!(
        "ISSUE1383_READBACK={}",
        root.join("issue1383-game-economy-panel-readback.json")
            .display()
    );
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault_dir = root.join("vault");
    let vault = create_vault(&vault_dir);
    let template = game_economy_default();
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
    let records = sample_economy_records();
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
            .expect("issue1383 base row");
        let decoded = encode::decode_constellation_base(&base_row).unwrap();
        let loaded_constellation = vault.get(*cx_id, snapshot).unwrap();
        assert_eq!(decoded.cx_id, *cx_id);
        assert_eq!(loaded_constellation.cx_id, *cx_id);
        assert_eq!(
            decoded.metadata["structured.entity_type"],
            "gameplay.economy"
        );
        assert_eq!(loaded_constellation.slots.len(), loaded.panel.slots.len());
        assert_eq!(decoded.slots.len(), loaded.panel.slots.len());

        let expected = expected_economy_vectors(record_index);
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.entity_type.categorical_one_hot",
            &expected.entity_type,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.rarity.ordinal_position",
            &[expected.rarity],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.source_type.categorical_one_hot",
            &expected.source_type,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.sink_type.categorical_one_hot",
            &expected.sink_type,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.quantity.scalar_min_max",
            &[expected.quantity],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.min_quantity.scalar_min_max",
            &[expected.min_quantity],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.max_quantity.scalar_min_max",
            &[expected.max_quantity],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.unit_value.scalar_min_max",
            &[expected.unit_value],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.drop_rate.scalar_min_max",
            &[expected.drop_rate],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.drop_weight.scalar_min_max",
            &[expected.drop_weight],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.stock_limit.scalar_min_max",
            &[expected.stock_limit],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.respawn_seconds.scalar_min_max",
            &[expected.respawn_seconds],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.decay_half_life_seconds.scalar_min_max",
            &[expected.decay_half_life_seconds],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.source_bound.boolean_scalar",
            &[expected.source_bound],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.tradeable.boolean_scalar",
            &[expected.tradeable],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.unique_drop.boolean_scalar",
            &[expected.unique_drop],
        );
        assert_sparse_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.tags.set_bag",
            &expected.tags,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.flow_vector.record_vector",
            &expected.flow_vector,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.expected_value_pressure.linear_feature",
            &[expected.expected_value_pressure],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_economy.scarcity_pressure.linear_feature",
            &[expected.scarcity_pressure],
        );

        let mut selected_slot_hashes = BTreeMap::new();
        for name in [
            "game_economy.entity_type.categorical_one_hot",
            "game_economy.rarity.ordinal_position",
            "game_economy.source_type.categorical_one_hot",
            "game_economy.sink_type.categorical_one_hot",
            "game_economy.tags.set_bag",
            "game_economy.flow_vector.record_vector",
            "game_economy.expected_value_pressure.linear_feature",
            "game_economy.scarcity_pressure.linear_feature",
            "game_economy.updated_time.temporal_recency",
            "game_economy.updated_time.temporal_periodic",
            "game_economy.updated_time.temporal_position",
        ] {
            let slot_id = name_to_slot[name];
            let slot_row = vault
                .read_cf_at(snapshot, ColumnFamily::slot(slot_id), &slot_key(*cx_id))
                .unwrap()
                .expect("issue1383 slot row");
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
            "economy_id": economy_id(&records[record_index]),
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
    let materialized = materialize_panel_template(&game_economy_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[economy_record(
            "eco_missing_time",
            "item_relic_sun",
            "lt_boss_frost",
            "boss_frost_titan",
            "gold",
            "loot_drop",
            "legendary",
            "enemy",
            "none",
            1.0,
            1.0,
            1.0,
            50_000.0,
            0.025,
            25.0,
            1.0,
            86_400.0,
            0.0,
            true,
            false,
            true,
            "loot|reward|equipment|rare|player_bound|economy",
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
    let materialized = materialize_panel_template(&game_economy_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_economy_records().remove(0);
    record.fields.insert(
        "economy_entity_type".to_string(),
        StructuredValue::Text("inflation".to_string()),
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
    let materialized = materialize_panel_template(&game_economy_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_economy_records().remove(0);
    record.fields.insert(
        "economy_tags".to_string(),
        StructuredValue::Text("loot|exploit".to_string()),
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

fn edge_zero_flow_vector(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_economy_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[economy_record(
            "eco_zero_flow",
            "item_zero",
            "lt_zero",
            "system",
            "gold",
            "currency",
            "common",
            "system",
            "none",
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            false,
            false,
            false,
            "currency|economy",
            Some(1_383_099),
        )],
        &IngestMicrobatchController::default(),
        CREATED_AT,
    )
    .unwrap_err();
    let after = aggregate_state(&vault, &slots);
    edge_report(before, after, error)
}

fn sample_economy_records() -> Vec<StructuredRecord> {
    vec![
        economy_record(
            "eco_boss_relic",
            "item_relic_sun",
            "lt_boss_frost",
            "boss_frost_titan",
            "gold",
            "loot_drop",
            "legendary",
            "enemy",
            "none",
            1.0,
            1.0,
            1.0,
            50_000.0,
            0.025,
            25.0,
            1.0,
            86_400.0,
            0.0,
            true,
            false,
            true,
            "loot|reward|equipment|rare|player_bound|economy",
            Some(1_383_100),
        ),
        economy_record(
            "eco_vendor_potion",
            "item_healing_potion",
            "lt_vendor_basic",
            "vendor_mira",
            "gold",
            "vendor_price",
            "common",
            "vendor",
            "vendor",
            25.0,
            1.0,
            5.0,
            75.0,
            1.0,
            5_000.0,
            25.0,
            3_600.0,
            604_800.0,
            false,
            true,
            false,
            "vendor|sink|consumable|economy|trade",
            Some(1_383_200),
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn economy_record(
    economy_id: &str,
    item_id: &str,
    loot_table_id: &str,
    source_id: &str,
    currency_id: &str,
    economy_entity_type: &str,
    rarity: &str,
    source_type: &str,
    sink_type: &str,
    quantity: f64,
    min_quantity: f64,
    max_quantity: f64,
    unit_value: f64,
    drop_rate: f64,
    drop_weight: f64,
    stock_limit: f64,
    respawn_seconds: f64,
    decay_half_life_seconds: f64,
    source_bound: bool,
    tradeable: bool,
    unique_drop: bool,
    economy_tags: &str,
    updated_time: Option<i64>,
) -> StructuredRecord {
    let mut fields = BTreeMap::from([
        (
            "economy_id".to_string(),
            StructuredValue::Text(economy_id.to_string()),
        ),
        (
            "item_id".to_string(),
            StructuredValue::Text(item_id.to_string()),
        ),
        (
            "loot_table_id".to_string(),
            StructuredValue::Text(loot_table_id.to_string()),
        ),
        (
            "source_id".to_string(),
            StructuredValue::Text(source_id.to_string()),
        ),
        (
            "currency_id".to_string(),
            StructuredValue::Text(currency_id.to_string()),
        ),
        (
            "economy_entity_type".to_string(),
            StructuredValue::Text(economy_entity_type.to_string()),
        ),
        (
            "rarity".to_string(),
            StructuredValue::Text(rarity.to_string()),
        ),
        (
            "source_type".to_string(),
            StructuredValue::Text(source_type.to_string()),
        ),
        (
            "sink_type".to_string(),
            StructuredValue::Text(sink_type.to_string()),
        ),
        ("quantity".to_string(), StructuredValue::F64(quantity)),
        (
            "min_quantity".to_string(),
            StructuredValue::F64(min_quantity),
        ),
        (
            "max_quantity".to_string(),
            StructuredValue::F64(max_quantity),
        ),
        ("unit_value".to_string(), StructuredValue::F64(unit_value)),
        ("drop_rate".to_string(), StructuredValue::F64(drop_rate)),
        ("drop_weight".to_string(), StructuredValue::F64(drop_weight)),
        ("stock_limit".to_string(), StructuredValue::F64(stock_limit)),
        (
            "respawn_seconds".to_string(),
            StructuredValue::F64(respawn_seconds),
        ),
        (
            "decay_half_life_seconds".to_string(),
            StructuredValue::F64(decay_half_life_seconds),
        ),
        (
            "source_bound".to_string(),
            StructuredValue::Bool(source_bound),
        ),
        ("tradeable".to_string(), StructuredValue::Bool(tradeable)),
        (
            "unique_drop".to_string(),
            StructuredValue::Bool(unique_drop),
        ),
        (
            "economy_tags".to_string(),
            StructuredValue::Text(economy_tags.to_string()),
        ),
    ]);
    if let Some(updated_time) = updated_time {
        fields.insert(
            "updated_time".to_string(),
            StructuredValue::I64(updated_time),
        );
    }
    StructuredRecord::new("gameplay.economy", fields).unwrap()
}

struct ExpectedVectors {
    entity_type: Vec<f32>,
    rarity: f32,
    source_type: Vec<f32>,
    sink_type: Vec<f32>,
    quantity: f32,
    min_quantity: f32,
    max_quantity: f32,
    unit_value: f32,
    drop_rate: f32,
    drop_weight: f32,
    stock_limit: f32,
    respawn_seconds: f32,
    decay_half_life_seconds: f32,
    source_bound: f32,
    tradeable: f32,
    unique_drop: f32,
    tags: Vec<u32>,
    flow_vector: Vec<f32>,
    expected_value_pressure: f32,
    scarcity_pressure: f32,
}

fn expected_economy_vectors(index: usize) -> ExpectedVectors {
    match index {
        0 => ExpectedVectors {
            entity_type: one_hot(10, 1),
            rarity: 4.0 / 5.0,
            source_type: one_hot(8, 0),
            sink_type: one_hot(10, 0),
            quantity: 1.0 / 1_000_000.0,
            min_quantity: 1.0 / 1_000_000.0,
            max_quantity: 1.0 / 1_000_000.0,
            unit_value: 50_000.0 / 1_000_000.0,
            drop_rate: 0.025,
            drop_weight: 25.0 / 10_000.0,
            stock_limit: 1.0 / 100_000.0,
            respawn_seconds: 1.0,
            decay_half_life_seconds: 0.0,
            source_bound: 1.0,
            tradeable: 0.0,
            unique_drop: 1.0,
            tags: vec![1, 2, 9, 10, 12, 15],
            flow_vector: normalize_unit(&[0.00001, 0.5, 0.025, 0.0025, 0.0001, 0.864, 0.0]),
            expected_value_pressure: 502.751,
            scarcity_pressure: 497.499,
        },
        1 => ExpectedVectors {
            entity_type: one_hot(10, 3),
            rarity: 0.0,
            source_type: one_hot(8, 3),
            sink_type: one_hot(10, 1),
            quantity: 25.0 / 1_000_000.0,
            min_quantity: 1.0 / 1_000_000.0,
            max_quantity: 5.0 / 1_000_000.0,
            unit_value: 75.0 / 1_000_000.0,
            drop_rate: 1.0,
            drop_weight: 5_000.0 / 10_000.0,
            stock_limit: 25.0 / 100_000.0,
            respawn_seconds: 3_600.0 / 86_400.0,
            decay_half_life_seconds: 604_800.0 / 2_592_000.0,
            source_bound: 0.0,
            tradeable: 1.0,
            unique_drop: 0.0,
            tags: vec![3, 6, 8, 15, 16],
            flow_vector: normalize_unit(&[0.00025, 0.00075, 1.0, 0.5, 0.0025, 0.036, 0.06048]),
            expected_value_pressure: 150.775,
            scarcity_pressure: -99.8798,
        },
        other => panic!("unexpected sample economy index {other}"),
    }
}

fn one_hot(dim: usize, index: usize) -> Vec<f32> {
    let mut values = vec![0.0; dim];
    values[index] = 1.0;
    values
}

fn normalize_unit(values: &[f32]) -> Vec<f32> {
    let norm = values
        .iter()
        .map(|value| (*value as f64) * (*value as f64))
        .sum::<f64>()
        .sqrt() as f32;
    values.iter().map(|value| value / norm).collect()
}

fn economy_id(record: &StructuredRecord) -> String {
    match record.fields.get("economy_id") {
        Some(StructuredValue::Text(value)) => value.clone(),
        other => panic!("unexpected economy_id value {other:?}"),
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
    reset_issue1383_path(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1383-game-economy-panel".to_vec(),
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
    base.join("issue1383_game_economy_panel").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn reset_issue1383_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1383_game_economy_panel")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1383 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!(
            "failed to reset issue1383 fsv path {}: {error}",
            path.display()
        ),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
