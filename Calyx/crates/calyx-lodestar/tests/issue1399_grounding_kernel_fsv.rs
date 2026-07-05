use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_lodestar::{
    KernelIndex, materialize_structured_grounding_kernel, read_structured_grounding_kernel_at,
};
use serde_json::json;

mod issue1399_grounding_kernel_support;
use issue1399_grounding_kernel_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_399;

#[test]
fn issue1399_structured_grounding_kernel_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let empty_graph = edge_empty_graph_preserves_state(&root.join("edge-empty"));
    let missing_embedding = edge_missing_embedding_preserves_state(&root.join("edge-missing"));
    let unanchored = edge_unanchored_preserves_state(&root.join("edge-unanchored"));
    let max_nodes = edge_max_nodes_preserves_state(&root.join("edge-max-nodes"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Aster Graph CF nodes/edges/CSR feed Lodestar directed-MFVS kernel selection; Aster Kernel CF and Ledger CF rows are reloaded after commit and decoded",
        "happy": happy,
        "edges": {
            "empty_graph_preserves_state": empty_graph,
            "missing_embedding_preserves_state": missing_embedding,
            "unanchored_preserves_state": unanchored,
            "max_nodes_preserves_state": max_nodes,
        },
    });
    let readback_path = root.join("issue1399-grounding-kernel-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    println!("ISSUE1399_FSV_ROOT={}", root.display());
    println!("ISSUE1399_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "kernel_members": readback["happy"]["run"]["row"]["kernel"]["members"].clone(),
                "kernel_graph": readback["happy"]["run"]["row"]["kernel"]["kernel_graph"].clone(),
                "index_rows": readback["happy"]["run"]["row"]["index"]["rows"].as_array().unwrap().len(),
                "probe_top_hit": readback["happy"]["run"]["row"]["probe"]["top_hit"].clone(),
                "answer_anchor": readback["happy"]["run"]["row"]["probe"]["answer_path"]["anchor_kernel_node"].clone(),
            },
            "edges": {
                "empty_graph": readback["edges"]["empty_graph_preserves_state"]["error_code"].clone(),
                "missing_embedding": readback["edges"]["missing_embedding_preserves_state"]["error_code"].clone(),
                "unanchored": readback["edges"]["unanchored_preserves_state"]["error_code"].clone(),
                "max_nodes": readback["edges"]["max_nodes_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    let row = &readback["happy"]["run"]["row"];
    assert_eq!(readback["happy"]["after"]["kernel_rows"], 1);
    assert_eq!(
        readback["happy"]["after"]["ledger_rows"],
        readback["happy"]["before"]["ledger_rows"].as_u64().unwrap() + 1
    );
    assert_eq!(row["graph_node_count"], 4);
    assert_eq!(row["graph_edge_count"], 5);
    assert_eq!(row["kernel"]["members"], json!([support::cx(support::C)]));
    assert_eq!(row["index"]["rows"].as_array().unwrap().len(), 1);
    assert_eq!(row["probe"]["query_cx_id"], json!(support::cx(support::C)));
    assert_eq!(row["probe"]["top_hit"], json!(support::cx(support::C)));
    assert_eq!(
        row["probe"]["answer_path"]["anchor_kernel_node"],
        json!(support::cx(support::C))
    );
    assert!(
        row["probe"]["answer_path"]["hops"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    assert_edge_preserved(
        &readback["edges"]["empty_graph_preserves_state"],
        "CALYX_KERNEL_EMPTY_GRAPH",
    );
    assert_edge_preserved(
        &readback["edges"]["missing_embedding_preserves_state"],
        "CALYX_KERNEL_EMBEDDING_MISSING",
    );
    assert_edge_preserved(
        &readback["edges"]["unanchored_preserves_state"],
        "CALYX_KERNEL_NO_ANCHORED_NODE",
    );
    assert_edge_preserved(
        &readback["edges"]["max_nodes_preserves_state"],
        "CALYX_KERNEL_INVALID_PARAMS",
    );
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let run = materialize_structured_grounding_kernel(&vault, support::config())
        .expect("materialize structured grounding kernel");
    let after = support::aggregate_state(&vault);
    let loaded = read_structured_grounding_kernel_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .expect("kernel row");
    assert_eq!(loaded, run.row);
    let index = KernelIndex::from_vector_rows(run.row.kernel.kernel_id, run.row.index.rows.clone())
        .unwrap();
    assert_eq!(index.rows().len(), 1);
    json!({
        "before": before,
        "after": after,
        "run": run.clone(),
        "loaded_row": loaded,
        "graph_rows": support::raw_graph_rows(&vault),
        "kernel_rows": support::raw_kernel_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
    })
}

fn edge_empty_graph_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::empty_vault(root);
    let before = support::aggregate_state(&vault);
    let error = materialize_structured_grounding_kernel(&vault, support::config()).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_missing_embedding_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::missing_embedding_vault(root);
    let before = support::aggregate_state(&vault);
    let error = materialize_structured_grounding_kernel(&vault, support::config()).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_unanchored_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::unanchored_vault(root);
    let before = support::aggregate_state(&vault);
    let error = materialize_structured_grounding_kernel(&vault, support::config()).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_max_nodes_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let mut config = support::config();
    config.max_nodes = 1;
    let error = materialize_structured_grounding_kernel(&vault, config).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    support::assert_edge_preserved(edge, code);
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1399_grounding_kernel").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}
