use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_oracle::{materialize_mechanics_consequence_tree, read_mechanics_consequence_tree_at};
use serde_json::{Value, json};

mod issue1406_mechanics_butterfly_support;
use issue1406_mechanics_butterfly_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_406;

#[test]
fn issue1406_mechanics_butterfly_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let malformed = malformed_edge_preserves_state(&root.join("malformed-edge"));
    let missing_root = missing_root_preserves_state(&root.join("missing-root"));
    let no_outgoing = no_outgoing_preserves_state(&root.join("no-outgoing"));
    let ungrounded = ungrounded_edge_preserves_state(&root.join("ungrounded-edge"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Oracle mechanics butterfly preview is computed from Aster PlainGraph mechanics rows, persisted in Aster Graph CF, and provenance is read back from Ledger CF",
        "research_context": [
            "Influence diagrams/decision trees represent decisions, uncertain variables, dependence, and scenario flow: https://pubsonline.informs.org/doi/10.1287/opre.34.6.871",
            "Decision-tree scenario expansion is the model for the bounded what-if consequence tree: https://pshenoy.ku.edu/Papers/EOLSS09.pdf"
        ],
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster Graph CF and Ledger CF byte readback",
        "happy": happy,
        "edges": {
            "malformed_edge_preserves_state": malformed,
            "missing_root_preserves_state": missing_root,
            "no_outgoing_preserves_state": no_outgoing,
            "ungrounded_edge_preserves_state": ungrounded,
        },
    });
    let readback_path = root.join("issue1406-mechanics-butterfly-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();
    write_blake3_manifest(&root, std::slice::from_ref(&readback_path));

    println!("ISSUE1406_FSV_ROOT={}", root.display());
    println!("ISSUE1406_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "effects": readback["happy"]["run"]["row"]["effects"].clone(),
                "stats": readback["happy"]["run"]["row"]["stats"].clone(),
            },
            "edges": {
                "malformed": readback["edges"]["malformed_edge_preserves_state"]["error_code"].clone(),
                "missing_root": readback["edges"]["missing_root_preserves_state"]["error_code"].clone(),
                "no_outgoing": readback["edges"]["no_outgoing_preserves_state"]["error_code"].clone(),
                "ungrounded": readback["edges"]["ungrounded_edge_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    assert_eq!(readback["happy"]["before"]["preview_rows"], 0);
    assert_eq!(readback["happy"]["before"]["ledger_rows"], 0);
    assert_eq!(readback["happy"]["after"]["preview_rows"], 1);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(
        readback["happy"]["loaded_row"],
        readback["happy"]["run"]["row"]
    );
    assert_eq!(
        readback["happy"]["preview_rows"][0]["decoded"],
        readback["happy"]["run"]["row"]
    );
    assert_eq!(readback["happy"]["ledger_rows"][0]["kind"], "answer");
    assert_eq!(readback["happy"]["ledger_rows"][0]["hash_verified"], true);
    assert_eq!(
        readback["happy"]["loaded_row"]["lowered_artifact"],
        readback["happy"]["run"]["row"]["lowered_artifact"]
    );
    assert_eq!(
        readback["happy"]["preview_rows"][0]["decoded"]["lowered_artifact"],
        readback["happy"]["run"]["row"]["lowered_artifact"]
    );
    assert_eq!(
        readback["happy"]["run"]["row"]["tree"]["root"]["action_or_event"],
        "weapon_damage.damage"
    );
    assert_eq!(
        readback["happy"]["run"]["row"]["stats"]["effects_emitted"],
        3
    );
    assert_eq!(readback["happy"]["run"]["row"]["stats"]["cycle_skips"], 1);
    assert_effect(
        &readback["happy"]["run"]["row"],
        "enemy_ttk",
        "time_to_kill",
        -1.0,
    );
    assert_effect(
        &readback["happy"]["run"]["row"],
        "xp_curve",
        "xp_per_minute",
        0.5,
    );
    assert_effect(
        &readback["happy"]["run"]["row"],
        "ammo_economy",
        "ammo_pressure",
        1.6,
    );

    support::assert_edge_preserved(
        &readback["edges"]["malformed_edge_preserves_state"],
        "CALYX_ORACLE_MECHANIC_GRAPH_INVALID",
    );
    support::assert_edge_preserved(
        &readback["edges"]["missing_root_preserves_state"],
        "CALYX_ORACLE_MECHANIC_NOT_FOUND",
    );
    support::assert_edge_preserved(
        &readback["edges"]["no_outgoing_preserves_state"],
        "CALYX_ORACLE_NO_RECURRENCE",
    );
    support::assert_edge_preserved(
        &readback["edges"]["ungrounded_edge_preserves_state"],
        "CALYX_ORACLE_MECHANIC_GRAPH_INVALID",
    );
}

fn happy_path(root: &Path) -> Value {
    let vault = support::create_vault(root);
    support::seed_happy_graph(&vault);
    let before = support::aggregate_state(&vault);
    let run = materialize_mechanics_consequence_tree(&vault, support::config())
        .expect("mechanics butterfly run");
    let after = support::aggregate_state(&vault);
    let loaded = read_mechanics_consequence_tree_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .expect("mechanics butterfly row");
    assert_eq!(loaded, run.row);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "preview_rows": support::raw_preview_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
        "source_graph": support::source_graph_summary(&vault),
    })
}

fn malformed_edge_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    support::seed_malformed_edge_graph(&vault);
    let before = support::aggregate_state(&vault);
    let error = materialize_mechanics_consequence_tree(&vault, support::config()).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn missing_root_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    let before = support::aggregate_state(&vault);
    let error = materialize_mechanics_consequence_tree(&vault, support::config()).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn no_outgoing_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    support::seed_no_outgoing_graph(&vault);
    let before = support::aggregate_state(&vault);
    let error = materialize_mechanics_consequence_tree(&vault, support::config()).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn ungrounded_edge_preserves_state(root: &Path) -> Value {
    let vault = support::create_vault(root);
    support::seed_ungrounded_edge_graph(&vault);
    let before = support::aggregate_state(&vault);
    let error = materialize_mechanics_consequence_tree(&vault, support::config()).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn assert_effect(row: &Value, to_mechanic: &str, target_field: &str, expected_delta: f64) {
    let effect = row["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|effect| {
            effect["to_mechanic"] == to_mechanic && effect["target_field"] == target_field
        })
        .unwrap_or_else(|| panic!("missing effect {to_mechanic}.{target_field}"));
    let actual = effect["predicted_delta"].as_f64().unwrap();
    assert!(
        (actual - expected_delta).abs() < 1.0e-5,
        "{actual} != {expected_delta}"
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
    base.join("issue1406_mechanics_butterfly").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}
