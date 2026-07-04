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
    AlgorithmicPanelLens, OrdinalLens, PanelLensRuntime, PanelSlotSpec, PanelTemplate, Registry,
    materialize_panel_template,
};
use serde_json::json;
use ulid::Ulid;

const PANEL_VERSION: u32 = 1_366;
const VAULT_SALT: &[u8] = b"issue-1366-ordinal-lens";

#[test]
fn issue1366_ordinal_lens_persists_deterministic_slots() {
    let dir = fsv_dir("issue1366_ordinal_lens");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x66; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_366_000),
    )
    .unwrap();

    let levels = vec![
        "common".to_string(),
        "uncommon".to_string(),
        "rare".to_string(),
        "epic".to_string(),
    ];
    let input = sample_record("rare").to_input().unwrap();
    let lens = OrdinalLens::new("rarity_ordinal", "rarity", levels.clone()).unwrap();
    assert_eq!(lens.levels(), levels.as_slice());
    let contract = lens.contract().clone();
    let mut registry = Registry::new();
    let lens_id = registry.register_frozen(lens, contract).unwrap();
    let vector = registry.measure(lens_id, &input).unwrap();
    assert_dense(&vector, &[2.0 / 3.0]);
    let second = registry.measure(lens_id, &input).unwrap();
    assert_eq!(vector, second);

    let materialized = materialize_panel_template(&ordinal_panel(), 1_366_010).unwrap();
    assert_eq!(materialized.registered_lenses_added, 1);
    assert_eq!(materialized.panel.slots[0].shape, SlotShape::Dense(1));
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
    metadata.insert("schema.catalog_issue".to_string(), "1366".to_string());
    metadata.insert("ordinal.field".to_string(), "rarity".to_string());
    let stored_id = vault
        .put(calyx_core::Constellation {
            cx_id,
            vault_id,
            panel_version: PANEL_VERSION,
            created_at: 1_366_001,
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
        .expect("ordinal Base CF row");
    let decoded = encode::decode_constellation_base(&base_row).unwrap();
    assert_eq!(decoded.cx_id, cx_id);
    let slot_row = vault
        .read_cf_at(
            vault.latest_seq(),
            ColumnFamily::slot(SlotId::new(0)),
            &slot_key(cx_id),
        )
        .unwrap()
        .expect("ordinal Slot CF row");
    let slot_vector = encode::decode_slot_vector(&slot_row).unwrap();
    assert_dense(&slot_vector, &[2.0 / 3.0]);

    let edge_before = counts(&vault);
    let edges = edge_cases();
    assert_eq!(counts(&vault), edge_before);
    let report = json!({
        "issue": 1366,
        "source_of_truth": "Aster durable vault Base CF, Slot CF, and Ledger CF; registered calyx-registry ordinal lens",
        "vault_dir": dir.display().to_string(),
        "registered_lens_id": lens_id.to_string(),
        "panel_materialized_lens_id": panel_lens_id.to_string(),
        "levels_actual": levels,
        "levels_expected": ["common", "uncommon", "rare", "epic"],
        "base_rows_actual": after.0,
        "base_rows_expected": before.0 + 1,
        "ledger_rows_actual": after.1,
        "ledger_rows_expected": before.1 + 1,
        "cx_id_first": cx_id.to_string(),
        "cx_id_second": cx_id_again.to_string(),
        "slot_values_actual": dense_values(&slot_vector),
        "slot_values_expected": [2.0 / 3.0],
        "base_cf_key_hex": hex(&key),
        "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
        "slot_cf_value_blake3": hex(blake3::hash(&slot_row).as_bytes()),
        "edges": edges,
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

fn ordinal_panel() -> PanelTemplate {
    PanelTemplate {
        name: "issue1366-ordinal-panel".to_string(),
        slots: vec![PanelSlotSpec::content(
            "rarity_ordinal",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Ordinal {
                    field: "rarity".to_string(),
                    levels: vec![
                        "common".to_string(),
                        "uncommon".to_string(),
                        "rare".to_string(),
                        "epic".to_string(),
                    ],
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        )],
    }
}

fn edge_cases() -> Vec<serde_json::Value> {
    let missing = OrdinalLens::new("missing_rarity", "missing", ["common", "rare"])
        .unwrap()
        .measure(&sample_record("rare").to_input().unwrap())
        .unwrap_err();
    let unknown = OrdinalLens::new("unknown_rarity", "rarity", ["common", "uncommon"])
        .unwrap()
        .measure(&sample_record("rare").to_input().unwrap())
        .unwrap_err();
    let bad_type = OrdinalLens::new("bad_type", "power", ["1", "2"])
        .unwrap()
        .measure(&numeric_record().to_input().unwrap())
        .unwrap_err();
    let duplicate_levels =
        OrdinalLens::new("duplicate_levels", "rarity", ["common", "rare", "common"]).unwrap_err();
    let too_few_levels = OrdinalLens::new("too_few_levels", "rarity", ["common"]).unwrap_err();
    assert_eq!(missing.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(unknown.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(bad_type.code, CALYX_RECORD_SCHEMA_VIOLATION);
    vec![
        edge("missing_field", &missing),
        edge("unknown_level", &unknown),
        edge("bad_value_type", &bad_type),
        edge("duplicate_levels", &duplicate_levels),
        edge("too_few_levels", &too_few_levels),
    ]
}

fn edge(name: &str, error: &calyx_core::CalyxError) -> serde_json::Value {
    json!({"name": name, "actual_code": error.code, "message": error.message})
}

fn sample_record(rarity: &str) -> StructuredRecord {
    StructuredRecord::new(
        "engine.item",
        BTreeMap::from([
            (
                "rarity".to_string(),
                StructuredValue::Text(rarity.to_string()),
            ),
            (
                "name".to_string(),
                StructuredValue::Text("ember blade".to_string()),
            ),
        ]),
    )
    .unwrap()
}

fn numeric_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.item",
        BTreeMap::from([("power".to_string(), StructuredValue::F64(10.0))]),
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
