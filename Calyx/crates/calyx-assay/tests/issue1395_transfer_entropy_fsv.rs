use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_assay::{
    AssayStore, AssaySubject, EstimatorKind, StructuredTransferEntropyConfig,
    StructuredTransferEntropyPair, TransferEntropyConfig, materialize_structured_transfer_entropy,
};
use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::dedup::EpochSecs;
use calyx_aster::recurrence::FREQUENCY_SCALAR;
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    Constellation, CxFlags, CxId, FixedClock, InputRef, LedgerRef, Modality, VaultId, VaultStore,
};
use calyx_loom::{OccurrenceContext, SeriesStore};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_395;
const CREATED_AT: u64 = 1_395_000;
const SPAWN: u8 = 1;
const DEATH: u8 = 2;
const REWARD: u8 = 3;
const LAG: usize = 2;
const SAMPLE_COUNT: usize = 160;

#[test]
fn issue1395_structured_transfer_entropy_fsv() {
    let root = fsv_root();
    reset_issue1395_path(&root);
    fs::create_dir_all(&root).expect("create issue1395 fsv root");

    let happy = happy_path(&root.join("happy"));
    let empty_pairs = edge_empty_pairs_preserves_state(&root.join("edge-empty-pairs"));
    let self_pair = edge_self_pair_preserves_state(&root.join("edge-self-pair"));
    let empty_series = edge_empty_series_preserves_state(&root.join("edge-empty-series"));
    let too_many_bins = edge_too_many_bins_preserves_state(&root.join("edge-too-many-bins"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Aster Recurrence CF rows feed transfer entropy; Aster Assay CF TemporalPair row and Ledger CF row are reloaded and decoded after commit",
        "happy": happy,
        "edges": {
            "empty_pairs_preserves_state": empty_pairs,
            "self_pair_preserves_state": self_pair,
            "empty_series_preserves_state": empty_series,
            "too_many_bins_preserves_state": too_many_bins,
        },
    });
    let readback_path = root.join("issue1395-transfer-entropy-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize issue1395 readback"),
    )
    .expect("write issue1395 readback");

    println!("ISSUE1395_FSV_ROOT={}", root.display());
    println!("ISSUE1395_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    assert_eq!(readback["happy"]["after"]["assay_rows"], 1);
    assert_eq!(
        readback["happy"]["after"]["ledger_rows"],
        readback["happy"]["before"]["ledger_rows"].as_u64().unwrap() + 1
    );
    assert_eq!(readback["happy"]["run"]["persisted_rows"], 1);
    assert_eq!(
        readback["happy"]["run"]["rows"][0]["result"]["dominant_direction"],
        "A_to_B"
    );
    assert!(
        readback["happy"]["run"]["rows"][0]["result"]["t_a_to_b"]
            .as_f64()
            .unwrap()
            > readback["happy"]["run"]["rows"][0]["result"]["t_b_to_a"]
                .as_f64()
                .unwrap()
    );
    assert_eq!(
        readback["happy"]["assay_row"]["decoded"]["estimate"]["estimator"],
        "transfer_entropy"
    );
    assert_eq!(
        readback["happy"]["assay_row"]["decoded"]["subject"]["temporal_pair"]["a"],
        cx(SPAWN).to_string()
    );
    assert_eq!(readback["happy"]["te_payload_matches_run"], true);
    assert_edge_preserved(
        &readback["edges"]["empty_pairs_preserves_state"],
        "CALYX_TE_INVALID_CONFIG",
    );
    assert_edge_preserved(
        &readback["edges"]["self_pair_preserves_state"],
        "CALYX_TE_INVALID_CONFIG",
    );
    assert_edge_preserved(
        &readback["edges"]["empty_series_preserves_state"],
        "CALYX_ASSAY_INSUFFICIENT_SAMPLES",
    );
    assert_edge_preserved(
        &readback["edges"]["too_many_bins_preserves_state"],
        "CALYX_TE_INVALID_CONFIG",
    );
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault = prepared_vault(root);
    let before = aggregate_state(&vault);
    let run = materialize_structured_transfer_entropy(
        &vault,
        &[pair("spawn_to_death", SPAWN, DEATH)],
        config(),
    )
    .expect("materialize transfer entropy");
    let after = aggregate_state(&vault);
    let loaded = AssayStore::load_from_vault(&vault).expect("load assay rows");
    let subject = AssaySubject::TemporalPair {
        a: cx(SPAWN),
        b: cx(DEATH),
    };
    let row = loaded
        .get(&run.cache_key, &subject)
        .expect("loaded TE row")
        .clone();
    let raw_row = raw_assay_row(&vault, run.te_write_seq, &row);
    let payload_result: calyx_assay::TEResult =
        serde_json::from_value(row.payload.as_ref().unwrap()["transfer_entropy"].clone()).unwrap();
    let recurrence_proof = recurrence_proof(&vault, &[cx(SPAWN), cx(DEATH), cx(REWARD)]);

    json!({
        "before": before,
        "after": after,
        "run": run,
        "assay_row": raw_row,
        "te_payload_matches_run": payload_result == run.rows[0].result,
        "recurrence_proof": recurrence_proof,
    })
}

