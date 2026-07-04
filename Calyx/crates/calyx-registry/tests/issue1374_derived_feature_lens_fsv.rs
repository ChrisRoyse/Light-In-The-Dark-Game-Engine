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
    AlgorithmicPanelLens, DerivedFeatureFormula, DerivedFeatureLens, DerivedFeatureTerm,
    PanelLensRuntime, PanelSlotSpec, PanelTemplate, Registry, materialize_panel_template,
};
use serde_json::json;
use ulid::Ulid;

const PANEL_VERSION: u32 = 1_374;
const VAULT_SALT: &[u8] = b"issue-1374-derived-feature-lens";

#[test]
fn issue1374_derived_feature_lens_persists_deterministic_slots() {
    let dir = fsv_dir("issue1374_derived_feature_lens");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x74; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_374_000),
    )
    .unwrap();

    let formula = effective_dps_formula();
    let input = sample_record(12.0, 1.5, 3).to_input().unwrap();
    let lens = DerivedFeatureLens::new("effective_dps", formula.clone()).unwrap();
    assert_eq!(lens.formula(), &formula);
    let contract = lens.contract().clone();
    let mut registry = Registry::new();
    let lens_id = registry.register_frozen(lens, contract).unwrap();
    let vector = registry.measure(lens_id, &input).unwrap();
    assert_dense(&vector, &[18.0]);
    let second = registry.measure(lens_id, &input).unwrap();
    assert_eq!(vector, second);

    let materialized = materialize_panel_template(&derived_feature_panel(), 1_374_010).unwrap();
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
    metadata.insert("schema.catalog_issue".to_string(), "1374".to_string());
    metadata.insert(
        "derived_feature.formula".to_string(),
        "effective_dps=damage*attack_speed".to_string(),
    );
    let stored_id = vault
        .put(calyx_core::Constellation {
            cx_id,
            vault_id,
            panel_version: PANEL_VERSION,
            created_at: 1_374_001,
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
        .expect("derived feature Base CF row");
    let decoded = encode::decode_constellation_base(&base_row).unwrap();
    assert_eq!(decoded.cx_id, cx_id);
    let slot_row = vault
        .read_cf_at(
            vault.latest_seq(),
            ColumnFamily::slot(SlotId::new(0)),
            &slot_key(cx_id),
        )
        .unwrap()
        .expect("derived feature Slot CF row");
    let slot_vector = encode::decode_slot_vector(&slot_row).unwrap();
    assert_dense(&slot_vector, &[18.0]);

    let edge_before = counts(&vault);
    let edges = edge_cases();
    assert_eq!(counts(&vault), edge_before);
    let report = json!({
        "issue": 1374,
        "source_of_truth": "Aster durable vault Base CF, Slot CF, and Ledger CF; registered calyx-registry derived feature lens",
        "vault_dir": dir.display().to_string(),
        "registered_lens_id": lens_id.to_string(),
        "panel_materialized_lens_id": panel_lens_id.to_string(),
        "formula": "effective_dps=damage*attack_speed",
        "base_rows_actual": after.0,
        "base_rows_expected": before.0 + 1,
        "ledger_rows_actual": after.1,
        "ledger_rows_expected": before.1 + 1,
        "cx_id_first": cx_id.to_string(),
        "cx_id_second": cx_id_again.to_string(),
        "slot_values_actual": dense_values(&slot_vector),
        "slot_values_expected": [18.0],
        "base_cf_key_hex": hex(&key),
        "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
        "slot_cf_value_blake3": hex(blake3::hash(&slot_row).as_bytes()),
        "edges": edges,
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

fn derived_feature_panel() -> PanelTemplate {
    PanelTemplate {
        name: "issue1374-derived-feature-panel".to_string(),
        slots: vec![PanelSlotSpec::content(
            "effective_dps",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: effective_dps_formula(),
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        )],
    }
}

fn effective_dps_formula() -> DerivedFeatureFormula {
    DerivedFeatureFormula::Product {
        left: "damage".to_string(),
        right: "attack_speed".to_string(),
        scale: 1.0,
        offset: 0.0,
    }
}

fn edge_cases() -> Vec<serde_json::Value> {
    let lens = || DerivedFeatureLens::new("edge_effective_dps", effective_dps_formula()).unwrap();
    let missing = lens()
        .measure(&missing_record().to_input().unwrap())
        .unwrap_err();
    let bad_type = lens()
        .measure(&bad_type_record().to_input().unwrap())
        .unwrap_err();
    let zero_denominator = DerivedFeatureLens::new(
        "edge_ratio",
        DerivedFeatureFormula::Ratio {
            numerator: "damage".to_string(),
            denominator: "cooldown".to_string(),
            scale: 1.0,
            offset: 0.0,
        },
    )
    .unwrap()
    .measure(&sample_record(12.0, 1.5, 0).to_input().unwrap())
    .unwrap_err();
    let non_finite_scale = DerivedFeatureLens::new(
        "non_finite_scale",
        DerivedFeatureFormula::Product {
            left: "damage".to_string(),
            right: "attack_speed".to_string(),
            scale: f64::INFINITY,
            offset: 0.0,
        },
    )
    .unwrap_err();
    let empty_sum = DerivedFeatureLens::new(
        "empty_sum",
        DerivedFeatureFormula::Sum {
            fields: Vec::new(),
            scale: 1.0,
            offset: 0.0,
        },
    )
    .unwrap_err();
    let duplicate_linear = DerivedFeatureLens::new(
        "duplicate_linear",
        DerivedFeatureFormula::Linear {
            terms: vec![
                DerivedFeatureTerm {
                    field: "damage".to_string(),
                    coefficient: 1.0,
                },
                DerivedFeatureTerm {
                    field: "damage".to_string(),
                    coefficient: 0.5,
                },
            ],
            intercept: 0.0,
        },
    )
    .unwrap_err();
    assert_eq!(missing.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(bad_type.code, CALYX_RECORD_SCHEMA_VIOLATION);
    vec![
        edge("missing_field", &missing),
        edge("bad_value_type", &bad_type),
        edge("zero_denominator", &zero_denominator),
        edge("non_finite_scale", &non_finite_scale),
        edge("empty_sum", &empty_sum),
        edge("duplicate_linear_field", &duplicate_linear),
    ]
}

fn edge(name: &str, error: &calyx_core::CalyxError) -> serde_json::Value {
    json!({"name": name, "actual_code": error.code, "message": error.message})
}

fn sample_record(damage: f64, attack_speed: f64, cooldown: u64) -> StructuredRecord {
    StructuredRecord::new(
        "engine.unit",
        BTreeMap::from([
            ("damage".to_string(), StructuredValue::F64(damage)),
            (
                "attack_speed".to_string(),
                StructuredValue::F64(attack_speed),
            ),
            ("cooldown".to_string(), StructuredValue::U64(cooldown)),
        ]),
    )
    .unwrap()
}

fn missing_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.unit",
        BTreeMap::from([("damage".to_string(), StructuredValue::F64(12.0))]),
    )
    .unwrap()
}

fn bad_type_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.unit",
        BTreeMap::from([
            ("damage".to_string(), StructuredValue::F64(12.0)),
            (
                "attack_speed".to_string(),
                StructuredValue::Text("fast".to_string()),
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
