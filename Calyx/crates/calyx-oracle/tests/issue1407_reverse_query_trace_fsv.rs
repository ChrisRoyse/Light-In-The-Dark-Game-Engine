use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_core::AnchorValue;
use calyx_oracle::{materialize_reverse_query_trace, read_reverse_query_trace_at};
use serde_json::{Value, json};

mod issue1407_reverse_query_trace_support;
use issue1407_reverse_query_trace_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_407;

#[test]
fn issue1407_reverse_query_trace_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let missing_answer = missing_answer_preserves_state(&root.join("missing-answer"));
    let malformed = malformed_recurrence_preserves_state(&root.join("malformed-recurrence"));
    let wrong_domain = wrong_domain_preserves_state(&root.join("wrong-domain"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Reverse query traces are computed from Aster Base/Recurrence rows, persisted in Aster Graph CF, and provenance is read back from Ledger CF",
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster Base, Recurrence, Graph, and Ledger CF byte readback",
        "happy": happy,
        "edges": {
            "missing_answer_preserves_state": missing_answer,
            "malformed_recurrence_preserves_state": malformed,
            "wrong_domain_preserves_state": wrong_domain,
        },
    });
    let readback_path = root.join("issue1407-reverse-query-trace-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();
    write_blake3_manifest(&root, std::slice::from_ref(&readback_path));

    println!("ISSUE1407_FSV_ROOT={}", root.display());
    println!("ISSUE1407_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "causes": readback["happy"]["run"]["row"]["causes"].clone(),
            },
            "edges": {
                "missing_answer": readback["edges"]["missing_answer_preserves_state"]["error_code"].clone(),
                "malformed": readback["edges"]["malformed_recurrence_preserves_state"]["error_code"].clone(),
                "wrong_domain": readback["edges"]["wrong_domain_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    assert_eq!(readback["happy"]["before"]["trace_rows"], 0);
    assert_eq!(readback["happy"]["before"]["ledger_rows"], 0);
    assert_eq!(readback["happy"]["after"]["trace_rows"], 1);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 2);
    assert_eq!(
        readback["happy"]["loaded_row"],
        readback["happy"]["run"]["row"]
    );
    assert_eq!(
        readback["happy"]["trace_rows"][0]["decoded"],
        readback["happy"]["run"]["row"]
    );
    assert_eq!(
        readback["happy"]["loaded_row"]["lowered_artifact"],
        readback["happy"]["run"]["row"]["lowered_artifact"]
    );
    assert_eq!(readback["happy"]["run"]["row"]["cause_count"], 3);
    assert_eq!(readback["happy"]["run"]["row"]["grounded_count"], 2);
    assert_eq!(readback["happy"]["run"]["row"]["provisional_count"], 1);
    assert!(
        readback["happy"]["ledger_rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["hash_verified"] == true)
    );
    assert!(
        readback["happy"]["ledger_rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["payload"]["mode"] == "reverse_query_trace")
    );
    assert_cause(
        &readback["happy"]["run"]["row"],
        "shop_price_hike",
        false,
        0.8,
    );
    assert_cause(
        &readback["happy"]["run"]["row"],
        "reward_cut",
        false,
        2.0 / 3.0,
    );
    assert_cause(&readback["happy"]["run"]["row"], "ui_confusion", true, 0.33);

    support::assert_edge_preserved(
        &readback["edges"]["missing_answer_preserves_state"],
        "CALYX_ORACLE_DOMAIN_NOT_FOUND",
    );
    support::assert_edge_preserved(
        &readback["edges"]["malformed_recurrence_preserves_state"],
        "CALYX_ORACLE_NO_RECURRENCE",
    );
    support::assert_edge_preserved(
        &readback["edges"]["wrong_domain_preserves_state"],
        "CALYX_ORACLE_DOMAIN_NOT_FOUND",
    );
}

fn happy_path(root: &Path) -> Value {
    let vault = support::create_vault(root);
    support::seed_happy_trace(&vault);
    let before = support::aggregate_state(&vault);
    let run = materialize_reverse_query_trace(
        &vault,
        AnchorValue::Text(support::ANSWER.to_string()),
        support::domain(),
        &support::clock(),
    )
    .expect("reverse query trace run");
    let after = support::aggregate_state(&vault);
    let loaded = read_reverse_query_trace_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .expect("reverse query trace row");
    assert_eq!(loaded, run.row);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "trace_rows": support::raw_trace_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
        "source_rows": support::source_rows(&vault),
    })
}

fn missing_answer_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    support::seed_happy_trace(&vault);
    let before = support::aggregate_state(&vault);
    let error = materialize_reverse_query_trace(
        &vault,
        AnchorValue::Text("absent_outcome".to_string()),
        support::domain(),
        &support::clock(),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn malformed_recurrence_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    support::seed_malformed_recurrence(&vault);
    let before = support::aggregate_state(&vault);
    let error = materialize_reverse_query_trace(
        &vault,
        AnchorValue::Text(support::ANSWER.to_string()),
        support::domain(),
        &support::clock(),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn wrong_domain_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    support::seed_wrong_domain(&vault);
    let before = support::aggregate_state(&vault);
    let error = materialize_reverse_query_trace(
        &vault,
        AnchorValue::Text(support::ANSWER.to_string()),
        support::domain(),
        &support::clock(),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn assert_cause(row: &Value, action: &str, provisional: bool, expected_confidence: f64) {
    let cause = row["causes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cause| cause["action_or_event"] == action)
        .unwrap_or_else(|| panic!("missing cause {action}"));
    assert_eq!(cause["provisional"], provisional);
    let actual = cause["confidence"].as_f64().unwrap();
    assert!(
        (actual - expected_confidence).abs() < 1.0e-5,
        "{actual} != {expected_confidence}"
    );
}

fn write_blake3_manifest(root: &Path, paths: &[PathBuf]) {
    let mut manifest = String::new();
    for path in paths {
        let bytes = fs::read(path).expect("read artifact");
        let name = path.file_name().unwrap().to_string_lossy();
        manifest.push_str(&format!("{}  {name}\n", blake3::hash(&bytes).to_hex()));
    }
    fs::write(root.join("BLAKE3SUMS.txt"), manifest).expect("write blake3 manifest");
}

fn fsv_root() -> PathBuf {
    let base = std::env::var_os("CALYX_FSV_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target").join("fsv"));
    base.join("issue1407_reverse_query_trace").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}
