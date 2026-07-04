use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, FixedClock, Input, Lens, Modality, SlotShape, SlotVector,
    StructuredRecord, StructuredValue, VaultId, VaultStore,
};
use calyx_registry::{
    AlgorithmicPanelLens, E4PositionalConfig, E4PositionalLens, IngestMicrobatchController,
    MaterializedPanelTemplate, PanelSlotSpec, PanelTemplate, SequenceOptions,
    ingest_structured_records, materialize_panel_template,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_373;
const REFERENCE_SECS: i64 = 7 * 86_400 + 14 * 3_600;
const OLD_SECS: i64 = REFERENCE_SECS - 86_400;
const MID_SECS: i64 = REFERENCE_SECS - 6 * 3_600;
const NEW_SECS: i64 = REFERENCE_SECS;

#[test]
fn issue1373_temporal_lenses_persist_event_spawn_quest_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1373 fsv root");

    let happy = happy_event_spawn_quest(&root.join("happy"));
    let missing = edge_missing_temporal_field(&root.join("edge-missing-field"));
    let invalid = edge_invalid_timestamp_format(&root.join("edge-invalid-format"));
    let ap60 = edge_temporal_content_slot_rejected(&root.join("edge-ap60-content-slot"));
    let position = edge_invalid_position_input(&root.join("edge-invalid-position"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Aster durable vault Base CF rows, Ledger CF rows, decoded Base bytes, loaded constellations, and dense temporal slot vectors",
        "happy": happy,
        "edges": {
            "missing_temporal_field": missing,
            "invalid_timestamp_format": invalid,
            "temporal_content_slot_rejected": ap60,
            "invalid_position_input": position,
        },
    });
    let readback_path = root.join("issue1373-temporal-lenses-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize readback"),
    )
    .expect("write issue1373 readback");
    println!("ISSUE1373_FSV_ROOT={}", root.display());
    println!("ISSUE1373_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    assert_eq!(readback["happy"]["before"]["base_rows"], 0);
    assert_eq!(readback["happy"]["after"]["base_rows"], 9);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 3);
    for domain in readback["happy"]["domains"].as_array().unwrap() {
        assert_eq!(domain["slot_flags"]["all_retrieval_only"], true);
        assert_eq!(domain["slot_flags"]["all_excluded_from_dedup"], true);
        assert_eq!(
            domain["slot_flags"]["shapes"],
            json!(["Dense(1)", "Dense(2)", "Dense(4)"])
        );
        assert_eq!(domain["records"].as_array().unwrap().len(), 3);
    }
    assert_eq!(
        readback["edges"]["missing_temporal_field"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["invalid_timestamp_format"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["temporal_content_slot_rejected"]["error_code"],
        "CALYX_LENS_FROZEN_VIOLATION"
    );
    assert_eq!(
        readback["edges"]["invalid_position_input"]["error_code"],
        "CALYX_LENS_DIM_MISMATCH"
    );
    assert_edges_preserved_state(&readback["edges"]["missing_temporal_field"]);
    assert_edges_preserved_state(&readback["edges"]["invalid_timestamp_format"]);
    assert_edges_preserved_state(&readback["edges"]["temporal_content_slot_rejected"]);
    assert_edges_preserved_state(&readback["edges"]["invalid_position_input"]);
}

fn happy_event_spawn_quest(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let before = aggregate_state(&vault);
    let domains = [
        ("game_event", "event_time"),
        ("spawn_wave", "spawn_time"),
        ("quest_step", "timeline"),
    ]
    .into_iter()
    .map(|(entity, field)| ingest_domain(&vault, entity, field))
    .collect::<Vec<_>>();
    vault.flush().expect("flush issue1373 happy vault");
    let after = aggregate_state(&vault);
    json!({
        "vault_dir": vault_dir.display().to_string(),
        "before": before,
        "after": after,
        "domains": domains,
    })
}

fn ingest_domain(vault: &AsterVault<FixedClock>, entity: &str, field: &str) -> serde_json::Value {
    let materialized = materialized_temporal_panel(entity, field);
    let records = temporal_records(entity, field);
    let commit = ingest_structured_records(
        vault,
        &materialized.panel,
        &materialized.registry,
        &records,
        &IngestMicrobatchController::default(),
        ISSUE * 10,
    )
    .expect("happy temporal ingest");
    let expected = expected_vectors();
    let mut record_readbacks = Vec::new();
    for (index, id) in commit.ids.iter().enumerate() {
        let key = base_key(*id);
        let base_row = vault
            .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &key)
            .unwrap()
            .expect("issue1373 base row");
        let decoded = encode::decode_constellation_base(&base_row).unwrap();
        let loaded = vault.get(*id, vault.latest_seq()).unwrap();
        assert_eq!(decoded.cx_id, *id);
        assert_eq!(loaded.cx_id, *id);
        assert_eq!(decoded.metadata["structured.entity_type"], entity);
        assert_eq!(loaded.metadata, decoded.metadata);
        assert_eq!(loaded.slots.len(), 3);
        assert_eq!(decoded.slots.len(), 3);

        let recency = dense_slot(&loaded.slots[&calyx_core::SlotId::new(0)]);
        let periodic = dense_slot(&loaded.slots[&calyx_core::SlotId::new(1)]);
        let position = dense_slot(&loaded.slots[&calyx_core::SlotId::new(2)]);
        assert_close(&recency, &expected[index].recency, 1e-6);
        assert_close(&periodic, &expected[index].periodic, 1e-6);
        assert_close(&position, &expected[index].position, 1e-5);
        record_readbacks.push(json!({
            "cx_id": id.to_string(),
            "base_cf_key_hex": hex(&key),
            "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
            "decoded_slot_count": decoded.slots.len(),
            "loaded_slot_count": loaded.slots.len(),
            "timestamp": timestamp_for_index(index),
            "vectors": {
                "recency": recency,
                "periodic": periodic,
                "position": position,
            },
        }));
    }
    json!({
        "entity": entity,
        "field": field,
        "commit_ids": commit.ids.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "measured_slot_count": commit.measured_slot_count,
        "ledger_payload_blake3": commit.ledger_payload_blake3,
        "slot_flags": slot_flags(&materialized),
        "records": record_readbacks,
    })
}

