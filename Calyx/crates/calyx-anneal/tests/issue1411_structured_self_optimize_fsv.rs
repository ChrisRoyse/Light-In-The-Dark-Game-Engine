use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_anneal::{
    ANNEAL_SELF_OPTIMIZATION_KEY_PREFIX, CALYX_ANNEAL_J_INVALID_METRIC,
    CALYX_ANNEAL_J_SYNTHETIC_RECURSION, CALYX_ANNEAL_SELF_OPTIMIZE_INVALID_CONFIG,
    CALYX_ANNEAL_SELF_OPTIMIZE_NO_GAIN, CandidateAction, GoodhartState, GradientCandidate,
    JGeneratedPositiveCredit, JWeights, StructuredPanelJMetrics,
    StructuredPanelSelfOptimizeRequest, StructuredPanelTuning, TuneScopeKind, decode_growth_row,
    decode_intelligence_report_row, decode_structured_self_optimization,
    materialize_structured_panel_self_optimization, read_structured_self_optimization_at,
};
use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{FixedClock, VaultId};
use calyx_ledger::decode as decode_ledger;
use serde_json::{Value, json};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_411;
const TEST_TS: u64 = 1_411_000;

#[test]
fn issue1411_structured_self_optimize_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let no_gain = no_gain_preserves_state(&root.join("no-gain"));
    let invalid_tuning = invalid_tuning_preserves_state(&root.join("invalid-tuning"));
    let invalid_metric = invalid_metric_preserves_state(&root.join("invalid-metric"));
    let synthetic = synthetic_recursion_preserves_state(&root.join("synthetic-recursion"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Aster AnnealOperators CF stores the reversible structured panel self-optimization record; Aster AnnealReport CF stores before/after intelligence reports; Aster AnnealGrowth CF stores before/after J samples; Aster Ledger CF stores Anneal provenance",
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster CF and Ledger byte readback",
        "happy": happy,
        "edges": {
            "no_gain_preserves_state": no_gain,
            "invalid_tuning_preserves_state": invalid_tuning,
            "invalid_metric_preserves_state": invalid_metric,
            "synthetic_recursion_preserves_state": synthetic,
        },
    });
    assert_eq!(readback["happy"]["before"]["optimization_rows"], json!([]));
    assert_eq!(
        readback["happy"]["after"]["optimization_rows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        readback["happy"]["after"]["report_rows"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        readback["happy"]["after"]["growth_rows"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        readback["happy"]["loaded_row"],
        readback["happy"]["run"]["record"]
    );
    assert_eq!(
        readback["happy"]["run"]["record"]["j_before"]["j"],
        json!(10.17)
    );
    assert_eq!(
        readback["happy"]["run"]["record"]["j_after"]["j"],
        json!(14.31)
    );
    assert!(
        (readback["happy"]["run"]["record"]["delta_j"]
            .as_f64()
            .unwrap()
            - 4.14)
            .abs()
            < 1e-12
    );
    assert_eq!(
        readback["happy"]["run"]["record"]["growth_summary"]["is_rising"],
        true
    );
    assert!(has_self_optimize_ledger(
        &readback["happy"]["after"]["ledger_rows"]
    ));
    assert_edge_preserved(
        &readback["edges"]["no_gain_preserves_state"],
        CALYX_ANNEAL_SELF_OPTIMIZE_NO_GAIN,
    );
    assert_edge_preserved(
        &readback["edges"]["invalid_tuning_preserves_state"],
        CALYX_ANNEAL_SELF_OPTIMIZE_INVALID_CONFIG,
    );
    assert_edge_preserved(
        &readback["edges"]["invalid_metric_preserves_state"],
        CALYX_ANNEAL_J_INVALID_METRIC,
    );
    assert_edge_preserved(
        &readback["edges"]["synthetic_recursion_preserves_state"],
        CALYX_ANNEAL_J_SYNTHETIC_RECURSION,
    );

    let readback_path = root.join("issue1411-structured-self-optimize-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();
    write_blake3_manifest(&root, std::slice::from_ref(&readback_path));
    println!("ISSUE1411_FSV_ROOT={}", root.display());
    println!("ISSUE1411_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "delta_j": readback["happy"]["run"]["record"]["delta_j"].clone(),
                "growth_is_rising": readback["happy"]["run"]["record"]["growth_summary"]["is_rising"].clone(),
                "optimization_rows": readback["happy"]["after"]["optimization_rows"].as_array().unwrap().len(),
                "report_rows": readback["happy"]["after"]["report_rows"].as_array().unwrap().len(),
                "growth_rows": readback["happy"]["after"]["growth_rows"].as_array().unwrap().len(),
            },
            "edges": {
                "no_gain": readback["edges"]["no_gain_preserves_state"]["error_code"].clone(),
                "invalid_tuning": readback["edges"]["invalid_tuning_preserves_state"]["error_code"].clone(),
                "invalid_metric": readback["edges"]["invalid_metric_preserves_state"]["error_code"].clone(),
                "synthetic_recursion": readback["edges"]["synthetic_recursion_preserves_state"]["error_code"].clone(),
            }
        }))
        .unwrap()
    );
}

