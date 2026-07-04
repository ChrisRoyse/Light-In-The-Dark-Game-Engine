use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, Constellation, CxFlags, FixedClock, LedgerRef, Lens, Modality,
    SlotId, SlotVector, StructuredRecord, StructuredValue, VaultId, VaultStore,
    structured_input_ref, structured_metadata,
};
use calyx_registry::{Registry, ScalarFieldLens, ScalarFieldNormalization};
use serde_json::json;
use ulid::Ulid;

const PANEL_VERSION: u32 = 1_364;
const VAULT_SALT: &[u8] = b"issue-1364-scalar-field-lens";

#[test]
fn issue1364_scalar_field_lenses_persist_deterministic_slots() {
    let dir = fsv_dir("issue1364_scalar_field_lens");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x64; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_364_000),
    )
    .unwrap();

    let input = sample_record(20.0).to_input().unwrap();
    let mut registry = Registry::new();
    let mut lens_rows = Vec::new();
    let specs = scalar_specs();
    let mut slots = BTreeMap::new();
    for (idx, (name, norm, expected)) in specs.into_iter().enumerate() {
        let lens = ScalarFieldLens::new(name, "power", norm).unwrap();
        let contract = lens.contract().clone();
        let lens_id = registry.register_frozen(lens, contract).unwrap();
        let vector = registry.measure(lens_id, &input).unwrap();
        assert_dense1(&vector, expected);
        let again = registry.measure(lens_id, &input).unwrap();
        assert_eq!(vector, again);
        slots.insert(SlotId::new(idx as u16), vector);
        lens_rows.push(json!({
            "slot": idx,
            "lens_id": lens_id.to_string(),
            "expected": expected,
            "actual": dense1(slots.get(&SlotId::new(idx as u16)).unwrap()),
        }));
    }

    let before = counts(&vault);
    let cx_id = vault.cx_id_for_input(&input.bytes, PANEL_VERSION);
    let cx_id_again = vault.cx_id_for_input(&input.bytes, PANEL_VERSION);
    assert_eq!(cx_id, cx_id_again);
    let mut metadata = structured_metadata(&input).unwrap();
    metadata.insert("schema.catalog_issue".to_string(), "1364".to_string());
    metadata.insert("scalar.field".to_string(), "power".to_string());
    let stored_id = vault
        .put(Constellation {
            cx_id,
            vault_id,
            panel_version: PANEL_VERSION,
            created_at: 1_364_001,
            input_ref: structured_input_ref(&input).unwrap(),
            modality: Modality::Structured,
            slots,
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
        .expect("scalar field Base CF row");
    let decoded = encode::decode_constellation_base(&base_row).unwrap();
    assert_eq!(decoded.cx_id, cx_id);
    let actual_slot_values = (0..5)
        .map(|slot| {
            let slot_id = SlotId::new(slot);
            let slot_row = vault
                .read_cf_at(
                    vault.latest_seq(),
                    ColumnFamily::slot(slot_id),
                    &slot_key(cx_id),
                )
                .unwrap()
                .expect("scalar field Slot CF row");
            let vector = encode::decode_slot_vector(&slot_row).unwrap();
            (
                slot,
                dense1(&vector),
                hex(blake3::hash(&slot_row).as_bytes()),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        actual_slot_values
            .iter()
            .map(|(slot, value, _)| (*slot, *value))
            .collect::<Vec<_>>(),
        vec![(0, 20.0), (1, 0.2), (2, 1.0), (3, 21.0_f32.ln()), (4, 0.6)]
    );

    let edge_before = counts(&vault);
    let edges = edge_cases(&registry);
    assert_eq!(counts(&vault), edge_before);
    let report = json!({
        "issue": 1364,
        "source_of_truth": "Aster durable vault Base CF, Slot CF, and Ledger CF; registered calyx-registry lenses",
        "vault_dir": dir.display().to_string(),
        "registered_lenses": lens_rows,
        "registry_lens_count": registry.lens_snapshots().len(),
        "base_rows_actual": after.0,
        "base_rows_expected": before.0 + 1,
        "ledger_rows_actual": after.1,
        "ledger_rows_expected": before.1 + 1,
        "cx_id_first": cx_id.to_string(),
        "cx_id_second": cx_id_again.to_string(),
        "slot_values_actual": actual_slot_values,
        "slot_values_expected": [[0, 20.0], [1, 0.2], [2, 1.0], [3, 21.0_f32.ln()], [4, 0.6]],
        "base_cf_key_hex": hex(&key),
        "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
        "edges": edges,
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

fn scalar_specs() -> Vec<(&'static str, ScalarFieldNormalization, f32)> {
    vec![
        ("power_raw", ScalarFieldNormalization::Raw, 20.0),
        (
            "power_min_max",
            ScalarFieldNormalization::MinMax {
                min: 0.0,
                max: 100.0,
            },
            0.2,
        ),
        (
            "power_z_score",
            ScalarFieldNormalization::ZScore {
                mean: 10.0,
                std_dev: 10.0,
            },
            1.0,
        ),
        (
            "power_log",
            ScalarFieldNormalization::Log {
                offset: 1.0,
                scale: 1.0,
            },
            21.0_f32.ln(),
        ),
        (
            "power_rank_quantile",
            ScalarFieldNormalization::RankQuantile {
                cutpoints: vec![0.0, 10.0, 20.0, 30.0],
            },
            0.6,
        ),
    ]
}

fn edge_cases(registry: &Registry) -> Vec<serde_json::Value> {
    let missing = ScalarFieldLens::raw("missing_power", "missing")
        .unwrap()
        .measure(&sample_record(1.0).to_input().unwrap())
        .unwrap_err();
    let non_numeric = ScalarFieldLens::raw("bad_power", "name")
        .unwrap()
        .measure(&sample_record(1.0).to_input().unwrap())
        .unwrap_err();
    let invalid_minmax = ScalarFieldLens::new(
        "invalid_minmax",
        "power",
        ScalarFieldNormalization::MinMax { min: 1.0, max: 1.0 },
    )
    .unwrap_err();
    let log_error = ScalarFieldLens::new(
        "log_edge",
        "power",
        ScalarFieldNormalization::Log {
            offset: 0.0,
            scale: 1.0,
        },
    )
    .unwrap()
    .measure(&sample_record(-1.0).to_input().unwrap())
    .unwrap_err();
    assert_eq!(missing.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(non_numeric.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(registry.lens_snapshots().len(), 5);
    vec![
        edge("missing_field", &missing),
        edge("non_numeric_field", &non_numeric),
        edge("invalid_minmax", &invalid_minmax),
        edge("log_domain", &log_error),
    ]
}

fn edge(name: &str, error: &calyx_core::CalyxError) -> serde_json::Value {
    json!({"name": name, "actual_code": error.code, "message": error.message})
}

fn sample_record(power: f64) -> StructuredRecord {
    StructuredRecord::new(
        "engine.unit",
        BTreeMap::from([
            (
                "name".to_string(),
                StructuredValue::Text("sentinel".to_string()),
            ),
            ("power".to_string(), StructuredValue::F64(power)),
        ]),
    )
    .unwrap()
}

fn assert_dense1(vector: &SlotVector, expected: f32) {
    let actual = dense1(vector);
    assert!(
        (actual - expected).abs() <= 1.0e-6,
        "{actual} != {expected}"
    );
}

fn dense1(vector: &SlotVector) -> f32 {
    match vector {
        SlotVector::Dense { dim: 1, data } if data.len() == 1 => data[0],
        other => panic!("expected Dense(1), got {other:?}"),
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
