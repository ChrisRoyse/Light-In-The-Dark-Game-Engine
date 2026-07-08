use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, temporal_xterm_key};
use calyx_aster::dedup::EpochSecs;
use calyx_aster::recurrence::FREQUENCY_SCALAR;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{
    Constellation, CxFlags, CxId, FixedClock, InputRef, LedgerRef, Modality, VaultId, VaultStore,
};
use calyx_loom::{
    CALYX_LOOM_SERIES_READ_ERROR, CALYX_LOOM_TEMPORAL_BATCH_EMPTY,
    CALYX_LOOM_TEMPORAL_BATCH_INVALID_CONFIG, CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR,
    OccurrenceContext, SeriesStore, TemporalLeadLagConfig, TemporalLeadLagPair,
    decode_lead_lag_result, decode_temporal_lead_lag_report, materialize_temporal_lead_lag_xterms,
    temporal_lead_lag_report_key,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const CREATED_AT: u64 = 1_388_000;
const REPORT_ID: &str = "issue1388-game-event-lead-lag";
const WINDOW_SECS: u64 = 120;
const SPAWN: u8 = 1;
const DEATH: u8 = 2;
const QUEST: u8 = 3;
const REWARD: u8 = 4;

#[test]
fn issue1388_temporal_lead_lag_batch_persists_xterms_fsv() {
    let root = fsv_root();
    reset_issue1388_path(&root);
    fs::create_dir_all(&root).expect("create issue1388 fsv root");

    let happy = happy_game_event_lead_lag(&root.join("happy-game-event-lead-lag"));
    let empty = edge_empty_pairs(&root.join("edge-empty-pairs"));
    let window_zero = edge_window_zero(&root.join("edge-window-zero"));
    let self_pair = edge_self_pair(&root.join("edge-self-pair"));
    let insufficient = edge_insufficient_pairs(&root.join("edge-insufficient-pairs"));
    let read_error = edge_series_read_error(&root.join("edge-series-read-error"));

    let readback = json!({
        "issue": 1388,
        "source_of_truth": "Aster TemporalXTerm CF lead-lag rows, Graph CF report row, Ledger CF row, and decoded byte readback after commit",
        "happy": happy,
        "edges": {
            "empty_pairs": empty,
            "window_zero": window_zero,
            "self_pair": self_pair,
            "insufficient_pairs": insufficient,
            "series_read_error": read_error,
        },
    });
    let readback_path = root.join("issue1388-temporal-lead-lag-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    assert_eq!(readback["happy"]["after"]["temporal_xterm_rows"], 2);
    assert_eq!(readback["happy"]["after"]["graph_rows"], 1);
    assert_eq!(
        readback["happy"]["after"]["ledger_rows"],
        readback["happy"]["expected_ledger_rows"]
    );
    assert_eq!(readback["happy"]["decoded_report_matches_committed"], true);
    assert_eq!(readback["happy"]["all_temporal_rows_decode"], true);
    assert_eq!(readback["happy"]["expected_lags_match"], true);
    assert_eq!(readback["happy"]["expected_pair_counts_match"], true);
    assert_edge_preserved(
        &readback["edges"]["empty_pairs"],
        CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR,
    );
    assert_edge_preserved(
        &readback["edges"]["window_zero"],
        CALYX_LOOM_TEMPORAL_BATCH_INVALID_CONFIG,
    );
    assert_edge_preserved(
        &readback["edges"]["self_pair"],
        CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR,
    );
    assert_edge_preserved(
        &readback["edges"]["insufficient_pairs"],
        CALYX_LOOM_TEMPORAL_BATCH_EMPTY,
    );
    assert_edge_preserved(
        &readback["edges"]["series_read_error"],
        CALYX_LOOM_SERIES_READ_ERROR,
    );

    println!("ISSUE1388_FSV_ROOT={}", root.display());
    println!("ISSUE1388_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_game_event_lead_lag(root: &Path) -> serde_json::Value {
    let vault = prepared_game_event_vault(root);
    let before = aggregate_state(&vault);
    let pairs = [
        pair("spawn_to_death", SPAWN, DEATH),
        pair("quest_to_reward", QUEST, REWARD),
    ];
    let commit = materialize_temporal_lead_lag_xterms(
        &vault,
        &pairs,
        TemporalLeadLagConfig {
            report_id: REPORT_ID.to_string(),
            window_secs: WINDOW_SECS,
        },
    )
    .unwrap();
    let after = aggregate_state(&vault);
    assert_eq!(after.temporal_xterm_rows, before.temporal_xterm_rows + 2);
    assert_eq!(after.graph_rows, before.graph_rows + 1);
    assert_eq!(after.ledger_rows, before.ledger_rows + 1);

    let report_key = temporal_lead_lag_report_key(REPORT_ID).unwrap();
    let report_row = vault
        .read_cf_at(commit.committed_seq, ColumnFamily::Graph, &report_key)
        .unwrap()
        .expect("report row");
    let decoded_report = decode_temporal_lead_lag_report(&report_row).unwrap();
    let expected_lags = BTreeMap::from([
        ("spawn_to_death".to_string(), 12.0),
        ("quest_to_reward".to_string(), 90.0),
    ]);
    let expected_pairs = BTreeMap::from([
        ("spawn_to_death".to_string(), 4usize),
        ("quest_to_reward".to_string(), 3usize),
    ]);
    let temporal_rows = pairs
        .iter()
        .map(|pair| temporal_row_json(&vault, commit.committed_seq, pair, &decoded_report))
        .collect::<Vec<_>>();
    let expected_lags_match = decoded_report.pairs.iter().all(|pair| {
        expected_lags
            .get(&pair.label)
            .is_some_and(|expected| (pair.lead_lag_secs - expected).abs() < f64::EPSILON)
    });
    let expected_pair_counts_match = decoded_report.pairs.iter().all(|pair| {
        expected_pairs
            .get(&pair.label)
            .is_some_and(|expected| pair.n_pairs == *expected)
    });

    json!({
        "before": before,
        "after": after,
        "expected_ledger_rows": before.ledger_rows + 1,
        "expected_lags": expected_lags,
        "expected_pairs": expected_pairs,
        "commit": {
            "committed_seq": commit.committed_seq,
            "rows_written": commit.rows_written,
            "xterm_rows_written": commit.xterm_rows_written,
            "report_row_written": commit.report_row_written,
            "verified_xterm_rows": commit.verified_xterm_rows,
            "report_value_blake3": commit.report_value_blake3,
        },
        "report_key_blake3": hex(blake3::hash(&report_key).as_bytes()),
        "decoded_report_matches_committed": decoded_report == commit.report,
        "all_temporal_rows_decode": temporal_rows.iter().all(|row| row["decoded_matches_report"] == true),
        "expected_lags_match": expected_lags_match,
        "expected_pair_counts_match": expected_pair_counts_match,
        "temporal_rows": temporal_rows,
        "report": decoded_report,
    })
}

fn edge_empty_pairs(root: &Path) -> serde_json::Value {
    let vault = prepared_game_event_vault(root);
    let before = aggregate_state(&vault);
    let error = materialize_temporal_lead_lag_xterms(
        &vault,
        &[],
        TemporalLeadLagConfig {
            report_id: "issue1388-empty".to_string(),
            window_secs: WINDOW_SECS,
        },
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_window_zero(root: &Path) -> serde_json::Value {
    let vault = prepared_game_event_vault(root);
    let before = aggregate_state(&vault);
    let error = materialize_temporal_lead_lag_xterms(
        &vault,
        &[pair("spawn_to_death", SPAWN, DEATH)],
        TemporalLeadLagConfig {
            report_id: "issue1388-window-zero".to_string(),
            window_secs: 0,
        },
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_self_pair(root: &Path) -> serde_json::Value {
    let vault = prepared_game_event_vault(root);
    let before = aggregate_state(&vault);
    let error = materialize_temporal_lead_lag_xterms(
        &vault,
        &[pair("self_pair", SPAWN, SPAWN)],
        TemporalLeadLagConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_insufficient_pairs(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    put_base(&vault, cx(10), 0.0);
    put_base(&vault, cx(11), 0.0);
    append_times(&vault, cx(10), &[100, 200, 300]);
    append_times(&vault, cx(11), &[105, 205]);
    vault.flush().unwrap();
    let before = aggregate_state(&vault);
    let error = materialize_temporal_lead_lag_xterms(
        &vault,
        &[TemporalLeadLagPair {
            label: "insufficient_pairs",
            cx_a: cx(10),
            cx_b: cx(11),
        }],
        TemporalLeadLagConfig {
            report_id: "issue1388-insufficient".to_string(),
            window_secs: 30,
        },
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_series_read_error(root: &Path) -> serde_json::Value {
    let vault = create_vault(root);
    put_base(&vault, cx(20), 0.0);
    put_base(&vault, cx(21), 1.5);
    append_times(&vault, cx(20), &[100, 200, 300]);
    vault.flush().unwrap();
    let before = aggregate_state(&vault);
    let error = materialize_temporal_lead_lag_xterms(
        &vault,
        &[TemporalLeadLagPair {
            label: "series_read_error",
            cx_a: cx(20),
            cx_b: cx(21),
        }],
        TemporalLeadLagConfig {
            report_id: "issue1388-missing".to_string(),
            window_secs: 30,
        },
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn temporal_row_json(
    vault: &AsterVault<FixedClock>,
    snapshot: u64,
    pair: &TemporalLeadLagPair<'_>,
    report: &calyx_loom::TemporalLeadLagReport,
) -> serde_json::Value {
    let key = temporal_xterm_key(pair.cx_a, pair.cx_b);
    let row = vault
        .read_cf_at(snapshot, ColumnFamily::TemporalXTerm, &key)
        .unwrap()
        .expect("temporal xterm row");
    let decoded = decode_lead_lag_result(&row).unwrap();
    let decoded_matches_report = report.pairs.iter().any(|reported| {
        reported.label == pair.label
            && reported.cx_a == decoded.cx_a
            && reported.cx_b == decoded.cx_b
            && (reported.lead_lag_secs - decoded.lead_lag_secs).abs() < f64::EPSILON
            && reported.n_pairs == decoded.n_pairs
            && reported.proximity_window_secs == decoded.proximity_window_secs
    });
    json!({
        "label": pair.label,
        "key_blake3": hex(blake3::hash(&key).as_bytes()),
        "value_hex": hex(&row),
        "decoded": decoded,
        "decoded_matches_report": decoded_matches_report,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
struct AggregateState {
    base_rows: usize,
    recurrence_rows: usize,
    temporal_xterm_rows: usize,
    graph_rows: usize,
    ledger_rows: usize,
}

fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: scan_count(vault, snapshot, ColumnFamily::Base),
        recurrence_rows: scan_count(vault, snapshot, ColumnFamily::Recurrence),
        temporal_xterm_rows: scan_count(vault, snapshot, ColumnFamily::TemporalXTerm),
        graph_rows: scan_count(vault, snapshot, ColumnFamily::Graph),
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

fn prepared_game_event_vault(root: &Path) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    put_base(&vault, cx(SPAWN), 0.0);
    put_base(&vault, cx(DEATH), 0.0);
    put_base(&vault, cx(QUEST), 0.0);
    put_base(&vault, cx(REWARD), 0.0);
    append_times(&vault, cx(SPAWN), &[100, 400, 700, 1_000]);
    append_times(&vault, cx(DEATH), &[112, 412, 712, 1_012]);
    append_times(&vault, cx(QUEST), &[2_000, 2_400, 2_800]);
    append_times(&vault, cx(REWARD), &[2_090, 2_490, 2_890]);
    vault.flush().unwrap();
    vault
}

fn create_vault(root: &Path) -> AsterVault<FixedClock> {
    reset_issue1388_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable_with_clock(
        &root.join("vault"),
        vault_id(),
        b"issue1388-temporal-lead-lag".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1388 vault")
}

fn append_times(vault: &AsterVault<FixedClock>, cx_id: CxId, times: &[i64]) {
    let store = SeriesStore::new(vault);
    for time in times {
        store
            .append_occurrence(
                cx_id,
                EpochSecs(*time),
                OccurrenceContext::new(format!("t={time}").into_bytes()).unwrap(),
            )
            .unwrap();
    }
}

fn put_base(vault: &AsterVault<FixedClock>, cx_id: CxId, frequency: f64) {
    let mut cx = Constellation {
        cx_id,
        vault_id: vault_id(),
        panel_version: 42,
        created_at: CREATED_AT,
        input_ref: InputRef {
            hash: [cx_id.to_bytes()[0]; 32],
            pointer: None,
            redacted: false,
        },
        modality: Modality::Text,
        slots: BTreeMap::new(),
        scalars: BTreeMap::new(),
        metadata: BTreeMap::new(),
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

fn pair(label: &'static str, a: u8, b: u8) -> TemporalLeadLagPair<'static> {
    TemporalLeadLagPair {
        label,
        cx_a: cx(a),
        cx_b: cx(b),
    }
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
    base.join("issue1388_temporal_lead_lag").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn reset_issue1388_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1388_temporal_lead_lag")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1388 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!(
            "failed to reset issue1388 fsv path {}: {error}",
            path.display()
        ),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