fn edge_empty_pairs_preserves_state(root: &Path) -> serde_json::Value {
    let vault = prepared_vault(root);
    let before = aggregate_state(&vault);
    let error = materialize_structured_transfer_entropy(&vault, &[], config()).unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_self_pair_preserves_state(root: &Path) -> serde_json::Value {
    let vault = prepared_vault(root);
    let before = aggregate_state(&vault);
    let error = materialize_structured_transfer_entropy(
        &vault,
        &[pair("self_pair", SPAWN, SPAWN)],
        config(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_empty_series_preserves_state(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    put_base(&vault, cx(SPAWN), 0.0);
    put_base(&vault, cx(DEATH), 0.0);
    vault.flush().unwrap();
    let before = aggregate_state(&vault);
    let error = materialize_structured_transfer_entropy(
        &vault,
        &[pair("empty_series", SPAWN, DEATH)],
        config(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_too_many_bins_preserves_state(root: &Path) -> serde_json::Value {
    let vault = prepared_vault(root);
    let before = aggregate_state(&vault);
    let mut bad_config = config();
    bad_config.max_bins = 4;
    let error = materialize_structured_transfer_entropy(
        &vault,
        &[pair("too_many_bins", SPAWN, DEATH)],
        bad_config,
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn prepared_vault(root: &Path) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    put_base(&vault, cx(SPAWN), 0.0);
    put_base(&vault, cx(DEATH), 0.0);
    put_base(&vault, cx(REWARD), 0.0);
    let mut spawn = Vec::new();
    let mut death = Vec::new();
    let mut reward = Vec::new();
    for t in 0..SAMPLE_COUNT {
        let value = event_value(t as u64, 31);
        spawn.push((t as i64, value));
        let death_value = if t >= LAG {
            event_value((t - LAG) as u64, 31)
        } else {
            event_value(t as u64, 73)
        };
        death.push((t as i64, death_value));
        reward.push((t as i64, event_value(t as u64, 91)));
    }
    append_values(&vault, cx(SPAWN), &spawn);
    append_values(&vault, cx(DEATH), &death);
    append_values(&vault, cx(REWARD), &reward);
    vault.flush().unwrap();
    vault
}

fn config() -> StructuredTransferEntropyConfig {
    StructuredTransferEntropyConfig {
        corpus_shard: "issue1395-game-event-causality".to_string(),
        panel_version: 1_395,
        lag_bins: LAG,
        bin_secs: 1,
        max_bins: 512,
        te: TransferEntropyConfig {
            bootstrap_resamples: 1,
            ..TransferEntropyConfig::default()
        },
    }
}

fn append_values(vault: &AsterVault<FixedClock>, cx_id: CxId, values: &[(i64, f32)]) {
    let store = SeriesStore::new(vault);
    for (time, value) in values {
        store
            .append_occurrence(
                cx_id,
                EpochSecs(*time),
                OccurrenceContext::new(format!("v={value:.6}").into_bytes()).unwrap(),
            )
            .unwrap();
    }
}

fn put_base(vault: &AsterVault<FixedClock>, cx_id: CxId, frequency: f64) {
    let mut cx = Constellation {
        cx_id,
        vault_id: vault_id(),
        panel_version: 1_395,
        created_at: CREATED_AT,
        input_ref: InputRef {
            hash: [cx_id.to_bytes()[0]; 32],
            pointer: None,
            redacted: false,
        },
        modality: Modality::Structured,
        slots: BTreeMap::new(),
        scalars: BTreeMap::new(),
        metadata: BTreeMap::from([(
            "structured.entity_type".to_string(),
            "gameplay.event".to_string(),
        )]),
        anchors: Vec::new(),
        provenance: LedgerRef {
            seq: 0,
            hash: [0; 32],
        },
        flags: CxFlags::default(),
    };
    cx.scalars.insert(FREQUENCY_SCALAR.to_string(), frequency);
    vault.put(cx).unwrap();
}

fn recurrence_proof(vault: &AsterVault<FixedClock>, ids: &[CxId]) -> Vec<serde_json::Value> {
    ids.iter()
        .map(|id| {
            let base = vault
                .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &base_key(*id))
                .unwrap()
                .expect("base row");
            let decoded = encode::decode_constellation_base(&base).unwrap();
            let series = calyx_aster::recurrence::read_series(vault, *id).unwrap();
            json!({
                "cx_id": id.to_string(),
                "base_blake3": blake3::hash(&base).to_hex().to_string(),
                "frequency_scalar": decoded.scalars.get(FREQUENCY_SCALAR),
                "occurrence_count": series.occurrences.len(),
                "cadence_secs": series.cadence_secs,
            })
        })
        .collect()
}

fn raw_assay_row(
    vault: &AsterVault<FixedClock>,
    snapshot: u64,
    expected: &calyx_assay::AssayRow,
) -> serde_json::Value {
    let rows = vault.scan_cf_at(snapshot, ColumnFamily::Assay).unwrap();
    let (key, value) = rows
        .into_iter()
        .find(|(_, value)| {
            serde_json::from_slice::<calyx_assay::AssayRow>(value).is_ok_and(|row| row == *expected)
        })
        .expect("raw assay row");
    let decoded: serde_json::Value = serde_json::from_slice(&value).unwrap();
    assert_eq!(expected.estimate.estimator, EstimatorKind::TransferEntropy);
    json!({
        "key_blake3": blake3::hash(&key).to_hex().to_string(),
        "value_blake3": blake3::hash(&value).to_hex().to_string(),
        "value_len": value.len(),
        "decoded": decoded,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
struct AggregateState {
    base_rows: usize,
    recurrence_rows: usize,
    assay_rows: usize,
    ledger_rows: usize,
}

fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: scan_count(vault, snapshot, ColumnFamily::Base),
        recurrence_rows: scan_count(vault, snapshot, ColumnFamily::Recurrence),
        assay_rows: scan_count(vault, snapshot, ColumnFamily::Assay),
        ledger_rows: scan_count(vault, snapshot, ColumnFamily::Ledger),
    }
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn edge_json(
    before: AggregateState,
    after: AggregateState,
    error: calyx_core::CalyxError,
) -> serde_json::Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code,
        "error_message": error.message,
        "error_remediation": error.remediation,
    })
}

fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

fn create_vault(root: &Path) -> AsterVault<FixedClock> {
    reset_issue1395_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable_with_clock(
        &root.join("vault"),
        vault_id(),
        b"issue1395-transfer-entropy".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1395 vault")
}

fn pair(label: &'static str, a: u8, b: u8) -> StructuredTransferEntropyPair {
    StructuredTransferEntropyPair {
        label: label.to_string(),
        cx_a: cx(a),
        cx_b: cx(b),
    }
}

fn event_value(t: u64, salt: u64) -> f32 {
    let mut x = t
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(salt.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    let bucket = ((x ^ (x >> 31)) & 0xffff) as f32 / 65_535.0;
    0.2 + 0.6 * bucket
}

fn cx(seed: u8) -> CxId {
    CxId::from_bytes([seed; 16])
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1395_transfer_entropy").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn reset_issue1395_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1395_transfer_entropy")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1395 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!(
            "failed to reset issue1395 fsv path {}: {error}",
            path.display()
        ),
    }
}
