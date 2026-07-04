use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, anchor_key, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    Anchor, AnchorKind, AnchorValue, Asymmetry, CALYX_RECORD_SCHEMA_VIOLATION, FixedClock, Lens,
    Modality, Panel, QuantPolicy, Slot, SlotId, SlotKey, SlotState, SlotVector, StructuredRecord,
    StructuredValue, VaultId, VaultStore,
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

#[test]
fn issue1391_structured_ingest_persists_grounded_outcome_anchors_fsv() {
    let root = fsv_root_issue1391();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1391 fsv root");

    let happy = happy_grounded_outcomes(&root.join("happy"));
    let missing_source = edge_anchor_missing_required_field(&root.join("edge-missing-source"));
    let duplicate_kind = edge_anchor_duplicate_kind(&root.join("edge-duplicate-kind"));
    let invalid_confidence = edge_anchor_invalid_confidence(&root.join("edge-invalid-confidence"));
    let invalid_recurrence = edge_anchor_invalid_recurrence(&root.join("edge-invalid-recurrence"));

    let readback = json!({
        "issue": 1391,
        "source_of_truth": "Aster durable vault Base CF rows, Anchors CF rows, Ledger CF rows, and decoded Anchor bytes",
        "happy": happy,
        "edges": {
            "missing_source": missing_source,
            "duplicate_kind": duplicate_kind,
            "invalid_confidence": invalid_confidence,
            "invalid_recurrence": invalid_recurrence,
        },
    });
    let readback_path = root.join("issue1391-structured-grounded-anchors-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize issue1391 readback"),
    )
    .expect("write issue1391 readback");
    println!("ISSUE1391_FSV_ROOT={}", root.display());
    println!("ISSUE1391_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    assert_eq!(readback["happy"]["before"]["base_rows"], 0);
    assert_eq!(readback["happy"]["before"]["anchors_rows"], 0);
    assert_eq!(readback["happy"]["after_happy"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after_happy"]["anchors_rows"], 5);
    assert_eq!(readback["happy"]["after_happy"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["after_duplicate"]["base_rows"], 2);
    assert_eq!(readback["happy"]["after_duplicate"]["anchors_rows"], 5);
    assert_eq!(readback["happy"]["after_duplicate"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["decoded_anchor_rows"], 5);
    assert_eq!(readback["happy"]["base_anchor_count"], 5);
    assert_eq!(readback["happy"]["grounded_constellations"], 2);
    assert_eq!(readback["happy"]["expected_anchor_rows_present"], true);
    assert_edges_preserved_state(&readback["edges"]["missing_source"]);
    assert_edges_preserved_state(&readback["edges"]["duplicate_kind"]);
    assert_edges_preserved_state(&readback["edges"]["invalid_confidence"]);
    assert_edges_preserved_state(&readback["edges"]["invalid_recurrence"]);
}

fn happy_grounded_outcomes(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let (registry, panel) = registry_and_panel();
    let records = anchored_records();
    let admission = IngestMicrobatchController::default();
    let before = aggregate_state(&vault);
    let first = ingest_structured_records(&vault, &panel, &registry, &records, &admission, 139_100)
        .expect("happy structured anchor ingest");
    vault.flush().expect("flush anchored ingest");
    let after_happy = aggregate_state(&vault);

    let duplicate =
        ingest_structured_records(&vault, &panel, &registry, &records, &admission, 139_200)
            .expect("duplicate structured anchor ingest");
    vault.flush().expect("flush duplicate anchored ingest");
    let after_duplicate = aggregate_state(&vault);
    assert_eq!(first.ids, duplicate.ids);
    assert_eq!(duplicate.ledger_ref, None);

    let snapshot = vault.latest_seq();
    let loaded = first
        .ids
        .iter()
        .map(|id| {
            vault
                .get(*id, snapshot)
                .expect("load anchored constellation")
        })
        .collect::<Vec<_>>();
    let decoded_anchor_rows = vault
        .scan_cf_at(snapshot, ColumnFamily::Anchors)
        .expect("scan Anchors CF")
        .into_iter()
        .map(|(key, bytes)| {
            let anchor = encode::decode_anchor(&bytes).expect("decode Anchors CF row");
            json!({
                "key_hex": hex(&key),
                "anchor": anchor_summary(&anchor),
                "value_blake3": hex(blake3::hash(&bytes).as_bytes()),
            })
        })
        .collect::<Vec<_>>();
    let expected = [
        (first.ids[0], AnchorKind::TestPass, AnchorValue::Bool(true)),
        (first.ids[0], AnchorKind::Reward, AnchorValue::Number(0.82)),
        (
            first.ids[0],
            AnchorKind::Recurrence,
            AnchorValue::Number(4.0),
        ),
        (first.ids[1], AnchorKind::Thumbs, AnchorValue::Bool(false)),
        (
            first.ids[1],
            AnchorKind::Label("combat_result".to_string()),
            AnchorValue::Enum("kite_win".to_string()),
        ),
    ];
    let mut expected_anchor_rows_present = true;
    let mut expected_anchor_readback = Vec::new();
    for (cx_id, kind, value) in expected {
        let key = anchor_key(cx_id, &kind);
        let bytes = vault
            .read_cf_at(snapshot, ColumnFamily::Anchors, &key)
            .expect("read expected anchor row")
            .expect("expected anchor row present");
        let anchor = encode::decode_anchor(&bytes).expect("decode expected anchor row");
        expected_anchor_rows_present &= anchor.kind == kind && anchor.value == value;
        expected_anchor_readback.push(json!({
            "cx_id": cx_id.to_string(),
            "key_hex": hex(&key),
            "expected_kind": kind.grounding_key(),
            "actual": anchor_summary(&anchor),
        }));
    }
    let base_anchor_count = loaded.iter().map(|cx| cx.anchors.len()).sum::<usize>();
    let grounded_constellations = loaded.iter().filter(|cx| !cx.flags.ungrounded).count();

    json!({
        "vault_dir": vault_dir.display().to_string(),
        "before": before,
        "after_happy": after_happy,
        "after_duplicate": after_duplicate,
        "first_ids": first.ids.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "duplicate_ids": duplicate.ids.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "first_ledger_ref": first.ledger_ref.as_ref().map(|ledger| json!({
            "seq": ledger.seq,
            "hash": hex(&ledger.hash),
        })),
        "duplicate_ledger_ref": duplicate.ledger_ref,
        "ledger_payload_blake3": first.ledger_payload_blake3,
        "decoded_anchor_rows": decoded_anchor_rows.len(),
        "decoded_anchor_row_summaries": decoded_anchor_rows,
        "expected_anchor_rows_present": expected_anchor_rows_present,
        "expected_anchor_readback": expected_anchor_readback,
        "base_anchor_count": base_anchor_count,
        "grounded_constellations": grounded_constellations,
        "base_constellation_summaries": loaded.iter().map(|cx| json!({
            "cx_id": cx.cx_id.to_string(),
            "ungrounded": cx.flags.ungrounded,
            "metadata_anchor_count": cx.metadata.get("structured.anchor_count"),
            "metadata_anchor_kinds": cx.metadata.get("structured.anchor_kinds"),
            "metadata_anchor_groups": cx.metadata.get("structured.anchor_groups"),
            "anchors": cx.anchors.iter().map(anchor_summary).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn edge_anchor_missing_required_field(vault_dir: &Path) -> serde_json::Value {
    let mut fields = anchored_record_one_fields();
    fields.remove("playtest.outcome.source");
    anchored_edge(vault_dir, fields)
}

fn edge_anchor_duplicate_kind(vault_dir: &Path) -> serde_json::Value {
    let mut fields = anchored_record_one_fields();
    fields.insert(
        "quality.outcome.kind".to_string(),
        StructuredValue::Text("test-pass".to_string()),
    );
    fields.insert(
        "quality.outcome.value".to_string(),
        StructuredValue::Bool(false),
    );
    fields.insert(
        "quality.outcome.source".to_string(),
        StructuredValue::Text("manual-quality-gate".to_string()),
    );
    fields.insert(
        "quality.outcome.confidence".to_string(),
        StructuredValue::F64(1.0),
    );
    fields.insert(
        "quality.outcome.observed_at".to_string(),
        StructuredValue::U64(1_783_215_001_000),
    );
    anchored_edge(vault_dir, fields)
}

fn edge_anchor_invalid_confidence(vault_dir: &Path) -> serde_json::Value {
    let mut fields = anchored_record_one_fields();
    fields.insert(
        "balance.outcome.confidence".to_string(),
        StructuredValue::F64(0.0),
    );
    anchored_edge(vault_dir, fields)
}

fn edge_anchor_invalid_recurrence(vault_dir: &Path) -> serde_json::Value {
    let mut fields = anchored_record_one_fields();
    fields.insert("usage.outcome.value".to_string(), StructuredValue::I64(-1));
    anchored_edge(vault_dir, fields)
}

fn anchored_edge(vault_dir: &Path, fields: BTreeMap<String, StructuredValue>) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let (registry, panel) = registry_and_panel();
    let record = StructuredRecord::new("game_unit", fields).expect("valid edge record schema");
    let before = aggregate_state(&vault);
    let error = ingest_structured_records(
        &vault,
        &panel,
        &registry,
        &[record],
        &IngestMicrobatchController::default(),
        139_300,
    )
    .expect_err("anchored edge must fail");
    let after = aggregate_state(&vault);
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn anchored_records() -> Vec<StructuredRecord> {
    vec![
        StructuredRecord::new("game_unit", anchored_record_one_fields()).unwrap(),
        StructuredRecord::new("game_unit", anchored_record_two_fields()).unwrap(),
    ]
}

fn anchored_record_one_fields() -> BTreeMap<String, StructuredValue> {
    BTreeMap::from([
        (
            "unit_id".to_string(),
            StructuredValue::Text("anchor-unit-001".to_string()),
        ),
        ("hp".to_string(), StructuredValue::U64(42)),
        ("flying".to_string(), StructuredValue::Bool(true)),
        (
            "playtest.outcome.kind".to_string(),
            StructuredValue::Text("test-pass".to_string()),
        ),
        (
            "playtest.outcome.value".to_string(),
            StructuredValue::Bool(true),
        ),
        (
            "playtest.outcome.source".to_string(),
            StructuredValue::Text("headless-playtest-run-1391".to_string()),
        ),
        (
            "playtest.outcome.confidence".to_string(),
            StructuredValue::F64(1.0),
        ),
        (
            "playtest.outcome.observed_at".to_string(),
            StructuredValue::U64(1_783_215_000_000),
        ),
        (
            "balance.outcome.kind".to_string(),
            StructuredValue::Text("reward".to_string()),
        ),
        (
            "balance.outcome.value".to_string(),
            StructuredValue::F64(0.82),
        ),
        (
            "balance.outcome.source".to_string(),
            StructuredValue::Text("economy-reward-sanity".to_string()),
        ),
        (
            "balance.outcome.confidence".to_string(),
            StructuredValue::F64(0.95),
        ),
        (
            "balance.outcome.observed_at".to_string(),
            StructuredValue::U64(1_783_215_000_100),
        ),
        (
            "usage.outcome.kind".to_string(),
            StructuredValue::Text("recurrence".to_string()),
        ),
        ("usage.outcome.value".to_string(), StructuredValue::U64(4)),
        (
            "usage.outcome.source".to_string(),
            StructuredValue::Text("usage-telemetry-rollup".to_string()),
        ),
        (
            "usage.outcome.confidence".to_string(),
            StructuredValue::Text("0.80".to_string()),
        ),
        (
            "usage.outcome.observed_at".to_string(),
            StructuredValue::Text("1783215000200".to_string()),
        ),
    ])
}

fn anchored_record_two_fields() -> BTreeMap<String, StructuredValue> {
    BTreeMap::from([
        (
            "unit_id".to_string(),
            StructuredValue::Text("anchor-unit-002".to_string()),
        ),
        ("hp".to_string(), StructuredValue::U64(55)),
        ("flying".to_string(), StructuredValue::Bool(false)),
        (
            "outcome.designer_feedback.kind".to_string(),
            StructuredValue::Text("thumbs".to_string()),
        ),
        (
            "outcome.designer_feedback.value".to_string(),
            StructuredValue::Text("thumbs-down".to_string()),
        ),
        (
            "outcome.designer_feedback.source".to_string(),
            StructuredValue::Text("designer-feedback-panel".to_string()),
        ),
        (
            "outcome.designer_feedback.confidence".to_string(),
            StructuredValue::F64(0.9),
        ),
        (
            "outcome.designer_feedback.observed_at".to_string(),
            StructuredValue::U64(1_783_215_000_300),
        ),
        (
            "outcome.result.kind".to_string(),
            StructuredValue::Text("label:combat_result".to_string()),
        ),
        (
            "outcome.result.value".to_string(),
            StructuredValue::Text("kite_win".to_string()),
        ),
        (
            "outcome.result.source".to_string(),
            StructuredValue::Text("playtest-labeler".to_string()),
        ),
        (
            "outcome.result.confidence".to_string(),
            StructuredValue::F64(0.88),
        ),
        (
            "outcome.result.observed_at".to_string(),
            StructuredValue::U64(1_783_215_000_400),
        ),
    ])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
struct AggregateState {
    anchors_rows: usize,
    base_rows: usize,
    ledger_rows: usize,
}

fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        anchors_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Anchors)
            .unwrap()
            .len(),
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
    assert_eq!(
        edge["before"]["anchors_rows"],
        edge["after"]["anchors_rows"]
    );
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

fn fsv_root_issue1391() -> PathBuf {
    if let Some(root) = std::env::var_os("CALYX_FSV_ROOT") {
        return PathBuf::from(root).join("issue1391_structured_grounded_anchors");
    }
    PathBuf::from("target")
        .join("fsv")
        .join("issue1391_structured_grounded_anchors")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn anchor_summary(anchor: &Anchor) -> serde_json::Value {
    json!({
        "kind": anchor.kind.grounding_key(),
        "value": anchor_value_summary(&anchor.value),
        "source": anchor.source,
        "observed_at": anchor.observed_at,
        "confidence": anchor.confidence,
    })
}

fn anchor_value_summary(value: &AnchorValue) -> serde_json::Value {
    match value {
        AnchorValue::Bool(value) => json!({"type": "bool", "value": value}),
        AnchorValue::Enum(value) => json!({"type": "enum", "value": value}),
        AnchorValue::Number(value) => json!({"type": "number", "value": value}),
        AnchorValue::OneHot(values) => json!({"type": "one_hot", "value": values}),
        AnchorValue::Text(value) => json!({"type": "text", "value": value}),
        AnchorValue::Vector(values) => json!({"type": "vector", "len": values.len()}),
    }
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
