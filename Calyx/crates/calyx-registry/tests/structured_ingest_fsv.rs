use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    Asymmetry, CALYX_RECORD_SCHEMA_VIOLATION, FixedClock, Lens, Modality, Panel, QuantPolicy, Slot,
    SlotId, SlotKey, SlotState, SlotVector, StructuredRecord, StructuredValue, VaultId, VaultStore,
};
use calyx_registry::{
    AlgorithmicLens, IngestMicrobatchController, Registry, ingest_structured_records,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

#[test]
fn issue1354_structured_ingest_persists_constellations_and_ledger_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1354 fsv root");

    let happy = happy_and_idempotent(&root.join("happy"));
    let empty_records = edge_empty_records(&root.join("edge-empty-records"));
    let no_slots = edge_no_slots(&root.join("edge-no-slots"));
    let missing_lens = edge_missing_lens(&root.join("edge-missing-lens"));

    let readback = json!({
        "issue": 1354,
        "source_of_truth": "Aster durable vault Base CF rows, Ledger CF rows, decoded constellation bytes, and loaded CxId readback",
        "happy": happy,
        "edges": {
            "empty_records": empty_records,
            "no_slots": no_slots,
            "missing_lens": missing_lens,
        },
    });
    let readback_path = root.join("issue1354-structured-ingest-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize readback"),
    )
    .expect("write issue1354 readback");
    println!("ISSUE1354_FSV_ROOT={}", root.display());
    println!("ISSUE1354_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    assert_eq!(readback["happy"]["before"]["base_rows"], 0);
    assert_eq!(readback["happy"]["after_happy"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after_happy"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["after_duplicate"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after_duplicate"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["first_decoded_slot_count"], 2);
    assert_eq!(readback["happy"]["first_decoded_entity_type"], "game_unit");
    assert_eq!(
        readback["edges"]["empty_records"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["no_slots"]["error_code"],
        "CALYX_LENS_UNREACHABLE"
    );
    assert_eq!(
        readback["edges"]["missing_lens"]["error_code"],
        "CALYX_LENS_UNREACHABLE"
    );
    assert_edges_preserved_state(&readback["edges"]["empty_records"]);
    assert_edges_preserved_state(&readback["edges"]["no_slots"]);
    assert_edges_preserved_state(&readback["edges"]["missing_lens"]);
}

fn happy_and_idempotent(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let (registry, panel) = registry_and_panel();
    let records = records();
    let admission = IngestMicrobatchController::default();
    let before = aggregate_state(&vault);
    let first = ingest_structured_records(&vault, &panel, &registry, &records, &admission, 13_540)
        .expect("happy structured ingest");
    vault.flush().expect("flush happy ingest");
    let after_happy = aggregate_state(&vault);

    let duplicate =
        ingest_structured_records(&vault, &panel, &registry, &records, &admission, 13_550)
            .expect("duplicate structured ingest");
    vault.flush().expect("flush duplicate ingest");
    let after_duplicate = aggregate_state(&vault);
    assert_eq!(first.ids, duplicate.ids);
    let first_ledger_ref = first
        .ledger_ref
        .clone()
        .expect("fresh structured ingest must return ledger ref");
    assert_eq!(duplicate.ledger_ref, None);

    let first_key = base_key(first.ids[0]);
    let first_row = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &first_key)
        .unwrap()
        .expect("first structured ingest base row");
    let decoded = encode::decode_constellation_base(&first_row).unwrap();
    let loaded = vault.get(first.ids[0], vault.latest_seq()).unwrap();
    assert_eq!(loaded.cx_id, first.ids[0]);
    assert_eq!(loaded.provenance, first_ledger_ref);
    assert_eq!(decoded.cx_id, first.ids[0]);
    assert_eq!(decoded.slots.len(), 2);
    assert_eq!(decoded.metadata["structured.entity_type"], "game_unit");
    assert_eq!(loaded.metadata, decoded.metadata);
    assert_eq!(loaded.scalars, decoded.scalars);
    assert_eq!(loaded.slots.len(), decoded.slots.len());
    let decoded_slot_ids = decoded
        .slots
        .keys()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    let loaded_slot_ids = loaded
        .slots
        .keys()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    assert_eq!(loaded_slot_ids, decoded_slot_ids);
    let base_decoded_slot_absent_count = decoded
        .slots
        .values()
        .filter(|vector| vector.is_absent())
        .count();
    let loaded_slot_absent_count = loaded
        .slots
        .values()
        .filter(|vector| vector.is_absent())
        .count();
    assert_eq!(base_decoded_slot_absent_count, 2);
    assert_eq!(loaded_slot_absent_count, 0);

    json!({
        "vault_dir": vault_dir.display().to_string(),
        "before": before,
        "after_happy": after_happy,
        "after_duplicate": after_duplicate,
        "first_ids": first.ids.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "duplicate_ids": duplicate.ids.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "idempotent_ids_equal": first.ids == duplicate.ids,
        "first_ledger_seq": first_ledger_ref.seq,
        "first_ledger_hash": hex(&first_ledger_ref.hash),
        "duplicate_ledger_ref": duplicate.ledger_ref,
        "readout_acknowledged_inputs": first.readout.acknowledged_inputs,
        "readout_outcomes": first.readout.outcomes.len(),
        "measured_slot_count": first.measured_slot_count,
        "ledger_payload_blake3": first.ledger_payload_blake3,
        "first_base_cf_key_hex": hex(&first_key),
        "first_base_cf_value_blake3": hex(blake3::hash(&first_row).as_bytes()),
        "first_decoded_slot_count": decoded.slots.len(),
        "first_decoded_scalar_count": decoded.scalars.len(),
        "first_decoded_entity_type": decoded.metadata["structured.entity_type"],
        "first_decoded_modality": format!("{:?}", decoded.modality),
        "base_decoded_slot_absent_count": base_decoded_slot_absent_count,
        "loaded_slot_count": loaded.slots.len(),
        "loaded_slot_absent_count": loaded_slot_absent_count,
        "loaded_metadata_matches_decoded": loaded.metadata == decoded.metadata,
        "loaded_scalars_matches_decoded": loaded.scalars == decoded.scalars,
        "loaded_slot_ids_match_decoded": loaded_slot_ids == decoded_slot_ids,
        "loaded_slot_summaries": loaded.slots.iter().map(|(slot, vector)| {
            json!({
                "slot": slot.to_string(),
                "vector": slot_vector_summary(vector),
            })
        }).collect::<Vec<_>>(),
    })
}

fn edge_empty_records(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let (registry, panel) = registry_and_panel();
    let before = aggregate_state(&vault);
    let error = ingest_structured_records(
        &vault,
        &panel,
        &registry,
        &[],
        &IngestMicrobatchController::default(),
        1,
    )
    .unwrap_err();
    let after = aggregate_state(&vault);
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn edge_no_slots(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let registry = Registry::new();
    let panel = empty_panel();
    let before = aggregate_state(&vault);
    let error = ingest_structured_records(
        &vault,
        &panel,
        &registry,
        &records(),
        &IngestMicrobatchController::default(),
        1,
    )
    .unwrap_err();
    let after = aggregate_state(&vault);
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn edge_missing_lens(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let (_, panel) = registry_and_panel();
    let before = aggregate_state(&vault);
    let error = ingest_structured_records(
        &vault,
        &panel,
        &Registry::new(),
        &records(),
        &IngestMicrobatchController::default(),
        1,
    )
    .unwrap_err();
    let after = aggregate_state(&vault);
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
struct AggregateState {
    base_rows: usize,
    ledger_rows: usize,
}

fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Base)
            .unwrap()
            .len(),
        ledger_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Ledger)
            .unwrap()
            .len(),
    }
}