fn edge_missing_temporal_field(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let materialized = materialized_temporal_panel("game_event", "event_time");
    let before = aggregate_state(&vault);
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[StructuredRecord::new(
            "game_event",
            BTreeMap::from([(
                "event_id".to_string(),
                StructuredValue::Text("event-missing-time".to_string()),
            )]),
        )
        .unwrap()],
        &IngestMicrobatchController::default(),
        ISSUE,
    )
    .unwrap_err();
    let after = aggregate_state(&vault);
    edge_report(before, after, error)
}

fn edge_invalid_timestamp_format(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let materialized = materialized_temporal_panel("quest_step", "timeline");
    let before = aggregate_state(&vault);
    let error = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &[StructuredRecord::new(
            "quest_step",
            BTreeMap::from([(
                "timeline".to_string(),
                StructuredValue::Text("2026-07-04T09:38:00-05:00".to_string()),
            )]),
        )
        .unwrap()],
        &IngestMicrobatchController::default(),
        ISSUE,
    )
    .unwrap_err();
    let after = aggregate_state(&vault);
    edge_report(before, after, error)
}

fn edge_temporal_content_slot_rejected(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let before = aggregate_state(&vault);
    let template = PanelTemplate {
        name: "issue1373_bad_temporal_content".to_string(),
        slots: vec![PanelSlotSpec::content(
            "issue1373.bad.event_time.temporal_recency",
            calyx_registry::PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::TemporalRecent,
            },
            SlotShape::Dense(1),
            Modality::Structured,
        )],
    };
    let error = match materialize_panel_template(&template, REFERENCE_SECS as u64) {
        Ok(_) => panic!("temporal content slot must fail AP-60 materialization"),
        Err(error) => error,
    };
    let after = aggregate_state(&vault);
    edge_report(before, after, error)
}

fn edge_invalid_position_input(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let before = aggregate_state(&vault);
    let lens = E4PositionalLens::new(E4PositionalConfig {
        options: SequenceOptions::default(),
    });
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&2_u64.to_le_bytes());
    bytes.extend_from_slice(&1_u64.to_le_bytes());
    let error = lens
        .measure(&Input::new(Modality::Structured, bytes))
        .unwrap_err();
    let after = aggregate_state(&vault);
    edge_report(before, after, error)
}

