use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_ward::{NoveltyAction, guard_structured_content, read_structured_content_guard_at};
use serde_json::{Value, json};

mod issue1403_structured_content_guard_support;
use issue1403_structured_content_guard_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_403;

#[test]
fn issue1403_structured_content_guard_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let new_region = edge_ood_new_region_persists(&root.join("edge-ood-new-region"));
    let refused = edge_ood_reject_closed_persists(&root.join("edge-ood-reject-closed"));
    let empty_region = edge_empty_region_refuses(&root.join("edge-empty-region"));
    let missing_slot = edge_missing_slot_preserves_state(&root.join("edge-missing-slot"));
    let scalar_artifact = edge_scalar_artifact_preserves_state(&root.join("edge-scalar-artifact"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "AI/agent structured content is lowered into the Aster Guard CF row, Ward evaluates per-slot G_tau against trusted regions, and the Guard CF plus Ledger CF rows are reloaded from durable Aster",
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster Guard CF and Ledger CF byte readback",
        "happy": happy,
        "edges": {
            "ood_new_region_persists": new_region,
            "ood_reject_closed_persists": refused,
            "empty_region_refuses": empty_region,
            "missing_slot_preserves_state": missing_slot,
            "scalar_artifact_preserves_state": scalar_artifact,
        },
    });
    let readback_path = root.join("issue1403-structured-content-guard-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();
    write_blake3_manifest(&root, std::slice::from_ref(&readback_path));

    println!("ISSUE1403_FSV_ROOT={}", root.display());
    println!("ISSUE1403_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "status": readback["happy"]["run"]["row"]["decision"]["status"].clone(),
                "per_slot": readback["happy"]["run"]["row"]["decision"]["per_slot"].clone(),
            },
            "edges": {
                "ood_new_region": readback["edges"]["ood_new_region_persists"]["run"]["row"]["decision"]["status"].clone(),
                "ood_reject_closed": readback["edges"]["ood_reject_closed_persists"]["run"]["row"]["decision"]["status"].clone(),
                "empty_region": readback["edges"]["empty_region_refuses"]["run"]["row"]["decision"]["reason"].clone(),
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
    assert_eq!(
        readback["happy"]["run"]["row"]["decision"]["status"],
        "accepted"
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
        readback["happy"]["ledger_rows"][0]["payload"]["status"],
        "accepted"
    );
    assert_eq!(readback["happy"]["ledger_rows"][0]["hash_verified"], true);
    assert_pass_slots(&readback["happy"]["run"]["row"], &[true, true]);

    assert_eq!(
        readback["edges"]["ood_new_region_persists"]["run"]["row"]["decision"]["status"],
        "new_region"
    );
    assert_pass_slots(
        &readback["edges"]["ood_new_region_persists"]["run"]["row"],
        &[true, false],
    );
    assert_eq!(
        readback["edges"]["ood_reject_closed_persists"]["run"]["row"]["decision"]["status"],
        "refused"
    );
    assert_eq!(
        readback["edges"]["ood_reject_closed_persists"]["run"]["row"]["decision"]["reason"],
        "outside_per_slot_guard_tau"
    );
    assert_pass_slots(
        &readback["edges"]["ood_reject_closed_persists"]["run"]["row"],
        &[true, false],
    );
    assert_eq!(
        readback["edges"]["empty_region_refuses"]["run"]["row"]["decision"]["status"],
        "refused"
    );
    assert_eq!(
        readback["edges"]["empty_region_refuses"]["run"]["row"]["decision"]["reason"],
        "no_trusted_region"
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

fn happy_path(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let run = guard_structured_content(
        &vault,
        &support::profile(NoveltyAction::RejectClosed),
        support::accepted_input(),
    )
    .expect("guard accepted structured content");
    let after = support::aggregate_state(&vault);
    let loaded = read_structured_content_guard_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .expect("guard row");
    assert_eq!(loaded, run.row);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "guard_rows": support::raw_guard_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
    })
}

fn edge_ood_new_region_persists(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let run = guard_structured_content(
        &vault,
        &support::profile(NoveltyAction::NewRegion),
        support::ood_input(20),
    )
    .expect("guard records new region");
    let after = support::aggregate_state(&vault);
    let loaded = read_structured_content_guard_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .expect("new-region guard row");
    assert_eq!(loaded, run.row);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "guard_rows": support::raw_guard_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
    })
}

fn edge_ood_reject_closed_persists(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let run = guard_structured_content(
        &vault,
        &support::profile(NoveltyAction::RejectClosed),
        support::ood_input(30),
    )
    .expect("guard records refused content");
    let after = support::aggregate_state(&vault);
    let loaded = read_structured_content_guard_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .expect("refused guard row");
    assert_eq!(loaded, run.row);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "guard_rows": support::raw_guard_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
    })
}

fn edge_empty_region_refuses(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let run = guard_structured_content(
        &vault,
        &support::profile(NoveltyAction::RejectClosed),
        support::empty_region_input(40),
    )
    .expect("guard refuses content with no trusted region");
    let after = support::aggregate_state(&vault);
    let loaded = read_structured_content_guard_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .expect("empty-region guard row");
    assert_eq!(loaded, run.row);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "guard_rows": support::raw_guard_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
    })
}

fn edge_missing_slot_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let error = guard_structured_content(
        &vault,
        &support::profile(NoveltyAction::RejectClosed),
        support::missing_slot_input(),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_scalar_artifact_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let error = guard_structured_content(
        &vault,
        &support::profile(NoveltyAction::RejectClosed),
        support::scalar_artifact_input(),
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
    base.join("issue1403_structured_content_guard")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
}