fn assert_edges_preserved_state(edge: &serde_json::Value) {
    assert_eq!(edge["before"]["base_rows"], edge["after"]["base_rows"]);
    assert_eq!(edge["before"]["ledger_rows"], edge["after"]["ledger_rows"]);
}

fn registry_and_panel() -> (Registry, Panel) {
    let mut registry = Registry::new();
    let scalar = AlgorithmicLens::scalar("issue1354-structured-scalar", Modality::Structured);
    let byte = AlgorithmicLens::byte_features("issue1354-structured-byte", Modality::Structured);
    let scalar_id = registry
        .register_frozen(scalar.clone(), scalar.contract().clone())
        .unwrap();
    let byte_id = registry
        .register_frozen(byte.clone(), byte.contract().clone())
        .unwrap();
    let panel = Panel {
        version: 1_354,
        slots: vec![
            slot(0, "issue1354.scalar", scalar_id, scalar.shape()),
            slot(1, "issue1354.byte_features", byte_id, byte.shape()),
        ],
        created_at: 13_540,
        kernel_ref: None,
        guard_ref: None,
    };
    (registry, panel)
}

fn slot(slot: u16, name: &str, lens_id: calyx_core::LensId, shape: calyx_core::SlotShape) -> Slot {
    let slot_id = SlotId::new(slot);
    Slot {
        slot_id,
        slot_key: SlotKey::new(slot_id, name),
        lens_id,
        shape,
        modality: Modality::Structured,
        asymmetry: Asymmetry::None,
        quant: QuantPolicy::None,
        resource: Default::default(),
        axis: Some(name.to_string()),
        retrieval_only: false,
        excluded_from_dedup: false,
        bits_about: BTreeMap::new(),
        state: SlotState::Active,
        added_at_panel_version: slot as u32 + 1,
    }
}

