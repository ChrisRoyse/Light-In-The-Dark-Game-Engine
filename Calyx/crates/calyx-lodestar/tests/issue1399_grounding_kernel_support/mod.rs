use std::fs;
use std::path::Path;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::plain_graph::PlainGraph;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{AnchorKind, CxId, FixedClock, VaultId};
use calyx_lodestar::{
    AsterAssocNodeProps, KernelGraphParams, StructuredGroundingKernelConfig,
    StructuredGroundingKernelRow,
};
use serde::Serialize;
use serde_json::json;

pub const CREATED_AT: u64 = 1_399_000;
pub const PANEL_VERSION: u64 = 1_399;
pub const COLLECTION: &str = "issue1399_world";
pub const ANCHOR: &str = "world_kernel";
pub const A: u8 = 1;
pub const B: u8 = 2;
pub const C: u8 = 3;
pub const D: u8 = 4;
pub const MISSING_EMBED: u8 = 5;
pub const UNANCHORED: u8 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AggregateState {
    pub graph_rows: usize,
    pub kernel_rows: usize,
    pub ledger_rows: usize,
}

pub fn prepared_vault(root: &Path) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    write_kernel_graph(&vault);
    vault.flush().unwrap();
    vault
}

pub fn missing_embedding_vault(root: &Path) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    let graph = PlainGraph::new(&vault, COLLECTION).unwrap();
    put_node(&graph, MISSING_EMBED, None, true);
    put_node(&graph, A, Some(vec![1.0, 0.0]), true);
    graph
        .put_edge(cx(MISSING_EMBED), "explains", cx(A), b"ma")
        .unwrap();
    graph
        .put_edge(cx(A), "explains", cx(MISSING_EMBED), b"am")
        .unwrap();
    graph.rebuild_csr(vault.latest_seq()).unwrap();
    vault.flush().unwrap();
    vault
}

pub fn unanchored_vault(root: &Path) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    let graph = PlainGraph::new(&vault, COLLECTION).unwrap();
    put_node(&graph, UNANCHORED, Some(vec![1.0, 0.0]), false);
    put_node(&graph, A, Some(vec![0.0, 1.0]), false);
    graph
        .put_edge(cx(UNANCHORED), "explains", cx(A), b"ua")
        .unwrap();
    graph
        .put_edge(cx(A), "explains", cx(UNANCHORED), b"au")
        .unwrap();
    graph.rebuild_csr(vault.latest_seq()).unwrap();
    vault.flush().unwrap();
    vault
}

pub fn empty_vault(root: &Path) -> AsterVault<FixedClock> {
    create_vault(root)
}

pub fn config() -> StructuredGroundingKernelConfig {
    StructuredGroundingKernelConfig {
        collection: COLLECTION.to_string(),
        corpus_shard: "issue1399-world-shard".to_string(),
        panel_version: PANEL_VERSION,
        built_at_millis: CREATED_AT,
        anchor_kind: anchor(),
        max_nodes: 64,
        max_answer_hops: 4,
        kernel_graph: KernelGraphParams {
            target_fraction: 1.0,
            max_groundedness_distance: 4,
            ..KernelGraphParams::default()
        },
    }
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
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Kernel)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            let decoded: StructuredGroundingKernelRow = serde_json::from_slice(&value).unwrap();
            json!({
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
                "decoded": decoded,
            })
        })
        .collect()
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

fn write_kernel_graph(vault: &AsterVault<FixedClock>) {
    let graph = PlainGraph::new(vault, COLLECTION).unwrap();
    put_node(&graph, A, Some(vec![1.0, 0.0]), true);
    put_node(&graph, B, Some(vec![0.5, 0.5]), true);
    put_node(&graph, C, Some(vec![0.0, 1.0]), true);
    put_node(&graph, D, Some(vec![0.0, 0.8]), true);
    graph.put_edge(cx(A), "explains", cx(B), b"ab").unwrap();
    graph.put_edge(cx(B), "explains", cx(C), b"bc").unwrap();
    graph.put_edge(cx(C), "explains", cx(A), b"ca").unwrap();
    graph.put_edge(cx(C), "explains", cx(D), b"cd").unwrap();
    graph.put_edge(cx(D), "explains", cx(C), b"dc").unwrap();
    graph.rebuild_csr(vault.latest_seq()).unwrap();
}

fn put_node(
    graph: &PlainGraph<'_, FixedClock>,
    seed: u8,
    embedding: Option<Vec<f32>>,
    anchored: bool,
) {
    let props = AsterAssocNodeProps {
        embedding,
        anchors: anchored.then(|| anchor()).into_iter().collect(),
        metadata: [("label".to_string(), format!("node-{seed}"))]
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
        b"issue1399-grounding-kernel".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1399 vault")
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
            .map(|name| name.to_string_lossy() == "issue1399_grounding_kernel")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1399 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1399 path {}: {error}", path.display()),
    }
}
