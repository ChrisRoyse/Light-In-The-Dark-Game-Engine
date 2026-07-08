use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_lodestar::{
    materialize_structured_grounding_kernel, materialize_structured_world_qa,
    read_structured_world_qa_at, structured_grounding_kernel_key,
};
use serde_json::json;

mod issue1400_world_qa_support;
use issue1400_world_qa_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_400;

#[test]
fn issue1400_structured_world_qa_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let missing_kernel = edge_missing_kernel_preserves_state(&root.join("edge-missing-kernel"));
    let no_path = edge_no_path_preserves_state(&root.join("edge-no-path"));
    let missing_label = edge_missing_label_preserves_state(&root.join("edge-missing-label"));
    let missing_embedding =
        edge_missing_query_embedding_preserves_state(&root.join("edge-missing-embedding"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Aster Kernel CF structured grounding-kernel row plus Aster Graph CF node/edge/CSR rows feed Lodestar kernel_answer and define; the design-QA row and answer Ledger rows are reloaded from Aster",
        "happy": happy,
        "edges": {
            "missing_kernel_preserves_state": missing_kernel,
            "no_path_preserves_state": no_path,
            "missing_label_preserves_state": missing_label,
            "missing_query_embedding_preserves_state": missing_embedding,
        },
    });
    let readback_path = root.join("issue1400-world-qa-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    println!("ISSUE1400_FSV_ROOT={}", root.display());
    println!("ISSUE1400_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "query": readback["happy"]["qa_run"]["row"]["answer"]["path"]["query_cx"].clone(),
                "anchor": readback["happy"]["qa_run"]["row"]["answer"]["path"]["anchor_kernel_node"].clone(),
                "hops": readback["happy"]["qa_run"]["row"]["answer"]["path"]["hops"].as_array().unwrap().len(),
                "definition": readback["happy"]["qa_run"]["row"]["definition"].clone(),
            },
            "edges": {
                "missing_kernel": readback["edges"]["missing_kernel_preserves_state"]["error_code"].clone(),
                "no_path": readback["edges"]["no_path_preserves_state"]["error_code"].clone(),
                "missing_label": readback["edges"]["missing_label_preserves_state"]["error_code"].clone(),
                "missing_embedding": readback["edges"]["missing_query_embedding_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    let row = &readback["happy"]["qa_run"]["row"];
    let before = &readback["happy"]["before"];
    let after = &readback["happy"]["after"];
    let provenance_count = row["answer"]["path"]["provenance"]
        .as_array()
        .unwrap()
        .len() as u64;
    assert_eq!(before["kernel_rows"], 1);
    assert_eq!(after["kernel_rows"], 2);
    assert_eq!(
        after["ledger_rows"].as_u64().unwrap(),
        before["ledger_rows"].as_u64().unwrap() + provenance_count + 1
    );
    assert_eq!(row["graph_node_count"], 4);
    assert_eq!(row["graph_edge_count"], 5);
    assert_eq!(
        row["answer"]["path"]["query_cx"],
        json!(support::cx(support::B))
    );
    assert_eq!(
        row["answer"]["path"]["anchor_kernel_node"],
        json!(support::cx(support::C))
    );
    assert_eq!(row["answer"]["path"]["hops"].as_array().unwrap().len(), 2);
    assert_eq!(
        row["answer"]["path"]["hops"][0]["from"],
        json!(support::cx(support::C))
    );
    assert_eq!(
        row["answer"]["path"]["hops"][0]["to"],
        json!(support::cx(support::A))
    );
    assert_eq!(
        row["answer"]["path"]["hops"][1]["from"],
        json!(support::cx(support::A))
    );
    assert_eq!(
        row["answer"]["path"]["hops"][1]["to"],
        json!(support::cx(support::B))
    );
    assert_eq!(row["definition"]["cx_id"], json!(support::cx(support::B)));
    assert_eq!(row["definition"]["label"], "node-2");
    assert_eq!(row["definition"]["kind"], "unit");
    assert_eq!(
        row["definition"]["nearest_kernel_cx_id"],
        json!(support::cx(support::C))
    );
    assert_eq!(readback["happy"]["loaded_row"], *row);

    assert_edge_preserved(
        &readback["edges"]["missing_kernel_preserves_state"],
        "CALYX_KERNEL_WORLD_QA_NOT_FOUND",
    );
    assert_edge_preserved(
        &readback["edges"]["no_path_preserves_state"],
        "CALYX_KERNEL_ANSWER_NO_PATH",
    );
    assert_edge_preserved(
        &readback["edges"]["missing_label_preserves_state"],
        "CALYX_KERNEL_DEFINE_FIELD_MISSING",
    );
    assert_edge_preserved(
        &readback["edges"]["missing_query_embedding_preserves_state"],
        "CALYX_KERNEL_EMBEDDING_MISSING",
    );
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let kernel_run = materialize_structured_grounding_kernel(&vault, support::kernel_config())
        .expect("materialize structured grounding kernel");
    let before = support::aggregate_state(&vault);
    let qa_run = materialize_structured_world_qa(
        &vault,
        support::qa_config(kernel_run.key.clone(), support::B, support::B),
    )
    .expect("materialize structured world QA");
    let after = support::aggregate_state(&vault);
    let loaded = read_structured_world_qa_at(&vault, qa_run.write_seq, &qa_run.key)
        .unwrap()
        .expect("world QA row");
    assert_eq!(loaded, qa_run.row);
    json!({
        "before": before,
        "after": after,
        "kernel_run": kernel_run,
        "qa_run": qa_run,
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
        materialize_structured_world_qa(&vault, support::qa_config(key, support::B, support::B))
            .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_no_path_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::no_path_vault(root);
    let kernel_run = materialize_structured_grounding_kernel(&vault, support::kernel_config())
        .expect("materialize no-path kernel");
    let before = support::aggregate_state(&vault);
    let error = materialize_structured_world_qa(
        &vault,
        support::qa_config(kernel_run.key, support::ISOLATED, support::ISOLATED),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_missing_label_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::missing_label_vault(root);
    let kernel_run = materialize_structured_grounding_kernel(&vault, support::kernel_config())
        .expect("materialize missing-label kernel");
    let before = support::aggregate_state(&vault);
    let error = materialize_structured_world_qa(
        &vault,
        support::qa_config(kernel_run.key, support::B, support::B),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_missing_query_embedding_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let kernel_run = materialize_structured_grounding_kernel(&vault, support::kernel_config())
        .expect("materialize missing-query-embedding kernel");
    support::remove_query_embedding(&vault);
    let before = support::aggregate_state(&vault);
    let error = materialize_structured_world_qa(
        &vault,
        support::qa_config(kernel_run.key, support::B, support::B),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    support::assert_edge_preserved(edge, code);
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1400_world_qa").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}