fn happy_path(root: &Path) -> Value {
    let vault = fixture(root);
    let before = snapshot(&vault);
    let clock = FixedClock::new(TEST_TS);
    let run = materialize_structured_panel_self_optimization(&vault, request(), &clock).unwrap();
    let loaded = read_structured_self_optimization_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .expect("self-optimization row");
    assert_eq!(loaded, run.record);
    json!({
        "before": before,
        "run": run,
        "loaded_row": loaded,
        "after": snapshot(&vault),
    })
}

fn no_gain_preserves_state(root: &Path) -> Value {
    let vault = fixture(root);
    let before = snapshot(&vault);
    let mut request = request();
    request.after_metrics = request.before_metrics.clone();
    let error = materialize_structured_panel_self_optimization(
        &vault,
        request,
        &FixedClock::new(TEST_TS + 10),
    )
    .unwrap_err();
    edge_json(before, snapshot(&vault), error)
}

fn invalid_tuning_preserves_state(root: &Path) -> Value {
    let vault = fixture(root);
    let before = snapshot(&vault);
    let mut request = request();
    request.after_config.quant_bits = 1;
    let error = materialize_structured_panel_self_optimization(
        &vault,
        request,
        &FixedClock::new(TEST_TS + 20),
    )
    .unwrap_err();
    edge_json(before, snapshot(&vault), error)
}

fn invalid_metric_preserves_state(root: &Path) -> Value {
    let vault = fixture(root);
    let before = snapshot(&vault);
    let mut request = request();
    request.after_metrics.generated_positive_credit = JGeneratedPositiveCredit {
        count: 1,
        w1_info: 99.0,
        ..JGeneratedPositiveCredit::default()
    };
    let error = materialize_structured_panel_self_optimization(
        &vault,
        request,
        &FixedClock::new(TEST_TS + 30),
    )
    .unwrap_err();
    edge_json(before, snapshot(&vault), error)
}

fn synthetic_recursion_preserves_state(root: &Path) -> Value {
    let vault = fixture(root);
    let before = snapshot(&vault);
    let mut request = request();
    request.after_metrics.synthetic_recursion_credit_attempted = true;
    let error = materialize_structured_panel_self_optimization(
        &vault,
        request,
        &FixedClock::new(TEST_TS + 40),
    )
    .unwrap_err();
    edge_json(before, snapshot(&vault), error)
}

fn request() -> StructuredPanelSelfOptimizeRequest {
    StructuredPanelSelfOptimizeRequest {
        domain: "game_unit".to_string(),
        panel_len: 10,
        weights: JWeights::default(),
        before_config: StructuredPanelTuning {
            fusion_weights: vec![0.5, 0.3, 0.2],
            quant_bits: 8,
            tau: 0.70,
        },
        after_config: StructuredPanelTuning {
            fusion_weights: vec![0.4, 0.4, 0.2],
            quant_bits: 6,
            tau: 0.82,
        },
        before_metrics: metrics_before(),
        after_metrics: metrics_after(),
        candidate_actions: vec![
            candidate(TuneScopeKind::FusionWeights, 0.30, 2),
            candidate(TuneScopeKind::Quantization, 0.20, 1),
            candidate(TuneScopeKind::Guard, 0.10, 2),
        ],
        goodhart_state: GoodhartState::default(),
        n_queries_since_last: 42,
        max_growth_samples: 128,
    }
}

