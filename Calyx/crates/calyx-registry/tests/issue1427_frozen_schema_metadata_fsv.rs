use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, FixedClock, Panel, Slot, SlotId, SlotVector, StructuredRecord,
    StructuredValue, VaultId, VaultStore, engine_structured_schema_catalog,
};
use calyx_registry::{
    IngestMicrobatchController, MaterializedPanelTemplate, Registry, ingest_structured_records,
    materialize_panel_template,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

#[test]
fn issue1427_exact_lenses_use_frozen_schema_metadata_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    let object = materialized_domain("object");
    let economy = materialized_domain("players_economy");
    let happy_object = happy_exact_slots(
        &root.join("happy-object"),
        &object.panel,
        &object.registry,
        object_record("unit", "alchemy_lab|field_medicine"),
        &[
            ".kind.categorical_one_hot",
            ".tech_tree_refs.set_bag",
            ".stats.hashed_feature",
        ],
    );
    let happy_economy = happy_exact_slots(
        &root.join("happy-economy"),
        &economy.panel,
        &economy.registry,
        player_record("potion|rare_sword", "rare", "server-na"),
        &[
            ".inventory_refs.set_bag",
            ".scarcity_tier.ordinal_position",
            ".ladder_score_profile.record_vector",
            ".player_server_graph.reference_graph",
        ],
    );
    let edge_bad_category = edge_ingest(
        &root.join("edge-bad-category"),
        &object.panel,
        &object.registry,
        object_record("boss", "alchemy_lab"),
    );
    let edge_bad_set = edge_ingest(
        &root.join("edge-bad-set"),
        &economy.panel,
        &economy.registry,
        player_record("potion|forbidden_item", "rare", "server-na"),
    );
    let edge_bad_ordinal = edge_ingest(
        &root.join("edge-bad-ordinal"),
        &economy.panel,
        &economy.registry,
        player_record("potion", "mythic", "server-na"),
    );
    let edge_bad_graph = edge_ingest(
        &root.join("edge-bad-reference-graph"),
        &economy.panel,
        &economy.registry,
        player_record("potion", "rare", "server-apac"),
    );

    let readback = json!({
        "issue": 1427,
        "source_of_truth": "Aster durable vault Base CF, Ledger CF, exact slot CF rows, decoded slot vectors, and loaded CxId readback",
        "metadata_counts": metadata_counts(),
        "happy": {
            "object": happy_object,
            "players_economy": happy_economy,
        },
        "edges": {
            "bad_category": edge_bad_category,
            "bad_set": edge_bad_set,
            "bad_ordinal": edge_bad_ordinal,
            "bad_reference_graph": edge_bad_graph,
        },
    });
    let report_path = root.join("issue1427-frozen-schema-metadata-readback.json");
    fs::write(&report_path, serde_json::to_vec_pretty(&readback).unwrap()).unwrap();
    println!("ISSUE1427_FSV_ROOT={}", root.display());
    println!("ISSUE1427_READBACK={}", report_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    assert_eq!(readback["happy"]["object"]["after"]["base_rows"], 1);
    assert_eq!(
        readback["happy"]["players_economy"]["after"]["base_rows"],
        1
    );
    assert_eq!(
        readback["happy"]["object"]["verified_slots"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        readback["happy"]["players_economy"]["verified_slots"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    for edge in [
        "bad_category",
        "bad_set",
        "bad_ordinal",
        "bad_reference_graph",
    ] {
        assert_eq!(
            readback["edges"][edge]["error_code"],
            CALYX_RECORD_SCHEMA_VIOLATION
        );
        assert_edges_preserved_state(&readback["edges"][edge]);
    }
}

fn happy_exact_slots(
    vault_dir: &Path,
    panel: &Panel,
    registry: &Registry,
    record: StructuredRecord,
    suffixes: &[&str],
) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let active_slot_ids = active_slot_ids(panel);
    let before = aggregate_state(&vault, &active_slot_ids);
    let input = record.to_input().unwrap();
    let expected = suffixes
        .iter()
        .map(|suffix| {
            let slot = find_slot(panel, suffix);
            let vector = registry.measure(slot.lens_id, &input).unwrap();
            (*suffix, slot, vector)
        })
        .collect::<Vec<_>>();
    let commit = ingest_structured_records(
        &vault,
        panel,
        registry,
        std::slice::from_ref(&record),
        &IngestMicrobatchController::default(),
        14_270,
    )
    .unwrap();
    vault.flush().unwrap();
    let after = aggregate_state(&vault, &active_slot_ids);
    let cx_id = commit.ids[0];
    let snapshot = vault.latest_seq();
    let base_row = vault
        .read_cf_at(snapshot, ColumnFamily::Base, &base_key(cx_id))
        .unwrap()
        .expect("base row exists");
    let loaded = vault.get(cx_id, snapshot).unwrap();
    let verified_slots = expected
        .iter()
        .map(|(suffix, slot, vector)| {
            assert_eq!(loaded.slots.get(&slot.slot_id), Some(vector));
            slot_cf_readback(&vault, snapshot, cx_id, suffix, slot, vector)
        })
        .collect::<Vec<_>>();

    json!({
        "vault_dir": vault_dir.display().to_string(),
        "before": before,
        "after": after,
        "cx_id": cx_id.to_string(),
        "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
        "loaded_slot_count": loaded.slots.len(),
        "verified_slots": verified_slots,
    })
}

fn edge_ingest(
    vault_dir: &Path,
    panel: &Panel,
    registry: &Registry,
    record: StructuredRecord,
) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let active_slot_ids = active_slot_ids(panel);
    let before = aggregate_state(&vault, &active_slot_ids);
    let error = ingest_structured_records(
        &vault,
        panel,
        registry,
        &[record],
        &IngestMicrobatchController::default(),
        14_271,
    )
    .unwrap_err();
    vault.flush().unwrap();
    let after = aggregate_state(&vault, &active_slot_ids);
    json!({
        "vault_dir": vault_dir.display().to_string(),
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn materialized_domain(domain: &str) -> MaterializedPanelTemplate {
    let catalog = engine_structured_schema_catalog();
    let plan = calyx_registry::construct_structured_domain_panel(&catalog, domain, 14_270).unwrap();
    materialize_panel_template(&plan.template, 14_270).unwrap()
}

fn metadata_counts() -> serde_json::Value {
    let catalog = engine_structured_schema_catalog();
    let total = catalog
        .entities
        .iter()
        .map(|entity| entity.lens_metadata.len())
        .sum::<usize>();
    json!({
        "entity_lens_metadata_total": total,
        "catalog_records": catalog.to_structured_records().unwrap().len(),
    })
}

fn object_record(kind: &str, tech_tree_refs: &str) -> StructuredRecord {
    StructuredRecord::new(
        "game_object",
        BTreeMap::from([
            (
                "object_id".to_string(),
                StructuredValue::Text("obj-crimson-medic".to_string()),
            ),
            ("kind".to_string(), StructuredValue::Text(kind.to_string())),
            (
                "display_name".to_string(),
                StructuredValue::Text("Crimson Medic".to_string()),
            ),
            ("spawn_time".to_string(), StructuredValue::I64(14_270)),
            (
                "stats".to_string(),
                StructuredValue::Text("hp=64|heal=12".to_string()),
            ),
            ("cost".to_string(), StructuredValue::U64(175)),
            (
                "tech_tree_refs".to_string(),
                StructuredValue::Text(tech_tree_refs.to_string()),
            ),
        ]),
    )
    .unwrap()
}

fn player_record(inventory_refs: &str, scarcity_tier: &str, server_ref: &str) -> StructuredRecord {
    StructuredRecord::new(
        "player_economy",
        BTreeMap::from([
            (
                "player_id".to_string(),
                StructuredValue::Text("player-alpha".to_string()),
            ),
            (
                "inventory_refs".to_string(),
                StructuredValue::Text(inventory_refs.to_string()),
            ),
            ("ladder_score".to_string(), StructuredValue::U64(2500)),
            (
                "server_ref".to_string(),
                StructuredValue::Text(server_ref.to_string()),
            ),
            (
                "scarcity_tier".to_string(),
                StructuredValue::Text(scarcity_tier.to_string()),
            ),
        ]),
    )
    .unwrap()
}

fn slot_cf_readback(
    vault: &AsterVault<FixedClock>,
    snapshot: u64,
    cx_id: calyx_core::CxId,
    suffix: &str,
    slot: &Slot,
    expected: &SlotVector,
) -> serde_json::Value {
    let key = slot_key(cx_id);
    let row = vault
        .read_cf_at(snapshot, ColumnFamily::slot(slot.slot_id), &key)
        .unwrap()
        .expect("slot CF row exists");
    let decoded = encode::decode_slot_vector(&row).unwrap();
    assert_eq!(&decoded, expected);
    json!({
        "suffix": suffix,
        "slot": slot.slot_key.key(),
        "slot_id": slot.slot_id.to_string(),
        "shape": format!("{:?}", slot.shape),
        "cf": ColumnFamily::slot(slot.slot_id).name(),
        "row_blake3": hex(blake3::hash(&row).as_bytes()),
        "vector": vector_summary(&decoded),
    })
}

fn active_slot_ids(panel: &Panel) -> Vec<SlotId> {
    panel
        .slots
        .iter()
        .filter(|slot| slot.state == calyx_core::SlotState::Active)
        .map(|slot| slot.slot_id)
        .collect()
}

fn aggregate_state(vault: &AsterVault<FixedClock>, slots: &[SlotId]) -> serde_json::Value {
    let snapshot = vault.latest_seq();
    json!({
        "latest_seq": snapshot,
        "base_rows": vault.scan_cf_at(snapshot, ColumnFamily::Base).unwrap().len(),
        "ledger_rows": vault.scan_cf_at(snapshot, ColumnFamily::Ledger).unwrap().len(),
        "slot_rows": slots.iter().map(|slot| {
            vault.scan_cf_at(snapshot, ColumnFamily::slot(*slot)).unwrap().len()
        }).sum::<usize>(),
    })
}

fn assert_edges_preserved_state(edge: &serde_json::Value) {
    assert_eq!(edge["before"]["base_rows"], edge["after"]["base_rows"]);
    assert_eq!(edge["before"]["ledger_rows"], edge["after"]["ledger_rows"]);
    assert_eq!(edge["before"]["slot_rows"], edge["after"]["slot_rows"]);
}

fn find_slot<'a>(panel: &'a Panel, suffix: &str) -> &'a Slot {
    panel
        .slots
        .iter()
        .find(|slot| {
            slot.state == calyx_core::SlotState::Active && slot.slot_key.key().ends_with(suffix)
        })
        .unwrap_or_else(|| panic!("slot ending {suffix} missing"))
}

fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    let _ = fs::remove_dir_all(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1427-frozen-schema-metadata".to_vec(),
        VaultOptions::default(),
        FixedClock::new(14_270),
    )
    .unwrap()
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    PathBuf::from("target")
        .join("fsv")
        .join("issue1427_frozen_schema_metadata")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
}

fn vector_summary(vector: &SlotVector) -> serde_json::Value {
    match vector {
        SlotVector::Dense { dim, data } => json!({"kind": "dense", "dim": dim, "len": data.len()}),
        SlotVector::Sparse { dim, entries } => {
            json!({"kind": "sparse", "dim": dim, "entries": entries.len()})
        }
        SlotVector::Multi { token_dim, tokens } => {
            json!({"kind": "multi", "token_dim": token_dim, "tokens": tokens.len()})
        }
        SlotVector::Absent { reason } => json!({"kind": "absent", "reason": format!("{reason:?}")}),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
