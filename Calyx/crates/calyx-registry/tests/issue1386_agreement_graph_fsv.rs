use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{FixedClock, Panel, SlotId, SlotKey, SlotState, VaultId};
use calyx_loom::{
    CALYX_LOOM_DOMAIN_INVALID, CALYX_LOOM_SLOT_MISSING, StructuredAgreementGraphConfig,
    decode_structured_agreement_graph_edge, decode_structured_agreement_graph_report,
    materialize_structured_agreement_graph, structured_agreement_graph_report_key,
};
use calyx_registry::{
    IngestMicrobatchController, ingest_structured_records, materialize_panel_template,
};
use serde_json::json;

#[path = "support/game_domain_records.rs"]
mod game_domain_records;

use game_domain_records::game_domain_fixtures;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const CREATED_AT: u64 = 1_386_000;

#[test]
fn issue1386_structured_agreement_graph_persists_field_pairs_fsv() {
    let root = fsv_root();
    reset_issue1386_path(&root);
    fs::create_dir_all(&root).expect("create issue1386 fsv root");

    let happy = happy_all_game_domains(&root.join("happy-all-game-domains"));
    let empty = edge_empty_domain(&root.join("edge-empty-domain"));
    let duplicate = edge_duplicate_cx(&root.join("edge-duplicate-cx"));
    let missing_slot = edge_missing_slot_vector(&root.join("edge-missing-slot-vector"));
    let bad_config = edge_invalid_top_n(&root.join("edge-invalid-top-n"));

    let readback = json!({
        "issue": 1386,
        "source_of_truth": "Aster XTerm CF agreement rows, Graph CF agreement edge/report rows, Ledger CF rows, and decoded Graph CF bytes read back after commit",
        "happy": happy,
        "edges": {
            "empty_domain": empty,
            "duplicate_cx": duplicate,
            "missing_slot_vector": missing_slot,
            "invalid_top_n": bad_config,
        },
    });
    let readback_path = root.join("issue1386-agreement-graph-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    assert_eq!(readback["happy"]["domains"].as_array().unwrap().len(), 7);
    assert_eq!(
        readback["happy"]["after"]["xterm_rows"],
        readback["happy"]["expected_xterm_rows"]
    );
    assert_eq!(
        readback["happy"]["after"]["graph_rows"],
        readback["happy"]["expected_graph_rows"]
    );
    for domain in readback["happy"]["domains"].as_array().unwrap() {
        assert_eq!(domain["report_readback_exists"], true);
        assert_eq!(domain["decoded_report_matches_committed"], true);
        assert_eq!(domain["sample_edge_readback_exists"], true);
        assert_eq!(domain["decoded_sample_edge_matches_report"], true);
        assert_eq!(
            domain["report"]["edge_count"],
            domain["expected_edge_count"]
        );
        assert_eq!(
            domain["report"]["candidate_edge_count"],
            domain["expected_candidate_edges"]
        );
        assert_eq!(
            domain["report"]["source_xterm_rows"],
            domain["expected_source_xterm_rows"]
        );
        assert_eq!(domain["ranks_are_contiguous"], true);
        assert_eq!(domain["weights_are_descending"], true);
        assert_eq!(domain["all_edges_have_support"], true);
    }
    assert_edge_preserved(
        &readback["edges"]["empty_domain"],
        CALYX_LOOM_DOMAIN_INVALID,
    );
    assert_edge_preserved(
        &readback["edges"]["duplicate_cx"],
        CALYX_LOOM_DOMAIN_INVALID,
    );
    assert_edge_preserved(
        &readback["edges"]["missing_slot_vector"],
        CALYX_LOOM_SLOT_MISSING,
    );
    assert_edge_preserved(
        &readback["edges"]["invalid_top_n"],
        CALYX_LOOM_DOMAIN_INVALID,
    );

    println!("ISSUE1386_FSV_ROOT={}", root.display());
    println!("ISSUE1386_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_all_game_domains(root: &Path) -> serde_json::Value {
    reset_issue1386_path(root);
    fs::create_dir_all(root).unwrap();
    let vault = create_vault(&root.join("vault"));
    let before = aggregate_state(&vault);
    let mut domains = Vec::new();
    let mut expected_xterm_rows = 0usize;
    let mut expected_graph_rows = 0usize;
    let mut expected_ledger_rows = 0usize;

    for (idx, fixture) in game_domain_fixtures().iter().enumerate() {
        let materialized =
            materialize_panel_template(&(fixture.template)(), CREATED_AT + idx as u64).unwrap();
        let records = (fixture.records)();
        let commit = ingest_structured_records(
            &vault,
            &materialized.panel,
            &materialized.registry,
            &records,
            &IngestMicrobatchController::default(),
            CREATED_AT + 100 + idx as u64,
        )
        .unwrap();
        let graph = materialize_structured_agreement_graph(
            &vault,
            fixture.domain,
            &materialized.panel,
            &commit.ids,
            StructuredAgreementGraphConfig {
                slot_sketch_dim: 16,
                min_weight: 0.0,
                top_n: 8,
                ..StructuredAgreementGraphConfig::default()
            },
        )
        .unwrap();
        let report_key =
            structured_agreement_graph_report_key(fixture.domain, materialized.panel.version)
                .unwrap();
        let report_row = vault
            .read_cf_at(graph.committed_seq, ColumnFamily::Graph, &report_key)
            .unwrap();
        let decoded =
            decode_structured_agreement_graph_report(report_row.as_ref().unwrap()).unwrap();
        let sample_edge = graph.sample_edge_key.as_ref().and_then(|key| {
            vault
                .read_cf_at(graph.committed_seq, ColumnFamily::Graph, key)
                .unwrap()
        });
        let decoded_edge = sample_edge
            .as_ref()
            .map(|bytes| decode_structured_agreement_graph_edge(bytes).unwrap());
        let expected_candidate_edges = pair_count(graph.report.n_lenses);
        let expected_source_xterm_rows = expected_candidate_edges * records.len();
        let expected_edge_count = expected_candidate_edges.min(8);
        expected_xterm_rows += expected_source_xterm_rows;
        expected_graph_rows += expected_edge_count + 1;
        expected_ledger_rows += 2;
        domains.push(json!({
            "domain": fixture.domain,
            "ingest_ids": commit.ids,
            "ingest_measured_slots": commit.measured_slot_count,
            "agreement_commit": commit_summary(&graph),
            "expected_candidate_edges": expected_candidate_edges,
            "expected_source_xterm_rows": expected_source_xterm_rows,
            "expected_edge_count": expected_edge_count,
            "report_readback_exists": report_row.is_some(),
            "decoded_report_matches_committed": decoded == graph.report,
            "sample_edge_readback_exists": sample_edge.is_some(),
            "decoded_sample_edge_matches_report": decoded_edge
                .as_ref()
                .is_some_and(|edge| Some(edge) == graph.report.top_edges.first()),
            "ranks_are_contiguous": ranks_are_contiguous(&graph.report.top_edges),
            "weights_are_descending": weights_are_descending(&graph.report.top_edges),
            "all_edges_have_support": graph.report.top_edges.iter().all(|edge| edge.support_n == records.len()),
            "report_key_blake3": hex(blake3::hash(&report_key).as_bytes()),
            "sample_edge_key_blake3": graph.sample_edge_key
                .as_ref()
                .map(|key| hex(blake3::hash(key).as_bytes())),
            "report": decoded,
        }));
    }
    vault.flush().unwrap();
    let after = aggregate_state(&vault);
    assert_eq!(after.xterm_rows, expected_xterm_rows);
    assert_eq!(after.graph_rows, expected_graph_rows);
    assert_eq!(after.ledger_rows, before.ledger_rows + expected_ledger_rows);

    json!({
        "before": before,
        "after": after,
        "expected_xterm_rows": expected_xterm_rows,
        "expected_graph_rows": expected_graph_rows,
        "expected_ledger_rows": expected_ledger_rows,
        "domains": domains,
    })
}

fn edge_empty_domain(root: &Path) -> serde_json::Value {
    let (vault, panel, _ids) = prepared_unit_domain(root);
    let before = aggregate_state(&vault);
    let error = materialize_structured_agreement_graph(
        &vault,
        "game-unit-empty",
        &panel,
        &[],
        StructuredAgreementGraphConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_duplicate_cx(root: &Path) -> serde_json::Value {
    let (vault, panel, ids) = prepared_unit_domain(root);
    let before = aggregate_state(&vault);
    let error = materialize_structured_agreement_graph(
        &vault,
        "game-unit-duplicate",
        &panel,
        &[ids[0], ids[0]],
        StructuredAgreementGraphConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_missing_slot_vector(root: &Path) -> serde_json::Value {
    let (vault, mut panel, ids) = prepared_unit_domain(root);
    let mut extra = panel.slots[0].clone();
    extra.slot_id = SlotId::new(900);
    extra.slot_key = SlotKey::new(extra.slot_id, "issue1386.synthetic_missing_slot");
    extra.state = SlotState::Active;
    panel.slots.push(extra);
    let before = aggregate_state(&vault);
    let error = materialize_structured_agreement_graph(
        &vault,
        "game-unit-missing-slot",
        &panel,
        &ids,
        StructuredAgreementGraphConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_invalid_top_n(root: &Path) -> serde_json::Value {
    let (vault, panel, ids) = prepared_unit_domain(root);
    let before = aggregate_state(&vault);
    let error = materialize_structured_agreement_graph(
        &vault,
        "game-unit-invalid-top-n",
        &panel,
        &ids,
        StructuredAgreementGraphConfig {
            top_n: 0,
            ..StructuredAgreementGraphConfig::default()
        },
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn prepared_unit_domain(root: &Path) -> (AsterVault<FixedClock>, Panel, Vec<calyx_core::CxId>) {
    reset_issue1386_path(root);
    fs::create_dir_all(root).unwrap();
    let vault = create_vault(&root.join("vault"));
    let fixture = game_domain_fixtures()
        .into_iter()
        .find(|fixture| fixture.domain == "game-unit-default")
        .unwrap();
    let materialized = materialize_panel_template(&(fixture.template)(), CREATED_AT).unwrap();
    let commit = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &(fixture.records)(),
        &IngestMicrobatchController::default(),
        CREATED_AT + 1,
    )
    .unwrap();
    (vault, materialized.panel, commit.ids)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
struct AggregateState {
    base_rows: usize,
    ledger_rows: usize,
    xterm_rows: usize,
    graph_rows: usize,
}

fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Base)
            .unwrap()
            .len(),
        ledger_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Ledger)
            .unwrap()
            .len(),
        xterm_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::XTerm)
            .unwrap()
            .len(),
        graph_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Graph)
            .unwrap()
            .len(),
    }
}

fn commit_summary(commit: &calyx_loom::StructuredAgreementGraphCommit) -> serde_json::Value {
    json!({
        "committed_seq": commit.committed_seq,
        "rows_written": commit.rows_written,
        "xterm_rows_written": commit.xterm_rows_written,
        "edge_rows_written": commit.edge_rows_written,
        "report_row_written": commit.report_row_written,
        "verified_xterm_rows": commit.verified_xterm_rows,
        "verified_edge_rows": commit.verified_edge_rows,
        "report_value_blake3": commit.report_value_blake3,
    })
}

fn edge_json(
    before: AggregateState,
    after: AggregateState,
    error: calyx_core::CalyxError,
) -> serde_json::Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code,
        "error_message": error.message,
        "error_remediation": error.remediation,
    })
}

fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

fn pair_count(n_lenses: usize) -> usize {
    n_lenses.saturating_mul(n_lenses.saturating_sub(1)) / 2
}

fn ranks_are_contiguous(edges: &[calyx_loom::StructuredAgreementGraphEdge]) -> bool {
    edges
        .iter()
        .enumerate()
        .all(|(idx, edge)| edge.rank == idx + 1)
}

fn weights_are_descending(edges: &[calyx_loom::StructuredAgreementGraphEdge]) -> bool {
    edges
        .windows(2)
        .all(|pair| pair[0].agreement_weight >= pair[1].agreement_weight)
}

fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    reset_issue1386_path(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1386-agreement-graph".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1386 vault")
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FC4".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1386_agreement_graph").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn reset_issue1386_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1386_agreement_graph")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1386 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!(
            "failed to reset issue1386 fsv path {}: {error}",
            path.display()
        ),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
