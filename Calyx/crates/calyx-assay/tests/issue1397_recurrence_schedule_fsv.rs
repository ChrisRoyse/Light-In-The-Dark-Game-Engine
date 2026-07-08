use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_assay::{
    AssayStore, AssaySubject, CALYX_RECURRENCE_SCHEDULE_INVALID_CONFIG, EstimatorKind, RateShift,
    StructuredRecurrenceScheduleSeries, materialize_structured_recurrence_schedule,
};
use calyx_aster::dedup::EpochSecs;
use serde_json::json;

mod issue1397_recurrence_schedule_support;
use issue1397_recurrence_schedule_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_397;

#[test]
fn issue1397_structured_recurrence_schedule_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let empty_targets = edge_empty_targets_preserves_state(&root.join("edge-empty-targets"));
    let duplicate = edge_duplicate_series_preserves_state(&root.join("edge-duplicate-series"));
    let empty_series = edge_empty_series_preserves_state(&root.join("edge-empty-series"));
    let too_many_bins = edge_too_many_bins_preserves_state(&root.join("edge-too-many-bins"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Aster Recurrence CF rows feed Lomb-Scargle periodicity, Gamma-renewal hazard, and CUSUM; Aster Assay CF TemporalPeriodicity/TemporalHazard rows and Ledger CF rows are reloaded and decoded after commit",
        "happy": happy,
        "edges": {
            "empty_targets_preserves_state": empty_targets,
            "duplicate_series_preserves_state": duplicate,
            "empty_series_preserves_state": empty_series,
            "too_many_bins_preserves_state": too_many_bins,
        },
    });
    let readback_path = root.join("issue1397-recurrence-schedule-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    println!("ISSUE1397_FSV_ROOT={}", root.display());
    println!("ISSUE1397_READBACK={}", readback_path.display());
    let console_summary = json!({
        "issue": ISSUE,
        "readback": readback_path.display().to_string(),
        "happy": {
            "before": readback["happy"]["before"].clone(),
            "after": readback["happy"]["after"].clone(),
            "persisted_rows": readback["happy"]["run"]["persisted_rows"].clone(),
            "series_count": readback["happy"]["run"]["series_count"].clone(),
            "periodic_peak_period": readback["happy"]["run"]["rows"][0]["periodicity"]["peaks"][0]["period"].clone(),
            "periodic_overdue": readback["happy"]["run"]["rows"][0]["hazard"]["overdue"].clone(),
            "shift_cusum_direction": readback["happy"]["run"]["rows"][1]["cusum"]["change_point"]["direction"].clone(),
            "shift_cusum_occurrence_index": readback["happy"]["run"]["rows"][1]["cusum"]["change_point"]["occurrence_index"].clone(),
        },
        "edges": {
            "empty_targets": readback["edges"]["empty_targets_preserves_state"]["error_code"].clone(),
            "duplicate_series": readback["edges"]["duplicate_series_preserves_state"]["error_code"].clone(),
            "empty_series": readback["edges"]["empty_series_preserves_state"]["error_code"].clone(),
            "too_many_bins": readback["edges"]["too_many_bins_preserves_state"]["error_code"].clone(),
        },
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&console_summary).unwrap()
    );

    assert_eq!(readback["happy"]["after"]["assay_rows"], 4);
    assert_eq!(
        readback["happy"]["after"]["ledger_rows"],
        readback["happy"]["before"]["ledger_rows"].as_u64().unwrap() + 1
    );
    assert_eq!(readback["happy"]["run"]["persisted_rows"], 4);
    assert_eq!(readback["happy"]["run"]["series_count"], 2);
    let periodic = &readback["happy"]["run"]["rows"][0];
    assert_eq!(periodic["series"]["label"], "periodic_spawn");
    assert!(
        (periodic["periodicity"]["peaks"][0]["period"]
            .as_f64()
            .unwrap()
            - 7.0)
            .abs()
            <= 1.0
    );
    assert_eq!(periodic["hazard"]["overdue"], true);
    let shift = &readback["happy"]["run"]["rows"][1];
    assert_eq!(
        shift["cusum"]["change_point"]["direction"],
        serde_json::Value::String("speed_up".to_string())
    );
    assert_eq!(shift["cusum"]["change_point"]["occurrence_index"], 20);
    let estimators: Vec<_> = readback["happy"]["assay_rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["decoded"]["estimate"]["estimator"].as_str().unwrap())
        .collect();
    assert_eq!(
        estimators
            .iter()
            .filter(|&&estimator| estimator == "periodicity")
            .count(),
        2
    );
    assert_eq!(
        estimators
            .iter()
            .filter(|&&estimator| estimator == "recurrence_hazard")
            .count(),
        2
    );
    assert_edge_preserved(
        &readback["edges"]["empty_targets_preserves_state"],
        CALYX_RECURRENCE_SCHEDULE_INVALID_CONFIG,
    );
    assert_edge_preserved(
        &readback["edges"]["duplicate_series_preserves_state"],
        CALYX_RECURRENCE_SCHEDULE_INVALID_CONFIG,
    );
    assert_edge_preserved(
        &readback["edges"]["empty_series_preserves_state"],
        "CALYX_ASSAY_INSUFFICIENT_SAMPLES",
    );
    assert_edge_preserved(
        &readback["edges"]["too_many_bins_preserves_state"],
        CALYX_RECURRENCE_SCHEDULE_INVALID_CONFIG,
    );
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let run =
        materialize_structured_recurrence_schedule(&vault, &support::targets(), support::config())
            .expect("materialize recurrence schedule");
    let after = support::aggregate_state(&vault);
    let loaded = AssayStore::load_from_vault(&vault).unwrap();
    let periodicity_subject = AssaySubject::TemporalPeriodicity {
        event: support::cx(support::PERIODIC),
    };
    let hazard_subject = AssaySubject::TemporalHazard {
        event: support::cx(support::PERIODIC),
    };
    assert_eq!(
        loaded
            .get(&run.cache_key, &periodicity_subject)
            .unwrap()
            .estimate
            .estimator,
        EstimatorKind::Periodicity
    );
    assert_eq!(
        loaded
            .get(&run.cache_key, &hazard_subject)
            .unwrap()
            .estimate
            .estimator,
        EstimatorKind::RecurrenceHazard
    );
    assert_eq!(
        run.rows[1].cusum.change_point.unwrap().direction,
        RateShift::SpeedUp
    );
    json!({
        "before": before,
        "after": after,
        "run": run.clone(),
        "assay_rows": support::raw_assay_rows(&vault, run.write_seq, &loaded),
        "source_proof": support::source_proof(&vault, &[support::PERIODIC, support::SHIFT]),
    })
}

fn edge_empty_targets_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let error =
        materialize_structured_recurrence_schedule(&vault, &[], support::config()).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_duplicate_series_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let mut targets = support::targets();
    targets.push(targets[0].clone());
    let error = materialize_structured_recurrence_schedule(&vault, &targets, support::config())
        .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_empty_series_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::empty_series_vault(root);
    let before = support::aggregate_state(&vault);
    let target = StructuredRecurrenceScheduleSeries {
        label: "empty_event".to_string(),
        cx_id: support::cx(support::EMPTY),
        now: EpochSecs(2_000),
    };
    let error = materialize_structured_recurrence_schedule(&vault, &[target], support::config())
        .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_too_many_bins_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let mut config = support::config();
    config.max_bins = 10;
    let error = materialize_structured_recurrence_schedule(&vault, &support::targets(), config)
        .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    support::assert_edge_preserved(edge, code);
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1397_recurrence_schedule").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}
