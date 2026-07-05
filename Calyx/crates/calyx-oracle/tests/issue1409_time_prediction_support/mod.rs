use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use calyx_aster::cf::{ColumnFamily, base_key, recurrence_key};
use calyx_aster::dedup::{EpochSecs, OccurrenceId};
use calyx_aster::recurrence::{
    Occurrence, OccurrenceContext, StoredRecurrenceRow, encode_recurrence_row,
};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    Constellation, CxFlags, CxId, FixedClock, InputRef, LedgerRef, Modality, VaultId,
    content_address,
};
use calyx_ledger::decode;
use calyx_oracle::{OracleError, TIME_PREDICTION_KEY_PREFIX};
use serde::Serialize;
use serde_json::{Value, json};

pub const CREATED_AT: u64 = 1_409_000;
pub const START: i64 = 1_704_204_000;
pub const WEEK_SECS: i64 = 604_800;
pub const EXPECTED_NEXT: i64 = START + WEEK_SECS * 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AggregateState {
    pub base_rows: usize,
    pub recurrence_rows: usize,
    pub graph_rows: usize,
    pub prediction_rows: usize,
    pub ledger_rows: usize,
}

pub struct Fixture {
    pub vault: AsterVault<FixedClock>,
    pub cx_id: CxId,
}

impl Fixture {
    pub fn happy(root: &Path) -> Self {
        let vault = create_vault(root);
        let cx_id = cx_id("weekly-spawn");
        write_base(&vault, cx_id, "weekly-spawn");
        write_series(
            &vault,
            cx_id,
            &[
                START,
                START + WEEK_SECS,
                START + WEEK_SECS * 2,
                START + WEEK_SECS * 3,
            ],
        );
        vault.flush().unwrap();
        Self { vault, cx_id }
    }

    pub fn sparse(root: &Path) -> Self {
        let vault = create_vault(root);
        let cx_id = cx_id("sparse-spawn");
        write_base(&vault, cx_id, "sparse-spawn");
        write_series(&vault, cx_id, &[START, START + WEEK_SECS]);
        vault.flush().unwrap();
        Self { vault, cx_id }
    }

    pub fn duplicate(root: &Path) -> Self {
        let vault = create_vault(root);
        let cx_id = cx_id("duplicate-spawn");
        write_base(&vault, cx_id, "duplicate-spawn");
        write_series(&vault, cx_id, &[START, START, START + WEEK_SECS]);
        vault.flush().unwrap();
        Self { vault, cx_id }
    }
}

pub fn clock() -> FixedClock {
    FixedClock::new(CREATED_AT)
}

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: scan_count(vault, snapshot, ColumnFamily::Base),
        recurrence_rows: scan_count(vault, snapshot, ColumnFamily::Recurrence),
        graph_rows: scan_count(vault, snapshot, ColumnFamily::Graph),
        prediction_rows: raw_prediction_rows(vault).len(),
        ledger_rows: scan_count(vault, snapshot, ColumnFamily::Ledger),
    }
}

pub fn raw_prediction_rows(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Graph)
        .unwrap()
        .into_iter()
        .filter(|(key, _)| key.starts_with(TIME_PREDICTION_KEY_PREFIX))
        .map(|(key, value)| {
            let row: calyx_oracle::TimePredictionRow =
                serde_json::from_slice(&value).expect("decode time prediction row");
            json!({
                "key_hex": hex(&key),
                "value_hex": hex(&value),
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
                "decoded": row,
            })
        })
        .collect()
}

pub fn raw_ledger_rows(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Ledger)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            let entry = decode(&value).expect("decode ledger row");
            let payload: Value = serde_json::from_slice(&entry.payload).expect("ledger json");
            json!({
                "key_hex": hex(&key),
                "value_hex": hex(&value),
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
                "seq": entry.seq,
                "kind": entry.kind.as_str(),
                "actor": format!("{:?}", entry.actor),
                "subject": format!("{:?}", entry.subject),
                "payload": payload,
                "entry_hash_hex": hex(&entry.entry_hash),
                "hash_verified": entry.verify(),
            })
        })
        .collect()
}

pub fn source_rows(vault: &AsterVault<FixedClock>) -> Value {
    json!({
        "base": raw_source_rows(vault, ColumnFamily::Base),
        "recurrence": raw_source_rows(vault, ColumnFamily::Recurrence),
    })
}

pub fn edge_json(before: AggregateState, after: AggregateState, error: OracleError) -> Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code(),
        "error_message": error.to_string(),
    })
}

pub fn assert_edge_preserved(edge: &Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

fn create_vault(root: &Path) -> AsterVault<FixedClock> {
    reset_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable_with_clock(
        root.join("vault"),
        vault_id(),
        b"issue1409-time-prediction".to_vec(),
        VaultOptions::default(),
        clock(),
    )
    .expect("create issue1409 vault")
}

fn write_base(vault: &AsterVault<FixedClock>, cx_id: CxId, label: &str) {
    let cx = Constellation {
        cx_id,
        vault_id: vault.vault_id(),
        panel_version: 1_409,
        created_at: CREATED_AT,
        input_ref: InputRef {
            hash: [cx_id.as_bytes()[0]; 32],
            pointer: Some(format!("event://{label}")),
            redacted: false,
        },
        modality: Modality::Structured,
        slots: BTreeMap::new(),
        scalars: BTreeMap::new(),
        metadata: BTreeMap::from([("event".to_string(), label.to_string())]),
        anchors: Vec::new(),
        provenance: LedgerRef {
            seq: 0,
            hash: [0; 32],
        },
        flags: CxFlags::default(),
    };
    vault
        .write_cf(
            ColumnFamily::Base,
            base_key(cx_id),
            encode::encode_constellation_base(&cx).unwrap(),
        )
        .unwrap();
}

fn write_series(vault: &AsterVault<FixedClock>, cx_id: CxId, times: &[i64]) {
    for (index, time) in times.iter().enumerate() {
        let occurrence = Occurrence {
            id: OccurrenceId(index as u64),
            t_k: EpochSecs(*time),
            context: OccurrenceContext::new(b"issue1409-event".to_vec()).unwrap(),
        };
        vault
            .write_cf(
                ColumnFamily::Recurrence,
                recurrence_key(cx_id, index as u64),
                encode_recurrence_row(&StoredRecurrenceRow::Occurrence(occurrence)).unwrap(),
            )
            .unwrap();
    }
}

fn raw_source_rows(vault: &AsterVault<FixedClock>, cf: ColumnFamily) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), cf)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            json!({
                "key_hex": hex(&key),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
            })
        })
        .collect()
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn cx_id(label: &str) -> CxId {
    CxId::from_bytes(content_address([b"issue1409", label.as_bytes()]))
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn reset_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1409_time_prediction")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1409 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1409 path {}: {error}", path.display()),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
