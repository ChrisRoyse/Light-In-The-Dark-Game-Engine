use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    Asymmetry, CALYX_RECORD_SCHEMA_VIOLATION, FixedClock, LensId, Modality, Panel, QuantPolicy,
    Slot, SlotId, SlotKey, SlotState, SlotVector, StructuredRecord, StructuredValue, VaultId,
    VaultStore,
};
use calyx_registry::{
    AlgorithmicLens, IngestMicrobatchConfig, IngestMicrobatchController, Registry,
    StructuredWorldDomainBatch, StructuredWorldIngestConfig, ingest_structured_world_batches,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

#[test]
fn issue1355_bulk_streaming_world_ingest_persists_abundance_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1355 fsv root");

    let happy = happy_streaming_world(&root.join("happy"));
    let empty_world = edge_empty_world(&root.join("edge-empty-world"));
    let empty_domain = edge_empty_domain(&root.join("edge-empty-domain"));
    let backpressure = edge_backpressure(&root.join("edge-backpressure"));
    let missing_lens = edge_missing_lens_preflight(&root.join("edge-missing-lens"));

    let readback = json!({
        "issue": 1355,
        "source_of_truth": "Aster durable vault Base CF rows, Ledger CF rows, decoded Base bytes, hydrated slot CF rows, and per-domain committed CxId abundance report",
        "happy": happy,
        "edges": {
            "empty_world": empty_world,
            "empty_domain": empty_domain,
            "backpressure": backpressure,
            "missing_lens_preflight": missing_lens,
        },
    });
    let readback_path = root.join("issue1355-structured-world-ingest-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize readback"),
    )
    .expect("write issue1355 readback");
    println!("ISSUE1355_FSV_ROOT={}", root.display());
    println!("ISSUE1355_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    assert_eq!(readback["happy"]["before"]["base_rows"], 0);
    assert_eq!(readback["happy"]["after_happy"]["base_rows"], 5);
    assert_eq!(readback["happy"]["after_happy"]["ledger_rows"], 3);
    assert_eq!(readback["happy"]["after_duplicate"]["base_rows"], 5);
    assert_eq!(readback["happy"]["after_duplicate"]["ledger_rows"], 3);
    assert_eq!(readback["happy"]["report"]["total_records"], 5);
    assert_eq!(readback["happy"]["report"]["total_microbatches"], 3);
    assert_eq!(readback["happy"]["report"]["total_ids"], 5);
    assert_eq!(
        readback["happy"]["report"]["domains"]["gameplay"]["record_count"],
        3
    );
    assert_eq!(
        readback["happy"]["report"]["domains"]["terrain"]["record_count"],
        2
    );
    assert_eq!(readback["happy"]["all_loaded_slot_absent_count"], 0);
    assert_eq!(
        readback["edges"]["empty_world"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["empty_domain"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["backpressure"]["error_code"],
        "CALYX_BACKPRESSURE"
    );
    assert_eq!(
        readback["edges"]["missing_lens_preflight"]["error_code"],
        "CALYX_LENS_UNREACHABLE"
    );
    assert_edges_preserved_state(&readback["edges"]["empty_world"]);
    assert_edges_preserved_state(&readback["edges"]["empty_domain"]);
    assert_edges_preserved_state(&readback["edges"]["backpressure"]);
    assert_edges_preserved_state(&readback["edges"]["missing_lens_preflight"]);
}

fn happy_streaming_world(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let (registry, gameplay_panel, terrain_panel) = registry_and_panels();
    let batches = world_batches(gameplay_panel, terrain_panel);
    let before = aggregate_state(&vault);
    let admission = IngestMicrobatchController::default();
    let config = StructuredWorldIngestConfig::new(2);
    let report =
        ingest_structured_world_batches(&vault, &registry, &batches, config, &admission, 13_550)
            .expect("happy structured world ingest");
    vault.flush().expect("flush happy world ingest");
    let after_happy = aggregate_state(&vault);

    let duplicate =
        ingest_structured_world_batches(&vault, &registry, &batches, config, &admission, 13_650)
            .expect("duplicate structured world ingest");
    vault.flush().expect("flush duplicate world ingest");
    let after_duplicate = aggregate_state(&vault);
    assert_eq!(all_ids(&report), all_ids(&duplicate));

    let ids = all_ids(&report);
    let first_key = base_key(ids[0]);
    let first_row = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &first_key)
        .unwrap()
        .expect("first world ingest base row");
    let decoded = encode::decode_constellation_base(&first_row).unwrap();
    let mut loaded_summaries = Vec::new();
    let mut all_loaded_slot_absent_count = 0usize;
    for id in &ids {
        let loaded = vault.get(*id, vault.latest_seq()).unwrap();
        let absent = loaded
            .slots
            .values()
            .filter(|vector| vector.is_absent())
            .count();
        all_loaded_slot_absent_count += absent;
        loaded_summaries.push(json!({
            "cx_id": id.to_string(),
            "slot_count": loaded.slots.len(),
            "slot_absent_count": absent,
            "slot_summaries": loaded.slots.iter().map(|(slot, vector)| {
                json!({
                    "slot": slot.to_string(),
                    "vector": slot_vector_summary(vector),
                })
            }).collect::<Vec<_>>(),
        }));
    }

    json!({
        "vault_dir": vault_dir.display().to_string(),
        "before": before,
        "after_happy": after_happy,
        "after_duplicate": after_duplicate,
        "report": report,
        "duplicate_report": duplicate,
        "idempotent_ids_equal": all_ids(&report) == all_ids(&duplicate),
        "first_base_cf_key_hex": hex(&first_key),
        "first_base_cf_value_blake3": hex(blake3::hash(&first_row).as_bytes()),
        "first_decoded_entity_type": decoded.metadata["structured.entity_type"],
        "first_decoded_modality": format!("{:?}", decoded.modality),
        "first_decoded_slot_count": decoded.slots.len(),
        "all_loaded_slot_absent_count": all_loaded_slot_absent_count,
        "loaded_summaries": loaded_summaries,
    })
}

fn edge_empty_world(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let (registry, _, _) = registry_and_panels();
    let before = aggregate_state(&vault);
    let error = ingest_structured_world_batches(
        &vault,
        &registry,
        &[],
        StructuredWorldIngestConfig::default(),
        &IngestMicrobatchController::default(),
        1,
    )
    .unwrap_err();
    let after = aggregate_state(&vault);
    edge_report(before, after, error)
}

fn edge_empty_domain(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let (registry, gameplay_panel, _) = registry_and_panels();
    let before = aggregate_state(&vault);
    let error = ingest_structured_world_batches(
        &vault,
        &registry,
        &[StructuredWorldDomainBatch::new(
            "gameplay",
            gameplay_panel,
            Vec::new(),
        )],
        StructuredWorldIngestConfig::default(),
        &IngestMicrobatchController::default(),
        1,
    )
    .unwrap_err();
    let after = aggregate_state(&vault);
    edge_report(before, after, error)
}

fn edge_backpressure(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let (registry, gameplay_panel, _) = registry_and_panels();
    let before = aggregate_state(&vault);
    let admission = IngestMicrobatchController::new(IngestMicrobatchConfig::new(1));
    let error = ingest_structured_world_batches(
        &vault,
        &registry,
        &[StructuredWorldDomainBatch::new(
            "gameplay",
            gameplay_panel,
            vec![large_gameplay_record()],
        )],
        StructuredWorldIngestConfig::new(1),
        &admission,
        1,
    )
    .unwrap_err();
    let after = aggregate_state(&vault);
    edge_report(before, after, error)
}

fn edge_missing_lens_preflight(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let (registry, gameplay_panel, _) = registry_and_panels();
    let before = aggregate_state(&vault);
    let error = ingest_structured_world_batches(
        &vault,
        &registry,
        &[
            StructuredWorldDomainBatch::new("gameplay", gameplay_panel, gameplay_records()),
            StructuredWorldDomainBatch::new("terrain", missing_lens_panel(), terrain_records()),
        ],
        StructuredWorldIngestConfig::new(2),
        &IngestMicrobatchController::default(),
        1,
    )
    .unwrap_err();
    let after = aggregate_state(&vault);
    edge_report(before, after, error)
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

fn edge_report(
    before: AggregateState,
    after: AggregateState,
    error: calyx_core::CalyxError,
) -> serde_json::Value {
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn assert_edges_preserved_state(edge: &serde_json::Value) {
    assert_eq!(edge["before"]["base_rows"], edge["after"]["base_rows"]);
    assert_eq!(edge["before"]["ledger_rows"], edge["after"]["ledger_rows"]);
}

fn registry_and_panels() -> (Registry, Panel, Panel) {
    let mut registry = Registry::new();
    let scalar = AlgorithmicLens::scalar("issue1355-world-scalar", Modality::Structured);
    let byte = AlgorithmicLens::byte_features("issue1355-world-byte", Modality::Structured);
    let scalar_id = registry
        .register_frozen(scalar.clone(), scalar.contract().clone())
        .unwrap();
    let byte_id = registry
        .register_frozen(byte.clone(), byte.contract().clone())
        .unwrap();
    (
        registry,
        panel(1_355, "issue1355.gameplay", scalar_id, byte_id),
        panel(1_356, "issue1355.terrain", scalar_id, byte_id),
    )
}

fn panel(version: u32, prefix: &str, scalar_id: LensId, byte_id: LensId) -> Panel {
    Panel {
        version,
        slots: vec![
            slot(
                0,
                &format!("{prefix}.scalar"),
                scalar_id,
                SlotVectorKind::Scalar,
            ),
            slot(
                1,
                &format!("{prefix}.byte_features"),
                byte_id,
                SlotVectorKind::ByteFeatures,
            ),
        ],
        created_at: version as u64,
        kernel_ref: None,
        guard_ref: None,
    }
}

enum SlotVectorKind {
    Scalar,
    ByteFeatures,
}

fn slot(slot: u16, name: &str, lens_id: LensId, kind: SlotVectorKind) -> Slot {
    let slot_id = SlotId::new(slot);
    Slot {
        slot_id,
        slot_key: SlotKey::new(slot_id, name),
        lens_id,
        shape: match kind {
            SlotVectorKind::Scalar => calyx_core::SlotShape::Dense(1),
            SlotVectorKind::ByteFeatures => calyx_core::SlotShape::Dense(16),
        },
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

fn missing_lens_panel() -> Panel {
    let missing = LensId::from_parts("issue1355-missing", b"missing", b"corpus", b"dense1");
    panel(1_357, "issue1355.missing", missing, missing)
}

fn world_batches(gameplay_panel: Panel, terrain_panel: Panel) -> Vec<StructuredWorldDomainBatch> {
    vec![
        StructuredWorldDomainBatch::new("gameplay", gameplay_panel, gameplay_records()),
        StructuredWorldDomainBatch::new("terrain", terrain_panel, terrain_records()),
    ]
}

fn gameplay_records() -> Vec<StructuredRecord> {
    vec![
        StructuredRecord::new(
            "gameplay.unit",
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
            "gameplay.item",
            BTreeMap::from([
                (
                    "item_id".to_string(),
                    StructuredValue::Text("item-wood".to_string()),
                ),
                ("stack_size".to_string(), StructuredValue::U64(99)),
                (
                    "rarity".to_string(),
                    StructuredValue::Text("common".to_string()),
                ),
            ]),
        )
        .unwrap(),
        StructuredRecord::new(
            "gameplay.ability",
            BTreeMap::from([
                (
                    "ability_id".to_string(),
                    StructuredValue::Text("blink".to_string()),
                ),
                ("cooldown_ms".to_string(), StructuredValue::U64(4500)),
                ("mana_cost".to_string(), StructuredValue::U64(35)),
            ]),
        )
        .unwrap(),
    ]
}

fn terrain_records() -> Vec<StructuredRecord> {
    vec![
        StructuredRecord::new(
            "terrain.chunk",
            BTreeMap::from([
                ("chunk_x".to_string(), StructuredValue::I64(0)),
                ("chunk_y".to_string(), StructuredValue::I64(0)),
                ("tile_count".to_string(), StructuredValue::U64(4096)),
                (
                    "height_digest".to_string(),
                    StructuredValue::Text("h-0000".to_string()),
                ),
            ]),
        )
        .unwrap(),
        StructuredRecord::new(
            "terrain.chunk",
            BTreeMap::from([
                ("chunk_x".to_string(), StructuredValue::I64(1)),
                ("chunk_y".to_string(), StructuredValue::I64(0)),
                ("tile_count".to_string(), StructuredValue::U64(4096)),
                (
                    "height_digest".to_string(),
                    StructuredValue::Text("h-1000".to_string()),
                ),
            ]),
        )
        .unwrap(),
    ]
}

fn large_gameplay_record() -> StructuredRecord {
    StructuredRecord::new(
        "gameplay.unit",
        BTreeMap::from([(
            "payload".to_string(),
            StructuredValue::Text("x".repeat(512)),
        )]),
    )
    .unwrap()
}

fn all_ids(report: &calyx_registry::StructuredWorldIngestReport) -> Vec<calyx_core::CxId> {
    report
        .domains
        .values()
        .flat_map(|domain| domain.committed_ids.iter().copied())
        .collect()
}

fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    let _ = fs::remove_dir_all(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1355-structured-world-ingest".to_vec(),
        VaultOptions::default(),
        FixedClock::new(13_550),
    )
    .expect("create issue1355 vault")
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV"
        .parse()
        .expect("issue1355 vault id")
}

fn fsv_root() -> PathBuf {
    if let Some(root) = std::env::var_os("CALYX_FSV_ROOT") {
        return PathBuf::from(root).join("issue1355_structured_world_ingest");
    }
    PathBuf::from("target")
        .join("fsv")
        .join("issue1355_structured_world_ingest")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
