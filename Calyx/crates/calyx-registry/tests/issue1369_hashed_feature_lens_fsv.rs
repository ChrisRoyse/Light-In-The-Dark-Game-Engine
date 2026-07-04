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
    AlgorithmicPanelLens, HashedFeatureLens, PanelLensRuntime, PanelSlotSpec, PanelTemplate,
    Registry, materialize_panel_template,
};
use serde_json::json;
use ulid::Ulid;

const PANEL_VERSION: u32 = 1_369;
const VAULT_SALT: &[u8] = b"issue-1369-hashed-feature-lens";
const FEATURE_VALUE: &str = "item:ember-blade:0001";
const FEATURE_FIELD: &str = "item_id";
const HASH_SALT: &str = "issue-1369-fsv";
const HASH_DIM: u32 = 8;

#[test]
fn issue1369_hashed_feature_lens_persists_deterministic_slots() {
    let dir = fsv_dir("issue1369_hashed_feature_lens");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x69; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_369_000),
    )
    .unwrap();

    let input = sample_record(FEATURE_VALUE).to_input().unwrap();
    let lens = HashedFeatureLens::new("item_id_hash", FEATURE_FIELD, HASH_DIM, HASH_SALT).unwrap();
    assert_eq!(lens.field(), FEATURE_FIELD);
    assert_eq!(lens.dim(), HASH_DIM);
    assert_eq!(lens.salt(), HASH_SALT);
    let (bucket, sign) = lens.bucket_and_sign(FEATURE_VALUE);
    let expected = expected_dense(bucket, sign, HASH_DIM);
    let contract = lens.contract().clone();
    let mut registry = Registry::new();
    let lens_id = registry.register_frozen(lens, contract).unwrap();
    let vector = registry.measure(lens_id, &input).unwrap();
    assert_dense(&vector, &expected);
    let second = registry.measure(lens_id, &input).unwrap();
    assert_eq!(vector, second);

    let materialized = materialize_panel_template(&hashed_feature_panel(), 1_369_010).unwrap();
    assert_eq!(materialized.registered_lenses_added, 1);
    assert_eq!(
        materialized.panel.slots[0].shape,
        SlotShape::Dense(HASH_DIM)
    );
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
    metadata.insert("schema.catalog_issue".to_string(), "1369".to_string());
    metadata.insert(
        "hashed_feature.field".to_string(),
        FEATURE_FIELD.to_string(),
    );
    metadata.insert("hashed_feature.dim".to_string(), HASH_DIM.to_string());
    let stored_id = vault
        .put(calyx_core::Constellation {
            cx_id,
            vault_id,
            panel_version: PANEL_VERSION,
            created_at: 1_369_001,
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
        .expect("hashed feature Base CF row");
    let decoded = encode::decode_constellation_base(&base_row).unwrap();
    assert_eq!(decoded.cx_id, cx_id);
    let slot_row = vault
        .read_cf_at(
            vault.latest_seq(),
            ColumnFamily::slot(SlotId::new(0)),
            &slot_key(cx_id),
        )
        .unwrap()
        .expect("hashed feature Slot CF row");
    let slot_vector = encode::decode_slot_vector(&slot_row).unwrap();
    assert_dense(&slot_vector, &expected);

    let edge_before = counts(&vault);
    let edges = edge_cases();
    assert_eq!(counts(&vault), edge_before);
    let report = json!({
        "issue": 1369,
        "source_of_truth": "Aster durable vault Base CF, Slot CF, and Ledger CF; registered calyx-registry hashed feature lens",
        "vault_dir": dir.display().to_string(),
        "registered_lens_id": lens_id.to_string(),
        "panel_materialized_lens_id": panel_lens_id.to_string(),
        "field_actual": FEATURE_FIELD,
        "field_expected": FEATURE_FIELD,
        "hash_dim": HASH_DIM,
        "hash_salt": HASH_SALT,
        "feature_value": FEATURE_VALUE,
        "bucket_actual": bucket,
        "sign_actual": sign,
        "collision_bound": format!("single feature maps to exactly one of {HASH_DIM} signed buckets"),
        "base_rows_actual": after.0,
        "base_rows_expected": before.0 + 1,
        "ledger_rows_actual": after.1,
        "ledger_rows_expected": before.1 + 1,
        "cx_id_first": cx_id.to_string(),
        "cx_id_second": cx_id_again.to_string(),
        "slot_values_actual": dense_values(&slot_vector),
        "slot_values_expected": expected,
        "base_cf_key_hex": hex(&key),
        "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
        "slot_cf_value_blake3": hex(blake3::hash(&slot_row).as_bytes()),
        "edges": edges,
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

fn hashed_feature_panel() -> PanelTemplate {
    PanelTemplate {
        name: "issue1369-hashed-feature-panel".to_string(),
        slots: vec![PanelSlotSpec::content(
            "item_id_hash",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::HashedFeature {
                    field: FEATURE_FIELD.to_string(),
                    dim: HASH_DIM,
                    salt: HASH_SALT.to_string(),
                },
            },
            SlotShape::Dense(HASH_DIM),
            Modality::Structured,
        )],
    }
}

fn edge_cases() -> Vec<serde_json::Value> {
    let missing = HashedFeatureLens::new("missing_item", FEATURE_FIELD, HASH_DIM, HASH_SALT)
        .unwrap()
        .measure(&missing_record().to_input().unwrap())
        .unwrap_err();
    let bad_type = HashedFeatureLens::new("bad_type", "weight", HASH_DIM, HASH_SALT)
        .unwrap()
        .measure(&numeric_record().to_input().unwrap())
        .unwrap_err();
    let empty_value = HashedFeatureLens::new("empty_value", FEATURE_FIELD, HASH_DIM, HASH_SALT)
        .unwrap()
        .measure(&sample_record(" ").to_input().unwrap())
        .unwrap_err();
    let zero_dim = HashedFeatureLens::new("zero_dim", FEATURE_FIELD, 0, HASH_SALT).unwrap_err();
    let empty_field = HashedFeatureLens::new("empty_field", "", HASH_DIM, HASH_SALT).unwrap_err();
    assert_eq!(missing.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(bad_type.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(empty_value.code, CALYX_RECORD_SCHEMA_VIOLATION);
    vec![
        edge("missing_field", &missing),
        edge("bad_value_type", &bad_type),
        edge("empty_value", &empty_value),
        edge("zero_dim", &zero_dim),
        edge("empty_field", &empty_field),
    ]
}

fn edge(name: &str, error: &calyx_core::CalyxError) -> serde_json::Value {
    json!({"name": name, "actual_code": error.code, "message": error.message})
}

fn sample_record(item_id: &str) -> StructuredRecord {
    StructuredRecord::new(
        "engine.item",
        BTreeMap::from([
            (
                FEATURE_FIELD.to_string(),
                StructuredValue::Text(item_id.to_string()),
            ),
            (
                "name".to_string(),
                StructuredValue::Text("ember blade".to_string()),
            ),
        ]),
    )
    .unwrap()
}

fn missing_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.item",
        BTreeMap::from([(
            "name".to_string(),
            StructuredValue::Text("ember blade".to_string()),
        )]),
    )
    .unwrap()
}

fn numeric_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.item",
        BTreeMap::from([("weight".to_string(), StructuredValue::F64(12.0))]),
    )
    .unwrap()
}

fn expected_dense(bucket: usize, sign: f32, dim: u32) -> Vec<f32> {
    let mut out = vec![0.0; dim as usize];
    out[bucket] = sign;
    out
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
