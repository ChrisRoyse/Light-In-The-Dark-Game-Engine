use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_oracle::{materialize_time_prediction, read_time_prediction_at};
use serde_json::{Value, json};

mod issue1409_time_prediction_support;
use issue1409_time_prediction_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_409;

#[test]
fn issue1409_time_prediction_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let sparse = sparse_preserves_state(&root.join("sparse"));
    let duplicate = duplicate_preserves_state(&root.join("duplicate"));
    let invalid_ceiling = invalid_ceiling_preserves_state(&root.join("invalid-ceiling"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Next-occurrence prediction source series is read back from Aster Recurrence CF; prediction artifact is persisted in Aster Graph CF with Ledger provenance",
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster Base, Recurrence, Graph, and Ledger CF byte readback",
        "happy": happy,
        "edges": {
            "sparse_preserves_state": sparse,
            "duplicate_preserves_state": duplicate,
            "invalid_ceiling_preserves_state": invalid_ceiling,
        },
    });
    let readback_path = root.join("issue1409-time-prediction-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();
    write_blake3_manifest(&root, std::slice::from_ref(&readback_path));

    println!("ISSUE1409_FSV_ROOT={}", root.display());
    println!("ISSUE1409_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "expected": readback["happy"]["expected"].clone(),
            },
            "edges": {
                "sparse": readback["edges"]["sparse_preserves_state"]["error_code"].clone(),
                "duplicate": readback["edges"]["duplicate_preserves_state"]["error_code"].clone(),
                "invalid_ceiling": readback["edges"]["invalid_ceiling_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    assert_eq!(readback["happy"]["before"]["prediction_rows"], 0);
    assert_eq!(readback["happy"]["before"]["ledger_rows"], 0);
    assert_eq!(readback["happy"]["after"]["prediction_rows"], 1);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(
        readback["happy"]["loaded_row"],
        readback["happy"]["run"]["row"]
    );
    assert_eq!(
        readback["happy"]["prediction_rows"][0]["decoded"],
        readback["happy"]["run"]["row"]
    );
    assert_eq!(
        readback["happy"]["loaded_row"]["lowered_artifact"],
        readback["happy"]["run"]["row"]["lowered_artifact"]
    );
    assert_eq!(
        readback["happy"]["expected"]["t_hat"],
        support::EXPECTED_NEXT
    );
    assert_eq!(readback["happy"]["expected"]["active_support"], 4);
    assert_eq!(
        readback["happy"]["expected"]["cadence_secs"],
        support::WEEK_SECS
    );
    assert_eq!(readback["happy"]["ledger_rows"][0]["kind"], "answer");
    assert_eq!(readback["happy"]["ledger_rows"][0]["hash_verified"], true);
    assert_eq!(
        readback["happy"]["ledger_rows"][0]["payload"]["mode"],
        "time_prediction"
    );

    support::assert_edge_preserved(
        &readback["edges"]["sparse_preserves_state"],
        "CALYX_ORACLE_INSUFFICIENT",
    );
    support::assert_edge_preserved(
        &readback["edges"]["duplicate_preserves_state"],
        "CALYX_ORACLE_INSUFFICIENT",
    );
    support::assert_edge_preserved(
        &readback["edges"]["invalid_ceiling_preserves_state"],
        "CALYX_ORACLE_INSUFFICIENT",
    );
}

fn happy_path(root: &Path) -> Value {
    let fixture = support::Fixture::happy(root);
    let before = support::aggregate_state(&fixture.vault);
    let run = materialize_time_prediction(&fixture.vault, fixture.cx_id, 0.8, 0, &support::clock())
        .expect("time prediction run");
    assert_eq!(run.row.prediction.t_hat.0, support::EXPECTED_NEXT);
    assert_eq!(run.row.prediction.active_support, 4);
    assert_eq!(run.row.prediction.cadence_secs, support::WEEK_SECS as f64);
    let after = support::aggregate_state(&fixture.vault);
    let loaded = read_time_prediction_at(&fixture.vault, run.write_seq, &run.key)
        .unwrap()
        .expect("time prediction row");
    assert_eq!(loaded, run.row);
    json!({
        "before": before,
        "after": after,
        "expected": {
            "t_hat": support::EXPECTED_NEXT,
            "active_support": 4,
            "cadence_secs": support::WEEK_SECS,
        },
        "run": run,
        "loaded_row": loaded,
        "prediction_rows": support::raw_prediction_rows(&fixture.vault),
        "ledger_rows": support::raw_ledger_rows(&fixture.vault),
        "source_rows": support::source_rows(&fixture.vault),
    })
}

fn sparse_preserves_state(root: &Path) -> Value {
    let fixture = support::Fixture::sparse(root);
    let before = support::aggregate_state(&fixture.vault);
    let error =
        materialize_time_prediction(&fixture.vault, fixture.cx_id, 1.0, 0, &support::clock())
            .unwrap_err();
    support::edge_json(before, support::aggregate_state(&fixture.vault), error)
}

fn duplicate_preserves_state(root: &Path) -> Value {
    let fixture = support::Fixture::duplicate(root);
    let before = support::aggregate_state(&fixture.vault);
    let error =
        materialize_time_prediction(&fixture.vault, fixture.cx_id, 1.0, 0, &support::clock())
            .unwrap_err();
    support::edge_json(before, support::aggregate_state(&fixture.vault), error)
}

fn invalid_ceiling_preserves_state(root: &Path) -> Value {
    let fixture = support::Fixture::happy(root);
    let before = support::aggregate_state(&fixture.vault);
    let error =
        materialize_time_prediction(&fixture.vault, fixture.cx_id, 1.1, 0, &support::clock())
            .unwrap_err();
    support::edge_json(before, support::aggregate_state(&fixture.vault), error)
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
    base.join("issue1409_time_prediction").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}
