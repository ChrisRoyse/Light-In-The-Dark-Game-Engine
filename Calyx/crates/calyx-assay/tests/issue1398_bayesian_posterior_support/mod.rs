use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use calyx_assay::{
    AssayStore, BAYES_EVENT_COUNT_SCALAR, BAYES_EXPOSURE_SCALAR, BAYES_FAILURE_COUNT_SCALAR,
    BAYES_SUCCESS_COUNT_SCALAR, Domain, StructuredBayesianPosteriorConfig,
};
use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    AnchorKind, Constellation, CxFlags, CxId, FixedClock, InputRef, LedgerRef, Modality, VaultId,
    VaultStore,
};
use serde::Serialize;
use serde_json::json;

pub const CREATED_AT: u64 = 1_398_000;
pub const PANEL_VERSION: u32 = 1_398;
pub const GOOD_A: u8 = 1;
pub const GOOD_B: u8 = 2;
pub const GOOD_C: u8 = 3;
pub const MISSING: u8 = 4;
pub const ZERO_EXPOSURE: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AggregateState {
    pub base_rows: usize,
    pub assay_rows: usize,
    pub ledger_rows: usize,
}

pub fn prepared_vault(root: &Path) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    put_bayes_row(&vault, GOOD_A, 2.0, 1.0, 3.0, 0.0);
    put_bayes_row(&vault, GOOD_B, 1.0, 2.0, 2.0, 1.0);
    put_bayes_row(&vault, GOOD_C, 0.0, 1.0, 2.0, 0.0);
    vault.flush().unwrap();
    vault
}

pub fn missing_scalar_vault(root: &Path) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    let mut scalars = bayes_scalars(1.0, 1.0, 1.0, 0.0);
    scalars.remove(BAYES_FAILURE_COUNT_SCALAR);
    put_row_with_scalars(&vault, MISSING, scalars);
    vault.flush().unwrap();
    vault
}

pub fn zero_exposure_vault(root: &Path) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    put_bayes_row(&vault, ZERO_EXPOSURE, 1.0, 0.0, 1.0, 0.0);
    vault.flush().unwrap();
    vault
}

pub fn create_vault(root: &Path) -> AsterVault<FixedClock> {
    reset_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable_with_clock(
        root.join("vault"),
        vault_id(),
        b"issue1398-bayesian-posterior".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1398 vault")
}

pub fn config() -> StructuredBayesianPosteriorConfig {
    StructuredBayesianPosteriorConfig {
        corpus_shard: "issue1398-bayesian".to_string(),
        panel_version: PANEL_VERSION,
        max_rows: 64,
        reliability_threshold: 0.6,
        reliability_confidence: 0.8,
        ..StructuredBayesianPosteriorConfig::default()
    }
}

pub fn domain() -> Domain {
    Domain::with_outcome_anchor(
        "game_balance_sparse",
        vec![cx(GOOD_A), cx(GOOD_B), cx(GOOD_C)],
        anchor(),
    )
}

pub fn single_domain(seed: u8) -> Domain {
    Domain::with_outcome_anchor("game_balance_sparse", vec![cx(seed)], anchor())
}

pub fn empty_domain() -> Domain {
    Domain::with_outcome_anchor("game_balance_sparse", Vec::new(), anchor())
}

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: scan_count(vault, snapshot, ColumnFamily::Base),
        assay_rows: scan_count(vault, snapshot, ColumnFamily::Assay),
        ledger_rows: scan_count(vault, snapshot, ColumnFamily::Ledger),
    }
}

pub fn source_proof(vault: &AsterVault<FixedClock>, ids: &[u8]) -> Vec<serde_json::Value> {
    ids.iter()
        .map(|seed| {
            let id = cx(*seed);
            let base = vault
                .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &base_key(id))
                .unwrap()
                .expect("base row");
            let decoded = encode::decode_constellation_base(&base).unwrap();
            json!({
                "cx_id": id.to_string(),
                "base_blake3": blake3::hash(&base).to_hex().to_string(),
                "base_len": base.len(),
                "panel_version": decoded.panel_version,
                "modality": decoded.modality,
                "scalars": decoded.scalars,
            })
        })
        .collect()
}

pub fn raw_assay_rows(
    vault: &AsterVault<FixedClock>,
    snapshot: u64,
    store: &AssayStore,
) -> Vec<serde_json::Value> {
    let expected = store.rows();
    vault
        .scan_cf_at(snapshot, ColumnFamily::Assay)
        .unwrap()
        .into_iter()
        .filter_map(|(key, value)| {
            let decoded: calyx_assay::AssayRow = serde_json::from_slice(&value).ok()?;
            if expected.iter().any(|row| row == &decoded) {
                Some(json!({
                    "key_blake3": blake3::hash(&key).to_hex().to_string(),
                    "value_blake3": blake3::hash(&value).to_hex().to_string(),
                    "value_len": value.len(),
                    "decoded": serde_json::from_slice::<serde_json::Value>(&value).unwrap(),
                }))
            } else {
                None
            }
        })
        .collect()
}

pub fn raw_ledger_rows(vault: &AsterVault<FixedClock>, snapshot: u64) -> Vec<serde_json::Value> {
    vault
        .scan_cf_at(snapshot, ColumnFamily::Ledger)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            json!({
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
            })
        })
        .collect()
}

pub fn edge_json(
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

pub fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

pub fn cx(seed: u8) -> CxId {
    CxId::from_bytes([seed; 16])
}

fn put_bayes_row(
    vault: &AsterVault<FixedClock>,
    seed: u8,
    events: f64,
    exposure: f64,
    successes: f64,
    failures: f64,
) {
    put_row_with_scalars(
        vault,
        seed,
        bayes_scalars(events, exposure, successes, failures),
    );
}

fn put_row_with_scalars(vault: &AsterVault<FixedClock>, seed: u8, scalars: BTreeMap<String, f64>) {
    vault
        .put(Constellation {
            cx_id: cx(seed),
            vault_id: vault_id(),
            panel_version: PANEL_VERSION,
            created_at: CREATED_AT,
            input_ref: InputRef {
                hash: [seed; 32],
                pointer: None,
                redacted: false,
            },
            modality: Modality::Structured,
            slots: BTreeMap::new(),
            scalars,
            metadata: BTreeMap::from([("domain".to_string(), "balance".to_string())]),
            anchors: Vec::new(),
            provenance: LedgerRef {
                seq: 0,
                hash: [0; 32],
            },
            flags: CxFlags::default(),
        })
        .unwrap();
}

fn bayes_scalars(
    events: f64,
    exposure: f64,
    successes: f64,
    failures: f64,
) -> BTreeMap<String, f64> {
    BTreeMap::from([
        (BAYES_EVENT_COUNT_SCALAR.to_string(), events),
        (BAYES_EXPOSURE_SCALAR.to_string(), exposure),
        (BAYES_SUCCESS_COUNT_SCALAR.to_string(), successes),
        (BAYES_FAILURE_COUNT_SCALAR.to_string(), failures),
    ])
}

fn anchor() -> AnchorKind {
    AnchorKind::Label("balance_consistency".to_string())
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn reset_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1398_bayesian_posterior")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1398 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1398 path {}: {error}", path.display()),
    }
}