fn metrics_before() -> StructuredPanelJMetrics {
    StructuredPanelJMetrics {
        mutual_info_panel_anchor: 1.0,
        n_eff: 8.0,
        panel_sufficiency: 0.8,
        kernel_recall: 0.7,
        oracle_accuracy: 0.65,
        mistake_rate: 0.08,
        compression_yield: 0.5,
        coverage: 0.6,
        dpi_ceiling: 2.0,
        provisional_count: 0,
        generated_positive_credit: JGeneratedPositiveCredit::default(),
        synthetic_recursion_credit_attempted: false,
    }
}

fn metrics_after() -> StructuredPanelJMetrics {
    StructuredPanelJMetrics {
        mutual_info_panel_anchor: 1.4,
        n_eff: 9.5,
        panel_sufficiency: 1.1,
        kernel_recall: 0.78,
        oracle_accuracy: 0.72,
        mistake_rate: 0.05,
        compression_yield: 0.62,
        coverage: 0.74,
        dpi_ceiling: 2.0,
        provisional_count: 0,
        generated_positive_credit: JGeneratedPositiveCredit::default(),
        synthetic_recursion_credit_attempted: false,
    }
}

fn candidate(scope: TuneScopeKind, estimated_dj: f64, cost_budget_units: u64) -> GradientCandidate {
    GradientCandidate {
        action: CandidateAction::RetuneMath {
            scope,
            estimated_dj,
        },
        cost_budget_units,
    }
}

fn fixture(root: &Path) -> AsterVault {
    reset_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable(
        root.join("vault"),
        vault_id(),
        b"issue1411-structured-self-optimize".to_vec(),
        VaultOptions::default(),
    )
    .unwrap()
}

fn snapshot(vault: &AsterVault) -> Value {
    let snapshot = vault.latest_seq();
    json!({
        "latest_seq": snapshot,
        "optimization_rows": optimization_rows(vault),
        "report_rows": report_rows(vault),
        "growth_rows": growth_rows(vault),
        "ledger_rows": ledger_rows(vault),
    })
}

fn optimization_rows(vault: &AsterVault) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::AnnealOperators)
        .unwrap()
        .into_iter()
        .filter(|(key, _)| key.starts_with(ANNEAL_SELF_OPTIMIZATION_KEY_PREFIX))
        .map(|(key, value)| {
            json!({
                "key_hex": hex(&key),
                "value_len": value.len(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "decoded": decode_structured_self_optimization(&value).unwrap(),
            })
        })
        .collect()
}

fn report_rows(vault: &AsterVault) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::AnnealReport)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            json!({
                "key_hex": hex(&key),
                "value_len": value.len(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "decoded": decode_intelligence_report_row(&value).unwrap(),
            })
        })
        .collect()
}

fn growth_rows(vault: &AsterVault) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::AnnealGrowth)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            let (seq, sample) = decode_growth_row(&value).unwrap();
            json!({
                "key_hex": hex(&key),
                "seq": seq,
                "value_len": value.len(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "sample": sample,
            })
        })
        .collect()
}

fn ledger_rows(vault: &AsterVault) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Ledger)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            let entry = decode_ledger(&value).unwrap();
            json!({
                "key_hex": hex(&key),
                "kind": entry.kind.as_str(),
                "value_len": value.len(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "entry_hash_hex": hex(&entry.entry_hash),
                "hash_verified": entry.verify(),
                "payload": serde_json::from_slice::<Value>(&entry.payload).unwrap(),
            })
        })
        .collect()
}

fn edge_json(before: Value, after: Value, error: calyx_core::CalyxError) -> Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code,
        "error_message": error.message,
        "error_remediation": error.remediation,
    })
}

fn assert_edge_preserved(edge: &Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

fn has_self_optimize_ledger(rows: &Value) -> bool {
    rows.as_array().unwrap().iter().any(|row| {
        row["payload"]["details"]["mode"]
            .as_str()
            .is_some_and(|mode| mode == "structured_self_optimize")
    })
}

fn write_blake3_manifest(root: &Path, paths: &[PathBuf]) {
    let mut manifest = String::new();
    for path in paths {
        let bytes = fs::read(path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy();
        manifest.push_str(&format!("{}  {name}\n", blake3::hash(&bytes).to_hex()));
    }
    fs::write(root.join("BLAKE3SUMS.txt"), manifest).unwrap();
}

fn fsv_root() -> PathBuf {
    let base = std::env::var_os("CALYX_FSV_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target").join("fsv"));
    base.join("issue1411_structured_self_optimize")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
}

fn reset_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1411_structured_self_optimize")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1411 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1411 path {}: {error}", path.display()),
    }
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