fn records() -> Vec<StructuredRecord> {
    vec![
        StructuredRecord::new(
            "game_unit",
            BTreeMap::from([
                (
                    "unit_id".to_string(),
                    StructuredValue::Text("unit-001".to_string()),
                ),
                ("hp".to_string(), StructuredValue::U64(42)),
                ("flying".to_string(), StructuredValue::Bool(true)),
            ]),
        )
        .unwrap(),
        StructuredRecord::new(
            "game_unit",
            BTreeMap::from([
                (
                    "unit_id".to_string(),
                    StructuredValue::Text("unit-002".to_string()),
                ),
                ("hp".to_string(), StructuredValue::U64(55)),
                ("flying".to_string(), StructuredValue::Bool(false)),
            ]),
        )
        .unwrap(),
    ]
}

fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    let _ = fs::remove_dir_all(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1354-structured-ingest".to_vec(),
        VaultOptions::default(),
        FixedClock::new(13_540),
    )
    .expect("create issue1354 vault")
}

fn empty_panel() -> Panel {
    Panel {
        version: 1,
        slots: Vec::new(),
        created_at: 1,
        kernel_ref: None,
        guard_ref: None,
    }
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV"
        .parse()
        .expect("issue1354 vault id")
}

fn fsv_root() -> PathBuf {
    if let Some(root) = std::env::var_os("CALYX_FSV_ROOT") {
        return PathBuf::from(root).join("issue1354_structured_ingest");
    }
    PathBuf::from("target")
        .join("fsv")
        .join("issue1354_structured_ingest")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn slot_vector_summary(vector: &SlotVector) -> serde_json::Value {
    match vector {
        SlotVector::Dense { dim, data } => json!({
            "kind": "dense",
            "dim": dim,
            "len": data.len(),
            "blake3": dense_blake3(data),
        }),
        SlotVector::Sparse { dim, entries } => json!({
            "kind": "sparse",
            "dim": dim,
            "entries": entries.len(),
        }),
        SlotVector::Multi { token_dim, tokens } => json!({
            "kind": "multi",
            "token_dim": token_dim,
            "tokens": tokens.len(),
        }),
        SlotVector::Absent { reason } => json!({
            "kind": "absent",
            "reason": format!("{reason:?}"),
        }),
    }
}

fn dense_blake3(data: &[f32]) -> String {
    let mut bytes = Vec::with_capacity(data.len() * std::mem::size_of::<f32>());
    for value in data {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    hex(blake3::hash(&bytes).as_bytes())
}
