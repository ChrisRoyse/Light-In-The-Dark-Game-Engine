use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CxFlags, FixedClock, LedgerRef, Lens, Modality, SlotId,
    SlotShape, SlotVector, StructuredRecord, StructuredValue, VaultId, VaultStore,
    structured_input_ref, structured_metadata,
};
use calyx_registry::{
    AlgorithmicPanelLens, PanelLensRuntime, PanelSlotSpec, PanelTemplate, RecordVectorField,
    RecordVectorLens, Registry, materialize_panel_template,
};
use serde_json::json;
use ulid::Ulid;

const PANEL_VERSION: u32 = 1_368;
const VAULT_SALT: &[u8] = b"issue-1368-record-vector-lens";

#[test]
fn issue1368_record_vector_lens_persists_deterministic_slots() {
    let dir = fsv_dir("issue1368_record_vector_lens");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x68; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_368_000),
    )
    .unwrap();

    let fields = vector_fields();
    let input = sample_record(3.0, 4).to_input().unwrap();
    let lens = RecordVectorLens::new("combat_record_vector", fields.clone()).unwrap();
    assert_eq!(lens.fields(), fields.as_slice());
    let contract = lens.contract().clone();
    let mut registry = Registry::new();
    let lens_id = registry.register_frozen(lens, contract).unwrap();
    let vector = registry.measure(lens_id, &input).unwrap();
    assert_dense(&vector, &[0.6, 0.8]);
    let second = registry.measure(lens_id, &input).unwrap();
    assert_eq!(vector, second);

    let materialized = materialize_panel_template(&record_vector_panel(), 1_368_010).unwrap();
    assert_eq!(materialized.registered_lenses_added, 1);
    assert_eq!(materialized.panel.slots[0].shape, SlotShape::Dense(2));
    let panel_lens_id = materialized.panel.slots[0].lens_id;
    let panel_vector = materialized
        .registry
        .measure(panel_lens_id, &input)
        .unwrap();
    assert_eq!(panel_vector, vector);

    let before = counts(&vault);
    let cx_id = vault.cx_id_for_input(&input.bytes, PANEL_VERSION);
    let cx_id_again = vault.cx_id_for_input(&input.bytes, PANEL_VERSION);
    assert_eq!(cx_id, cx_id_again);
    let mut metadata = structured_metadata(&input).unwrap();
    metadata.insert("schema.catalog_issue".to_string(), "1368".to_string());
    metadata.insert(
        "record_vector.fields".to_string(),
        "attack,armor".to_string(),
    );
    let stored_id = vault
        .put(calyx_core::Constellation {
            cx_id,
            vault_id,
            panel_version: PANEL_VERSION,
            created_at: 1_368_001,
            input_ref: structured_input_ref(&input).unwrap(),
            modality: Modality::Structured,
            slots: BTreeMap::from([(SlotId::new(0), vector)]),
            scalars: BTreeMap::new(),
            metadata,
            anchors: Vec::new(),
            provenance: LedgerRef {
                seq: 0,
                hash: [0; 32],
            },
            flags: CxFlags::default(),
        })
        .unwrap();
    vault.flush().unwrap();
    let after = counts(&vault);
    assert_eq!(after, (before.0 + 1, before.1 + 1));

    let key = base_key(stored_id);
    let base_row = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &key)
        .unwrap()
        .expect("record vector Base CF row");
    let decoded = encode::decode_constellation_base(&base_row).unwrap();
    assert_eq!(decoded.cx_id, cx_id);
    let slot_row = vault
        .read_cf_at(
            vault.latest_seq(),
            ColumnFamily::slot(SlotId::new(0)),
            &slot_key(cx_id),
        )
        .unwrap()
        .expect("record vector Slot CF row");
    let slot_vector = encode::decode_slot_vector(&slot_row).unwrap();
    assert_dense(&slot_vector, &[0.6, 0.8]);

    let edge_before = counts(&vault);
    let edges = edge_cases();
    assert_eq!(counts(&vault), edge_before);
    let report = json!({
        "issue": 1368,
        "source_of_truth": "Aster durable vault Base CF, Slot CF, and Ledger CF; registered calyx-registry record vector lens",
        "vault_dir": dir.display().to_string(),
        "registered_lens_id": lens_id.to_string(),
        "panel_materialized_lens_id": panel_lens_id.to_string(),
        "fields_actual": fields.iter().map(|field| field.field.as_str()).collect::<Vec<_>>(),
        "fields_expected": ["attack", "armor"],
        "base_rows_actual": after.0,
        "base_rows_expected": before.0 + 1,
        "ledger_rows_actual": after.1,
        "ledger_rows_expected": before.1 + 1,
        "cx_id_first": cx_id.to_string(),
        "cx_id_second": cx_id_again.to_string(),
        "slot_values_actual": dense_values(&slot_vector),
        "slot_values_expected": [0.6, 0.8],
        "base_cf_key_hex": hex(&key),
        "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
        "slot_cf_value_blake3": hex(blake3::hash(&slot_row).as_bytes()),
        "edges": edges,
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

fn record_vector_panel() -> PanelTemplate {
    PanelTemplate {
        name: "issue1368-record-vector-panel".to_string(),
        slots: vec![PanelSlotSpec::content(
            "combat_record_vector",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::RecordVector {
                    fields: vector_fields(),
                },
            },
            SlotShape::Dense(2),
            Modality::Structured,
        )],
    }
}

fn vector_fields() -> Vec<RecordVectorField> {
    vec![
        RecordVectorField {
            field: "attack".to_string(),
            offset: 0.0,
            scale: 1.0,
        },
        RecordVectorField {
            field: "armor".to_string(),
            offset: 0.0,
            scale: 1.0,
        },
    ]
}

fn edge_cases() -> Vec<serde_json::Value> {
    let missing = RecordVectorLens::new("missing_armor", vector_fields())
        .unwrap()
        .measure(&missing_record().to_input().unwrap())
        .unwrap_err();
    let bad_type = RecordVectorLens::new("bad_type", vector_fields())
        .unwrap()
        .measure(&bad_type_record().to_input().unwrap())
        .unwrap_err();
    let zero_vector = RecordVectorLens::new("zero_vector", vector_fields())
        .unwrap()
        .measure(&sample_record(0.0, 0).to_input().unwrap())
        .unwrap_err();
    let non_finite_scale = RecordVectorLens::new(
        "non_finite_scale",
        [RecordVectorField {
            field: "attack".to_string(),
            offset: 0.0,
            scale: f64::INFINITY,
        }],
    )
    .unwrap_err();
    let duplicate_fields = RecordVectorLens::new(
        "duplicate_fields",
        [
            RecordVectorField {
                field: "attack".to_string(),
                offset: 0.0,
                scale: 1.0,
            },
            RecordVectorField {
                field: "attack".to_string(),
                offset: 0.0,
                scale: 1.0,
            },
        ],
    )
    .unwrap_err();
    let empty_fields =
        RecordVectorLens::new("empty_fields", Vec::<RecordVectorField>::new()).unwrap_err();
    assert_eq!(missing.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(bad_type.code, CALYX_RECORD_SCHEMA_VIOLATION);
    vec![
        edge("missing_field", &missing),
        edge("bad_value_type", &bad_type),
        edge("zero_vector", &zero_vector),
        edge("non_finite_scale", &non_finite_scale),
        edge("duplicate_fields", &duplicate_fields),
        edge("empty_fields", &empty_fields),
    ]
}

fn edge(name: &str, error: &calyx_core::CalyxError) -> serde_json::Value {
    json!({"name": name, "actual_code": error.code, "message": error.message})
}

fn sample_record(attack: f64, armor: u64) -> StructuredRecord {
    StructuredRecord::new(
        "engine.unit",
        BTreeMap::from([
            ("attack".to_string(), StructuredValue::F64(attack)),
            ("armor".to_string(), StructuredValue::U64(armor)),
            (
                "name".to_string(),
                StructuredValue::Text("sentinel".to_string()),
            ),
        ]),
    )
    .unwrap()
}

fn missing_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.unit",
        BTreeMap::from([("attack".to_string(), StructuredValue::F64(3.0))]),
    )
    .unwrap()
}

fn bad_type_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.unit",
        BTreeMap::from([
            ("attack".to_string(), StructuredValue::F64(3.0)),
            (
                "armor".to_string(),
                StructuredValue::Text("heavy".to_string()),
            ),
        ]),
    )
    .unwrap()
}

fn assert_dense(vector: &SlotVector, expected: &[f32]) {
    let actual = dense_values(vector);
    assert_eq!(actual.len(), expected.len());
    for (actual, expected) in actual.iter().zip(expected) {
        assert!(
            (actual - expected).abs() <= 1.0e-6,
            "{actual} != {expected}"
        );
    }
}

fn dense_values(vector: &SlotVector) -> Vec<f32> {
    match vector {
        SlotVector::Dense { dim, data } if *dim as usize == data.len() => data.clone(),
        other => panic!("expected dense vector, got {other:?}"),
    }
}

fn counts(vault: &AsterVault<FixedClock>) -> (usize, usize) {
    let snapshot = vault.latest_seq();
    (
        vault
            .scan_cf_at(snapshot, ColumnFamily::Base)
            .unwrap()
            .len(),
        vault
            .scan_cf_at(snapshot, ColumnFamily::Ledger)
            .unwrap()
            .len(),
    )
}

fn fsv_dir(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "calyx-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
