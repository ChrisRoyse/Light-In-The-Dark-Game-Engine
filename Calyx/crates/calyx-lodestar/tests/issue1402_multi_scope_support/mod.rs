use std::fs;
use std::path::Path;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::plain_graph::PlainGraph;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{AnchorKind, CxId, FixedClock, VaultId};
use calyx_lodestar::{
    AsterAssocNodeProps, FilterExpr, KernelGraphParams, KernelParams, Scope,
    StructuredMultiScopeKernelConfig, StructuredScopeKernelRequest,
};
use serde::Serialize;
use serde_json::json;

pub const CREATED_AT: u64 = 1_402_000;
pub const PANEL_VERSION: u64 = 1_402;
pub const COLLECTION: &str = "issue1402_world";
pub const ANCHOR: &str = "world_kernel";
pub const A: u8 = 1;
pub const B: u8 = 2;
pub const C: u8 = 3;
pub const D: u8 = 4;
pub const E: u8 = 5;
pub const F: u8 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AggregateState {
    pub graph_rows: usize,
    pub kernel_rows: usize,
    pub ledger_rows: usize,
}

pub fn prepared_vault(root: &Path) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    write_scope_graph(&vault);
    vault.flush().unwrap();
    vault
}

pub fn config() -> StructuredMultiScopeKernelConfig {
    StructuredMultiScopeKernelConfig {
        collection: COLLECTION.to_string(),
        anchor_kind: anchor(),
        params: KernelParams {
            panel_version: PANEL_VERSION,
            corpus_shard_hash: *blake3::hash(b"issue1402-world-shard").as_bytes(),
            built_at_millis: CREATED_AT,
            kernel_graph: KernelGraphParams {
                target_fraction: 1.0,
                max_groundedness_distance: 3,
                ..KernelGraphParams::default()
            },
            ..KernelParams::default()
        },
        scopes: vec![
            StructuredScopeKernelRequest {
                name: "project_all".to_string(),
                scope: Scope::AllAssociations,
            },
            StructuredScopeKernelRequest {
                name: "zone_alpha".to_string(),
                scope: Scope::Filter {
                    expr: FilterExpr::MetadataEq {
                        key: "zone".to_string(),
                        value: "alpha".to_string(),
                    },
                },
            },
            StructuredScopeKernelRequest {
                name: "faction_blue".to_string(),
                scope: Scope::Filter {
                    expr: FilterExpr::MetadataEq {
                        key: "faction".to_string(),
                        value: "blue".to_string(),
                    },
                },
            },
        ],
        cache_capacity: 8,
        max_scope_nodes: 16,
    }
}

pub fn corrupt_node_props(vault: &AsterVault<FixedClock>) {
    let graph = PlainGraph::new(vault, COLLECTION).unwrap();
    graph.put_node(cx(A), b"not-json").unwrap();
    graph.rebuild_csr(vault.latest_seq()).unwrap();
    vault.flush().unwrap();
}

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        graph_rows: scan_count(vault, snapshot, ColumnFamily::Graph),
        kernel_rows: scan_count(vault, snapshot, ColumnFamily::Kernel),
        ledger_rows: scan_count(vault, snapshot, ColumnFamily::Ledger),
    }
}

pub fn raw_graph_rows(vault: &AsterVault<FixedClock>) -> Vec<serde_json::Value> {
    raw_cf_rows(vault, ColumnFamily::Graph)
}

pub fn raw_kernel_rows(vault: &AsterVault<FixedClock>) -> Vec<serde_json::Value> {
    raw_cf_rows(vault, ColumnFamily::Kernel)
}

pub fn raw_ledger_rows(vault: &AsterVault<FixedClock>) -> Vec<serde_json::Value> {
    raw_cf_rows(vault, ColumnFamily::Ledger)
}

pub fn edge_json(
    before: AggregateState,
    after: AggregateState,
    error: calyx_lodestar::LodestarError,
) -> serde_json::Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code(),
        "error_message": error.to_string(),
    })
}

pub fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

pub fn cx(seed: u8) -> CxId {
    CxId::from_bytes([seed; 16])
}

pub fn anchor() -> AnchorKind {
    AnchorKind::Label(ANCHOR.to_string())
}

fn write_scope_graph(vault: &AsterVault<FixedClock>) {
    let graph = PlainGraph::new(vault, COLLECTION).unwrap();
    put_node(&graph, A, vec![1.0, 0.0], false, "alpha", "red");
    put_node(&graph, B, vec![0.7, 0.3], false, "alpha", "red");
    put_node(&graph, C, vec![0.0, 1.0], true, "alpha", "red");
    put_node(&graph, D, vec![0.0, 0.9], true, "beta", "blue");
    put_node(&graph, E, vec![0.4, 0.6], false, "beta", "blue");
    put_node(&graph, F, vec![0.2, 0.8], false, "beta", "blue");
    graph.put_edge(cx(A), "explains", cx(B), b"ab").unwrap();
    graph.put_edge(cx(B), "explains", cx(C), b"bc").unwrap();
    graph.put_edge(cx(C), "explains", cx(A), b"ca").unwrap();
    graph.put_edge(cx(D), "explains", cx(E), b"de").unwrap();
    graph.put_edge(cx(E), "explains", cx(F), b"ef").unwrap();
    graph.put_edge(cx(F), "explains", cx(D), b"fd").unwrap();
    graph.put_edge(cx(C), "explains", cx(D), b"cd").unwrap();
    graph.rebuild_csr(vault.latest_seq()).unwrap();
}

fn put_node(
    graph: &PlainGraph<'_, FixedClock>,
    seed: u8,
    embedding: Vec<f32>,
    anchored: bool,
    zone: &str,
    faction: &str,
) {
    let props = AsterAssocNodeProps {
        embedding: Some(embedding),
        anchors: anchored.then(|| anchor()).into_iter().collect(),
        metadata: [
            ("kind".to_string(), "unit".to_string()),
            ("label".to_string(), format!("node-{seed}")),
            ("zone".to_string(), zone.to_string()),
            ("faction".to_string(), faction.to_string()),
        ]
        .into_iter()
        .collect(),
        ..AsterAssocNodeProps::default()
    };
    graph
        .put_node(cx(seed), &serde_json::to_vec(&props).unwrap())
        .unwrap();
}

fn create_vault(root: &Path) -> AsterVault<FixedClock> {
    reset_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable_with_clock(
        root.join("vault"),
        vault_id(),
        b"issue1402-multi-scope".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1402 vault")
}

fn raw_cf_rows(vault: &AsterVault<FixedClock>, cf: ColumnFamily) -> Vec<serde_json::Value> {
    vault
        .scan_cf_at(vault.latest_seq(), cf)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            json!({
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
            })
        })
        .collect()
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn reset_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1402_multi_scope")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1402 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1402 path {}: {error}", path.display()),
    }
}
