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
    IngestMicrobatchController, game_ability_default, ingest_structured_records, list_panel,
    load_vault_panel_state, materialize_panel_template, persist_vault_panel_state,
};
use serde_json::json;
use sha2::{Digest, Sha256};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_379;
const CREATED_AT: u64 = 1_379_000;

#[test]
fn issue1379_game_ability_panel_materializes_and_ingests_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1379 fsv root");

    let happy = happy_path(&root.join("happy"));
    let missing_activation = edge_missing_activated_time(&root.join("edge-missing-activated-time"));
    let unknown_school = edge_unknown_school(&root.join("edge-unknown-school"));
    let unknown_tag = edge_unknown_tag(&root.join("edge-unknown-tag"));
    let missing_cooldown = edge_missing_cooldown(&root.join("edge-missing-cooldown"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "game-ability-default PanelTemplate materialized into frozen registry lenses, persisted vault panel/registry assets, Aster durable Base CF rows, Ledger CF rows, Slot CF rows, decoded slot vectors, and loaded CxId readback",
        "happy": happy,
        "edges": {
            "missing_activated_time": missing_activation,
            "unknown_school": unknown_school,
            "unknown_tag": unknown_tag,
            "missing_cooldown": missing_cooldown,
        },
    });
    fs::write(
        root.join("issue1379-game-ability-panel-readback.json"),
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    assert_eq!(readback["happy"]["after"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["after"]["slot_rows"], 42);
    assert_eq!(readback["happy"]["content_slot_count"], 18);
    assert_eq!(readback["happy"]["temporal_slot_count"], 3);
    assert_edge_preserved_empty_vault(&readback["edges"]["missing_activated_time"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_school"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_tag"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["missing_cooldown"]);

    println!("ISSUE1379_FSV_ROOT={}", root.display());
    println!(
        "ISSUE1379_READBACK={}",
        root.join("issue1379-game-ability-panel-readback.json")
            .display()
    );
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault_dir = root.join("vault");
    let vault = create_vault(&vault_dir);
    let template = game_ability_default();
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
    let records = sample_abilities();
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
            .expect("issue1379 base row");
        let decoded = encode::decode_constellation_base(&base_row).unwrap();
        let loaded_constellation = vault.get(*cx_id, snapshot).unwrap();
        assert_eq!(decoded.cx_id, *cx_id);
        assert_eq!(loaded_constellation.cx_id, *cx_id);
        assert_eq!(
            decoded.metadata["structured.entity_type"],
            "gameplay.ability"
        );
        assert_eq!(loaded_constellation.slots.len(), loaded.panel.slots.len());
        assert_eq!(decoded.slots.len(), loaded.panel.slots.len());

        let expected = expected_ability_vectors(record_index);
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_ability.school.categorical_one_hot",
            &expected.school,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_ability.target_type.categorical_one_hot",
            &expected.target_type,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_ability.delivery_type.categorical_one_hot",
            &expected.delivery_type,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_ability.ability_tier.ordinal_position",
            &[expected.ability_tier],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_ability.damage.scalar_min_max",
            &[expected.damage],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_ability.cooldown.scalar_min_max",
            &[expected.cooldown],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_ability.requires_line_of_sight.boolean_scalar",
            &[expected.requires_line_of_sight],
        );
        assert_sparse_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_ability.tags.set_bag",
            &expected.tags,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_ability.stat_vector.record_vector",
            &expected.stat_vector,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_ability.burst_score.linear_feature",
            &[expected.burst_score],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_ability.tempo_pressure.linear_feature",
            &[expected.tempo_pressure],
        );

        let mut selected_slot_hashes = BTreeMap::new();
        for name in [
            "game_ability.school.categorical_one_hot",
            "game_ability.target_type.categorical_one_hot",
            "game_ability.delivery_type.categorical_one_hot",
            "game_ability.tags.set_bag",
            "game_ability.activated_time.temporal_recency",
            "game_ability.activated_time.temporal_periodic",
            "game_ability.activated_time.temporal_position",
        ] {
            let slot_id = name_to_slot[name];
            let slot_row = vault
                .read_cf_at(snapshot, ColumnFamily::slot(slot_id), &slot_key(*cx_id))
                .unwrap()
                .expect("issue1379 slot row");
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

fn edge_missing_activated_time(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_ability_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[ability_record(
            "ability_missing_time",
            "unit_pyromancer",
            "effect_burn",
            "fire",
            "enemy",
            "projectile",
            "skill",
            180,
            8.0,
            1.2,
            24.0,
            2.5,
            35,
            true,
            "damage|projectile|aoe|debuff",
            None,
        )],
        &IngestMicrobatchController::default(),
        CREATED_AT,
    )
    .unwrap_err();
    let after = aggregate_state(&vault, &slots);
    edge_report(before, after, error)
}

fn edge_unknown_school(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_ability_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_abilities().remove(0);
    record.fields.insert(
        "school".to_string(),
        StructuredValue::Text("void".to_string()),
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
    let materialized = materialize_panel_template(&game_ability_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_abilities().remove(0);
    record.fields.insert(
        "tags".to_string(),
        StructuredValue::Text("damage|polymorph".to_string()),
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

fn edge_missing_cooldown(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_ability_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_abilities().remove(0);
    record.fields.remove("cooldown");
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

fn sample_abilities() -> Vec<StructuredRecord> {
    vec![
        ability_record(
            "ability_flame_lance",
            "unit_pyromancer",
            "effect_burn",
            "fire",
            "enemy",
            "projectile",
            "skill",
            180,
            8.0,
            1.2,
            24.0,
            2.5,
            35,
            true,
            "damage|projectile|aoe|debuff",
            Some(1_378_900),
        ),
        ability_record(
            "ability_guardian_aura",
            "unit_guardian",
            "effect_shield",
            "holy",
            "ally",
            "aura",
            "elite",
            0,
            18.0,
            0.5,
            12.0,
            8.0,
            50,
            false,
            "healing|shielding|aoe|buff",
            Some(1_378_950),
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn ability_record(
    ability_id: &str,
    caster_archetype_id: &str,
    effect_id: &str,
    school: &str,
    target_type: &str,
    delivery_type: &str,
    ability_tier: &str,
    damage: u64,
    cooldown: f64,
    cast_time: f64,
    range: f64,
    radius: f64,
    resource_cost: u64,
    requires_line_of_sight: bool,
    tags: &str,
    activated_time: Option<i64>,
) -> StructuredRecord {
    let mut fields = BTreeMap::from([
        (
            "ability_id".to_string(),
            StructuredValue::Text(ability_id.to_string()),
        ),
        (
            "caster_archetype_id".to_string(),
            StructuredValue::Text(caster_archetype_id.to_string()),
        ),
        (
            "effect_id".to_string(),
            StructuredValue::Text(effect_id.to_string()),
        ),
        (
            "school".to_string(),
            StructuredValue::Text(school.to_string()),
        ),
        (
            "target_type".to_string(),
            StructuredValue::Text(target_type.to_string()),
        ),
        (
            "delivery_type".to_string(),
            StructuredValue::Text(delivery_type.to_string()),
        ),
        (
            "ability_tier".to_string(),
            StructuredValue::Text(ability_tier.to_string()),
        ),
        ("damage".to_string(), StructuredValue::U64(damage)),
        ("cooldown".to_string(), StructuredValue::F64(cooldown)),
        ("cast_time".to_string(), StructuredValue::F64(cast_time)),
        ("range".to_string(), StructuredValue::F64(range)),
        ("radius".to_string(), StructuredValue::F64(radius)),
        (
            "resource_cost".to_string(),
            StructuredValue::U64(resource_cost),
        ),
        (
            "requires_line_of_sight".to_string(),
            StructuredValue::Bool(requires_line_of_sight),
        ),
        ("tags".to_string(), StructuredValue::Text(tags.to_string())),
    ]);
    if let Some(activated_time) = activated_time {
        fields.insert(
            "activated_time".to_string(),
            StructuredValue::I64(activated_time),
        );
    }
    StructuredRecord::new("gameplay.ability", fields).unwrap()
}

struct ExpectedVectors {
    school: Vec<f32>,
    target_type: Vec<f32>,
    delivery_type: Vec<f32>,
    ability_tier: f32,
    damage: f32,
    cooldown: f32,
    requires_line_of_sight: f32,
    tags: Vec<u32>,
    stat_vector: Vec<f32>,
    burst_score: f32,
    tempo_pressure: f32,
}

fn expected_ability_vectors(index: usize) -> ExpectedVectors {
    match index {
        0 => ExpectedVectors {
            school: vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            target_type: vec![0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            delivery_type: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ability_tier: 0.25,
            damage: 0.09,
            cooldown: 8.0 / 120.0,
            requires_line_of_sight: 1.0,
            tags: vec![0, 6, 7, 10],
            stat_vector: vec![
                0.37068123, 0.16474722, 0.24712083, 0.49424165, 0.10296701, 0.7207691,
            ],
            burst_score: 199.0,
            tempo_pressure: 27.5,
        },
        1 => ExpectedVectors {
            school: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            target_type: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            delivery_type: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
            ability_tier: 0.5,
            damage: 0.0,
            cooldown: 0.15,
            requires_line_of_sight: 0.0,
            tags: vec![1, 2, 7, 9],
            stat_vector: vec![0.0, 0.31578946, 0.0877193, 0.21052632, 0.28070176, 0.877193],
            burst_score: 77.5,
            tempo_pressure: 27.0,
        },
        other => panic!("unexpected sample ability index {other}"),
    }
}

fn entity_id(record: &StructuredRecord) -> String {
    match record.fields.get("ability_id") {
        Some(StructuredValue::Text(value)) => value.clone(),
        other => panic!("unexpected ability_id value {other:?}"),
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
        b"issue1379-game-ability-panel".to_vec(),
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
    "01ARZ3NDEKTSV4RRFFQ69G5FAX".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1379_game_ability_panel").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
