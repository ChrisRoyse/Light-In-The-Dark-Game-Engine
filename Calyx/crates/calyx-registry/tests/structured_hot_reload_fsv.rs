use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    Asymmetry, CALYX_RECORD_SCHEMA_VIOLATION, FixedClock, Lens, LensId, Modality, Panel,
    QuantPolicy, Slot, SlotId, SlotKey, SlotState, SlotVector, StructuredRecord, StructuredValue,
    VaultId, VaultStore,
};
use calyx_registry::{
    AlgorithmicLens, BackfillConfig, BackfillPriority, BackfillScheduler, IngestMicrobatchConfig,
    IngestMicrobatchController, Registry, ingest_structured_records,
    reingest_structured_record_edit,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

#[test]
fn issue1356_structured_hot_reload_persists_new_panel_version_and_backfill_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1356 fsv root");

    let happy = happy_panel_versioned_edit(&root.join("happy"));
    let stale_version = edge_stale_panel_version(&root.join("edge-stale-panel-version"));
    let missing_lens = edge_missing_added_lens(&root.join("edge-missing-added-lens"));
    let backpressure = edge_backpressure(&root.join("edge-backpressure"));

    let readback = json!({
        "issue": 1356,
        "source_of_truth": "Aster durable vault Base CF rows, Ledger CF rows, decoded Base bytes, hydrated slot CF rows, and persisted BackfillScheduler JSON bytes",
        "happy": happy,
        "edges": {
            "stale_panel_version": stale_version,
            "missing_added_lens": missing_lens,
            "backpressure": backpressure,
        },
    });
    let readback_path = root.join("issue1356-structured-hot-reload-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize readback"),
    )
    .expect("write issue1356 readback");
    println!("ISSUE1356_FSV_ROOT={}", root.display());
    println!("ISSUE1356_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    assert_eq!(readback["happy"]["before_edit"]["base_rows"], 1);
    assert_eq!(readback["happy"]["after_edit"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after_edit"]["ledger_rows"], 2);
    assert_eq!(readback["happy"]["after_duplicate"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after_duplicate"]["ledger_rows"], 2);
    assert_eq!(readback["happy"]["old_id_differs_from_edited_id"], true);
    assert_eq!(readback["happy"]["edited_decoded_panel_version"], 1_357);
    assert_eq!(readback["happy"]["edited_loaded_slot_count"], 3);
    assert_eq!(readback["happy"]["edited_loaded_slot_absent_count"], 0);
    assert_eq!(readback["happy"]["scheduled_backfill_count"], 1);
    assert_eq!(
        readback["happy"]["scheduler_after_edit"]["request_count"],
        1
    );
    assert_eq!(
        readback["happy"]["scheduler_after_duplicate"]["request_count"],
        1
    );
    assert_eq!(
        readback["happy"]["scheduler_after_duplicate"]["pending_total"],
        1
    );
    assert_eq!(
        readback["edges"]["stale_panel_version"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["missing_added_lens"]["error_code"],
        "CALYX_LENS_UNREACHABLE"
    );
    assert_eq!(
        readback["edges"]["backpressure"]["error_code"],
        "CALYX_BACKPRESSURE"
    );
    assert_edges_preserved_state(&readback["edges"]["stale_panel_version"]);
    assert_edges_preserved_state(&readback["edges"]["missing_added_lens"]);
    assert_edges_preserved_state(&readback["edges"]["backpressure"]);
}

fn happy_panel_versioned_edit(root: &Path) -> serde_json::Value {
    let vault_dir = root.join("vault");
    let scheduler_path = root.join("scheduler.json");
    let vault = create_vault(&vault_dir);
    let (registry, previous_panel, next_panel, added_slot_id, added_lens_id) =
        registry_and_panels();
    let scheduler_config = scheduler_config();
    let mut scheduler = BackfillScheduler::open(&scheduler_path, scheduler_config.clone()).unwrap();
    let admission = IngestMicrobatchController::default();
    let old_record = old_unit_record();
    let edited_record = edited_unit_record();
    let old_commit = ingest_structured_records(
        &vault,
        &previous_panel,
        &registry,
        std::slice::from_ref(&old_record),
        &admission,
        13_560,
    )
    .expect("seed previous panel version");
    vault.flush().expect("flush previous version");
    let before_edit = aggregate_state(&vault);
    let scheduler_before = scheduler_state(&scheduler_path, scheduler_config.clone());

    let edit_report = reingest_structured_record_edit(
        &vault,
        &registry,
        &mut scheduler,
        &previous_panel,
        &next_panel,
        &edited_record,
        BackfillPriority::Hot,
        &admission,
        13_570,
    )
    .expect("hot reload edit reingest");
    vault.flush().expect("flush edited version");
    let after_edit = aggregate_state(&vault);
    let scheduler_after_edit = scheduler_state(&scheduler_path, scheduler_config.clone());

    let duplicate = reingest_structured_record_edit(
        &vault,
        &registry,
        &mut scheduler,
        &previous_panel,
        &next_panel,
        &edited_record,
        BackfillPriority::Hot,
        &admission,
        13_580,
    )
    .expect("duplicate hot reload edit reingest");
    vault.flush().expect("flush duplicate edited version");
    let after_duplicate = aggregate_state(&vault);
    let scheduler_after_duplicate = scheduler_state(&scheduler_path, scheduler_config);
    assert_eq!(edit_report.edited_id, duplicate.edited_id);

    let edited_key = base_key(edit_report.edited_id);
    let edited_row = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &edited_key)
        .unwrap()
        .expect("edited base row");
    let decoded = encode::decode_constellation_base(&edited_row).unwrap();
    let loaded = vault
        .get(edit_report.edited_id, vault.latest_seq())
        .unwrap();
    assert_eq!(decoded.cx_id, edit_report.edited_id);
    assert_eq!(decoded.panel_version, 1_357);
    assert_eq!(loaded.cx_id, edit_report.edited_id);
    assert_eq!(loaded.slots.len(), 3);
    assert_eq!(loaded.metadata["structured.entity_type"], "gameplay.unit");
    let edited_loaded_slot_absent_count = loaded
        .slots
        .values()
        .filter(|vector| vector.is_absent())
        .count();
    assert_eq!(edited_loaded_slot_absent_count, 0);
    let old_id = old_commit.ids[0];
    assert_ne!(old_id, edit_report.edited_id);

    json!({
        "vault_dir": vault_dir.display().to_string(),
        "scheduler_path": scheduler_path.display().to_string(),
        "before_edit": before_edit,
        "scheduler_before": scheduler_before,
        "after_edit": after_edit,
        "scheduler_after_edit": scheduler_after_edit,
        "after_duplicate": after_duplicate,
        "scheduler_after_duplicate": scheduler_after_duplicate,
        "old_id": old_id.to_string(),
        "edited_id": edit_report.edited_id.to_string(),
        "duplicate_edited_id": duplicate.edited_id.to_string(),
        "old_id_differs_from_edited_id": old_id != edit_report.edited_id,
        "edited_base_cf_key_hex": hex(&edited_key),
        "edited_base_cf_value_blake3": hex(blake3::hash(&edited_row).as_bytes()),
        "edited_decoded_panel_version": decoded.panel_version,
        "edited_decoded_entity_type": decoded.metadata["structured.entity_type"],
        "edited_decoded_slot_count": decoded.slots.len(),
        "edited_loaded_slot_count": loaded.slots.len(),
        "edited_loaded_slot_absent_count": edited_loaded_slot_absent_count,
        "scheduled_backfill_count": edit_report.scheduled_backfill_requests.len(),
        "scheduled_slot_id": added_slot_id.to_string(),
        "scheduled_lens_id": added_lens_id.to_string(),
        "scheduled_candidate_ids": edit_report.scheduled_backfill_requests.iter()
            .flat_map(|request| request.candidates.iter().map(ToString::to_string))
            .collect::<Vec<_>>(),
        "loaded_slot_summaries": loaded.slots.iter().map(|(slot, vector)| {
            json!({
                "slot": slot.to_string(),
                "vector": slot_vector_summary(vector),
            })
        }).collect::<Vec<_>>(),
    })
}

fn edge_stale_panel_version(root: &Path) -> serde_json::Value {
    let fixture = EdgeFixture::new(root);
    let (_, previous_panel, mut next_panel, _, _) = registry_and_panels();
    next_panel.version = previous_panel.version;
    let before = fixture.aggregate_and_scheduler();
    let error = reingest_structured_record_edit(
        &fixture.vault,
        &fixture.registry,
        &mut fixture.scheduler(),
        &previous_panel,
        &next_panel,
        &edited_unit_record(),
        BackfillPriority::Hot,
        &IngestMicrobatchController::default(),
        1,
    )
    .unwrap_err();
    fixture.vault.flush().expect("flush stale edge");
    let after = fixture.aggregate_and_scheduler();
    edge_report(before, after, error)
}

fn edge_missing_added_lens(root: &Path) -> serde_json::Value {
    let fixture = EdgeFixture::new(root);
    let (_, previous_panel, mut next_panel, _, _) = registry_and_panels();
    next_panel.slots[2].lens_id =
        LensId::from_parts("issue1356-missing", b"missing", b"corpus", b"dense1");
    let before = fixture.aggregate_and_scheduler();
    let error = reingest_structured_record_edit(
        &fixture.vault,
        &fixture.registry,
        &mut fixture.scheduler(),
        &previous_panel,
        &next_panel,
        &edited_unit_record(),
        BackfillPriority::Hot,
        &IngestMicrobatchController::default(),
        1,
    )
    .unwrap_err();
    fixture.vault.flush().expect("flush missing lens edge");
    let after = fixture.aggregate_and_scheduler();
    edge_report(before, after, error)
}

fn edge_backpressure(root: &Path) -> serde_json::Value {
    let fixture = EdgeFixture::new(root);
    let (_, previous_panel, next_panel, _, _) = registry_and_panels();
    let before = fixture.aggregate_and_scheduler();
    let error = reingest_structured_record_edit(
        &fixture.vault,
        &fixture.registry,
        &mut fixture.scheduler(),
        &previous_panel,
        &next_panel,
        &large_edited_unit_record(),
        BackfillPriority::Hot,
        &IngestMicrobatchController::new(IngestMicrobatchConfig::new(1)),
        1,
    )
    .unwrap_err();
    fixture.vault.flush().expect("flush backpressure edge");
    let after = fixture.aggregate_and_scheduler();
    edge_report(before, after, error)
}

struct EdgeFixture {
    vault: AsterVault<FixedClock>,
    registry: Registry,
    previous_panel: Panel,
    scheduler_path: PathBuf,
    scheduler_config: BackfillConfig,
}

impl EdgeFixture {
    fn new(root: &Path) -> Self {
        let vault_dir = root.join("vault");
        let scheduler_path = root.join("scheduler.json");
        let vault = create_vault(&vault_dir);
        let (registry, previous_panel, _, _, _) = registry_and_panels();
        ingest_structured_records(
            &vault,
            &previous_panel,
            &registry,
            &[old_unit_record()],
            &IngestMicrobatchController::default(),
            13_561,
        )
        .expect("seed edge previous version");
        vault.flush().expect("flush edge baseline");
        Self {
            vault,
            registry,
            previous_panel,
            scheduler_path,
            scheduler_config: scheduler_config(),
        }
    }

    fn scheduler(&self) -> BackfillScheduler {
        BackfillScheduler::open(&self.scheduler_path, self.scheduler_config.clone())
            .expect("open edge scheduler")
    }

    fn aggregate_and_scheduler(&self) -> serde_json::Value {
        json!({
            "aster": aggregate_state(&self.vault),
            "scheduler": scheduler_state(&self.scheduler_path, self.scheduler_config.clone()),
            "previous_panel_version": self.previous_panel.version,
        })
    }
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
    before: serde_json::Value,
    after: serde_json::Value,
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
    assert_eq!(edge["before"]["aster"], edge["after"]["aster"]);
    assert_eq!(edge["before"]["scheduler"], edge["after"]["scheduler"]);
}

fn scheduler_state(path: &Path, config: BackfillConfig) -> serde_json::Value {
    if !path.exists() {
        return json!({
            "exists": false,
            "request_count": 0,
            "pending_total": 0,
            "byte_len": 0,
            "blake3": null,
            "persisted_candidate_ids": [],
            "watermarks": [],
        });
    }
    let bytes = fs::read(path).expect("read scheduler state");
    let raw: serde_json::Value = serde_json::from_slice(&bytes).expect("parse scheduler state");
    let request_values = raw["requests"]
        .as_object()
        .expect("scheduler requests object")
        .values()
        .collect::<Vec<_>>();
    let persisted_candidate_ids = request_values
        .iter()
        .flat_map(|request| {
            request["request"]["candidates"]
                .as_array()
                .expect("scheduler request candidates")
                .iter()
                .map(|candidate| candidate.as_str().expect("candidate id string").to_string())
        })
        .collect::<Vec<_>>();
    let reopened = BackfillScheduler::open(path, config).expect("reopen scheduler for watermarks");
    let watermarks = reopened.watermarks();
    let pending_total = watermarks.iter().map(|mark| mark.pending).sum::<usize>();
    json!({
        "exists": true,
        "request_count": request_values.len(),
        "pending_total": pending_total,
        "byte_len": bytes.len(),
        "blake3": hex(blake3::hash(&bytes).as_bytes()),
        "persisted_candidate_ids": persisted_candidate_ids,
        "watermarks": watermarks,
    })
}

fn registry_and_panels() -> (Registry, Panel, Panel, SlotId, LensId) {
    let mut registry = Registry::new();
    let scalar = AlgorithmicLens::scalar("issue1356-hot-reload-scalar", Modality::Structured);
    let byte = AlgorithmicLens::byte_features("issue1356-hot-reload-byte", Modality::Structured);
    let added = AlgorithmicLens::scalar("issue1356-hot-reload-added", Modality::Structured);
    let scalar_id = registry
        .register_frozen(scalar.clone(), scalar.contract().clone())
        .unwrap();
    let byte_id = registry
        .register_frozen(byte.clone(), byte.contract().clone())
        .unwrap();
    let added_id = registry
        .register_frozen(added.clone(), added.contract().clone())
        .unwrap();
    let previous = Panel {
        version: 1_356,
        slots: vec![
            slot(0, "issue1356.scalar", scalar_id, scalar.shape()),
            slot(1, "issue1356.byte_features", byte_id, byte.shape()),
        ],
        created_at: 13_560,
        kernel_ref: None,
        guard_ref: None,
    };
    let added_slot = slot(2, "issue1356.added_scalar", added_id, added.shape());
    let added_slot_id = added_slot.slot_id;
    let next = Panel {
        version: 1_357,
        slots: vec![
            previous.slots[0].clone(),
            previous.slots[1].clone(),
            added_slot,
        ],
        created_at: 13_570,
        kernel_ref: None,
        guard_ref: None,
    };
    (registry, previous, next, added_slot_id, added_id)
}

fn slot(slot: u16, name: &str, lens_id: LensId, shape: calyx_core::SlotShape) -> Slot {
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

fn old_unit_record() -> StructuredRecord {
    StructuredRecord::new(
        "gameplay.unit",
        BTreeMap::from([
            (
                "unit_id".to_string(),
                StructuredValue::Text("unit-1356".to_string()),
            ),
            ("hp".to_string(), StructuredValue::U64(42)),
            ("flying".to_string(), StructuredValue::Bool(true)),
        ]),
    )
    .unwrap()
}

fn edited_unit_record() -> StructuredRecord {
    StructuredRecord::new(
        "gameplay.unit",
        BTreeMap::from([
            (
                "unit_id".to_string(),
                StructuredValue::Text("unit-1356".to_string()),
            ),
            ("hp".to_string(), StructuredValue::U64(47)),
            ("flying".to_string(), StructuredValue::Bool(true)),
            (
                "vfx_profile".to_string(),
                StructuredValue::Text("blue-spark".to_string()),
            ),
        ]),
    )
    .unwrap()
}

fn large_edited_unit_record() -> StructuredRecord {
    StructuredRecord::new(
        "gameplay.unit",
        BTreeMap::from([(
            "payload".to_string(),
            StructuredValue::Text("x".repeat(512)),
        )]),
    )
    .unwrap()
}

fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    let _ = fs::remove_dir_all(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1356-structured-hot-reload".to_vec(),
        VaultOptions::default(),
        FixedClock::new(13_560),
    )
    .expect("create issue1356 vault")
}

fn scheduler_config() -> BackfillConfig {
    BackfillConfig {
        max_concurrent: 1,
        batch_size: 8,
        throttle_ms: 10,
    }
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV"
        .parse()
        .expect("issue1356 vault id")
}

fn fsv_root() -> PathBuf {
    if let Some(root) = std::env::var_os("CALYX_FSV_ROOT") {
        return PathBuf::from(root).join("issue1356_structured_hot_reload");
    }
    PathBuf::from("target")
        .join("fsv")
        .join("issue1356_structured_hot_reload")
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
