use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    FixedClock, Panel, SlotId, SlotVector, StructuredRecord, StructuredValue, VaultId, VaultStore,
};
use calyx_registry::{
    IngestMicrobatchController, game_item_default, ingest_structured_records, list_panel,
    load_vault_panel_state, materialize_panel_template, persist_vault_panel_state,
};
use serde_json::json;
use sha2::{Digest, Sha256};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_378;
const CREATED_AT: u64 = 1_378_000;

#[test]
fn issue1378_game_item_panel_materializes_and_ingests_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1378 fsv root");

    let happy = happy_path(&root.join("happy"));
    let missing_acquired = edge_missing_acquired_time(&root.join("edge-missing-acquired-time"));
    let unknown_rarity = edge_unknown_rarity(&root.join("edge-unknown-rarity"));
    let unknown_tag = edge_unknown_tag(&root.join("edge-unknown-tag"));
    let zero_weight = edge_zero_weight_denominator(&root.join("edge-zero-weight"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "game-item-default PanelTemplate materialized into frozen registry lenses, persisted vault panel/registry assets, Aster durable Base CF rows, Ledger CF rows, Slot CF rows, decoded slot vectors, and loaded CxId readback",
        "happy": happy,
        "edges": {
            "missing_acquired_time": missing_acquired,
            "unknown_rarity": unknown_rarity,
            "unknown_tag": unknown_tag,
            "zero_weight_denominator": zero_weight,
        },
    });
    fs::write(
        root.join("issue1378-game-item-panel-readback.json"),
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    assert_eq!(readback["happy"]["after"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["after"]["slot_rows"], 38);
    assert_eq!(readback["happy"]["content_slot_count"], 16);
    assert_eq!(readback["happy"]["temporal_slot_count"], 3);
    assert_edge_preserved_empty_vault(&readback["edges"]["missing_acquired_time"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_rarity"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_tag"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["zero_weight_denominator"]);

    println!("ISSUE1378_FSV_ROOT={}", root.display());
    println!(
        "ISSUE1378_READBACK={}",
        root.join("issue1378-game-item-panel-readback.json")
            .display()
    );
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault_dir = root.join("vault");
    let vault = create_vault(&vault_dir);
    let template = game_item_default();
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
    let records = sample_items();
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
            .expect("issue1378 base row");
        let decoded = encode::decode_constellation_base(&base_row).unwrap();
        let loaded_constellation = vault.get(*cx_id, snapshot).unwrap();
        assert_eq!(decoded.cx_id, *cx_id);
        assert_eq!(loaded_constellation.cx_id, *cx_id);
        assert_eq!(decoded.metadata["structured.entity_type"], "gameplay.item");
        assert_eq!(loaded_constellation.slots.len(), loaded.panel.slots.len());
        assert_eq!(decoded.slots.len(), loaded.panel.slots.len());

        let expected = expected_item_vectors(record_index);
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_item.item_type.categorical_one_hot",
            &expected.item_type,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_item.rarity.ordinal_position",
            &[expected.rarity],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_item.equip_slot.categorical_one_hot",
            &expected.equip_slot,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_item.item_level.scalar_min_max",
            &[expected.item_level],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_item.sell_value.scalar_min_max",
            &[expected.sell_value],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_item.stackable.boolean_scalar",
            &[expected.stackable],
        );
        assert_sparse_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_item.tags.set_bag",
            &expected.tags,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_item.stat_vector.record_vector",
            &expected.stat_vector,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_item.power_score.linear_feature",
            &[expected.power_score],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_item.value_per_weight.ratio_feature",
            &[expected.value_per_weight],
        );

        let mut selected_slot_hashes = BTreeMap::new();
        for name in [
            "game_item.item_type.categorical_one_hot",
            "game_item.rarity.ordinal_position",
            "game_item.equip_slot.categorical_one_hot",
            "game_item.tags.set_bag",
            "game_item.acquired_time.temporal_recency",
            "game_item.acquired_time.temporal_periodic",
            "game_item.acquired_time.temporal_position",
        ] {
            let slot_id = name_to_slot[name];
            let slot_row = vault
                .read_cf_at(snapshot, ColumnFamily::slot(slot_id), &slot_key(*cx_id))
                .unwrap()
                .expect("issue1378 slot row");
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

fn edge_missing_acquired_time(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_item_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[item_record(
            "item_missing_time",
            "set_solar",
            "weapon",
            "rare",
            "main_hand",
            12,
            250,
            1,
            3.0,
            42,
            5,
            false,
            "weapon|fire|crafted",
            None,
        )],
        &IngestMicrobatchController::default(),
        CREATED_AT,
    )
    .unwrap_err();
    let after = aggregate_state(&vault, &slots);
    edge_report(before, after, error)
}

fn edge_unknown_rarity(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_item_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_items().remove(0);
    record.fields.insert(
        "rarity".to_string(),
        StructuredValue::Text("artifact".to_string()),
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
    let materialized = materialize_panel_template(&game_item_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_items().remove(0);
    record.fields.insert(
        "tags".to_string(),
        StructuredValue::Text("weapon|cursed".to_string()),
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

fn edge_zero_weight_denominator(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_item_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_items().remove(0);
    record
        .fields
        .insert("weight".to_string(), StructuredValue::F64(0.0));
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

fn sample_items() -> Vec<StructuredRecord> {
    vec![
        item_record(
            "item_sun_blade",
            "set_solar",
            "weapon",
            "rare",
            "main_hand",
            12,
            250,
            1,
            3.0,
            42,
            5,
            false,
            "weapon|fire|crafted",
            Some(1_377_900),
        ),
        item_record(
            "item_moon_herb",
            "set_alchemy",
            "consumable",
            "common",
            "consumable",
            3,
            15,
            20,
            0.2,
            0,
            0,
            true,
            "consumable|alchemy|healing",
            Some(1_377_950),
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn item_record(
    item_id: &str,
    set_id: &str,
    item_type: &str,
    rarity: &str,
    equip_slot: &str,
    item_level: u64,
    sell_value: u64,
    max_stack: u64,
    weight: f64,
    attack_power: u64,
    defense: u64,
    stackable: bool,
    tags: &str,
    acquired_time: Option<i64>,
) -> StructuredRecord {
    let mut fields = BTreeMap::from([
        (
            "item_id".to_string(),
            StructuredValue::Text(item_id.to_string()),
        ),
        (
            "set_id".to_string(),
            StructuredValue::Text(set_id.to_string()),
        ),
        (
            "item_type".to_string(),
            StructuredValue::Text(item_type.to_string()),
        ),
        (
            "rarity".to_string(),
            StructuredValue::Text(rarity.to_string()),
        ),
        (
            "equip_slot".to_string(),
            StructuredValue::Text(equip_slot.to_string()),
        ),
        ("item_level".to_string(), StructuredValue::U64(item_level)),
        ("sell_value".to_string(), StructuredValue::U64(sell_value)),
        ("max_stack".to_string(), StructuredValue::U64(max_stack)),
        ("weight".to_string(), StructuredValue::F64(weight)),
        (
            "attack_power".to_string(),
            StructuredValue::U64(attack_power),
        ),
        ("defense".to_string(), StructuredValue::U64(defense)),
        ("stackable".to_string(), StructuredValue::Bool(stackable)),
        ("tags".to_string(), StructuredValue::Text(tags.to_string())),
    ]);
    if let Some(acquired_time) = acquired_time {
        fields.insert(
            "acquired_time".to_string(),
            StructuredValue::I64(acquired_time),
        );
    }
    StructuredRecord::new("gameplay.item", fields).unwrap()
}

struct ExpectedVectors {
    item_type: Vec<f32>,
    rarity: f32,
    equip_slot: Vec<f32>,
    item_level: f32,
    sell_value: f32,
    stackable: f32,
    tags: Vec<u32>,
    stat_vector: Vec<f32>,
    power_score: f32,
    value_per_weight: f32,
}

fn expected_item_vectors(index: usize) -> ExpectedVectors {
    match index {
        0 => ExpectedVectors {
            item_type: vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            rarity: 0.4,
            equip_slot: vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
            item_level: 11.0 / 99.0,
            sell_value: 0.025,
            stackable: 0.0,
            tags: vec![0, 6, 8],
            stat_vector: vec![
                0.22422074,
                0.046712656,
                0.09342531,
                0.5605519,
                0.7847726,
                0.09342531,
            ],
            power_score: 46.95,
            value_per_weight: 250.0 / 3.0,
        },
        1 => ExpectedVectors {
            item_type: vec![0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            rarity: 0.0,
            equip_slot: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            item_level: 2.0 / 99.0,
            sell_value: 0.0015,
            stackable: 1.0,
            tags: vec![2, 4, 5],
            stat_vector: vec![0.029980486, 0.0014990243, 0.99934953, 0.01998699, 0.0, 0.0],
            power_score: 0.3,
            value_per_weight: 75.0,
        },
        other => panic!("unexpected sample item index {other}"),
    }
}

fn entity_id(record: &StructuredRecord) -> String {
    match record.fields.get("item_id") {
        Some(StructuredValue::Text(value)) => value.clone(),
        other => panic!("unexpected item_id value {other:?}"),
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
        b"issue1378-game-item-panel".to_vec(),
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
    "01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1378_game_item_panel").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
