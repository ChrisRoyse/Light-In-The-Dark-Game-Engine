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
    IngestMicrobatchController, game_terrain_default, ingest_structured_records, list_panel,
    load_vault_panel_state, materialize_panel_template, persist_vault_panel_state,
};
use serde_json::json;
use sha2::{Digest, Sha256};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_380;
const CREATED_AT: u64 = 1_380_000;

#[test]
fn issue1380_game_terrain_panel_materializes_and_ingests_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1380 fsv root");

    let happy = happy_path(&root.join("happy"));
    let missing_updated = edge_missing_updated_time(&root.join("edge-missing-updated-time"));
    let unknown_biome = edge_unknown_biome(&root.join("edge-unknown-biome"));
    let unknown_tag = edge_unknown_tag(&root.join("edge-unknown-tag"));
    let missing_traversal = edge_missing_traversal_cost(&root.join("edge-missing-traversal"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "game-terrain-default PanelTemplate materialized into frozen registry lenses, persisted vault panel/registry assets, Aster durable Base CF rows, Ledger CF rows, Slot CF rows, decoded slot vectors, and loaded CxId readback",
        "happy": happy,
        "edges": {
            "missing_updated_time": missing_updated,
            "unknown_biome": unknown_biome,
            "unknown_tag": unknown_tag,
            "missing_traversal_cost": missing_traversal,
        },
    });
    fs::write(
        root.join("issue1380-game-terrain-panel-readback.json"),
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    assert_eq!(readback["happy"]["after"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["after"]["slot_rows"], 44);
    assert_eq!(readback["happy"]["content_slot_count"], 19);
    assert_eq!(readback["happy"]["temporal_slot_count"], 3);
    assert_edge_preserved_empty_vault(&readback["edges"]["missing_updated_time"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_biome"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_tag"]);
    assert_edge_preserved_empty_vault(&readback["edges"]["missing_traversal_cost"]);

    println!("ISSUE1380_FSV_ROOT={}", root.display());
    println!(
        "ISSUE1380_READBACK={}",
        root.join("issue1380-game-terrain-panel-readback.json")
            .display()
    );
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault_dir = root.join("vault");
    let vault = create_vault(&vault_dir);
    let template = game_terrain_default();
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
    let records = sample_terrain();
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
            .expect("issue1380 base row");
        let decoded = encode::decode_constellation_base(&base_row).unwrap();
        let loaded_constellation = vault.get(*cx_id, snapshot).unwrap();
        assert_eq!(decoded.cx_id, *cx_id);
        assert_eq!(loaded_constellation.cx_id, *cx_id);
        assert_eq!(decoded.metadata["structured.entity_type"], "terrain.tile");
        assert_eq!(loaded_constellation.slots.len(), loaded.panel.slots.len());
        assert_eq!(decoded.slots.len(), loaded.panel.slots.len());

        let expected = expected_terrain_vectors(record_index);
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_terrain.biome.categorical_one_hot",
            &expected.biome,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_terrain.terrain_type.categorical_one_hot",
            &expected.terrain_type,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_terrain.pathing_class.categorical_one_hot",
            &expected.pathing_class,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_terrain.height.scalar_min_max",
            &[expected.height],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_terrain.slope.scalar_min_max",
            &[expected.slope],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_terrain.traversal_cost.scalar_min_max",
            &[expected.traversal_cost],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_terrain.blocks_movement.boolean_scalar",
            &[expected.blocks_movement],
        );
        assert_sparse_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_terrain.tags.set_bag",
            &expected.tags,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_terrain.stat_vector.record_vector",
            &expected.stat_vector,
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_terrain.pathing_pressure.linear_feature",
            &[expected.pathing_pressure],
        );
        assert_dense_slot(
            &loaded_constellation,
            &name_to_slot,
            "game_terrain.strategic_value.linear_feature",
            &[expected.strategic_value],
        );

        let mut selected_slot_hashes = BTreeMap::new();
        for name in [
            "game_terrain.biome.categorical_one_hot",
            "game_terrain.terrain_type.categorical_one_hot",
            "game_terrain.pathing_class.categorical_one_hot",
            "game_terrain.tags.set_bag",
            "game_terrain.updated_time.temporal_recency",
            "game_terrain.updated_time.temporal_periodic",
            "game_terrain.updated_time.temporal_position",
        ] {
            let slot_id = name_to_slot[name];
            let slot_row = vault
                .read_cf_at(snapshot, ColumnFamily::slot(slot_id), &slot_key(*cx_id))
                .unwrap()
                .expect("issue1380 slot row");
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
    let materialized = materialize_panel_template(&game_terrain_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[terrain_record(
            "tile_missing_time",
            "chunk_north",
            "doodad_oak",
            "prefab_tree_oak",
            "forest",
            "forest",
            "difficult",
            "soil",
            18.0,
            12.0,
            4.0,
            0.6,
            0.35,
            0.7,
            false,
            "walkable|cover|resource|forest|doodad",
            None,
        )],
        &IngestMicrobatchController::default(),
        CREATED_AT,
    )
    .unwrap_err();
    let after = aggregate_state(&vault, &slots);
    edge_report(before, after, error)
}

