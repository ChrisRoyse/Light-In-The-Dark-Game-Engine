use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use calyx_assay::{
    AssayStore, CusumConfig, StructuredRecurrenceScheduleConfig, StructuredRecurrenceScheduleSeries,
};
use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::dedup::EpochSecs;
use calyx_aster::recurrence::{
    OccurrenceContext, RetentionPolicy, append_occurrence, read_series, read_series_readback,
};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    Constellation, CxFlags, CxId, FixedClock, InputRef, LedgerRef, Modality, VaultId, VaultStore,
};
use serde::Serialize;
use serde_json::json;

pub const CREATED_AT: u64 = 1_397_000;
pub const PANEL_VERSION: u32 = 1_397;
pub const PERIODIC: u8 = 1;
pub const SHIFT: u8 = 2;
pub const EMPTY: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AggregateState {
    pub base_rows: usize,
    pub recurrence_rows: usize,
    pub assay_rows: usize,
    pub ledger_rows: usize,
}

pub fn prepared_vault(root: &Path) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    put_base(&vault, PERIODIC, "periodic_spawn");
    put_base(&vault, SHIFT, "wave_rate_shift");
    append_gaps(&vault, PERIODIC, 1_000, &periodic_gaps());
    append_gaps(&vault, SHIFT, 2_000, &shift_gaps());
    vault.flush().unwrap();
    vault
}

pub fn empty_series_vault(root: &Path) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    put_base(&vault, EMPTY, "empty_event");
    vault.flush().unwrap();
    vault
}

pub fn create_vault(root: &Path) -> AsterVault<FixedClock> {
    reset_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable_with_clock(
        root.join("vault"),
        vault_id(),
        b"issue1397-recurrence-schedule".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1397 vault")
}

pub fn config() -> StructuredRecurrenceScheduleConfig {
    StructuredRecurrenceScheduleConfig {
        corpus_shard: "issue1397-schedule".to_string(),
        panel_version: PANEL_VERSION,
        bin_secs: 1,
        max_bins: 4_096,
        alpha: 0.05,
        periodogram: calyx_assay::PeriodogramConfig {
            fap_permutations: 20,
            max_peaks: 3,
            ..calyx_assay::PeriodogramConfig::default()
        },
        cusum: CusumConfig::with_baseline(10),
    }
}

pub fn targets() -> Vec<StructuredRecurrenceScheduleSeries> {
    vec![
        StructuredRecurrenceScheduleSeries {
            label: "periodic_spawn".to_string(),
            cx_id: cx(PERIODIC),
            now: EpochSecs(periodic_last_time() + 30),
        },
        StructuredRecurrenceScheduleSeries {
            label: "wave_rate_shift".to_string(),
            cx_id: cx(SHIFT),
            now: EpochSecs(shift_last_time() + 10),
        },
    ]
}

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: scan_count(vault, snapshot, ColumnFamily::Base),
        recurrence_rows: scan_count(vault, snapshot, ColumnFamily::Recurrence),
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
            let readback = read_series_readback(vault, id).unwrap();
            let recurrence_hashes: Vec<_> = vault
                .scan_cf_at(vault.latest_seq(), ColumnFamily::Recurrence)
                .unwrap()
                .into_iter()
                .filter(|(key, _)| key.starts_with(id.as_bytes()))
                .map(|(key, value)| {
                    json!({
                        "key_blake3": blake3::hash(&key).to_hex().to_string(),
                        "value_blake3": blake3::hash(&value).to_hex().to_string(),
                        "value_len": value.len(),
                    })
                })
                .collect();
            json!({
                "cx_id": id.to_string(),
                "base_blake3": blake3::hash(&base).to_hex().to_string(),
                "panel_version": decoded.panel_version,
                "occurrence_count": readback.series.occurrences.len(),
                "cadence_secs": readback.series.cadence_secs,
                "read_stats": readback.stats,
                "recurrence_rows": recurrence_hashes,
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

pub fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn put_base(vault: &AsterVault<FixedClock>, seed: u8, label: &str) {
    let id = cx(seed);
    vault
        .put(Constellation {
            cx_id: id,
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
            scalars: BTreeMap::new(),
            metadata: BTreeMap::from([("event.label".to_string(), label.to_string())]),
            anchors: Vec::new(),
            provenance: LedgerRef {
                seq: 0,
                hash: [0; 32],
            },
            flags: CxFlags::default(),
        })
        .unwrap();
}

fn append_gaps(vault: &AsterVault<FixedClock>, seed: u8, start: i64, gaps: &[i64]) {
    let mut t = start;
    append_time(vault, seed, t);
    for gap in gaps {
        t += *gap;
        append_time(vault, seed, t);
    }
    let series = read_series(vault, cx(seed)).unwrap();
    assert_eq!(series.occurrences.len(), gaps.len() + 1);
}

fn append_time(vault: &AsterVault<FixedClock>, seed: u8, t: i64) {
    append_occurrence(
        vault,
        cx(seed),
        EpochSecs(t),
        OccurrenceContext::new(Vec::new()).unwrap(),
        EpochSecs(t),
        RetentionPolicy::default(),
    )
    .unwrap();
}

fn periodic_gaps() -> Vec<i64> {
    (0..99)
        .map(|idx| match idx % 5 {
            0 => 7,
            1 => 8,
            2 => 7,
            3 => 6,
            _ => 7,
        })
        .collect()
}

fn shift_gaps() -> Vec<i64> {
    let mut gaps = vec![100; 20];
    gaps.extend(std::iter::repeat_n(20, 20));
    gaps
}

fn periodic_last_time() -> i64 {
    1_000 + periodic_gaps().iter().sum::<i64>()
}

fn shift_last_time() -> i64 {
    2_000 + shift_gaps().iter().sum::<i64>()
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn reset_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1397_recurrence_schedule")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1397 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1397 path {}: {error}", path.display()),
    }
}
