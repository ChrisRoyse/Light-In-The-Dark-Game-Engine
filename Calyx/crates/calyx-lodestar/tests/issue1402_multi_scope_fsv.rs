use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_lodestar::{
    materialize_structured_multi_scope_kernels, read_structured_multi_scope_kernel_at,
};
use serde_json::json;

mod issue1402_multi_scope_support;
use issue1402_multi_scope_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_402;

#[test]
fn issue1402_structured_multi_scope_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let empty_scopes = edge_empty_scopes_preserves_state(&root.join("edge-empty-scopes"));
    let duplicate_names = edge_duplicate_names_preserves_state(&root.join("edge-duplicate-names"));
    let max_nodes = edge_max_nodes_preserves_state(&root.join("edge-max-nodes"));
    let corrupt_props = edge_corrupt_props_preserves_state(&root.join("edge-corrupt-props"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Aster Graph CF node/edge/CSR rows feed AsterAssocSnapshot scopes; Lodestar build_kernel computes project/zone/faction kernels; Kernel CF and Ledger CF rows are reloaded from Aster",
        "happy": happy,
        "edges": {
            "empty_scopes_preserves_state": empty_scopes,
            "duplicate_names_preserves_state": duplicate_names,
            "max_nodes_preserves_state": max_nodes,
            "corrupt_props_preserves_state": corrupt_props,
        },
    });
    let readback_path = root.join("issue1402-multi-scope-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    println!("ISSUE1402_FSV_ROOT={}", root.display());
    println!("ISSUE1402_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "scope_count": readback["happy"]["run"]["row"]["scope_count"].clone(),
                "scopes": readback["happy"]["run"]["row"]["scopes"].clone(),
                "cache_stats": readback["happy"]["run"]["row"]["cache_stats"].clone(),
            },
            "edges": {
                "empty_scopes": readback["edges"]["empty_scopes_preserves_state"]["error_code"].clone(),
                "duplicate_names": readback["edges"]["duplicate_names_preserves_state"]["error_code"].clone(),
                "max_nodes": readback["edges"]["max_nodes_preserves_state"]["error_code"].clone(),
                "corrupt_props": readback["edges"]["corrupt_props_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    let row = &readback["happy"]["run"]["row"];
    assert_eq!(readback["happy"]["before"]["kernel_rows"], 0);
    assert_eq!(readback["happy"]["after"]["kernel_rows"], 1);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(row["scope_count"], 3);
    assert_eq!(row["cache_stats"]["misses"], 3);
    assert_eq!(row["cache_stats"]["current_size"], 3);
    assert_scope(row, "project_all", 6, 7, 2, &[1, 2, 3, 4, 5, 6]);
    assert_scope(row, "zone_alpha", 3, 3, 1, &[1, 2, 3]);
    assert_scope(row, "faction_blue", 3, 3, 1, &[4, 5, 6]);
    assert_eq!(readback["happy"]["loaded_row"], *row);

    assert_edge_preserved(
        &readback["edges"]["empty_scopes_preserves_state"],
        "CALYX_KERNEL_INVALID_PARAMS",
    );
    assert_edge_preserved(
        &readback["edges"]["duplicate_names_preserves_state"],
        "CALYX_KERNEL_INVALID_PARAMS",
    );
    assert_edge_preserved(
        &readback["edges"]["max_nodes_preserves_state"],
        "CALYX_KERNEL_INVALID_PARAMS",
    );
    assert_edge_preserved(
        &readback["edges"]["corrupt_props_preserves_state"],
        "CALYX_KERNEL_INDEX_CODEC",
    );
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let run = materialize_structured_multi_scope_kernels(&vault, support::config())
        .expect("materialize structured multi-scope kernels");
    let after = support::aggregate_state(&vault);
    let loaded = read_structured_multi_scope_kernel_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .expect("multi-scope kernel row");
    assert_eq!(loaded, run.row);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "graph_rows": support::raw_graph_rows(&vault),
        "kernel_rows": support::raw_kernel_rows(&vault),
        "ledger_rows": support::raw_ledger_rows(&vault),
    })
}

fn edge_empty_scopes_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let mut config = support::config();
    config.scopes.clear();
    let error = materialize_structured_multi_scope_kernels(&vault, config).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_duplicate_names_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let mut config = support::config();
    config.scopes[1].name = config.scopes[0].name.clone();
    let error = materialize_structured_multi_scope_kernels(&vault, config).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_max_nodes_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let mut config = support::config();
    config.max_scope_nodes = 1;
    let error = materialize_structured_multi_scope_kernels(&vault, config).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_corrupt_props_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    support::corrupt_node_props(&vault);
    let before = support::aggregate_state(&vault);
    let error = materialize_structured_multi_scope_kernels(&vault, support::config()).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn assert_scope(
    row: &serde_json::Value,
    name: &str,
    nodes: u64,
    edges: u64,
    anchors: u64,
    allowed: &[u8],
) {
    let scope = row["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|scope| scope["name"] == name)
        .unwrap_or_else(|| panic!("missing scope {name}"));
    assert_eq!(scope["node_count"], nodes);
    assert_eq!(scope["edge_count"], edges);
    assert_eq!(scope["anchor_count"], anchors);
    let allowed = allowed
        .iter()
        .map(|seed| support::cx(*seed).to_string())
        .collect::<BTreeSet<_>>();
    let members = scope["kernel"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert!(!members.is_empty(), "scope {name} returned empty kernel");
    assert!(
        members.iter().all(|member| allowed.contains(member)),
        "scope {name} members {members:?} outside allowed {allowed:?}"
    );
}

fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    support::assert_edge_preserved(edge, code);
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1402_multi_scope").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}