fn edge_unknown_biome(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_terrain_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_terrain().remove(0);
    record.fields.insert(
        "biome".to_string(),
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
    let materialized = materialize_panel_template(&game_terrain_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_terrain().remove(0);
    record.fields.insert(
        "tags".to_string(),
        StructuredValue::Text("walkable|unknown_ruin".to_string()),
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

fn edge_missing_traversal_cost(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    let materialized = materialize_panel_template(&game_terrain_default(), CREATED_AT).unwrap();
    let slots = slot_ids(&materialized.panel);
    let before = aggregate_state(&vault, &slots);
    let mut record = sample_terrain().remove(0);
    record.fields.remove("traversal_cost");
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

fn sample_terrain() -> Vec<StructuredRecord> {
    vec![
        terrain_record(
            "tile_forest_hill",
            "chunk_north",
            "doodad_oak",
            "prefab_tree_oak",
            "forest",
            "forest",
            "difficult",
            "soil",
            18.0,
            12.0,
            4.0,
            0.6,
            0.35,
            0.7,
            false,
            "walkable|cover|resource|forest|doodad",
            Some(1_379_900),
        ),
        terrain_record(
            "tile_lava_cliff",
            "chunk_volcano",
            "doodad_obsidian",
            "prefab_rock_spire",
            "mountain",
            "lava",
            "hazard",
            "stone",
            42.0,
            40.0,
            80.0,
            0.2,
            0.1,
            0.0,
            true,
            "blocked|hazard|high_ground|doodad|destructible",
            Some(1_379_950),
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn terrain_record(
    tile_id: &str,
    chunk_id: &str,
    doodad_id: &str,
    prefab_id: &str,
    biome: &str,
    terrain_type: &str,
    pathing_class: &str,
    surface_material: &str,
    height: f64,
    slope: f64,
    traversal_cost: f64,
    cover_value: f64,
    resource_density: f64,
    moisture: f64,
    blocks_movement: bool,
    tags: &str,
    updated_time: Option<i64>,
) -> StructuredRecord {
    let mut fields = BTreeMap::from([
        (
            "tile_id".to_string(),
            StructuredValue::Text(tile_id.to_string()),
        ),
        (
            "chunk_id".to_string(),
            StructuredValue::Text(chunk_id.to_string()),
        ),
        (
            "doodad_id".to_string(),
            StructuredValue::Text(doodad_id.to_string()),
        ),
        (
            "prefab_id".to_string(),
            StructuredValue::Text(prefab_id.to_string()),
        ),
        (
            "biome".to_string(),
            StructuredValue::Text(biome.to_string()),
        ),
        (
            "terrain_type".to_string(),
            StructuredValue::Text(terrain_type.to_string()),
        ),
        (
            "pathing_class".to_string(),
            StructuredValue::Text(pathing_class.to_string()),
        ),
        (
            "surface_material".to_string(),
            StructuredValue::Text(surface_material.to_string()),
        ),
        ("height".to_string(), StructuredValue::F64(height)),
        ("slope".to_string(), StructuredValue::F64(slope)),
        (
            "traversal_cost".to_string(),
            StructuredValue::F64(traversal_cost),
        ),
        ("cover_value".to_string(), StructuredValue::F64(cover_value)),
        (
            "resource_density".to_string(),
            StructuredValue::F64(resource_density),
        ),
        ("moisture".to_string(), StructuredValue::F64(moisture)),
        (
            "blocks_movement".to_string(),
            StructuredValue::Bool(blocks_movement),
        ),
        ("tags".to_string(), StructuredValue::Text(tags.to_string())),
    ]);
    if let Some(updated_time) = updated_time {
        fields.insert(
            "updated_time".to_string(),
            StructuredValue::I64(updated_time),
        );
    }
    StructuredRecord::new("terrain.tile", fields).unwrap()
}

struct ExpectedVectors {
    biome: Vec<f32>,
    terrain_type: Vec<f32>,
    pathing_class: Vec<f32>,
    height: f32,
    slope: f32,
    traversal_cost: f32,
    blocks_movement: f32,
    tags: Vec<u32>,
    stat_vector: Vec<f32>,
    pathing_pressure: f32,
    strategic_value: f32,
}

fn expected_terrain_vectors(index: usize) -> ExpectedVectors {
    match index {
        0 => ExpectedVectors {
            biome: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            terrain_type: vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
            pathing_class: vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
            height: 0.59,
            slope: 12.0 / 90.0,
            traversal_cost: 0.04,
            blocks_movement: 0.0,
            tags: vec![0, 2, 3, 8, 11],
            stat_vector: vec![
                0.17814799, 0.11876532, 0.03958844, 0.5938266, 0.34639886, 0.6927977,
            ],
            pathing_pressure: 10.9,
            strategic_value: 39.75,
        },
        1 => ExpectedVectors {
            biome: vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            terrain_type: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            pathing_class: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            height: 0.71,
            slope: 40.0 / 90.0,
            traversal_cost: 0.8,
            blocks_movement: 1.0,
            tags: vec![1, 5, 9, 11, 12],
            stat_vector: vec![
                0.41456342,
                0.3948223,
                0.7896446,
                0.19741115,
                0.098705575,
                0.0,
            ],
            pathing_pressure: 102.1,
            strategic_value: 0.7,
        },
        other => panic!("unexpected sample terrain index {other}"),
    }
}

fn entity_id(record: &StructuredRecord) -> String {
    match record.fields.get("tile_id") {
        Some(StructuredValue::Text(value)) => value.clone(),
        other => panic!("unexpected tile_id value {other:?}"),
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
        b"issue1380-game-terrain-panel".to_vec(),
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
    "01ARZ3NDEKTSV4RRFFQ69G5FAY".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1380_game_terrain_panel").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
