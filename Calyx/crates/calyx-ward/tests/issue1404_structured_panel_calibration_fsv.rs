use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_core::FixedClock;
use calyx_ward::{calibrate, calibrate_structured_panel, read_structured_panel_calibration_at};
use serde_json::{Value, json};

mod issue1404_structured_panel_calibration_support;
use issue1404_structured_panel_calibration_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_404;

#[test]
fn issue1404_structured_panel_calibration_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let insufficient =
        edge_insufficient_bad_scores_preserves_state(&root.join("edge-insufficient-bad-scores"));
    let duplicate = edge_duplicate_slot_preserves_state(&root.join("edge-duplicate-slot"));
    let loose_identity = edge_loose_identity_preserves_state(&root.join("edge-loose-identity"));
    let scalar_panel = edge_scalar_panel_preserves_state(&root.join("edge-scalar-panel"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Ward calibrate() runs conformal_quantile_v1 over lowered structured-panel slot scores, persists the calibrated profile into Aster Guard CF, and appends Ledger CF provenance read back from durable Aster",
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster Guard CF and Ledger CF byte readback",
        "happy": happy,
        "edges": {
            "insufficient_bad_scores_preserves_state": insufficient,
            "duplicate_slot_preserves_state": duplicate,
            "loose_identity_preserves_state": loose_identity,
            "scalar_panel_preserves_state": scalar_panel,
        },
    });
    let readback_path = root.join("issue1404-structured-panel-calibration-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();
    write_blake3_manifest(&root, std::slice::from_ref(&readback_path));

    println!("ISSUE1404_FSV_ROOT={}", root.display());
    println!("ISSUE1404_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "slot_count": readback["happy"]["run"]["row"]["slot_count"].clone(),
                "slots": readback["happy"]["run"]["row"]["slots"].clone(),
            },
            "edges": {
                "insufficient_bad_scores": readback["edges"]["insufficient_bad_scores_preserves_state"]["error_code"].clone(),
                "duplicate_slot": readback["edges"]["duplicate_slot_preserves_state"]["error_code"].clone(),
                "loose_identity": readback["edges"]["loose_identity_preserves_state"]["error_code"].clone(),
                "scalar_panel": readback["edges"]["scalar_panel_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    assert_eq!(readback["happy"]["before"]["guard_rows"], 0);
    assert_eq!(readback["happy"]["before"]["ledger_rows"], 0);
    assert_eq!(readback["happy"]["after"]["guard_rows"], 1);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["run"]["row"]["slot_count"], 2);
    assert_eq!(
        readback["happy"]["run"]["row"]["profile"],
        readback["happy"]["expected_profile"]
    );
    assert_eq!(
        readback["happy"]["loaded_row"],
        readback["happy"]["run"]["row"]
    );
    assert_eq!(
        readback["happy"]["guard_rows"][0]["decoded"],
        readback["happy"]["run"]["row"]
    );
    assert_eq!(
        readback["happy"]["ledger_rows"][0]["payload"]["ward_provenance"],
        "structured_panel_calibration_v1"
    );
    assert_eq!(
        readback["happy"]["ledger_rows"][0]["payload"]["slot_count"],
        2
    );
    assert_eq!(readback["happy"]["ledger_rows"][0]["hash_verified"], true);
    assert_slot_row(&readback["happy"]["run"]["row"], 1, "Identity", 100, 100);
    assert_slot_row(&readback["happy"]["run"]["row"], 2, "Content", 100, 100);

    support::assert_edge_preserved(
        &readback["edges"]["insufficient_bad_scores_preserves_state"],
        "CALYX_GUARD_PROVISIONAL",
    );
    support::assert_edge_preserved(
        &readback["edges"]["duplicate_slot_preserves_state"],
        "CALYX_GUARD_PROVISIONAL",
    );
    support::assert_edge_preserved(
        &readback["edges"]["loose_identity_preserves_state"],
        "CALYX_GUARD_PROVISIONAL",
    );
    support::assert_edge_preserved(
        &readback["edges"]["scalar_panel_preserves_state"],
        "CALYX_WARD_INVALID_INPUT",
    );
}

fn happy_path(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let config = support::config();
    let expected_profile = calibrate(
        config.profile_template.clone(),
        config.inputs.clone(),
        config.alpha,
        &FixedClock::new(support::CREATED_AT),
    )
    .expect("expected profile");
    let run = calibrate_structured_panel(&vault, config, &FixedClock::new(support::CREATED_AT))
        .expect("structured panel calibration");
    let after = support::aggregate_state(&vault);
    let loaded = read_structured_panel_calibration_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .expect("calibration row");
    assert_eq!(loaded, run.row);
    assert_eq!(run.row.profile, expected_profile);
    json!({
        "before": before,
        "after": after,
        "expected_profile": expected_profile,
        "run": run,
        "loaded_row": loaded,
        "guard_rows": support::raw_guard_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
    })
}

fn edge_insufficient_bad_scores_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let error = calibrate_structured_panel(
        &vault,
        support::insufficient_config(),
        &FixedClock::new(support::CREATED_AT),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_duplicate_slot_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let error = calibrate_structured_panel(
        &vault,
        support::duplicate_slot_config(),
        &FixedClock::new(support::CREATED_AT),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_loose_identity_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let error = calibrate_structured_panel(
        &vault,
        support::loose_identity_config(),
        &FixedClock::new(support::CREATED_AT),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_scalar_panel_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let error = calibrate_structured_panel(
        &vault,
        support::scalar_panel_config(),
        &FixedClock::new(support::CREATED_AT),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn assert_slot_row(row: &Value, slot_id: u64, slot_kind: &str, good_count: u64, bad_count: u64) {
    let slot = row["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|slot| slot["slot"] == slot_id)
        .unwrap_or_else(|| panic!("missing slot {slot_id}"));
    assert_eq!(slot["slot_kind"], slot_kind);
    assert_eq!(slot["good_scores"]["count"], good_count);
    assert_eq!(slot["bad_scores"]["count"], bad_count);
    assert!(slot["tau"].as_f64().unwrap().is_finite());
    assert!(slot["far"].as_f64().unwrap() <= slot["target_far"].as_f64().unwrap() + 1e-6);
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
    base.join("issue1404_structured_panel_calibration")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
}
