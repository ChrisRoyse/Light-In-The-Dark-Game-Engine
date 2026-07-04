use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CxFlags, FixedClock, LedgerRef, Modality, SlotShape, SlotVector,
    StructuredRecord, StructuredValue, VaultId, VaultStore, structured_input_ref,
    structured_metadata,
};
use calyx_registry::{
    AlgorithmicPanelLens, LensCountMaximizerConfig, PanelLensRuntime, PanelSlotSpec, PanelTemplate,
    ProfileProbe, maximize_structured_lens_count,
};
use serde_json::json;
use ulid::Ulid;

const PANEL_VERSION: u32 = 1_376;
const VAULT_SALT: &[u8] = b"issue-1376-lens-count-maximizer";
const PATTERNS: [&str; 10] = [
    "000001", "000010", "000011", "000100", "000101", "000110", "000111", "001000", "001001",
    "001010",
];

#[test]
fn issue1376_lens_count_maximizer_persists_dda_reported_slots() {
    let dir = fsv_dir("issue1376_lens_count_maximizer");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x76; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_376_000),
    )
    .unwrap();

    let template = diverse_boolean_panel();
    let probes = profile_probes();
    let output = maximize_structured_lens_count(
        &template,
        &probes,
        1_376_010,
        LensCountMaximizerConfig::default(),
    )
    .unwrap();
    let report = output.report;
    assert_eq!(report.candidate_lenses, 10);
    assert_eq!(report.admitted_lenses, 10);
    assert_eq!(report.pruned_lenses, 0);
    assert_eq!(report.cross_term_upper_bound, 45);
    assert_eq!(report.dda_signals_per_input, 56);
    assert_eq!(report.dda_signals_for_probe_count, 336);
    assert!(report.max_pairwise_corr <= 0.6);
    assert!(report.n_eff.is_finite());
    assert!(report.n_eff > 0.0);
    assert!(report.candidates.iter().all(|candidate| candidate.admitted));

    let input = sample_record(0).to_input().unwrap();
    let mut slots = BTreeMap::new();
    for candidate in &report.candidates {
        let vector = output
            .materialized
            .registry
            .measure(candidate.lens_id, &input)
            .unwrap();
        assert_dense(&vector, &[0.0]);
        slots.insert(candidate.slot_id, vector);
    }

    let before = counts(&vault);
    let cx_id = vault.cx_id_for_input(&input.bytes, PANEL_VERSION);
    let cx_id_again = vault.cx_id_for_input(&input.bytes, PANEL_VERSION);
    assert_eq!(cx_id, cx_id_again);
    let mut metadata = structured_metadata(&input).unwrap();
    metadata.insert("schema.catalog_issue".to_string(), "1376".to_string());
    metadata.insert(
        "lens_count.admitted".to_string(),
        report.admitted_lenses.to_string(),
    );
    metadata.insert(
        "lens_count.dda_signals_per_input".to_string(),
        report.dda_signals_per_input.to_string(),
    );
    metadata.insert(
        "lens_count.n_eff".to_string(),
        format!("{:.6}", report.n_eff),
    );
    let stored_id = vault
        .put(calyx_core::Constellation {
            cx_id,
            vault_id,
            panel_version: PANEL_VERSION,
            created_at: 1_376_001,
            input_ref: structured_input_ref(&input).unwrap(),
            modality: Modality::Structured,
            slots,
            scalars: BTreeMap::from([
                (
                    "lens_count.admitted".to_string(),
                    report.admitted_lenses as f64,
                ),
                (
                    "lens_count.dda_signals_per_input".to_string(),
                    report.dda_signals_per_input as f64,
                ),
                ("lens_count.n_eff".to_string(), report.n_eff as f64),
            ]),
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
        .expect("lens-count Base CF row");
    let decoded = encode::decode_constellation_base(&base_row).unwrap();
    assert_eq!(decoded.cx_id, cx_id);
    assert_eq!(
        decoded
            .metadata
            .get("lens_count.admitted")
            .map(String::as_str),
        Some("10")
    );
    assert_eq!(
        decoded
            .metadata
            .get("lens_count.dda_signals_per_input")
            .map(String::as_str),
        Some("56")
    );

    let mut slot_hashes = Vec::new();
    for candidate in &report.candidates {
        let slot_row = vault
            .read_cf_at(
                vault.latest_seq(),
                ColumnFamily::slot(candidate.slot_id),
                &slot_key(cx_id),
            )
            .unwrap()
            .expect("lens-count Slot CF row");
        let slot_vector = encode::decode_slot_vector(&slot_row).unwrap();
        assert_dense(&slot_vector, &[0.0]);
        slot_hashes.push(json!({
            "slot_id": candidate.slot_id.get(),
            "slot_name": candidate.slot_name,
            "slot_cf_value_blake3": hex(blake3::hash(&slot_row).as_bytes()),
        }));
    }

    let edge_before = counts(&vault);
    let edges = edge_cases();
    assert_eq!(counts(&vault), edge_before);
    let report_json = json!({
        "issue": 1376,
        "source_of_truth": "Aster durable vault Base CF, Slot CFs, and Ledger CF; calyx-registry lens-count maximizer over materialized structured panel",
        "vault_dir": dir.display().to_string(),
        "candidate_lenses": report.candidate_lenses,
        "admitted_lenses": report.admitted_lenses,
        "pruned_lenses": report.pruned_lenses,
        "cross_term_upper_bound": report.cross_term_upper_bound,
        "dda_signals_per_input": report.dda_signals_per_input,
        "dda_signals_for_probe_count": report.dda_signals_for_probe_count,
        "max_pairwise_corr": report.max_pairwise_corr,
        "n_eff": report.n_eff,
        "n_eff_trace": report.n_eff_trace,
        "n_eff_frobenius_sq": report.n_eff_frobenius_sq,
        "base_rows_actual": after.0,
        "base_rows_expected": before.0 + 1,
        "ledger_rows_actual": after.1,
        "ledger_rows_expected": before.1 + 1,
        "cx_id_first": cx_id.to_string(),
        "cx_id_second": cx_id_again.to_string(),
        "base_cf_key_hex": hex(&key),
        "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
        "slot_hashes": slot_hashes,
        "edges": edges,
    });
    println!("{}", serde_json::to_string_pretty(&report_json).unwrap());
}

fn diverse_boolean_panel() -> PanelTemplate {
    PanelTemplate {
        name: "issue1376-lens-count-panel".to_string(),
        slots: (0..PATTERNS.len())
            .map(|idx| {
                PanelSlotSpec::content(
                    format!("flag_{idx}_boolean"),
                    PanelLensRuntime::Algorithmic {
                        lens: AlgorithmicPanelLens::Boolean {
                            field: format!("flag_{idx}"),
                        },
                    },
                    SlotShape::Dense(1),
                    Modality::Structured,
                )
            })
            .collect(),
    }
}

fn duplicate_boolean_panel() -> PanelTemplate {
    PanelTemplate {
        name: "issue1376-duplicate-panel".to_string(),
        slots: (0..10)
            .map(|idx| {
                PanelSlotSpec::content(
                    format!("dup_{idx}_boolean"),
                    PanelLensRuntime::Algorithmic {
                        lens: AlgorithmicPanelLens::Boolean {
                            field: "flag_0".to_string(),
                        },
                    },
                    SlotShape::Dense(1),
                    Modality::Structured,
                )
            })
            .collect(),
    }
}

fn profile_probes() -> Vec<ProfileProbe> {
    (0..6)
        .map(|row| ProfileProbe::new(sample_record(row).to_input().unwrap()))
        .collect()
}

fn sample_record(row: usize) -> StructuredRecord {
    let mut fields = BTreeMap::new();
    for (field, pattern) in PATTERNS.iter().enumerate() {
        let value = pattern.as_bytes()[row] == b'1';
        fields.insert(format!("flag_{field}"), StructuredValue::Bool(value));
    }
    StructuredRecord::new("engine.lens_count_probe", fields).unwrap()
}

fn edge_cases() -> Vec<serde_json::Value> {
    let template = diverse_boolean_panel();
    let too_few_probes = expect_maximizer_error(maximize_structured_lens_count(
        &template,
        &profile_probes()[..2],
        1,
        LensCountMaximizerConfig::default(),
    ));
    let duplicate_panel = expect_maximizer_error(maximize_structured_lens_count(
        &duplicate_boolean_panel(),
        &profile_probes(),
        1,
        LensCountMaximizerConfig::default(),
    ));
    let invalid_threshold = expect_maximizer_error(maximize_structured_lens_count(
        &template,
        &profile_probes(),
        1,
        LensCountMaximizerConfig {
            min_diverse_lenses: 10,
            max_pairwise_corr: f32::NAN,
        },
    ));
    let dim_mismatch = expect_maximizer_error(maximize_structured_lens_count(
        &PanelTemplate {
            name: "issue1376-dim-mismatch".to_string(),
            slots: vec![PanelSlotSpec::content(
                "flag_0_wrong_dim",
                PanelLensRuntime::Algorithmic {
                    lens: AlgorithmicPanelLens::Boolean {
                        field: "flag_0".to_string(),
                    },
                },
                SlotShape::Dense(2),
                Modality::Structured,
            )],
        },
        &profile_probes(),
        1,
        LensCountMaximizerConfig::default(),
    ));
    assert_eq!(duplicate_panel.code, CALYX_RECORD_SCHEMA_VIOLATION);
    vec![
        edge("too_few_probes", &too_few_probes),
        edge("duplicate_panel_below_10", &duplicate_panel),
        edge("invalid_threshold", &invalid_threshold),
        edge("dim_mismatch", &dim_mismatch),
    ]
}

fn expect_maximizer_error(
    result: calyx_core::Result<calyx_registry::LensCountMaximizerOutput>,
) -> calyx_core::CalyxError {
    match result {
        Ok(_) => panic!("expected lens-count maximizer error"),
        Err(error) => error,
    }
}

fn edge(name: &str, error: &calyx_core::CalyxError) -> serde_json::Value {
    json!({"name": name, "actual_code": error.code, "message": error.message})
}

fn assert_dense(vector: &SlotVector, expected: &[f32]) {
    match vector {
        SlotVector::Dense { dim, data } if *dim as usize == data.len() => {
            assert_eq!(data.len(), expected.len());
            for (actual, expected) in data.iter().zip(expected) {
                assert!(
                    (actual - expected).abs() <= 1.0e-6,
                    "{actual} != {expected}"
                );
            }
        }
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
