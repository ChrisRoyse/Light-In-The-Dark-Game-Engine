use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_lodestar::{
    materialize_structured_grounding_gap_report, materialize_structured_grounding_kernel,
    read_structured_grounding_gap_report_at, structured_grounding_kernel_key,
};
use serde_json::json;

mod issue1401_grounding_gap_support;
use issue1401_grounding_gap_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_401;

#[test]
fn issue1401_structured_grounding_gap_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let missing_kernel = edge_missing_kernel_preserves_state(&root.join("edge-missing-kernel"));
    let collection_mismatch =
        edge_collection_mismatch_preserves_state(&root.join("edge-collection-mismatch"));
    let invalid_distance =
        edge_invalid_distance_preserves_state(&root.join("edge-invalid-distance"));
    let corrupt_props = edge_corrupt_props_preserves_state(&root.join("edge-corrupt-props"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Aster Kernel CF structured grounding-kernel row plus Aster Graph CF node/edge/CSR rows feed Lodestar grounding_gaps; report row and Ledger row are reloaded from Aster",
        "happy": happy,
        "edges": {
            "missing_kernel_preserves_state": missing_kernel,
            "collection_mismatch_preserves_state": collection_mismatch,
            "invalid_distance_preserves_state": invalid_distance,
            "corrupt_props_preserves_state": corrupt_props,
        },
    });
    let readback_path = root.join("issue1401-grounding-gap-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    println!("ISSUE1401_FSV_ROOT={}", root.display());
    println!("ISSUE1401_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "direct_anchor_gaps": readback["happy"]["gap_run"]["row"]["direct_anchor_gaps"].clone(),
                "reachability_gaps": readback["happy"]["gap_run"]["row"]["reachability_gaps"].clone(),
                "zones": readback["happy"]["gap_run"]["row"]["zones"].clone(),
                "kernel_member_gaps": readback["happy"]["gap_run"]["row"]["kernel_member_gaps"].clone(),
            },
            "edges": {
                "missing_kernel": readback["edges"]["missing_kernel_preserves_state"]["error_code"].clone(),
                "collection_mismatch": readback["edges"]["collection_mismatch_preserves_state"]["error_code"].clone(),
                "invalid_distance": readback["edges"]["invalid_distance_preserves_state"]["error_code"].clone(),
                "corrupt_props": readback["edges"]["corrupt_props_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    let row = &readback["happy"]["gap_run"]["row"];
    assert_eq!(readback["happy"]["before"]["kernel_rows"], 1);
    assert_eq!(readback["happy"]["after"]["kernel_rows"], 2);
    assert_eq!(
        readback["happy"]["after"]["ledger_rows"].as_u64().unwrap(),
        readback["happy"]["before"]["ledger_rows"].as_u64().unwrap() + 1
    );
    assert_eq!(row["graph_node_count"], 5);
    assert_eq!(row["graph_edge_count"], 5);
    assert_eq!(row["anchor_count"], 1);
    assert_eq!(
        ids(&row["direct_anchor_gaps"]),
        vec![
            support::cx(support::A).to_string(),
            support::cx(support::B).to_string(),
            support::cx(support::D).to_string(),
            support::cx(support::E).to_string(),
        ]
    );
    assert_eq!(
        ids(&row["reachability_gaps"]),
        vec![support::cx(support::E).to_string()]
    );
    assert!(
        row["kernel_member_gaps"]["gaps"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(row["kernel_member_gaps"]["grounded_fraction"], 1.0);
    assert_zone(row, "alpha", 2, 2, 0);
    assert_zone(row, "beta", 1, 1, 0);
    assert_zone(row, "core", 1, 0, 0);
    assert_zone(row, "wild", 1, 1, 1);
    assert_eq!(readback["happy"]["loaded_row"], *row);

    assert_edge_preserved(
        &readback["edges"]["missing_kernel_preserves_state"],
        "CALYX_KERNEL_GROUNDING_GAP_REPORT_NOT_FOUND",
    );
    assert_edge_preserved(
        &readback["edges"]["collection_mismatch_preserves_state"],
        "CALYX_KERNEL_INVALID_PARAMS",
    );
    assert_edge_preserved(
        &readback["edges"]["invalid_distance_preserves_state"],
        "CALYX_KERNEL_INVALID_PARAMS",
    );
    assert_edge_preserved(
        &readback["edges"]["corrupt_props_preserves_state"],
        "CALYX_KERNEL_ARTIFACT_CODEC",
    );
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let kernel_run = materialize_structured_grounding_kernel(&vault, support::kernel_config())
        .expect("materialize structured grounding kernel");
    let before = support::aggregate_state(&vault);
    let gap_run = materialize_structured_grounding_gap_report(
        &vault,
        support::gap_config(kernel_run.key.clone()),
    )
    .expect("materialize structured grounding-gap report");
    let after = support::aggregate_state(&vault);
    let loaded = read_structured_grounding_gap_report_at(&vault, gap_run.write_seq, &gap_run.key)
        .unwrap()
        .expect("grounding-gap row");
    assert_eq!(loaded, gap_run.row);
    json!({
        "before": before,
        "after": after,
        "kernel_run": kernel_run,
        "gap_run": gap_run,
        "loaded_row": loaded,
        "graph_rows": support::raw_graph_rows(&vault),
        "kernel_rows": support::raw_kernel_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
    })
}

fn edge_missing_kernel_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let key = structured_grounding_kernel_key(&support::kernel_config()).unwrap();
    let error =
        materialize_structured_grounding_gap_report(&vault, support::gap_config(key)).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_collection_mismatch_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let kernel_run = materialize_structured_grounding_kernel(&vault, support::kernel_config())
        .expect("materialize collection-mismatch kernel");
    let before = support::aggregate_state(&vault);
    let mut config = support::gap_config(kernel_run.key);
    config.collection = "issue1401_other_world".to_string();
    let error = materialize_structured_grounding_gap_report(&vault, config).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_invalid_distance_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let kernel_run = materialize_structured_grounding_kernel(&vault, support::kernel_config())
        .expect("materialize invalid-distance kernel");
    let before = support::aggregate_state(&vault);
    let mut config = support::gap_config(kernel_run.key);
    config.max_anchor_distance = 0;
    let error = materialize_structured_grounding_gap_report(&vault, config).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_corrupt_props_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let kernel_run = materialize_structured_grounding_kernel(&vault, support::kernel_config())
        .expect("materialize corrupt-props kernel");
    support::corrupt_node_props(&vault);
    let before = support::aggregate_state(&vault);
    let error =
        materialize_structured_grounding_gap_report(&vault, support::gap_config(kernel_run.key))
            .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn ids(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["cx_id"].as_str().unwrap().to_string())
        .collect()
}

fn assert_zone(row: &serde_json::Value, zone: &str, nodes: u64, direct: u64, reach: u64) {
    let found = row["zones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["zone"] == zone)
        .unwrap_or_else(|| panic!("missing zone {zone}"));
    assert_eq!(found["node_count"], nodes);
    assert_eq!(found["direct_anchor_gap_count"], direct);
    assert_eq!(found["reachability_gap_count"], reach);
}

fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    support::assert_edge_preserved(edge, code);
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1401_grounding_gap").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}
