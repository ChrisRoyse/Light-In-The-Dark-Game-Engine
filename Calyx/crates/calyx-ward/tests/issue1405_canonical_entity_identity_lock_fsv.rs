use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_ward::{guard_canonical_entity_generation, read_structured_content_guard_at};
use serde_json::{Value, json};

mod issue1405_canonical_entity_identity_lock_support;
use issue1405_canonical_entity_identity_lock_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_405;

#[test]
fn issue1405_canonical_entity_identity_lock_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let accepted = accepted_path(&root.join("accepted"));
    let lore_drift = refused_path(&root.join("lore-drift"), support::lore_drift_candidate());
    let stat_drift = refused_path(&root.join("stat-drift"), support::stat_drift_candidate());
    let bad_action = edge_bad_action_preserves_state(&root.join("edge-bad-action"));
    let missing_slot = edge_missing_slot_preserves_state(&root.join("edge-missing-slot"));
    let scalar_artifact = edge_scalar_artifact_preserves_state(&root.join("edge-scalar-artifact"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Canonical entity generated structured content is identity-locked through Ward per-slot G_tau, persisted in Aster Guard CF, and provenance is read back from Ledger CF",
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster Guard CF and Ledger CF byte readback",
        "happy": accepted,
        "edges": {
            "lore_drift_refused": lore_drift,
            "stat_drift_refused": stat_drift,
            "bad_action_preserves_state": bad_action,
            "missing_slot_preserves_state": missing_slot,
            "scalar_artifact_preserves_state": scalar_artifact,
        },
    });
    let readback_path = root.join("issue1405-canonical-entity-identity-lock-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();
    write_blake3_manifest(&root, std::slice::from_ref(&readback_path));

    println!("ISSUE1405_FSV_ROOT={}", root.display());
    println!("ISSUE1405_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "accepted": readback["happy"]["run"]["accepted"].clone(),
                "status": readback["happy"]["run"]["guard_run"]["row"]["decision"]["status"].clone(),
            },
            "edges": {
                "lore_drift": readback["edges"]["lore_drift_refused"]["run"]["guard_run"]["row"]["decision"]["status"].clone(),
                "stat_drift": readback["edges"]["stat_drift_refused"]["run"]["guard_run"]["row"]["decision"]["status"].clone(),
                "bad_action": readback["edges"]["bad_action_preserves_state"]["error_code"].clone(),
                "missing_slot": readback["edges"]["missing_slot_preserves_state"]["error_code"].clone(),
                "scalar_artifact": readback["edges"]["scalar_artifact_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    assert_eq!(readback["happy"]["before"]["guard_rows"], 0);
    assert_eq!(readback["happy"]["before"]["ledger_rows"], 0);
    assert_eq!(readback["happy"]["after"]["guard_rows"], 1);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["run"]["accepted"], true);
    assert_eq!(
        readback["happy"]["run"]["guard_run"]["row"]["decision"]["status"],
        "accepted"
    );
    assert_eq!(
        readback["happy"]["loaded_row"],
        readback["happy"]["run"]["guard_run"]["row"]
    );
    assert_eq!(
        readback["happy"]["guard_rows"][0]["decoded"],
        readback["happy"]["run"]["guard_run"]["row"]
    );
    assert_eq!(readback["happy"]["ledger_rows"][0]["hash_verified"], true);
    assert_pass_slots(&readback["happy"]["run"]["guard_run"]["row"], &[true, true]);

    assert_eq!(
        readback["edges"]["lore_drift_refused"]["run"]["accepted"],
        false
    );
    assert_eq!(
        readback["edges"]["lore_drift_refused"]["run"]["guard_run"]["row"]["decision"]["status"],
        "refused"
    );
    assert_pass_slots(
        &readback["edges"]["lore_drift_refused"]["run"]["guard_run"]["row"],
        &[false, true],
    );
    assert_eq!(
        readback["edges"]["stat_drift_refused"]["run"]["accepted"],
        false
    );
    assert_eq!(
        readback["edges"]["stat_drift_refused"]["run"]["guard_run"]["row"]["decision"]["status"],
        "refused"
    );
    assert_pass_slots(
        &readback["edges"]["stat_drift_refused"]["run"]["guard_run"]["row"],
        &[true, false],
    );

    support::assert_edge_preserved(
        &readback["edges"]["bad_action_preserves_state"],
        "CALYX_GUARD_PROVISIONAL",
    );
    support::assert_edge_preserved(
        &readback["edges"]["missing_slot_preserves_state"],
        "CALYX_GUARD_MISSING_SLOT",
    );
    support::assert_edge_preserved(
        &readback["edges"]["scalar_artifact_preserves_state"],
        "CALYX_WARD_INVALID_INPUT",
    );
}

fn accepted_path(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let run =
        guard_canonical_entity_generation(&vault, &support::lock(), support::accepted_candidate())
            .expect("canonical entity accepted");
    let after = support::aggregate_state(&vault);
    let loaded =
        read_structured_content_guard_at(&vault, run.guard_run.write_seq, &run.guard_run.key)
            .unwrap()
            .expect("accepted row");
    assert_eq!(loaded, run.guard_run.row);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "guard_rows": support::raw_guard_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
    })
}

fn refused_path(root: &Path, candidate: calyx_ward::CanonicalEntityCandidate) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let run = guard_canonical_entity_generation(&vault, &support::lock(), candidate)
        .expect("canonical entity refused");
    let after = support::aggregate_state(&vault);
    let loaded =
        read_structured_content_guard_at(&vault, run.guard_run.write_seq, &run.guard_run.key)
            .unwrap()
            .expect("refused row");
    assert_eq!(loaded, run.guard_run.row);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "guard_rows": support::raw_guard_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
    })
}

fn edge_bad_action_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let error = guard_canonical_entity_generation(
        &vault,
        &support::bad_action_lock(),
        support::accepted_candidate(),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_missing_slot_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let error = guard_canonical_entity_generation(
        &vault,
        &support::lock(),
        support::missing_slot_candidate(),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_scalar_artifact_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let error = guard_canonical_entity_generation(
        &vault,
        &support::lock(),
        support::scalar_artifact_candidate(),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn assert_pass_slots(row: &Value, expected: &[bool]) {
    let slots = row["decision"]["per_slot"].as_array().unwrap();
    assert_eq!(slots.len(), expected.len());
    for (slot, expected_pass) in slots.iter().zip(expected) {
        assert_eq!(slot["pass"], *expected_pass);
    }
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
    base.join("issue1405_canonical_entity_identity_lock")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
}