fn materialized_temporal_panel(entity: &str, field: &str) -> MaterializedPanelTemplate {
    let template = PanelTemplate {
        name: format!("issue1373_{entity}_{field}"),
        slots: vec![
            PanelSlotSpec::temporal(
                format!("issue1373.{entity}.{field}.temporal_recency"),
                AlgorithmicPanelLens::TemporalRecent,
                SlotShape::Dense(1),
            ),
            PanelSlotSpec::temporal(
                format!("issue1373.{entity}.{field}.temporal_periodic"),
                AlgorithmicPanelLens::TemporalPeriodic,
                SlotShape::Dense(2),
            ),
            PanelSlotSpec::temporal(
                format!("issue1373.{entity}.{field}.temporal_position"),
                AlgorithmicPanelLens::TemporalPositional,
                SlotShape::Dense(4),
            ),
        ],
    };
    materialize_panel_template(&template, REFERENCE_SECS as u64)
        .expect("materialize temporal panel")
}

fn temporal_records(entity: &str, field: &str) -> Vec<StructuredRecord> {
    [OLD_SECS, MID_SECS, NEW_SECS]
        .into_iter()
        .enumerate()
        .map(|(index, timestamp)| {
            StructuredRecord::new(
                entity,
                BTreeMap::from([
                    (
                        format!("{entity}_id"),
                        StructuredValue::Text(format!("{entity}-{index}")),
                    ),
                    (field.to_string(), StructuredValue::I64(timestamp)),
                ]),
            )
            .unwrap()
        })
        .collect()
}

#[derive(Clone)]
struct ExpectedVectors {
    recency: Vec<f32>,
    periodic: Vec<f32>,
    position: Vec<f32>,
}

fn expected_vectors() -> Vec<ExpectedVectors> {
    vec![
        ExpectedVectors {
            recency: vec![0.5],
            periodic: vec![1.0, 1.0 - 1.0 / 3.5],
            position: vec![0.0, 1.0, 0.0, -1.0],
        },
        ExpectedVectors {
            recency: vec![(-0.25_f32 * std::f32::consts::LN_2).exp()],
            periodic: vec![0.5, 1.0],
            position: vec![1.0, 0.0, 1.0, 0.0],
        },
        ExpectedVectors {
            recency: vec![1.0],
            periodic: vec![1.0, 1.0],
            position: vec![0.0, -1.0, 0.0, 1.0],
        },
    ]
}

fn timestamp_for_index(index: usize) -> i64 {
    [OLD_SECS, MID_SECS, NEW_SECS][index]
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

fn slot_flags(materialized: &MaterializedPanelTemplate) -> serde_json::Value {
    json!({
        "registered_lenses_added": materialized.registered_lenses_added,
        "inactive_unmaterialized_slots": materialized.inactive_unmaterialized_slots,
        "all_retrieval_only": materialized.panel.slots.iter().all(|slot| slot.retrieval_only),
        "all_excluded_from_dedup": materialized.panel.slots.iter().all(|slot| slot.excluded_from_dedup),
        "shapes": materialized.panel.slots.iter().map(|slot| format!("{:?}", slot.shape)).collect::<Vec<_>>(),
    })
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

fn dense_slot(vector: &SlotVector) -> Vec<f32> {
    vector.as_dense().expect("dense temporal slot").to_vec()
}

fn assert_close(actual: &[f32], expected: &[f32], tolerance: f32) {
    assert_eq!(actual.len(), expected.len());
    for (actual, expected) in actual.iter().zip(expected) {
        assert!(
            (*actual - *expected).abs() <= tolerance,
            "actual={actual:?} expected={expected:?} tolerance={tolerance}"
        );
    }
}

fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    let _ = fs::remove_dir_all(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1373-temporal-lenses".to_vec(),
        VaultOptions::default(),
        FixedClock::new(REFERENCE_SECS as u64),
    )
    .expect("create issue1373 vault")
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV"
        .parse()
        .expect("issue1373 vault id")
}

fn fsv_root() -> PathBuf {
    if let Some(root) = std::env::var_os("CALYX_FSV_ROOT") {
        return PathBuf::from(root).join("issue1373_temporal_lenses");
    }
    PathBuf::from("target")
        .join("fsv")
        .join("issue1373_temporal_lenses")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
