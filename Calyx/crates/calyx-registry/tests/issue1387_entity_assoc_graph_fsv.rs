use std::fs;
use std::path::Path;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::plain_graph::PlainGraph;
use calyx_core::{SlotId, SlotKey, SlotState};
use calyx_loom::{
    CALYX_LOOM_ENTITY_ASSOC_INVALID_CONFIG, CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN,
    CALYX_LOOM_SLOT_MISSING, StructuredEntityAssocDomain, StructuredEntityAssocGraphConfig,
    decode_structured_entity_assoc_edge, decode_structured_entity_assoc_node,
    decode_structured_entity_assoc_report, materialize_structured_entity_assoc_graph,
    structured_entity_assoc_report_key,
};
use issue1387_entity_assoc::{
    aggregate_state, all_cx_ids, assert_edge_preserved, create_vault, domain_inputs, edge_json,
    fsv_root, hex, neighbor_readbacks, prepared_all_domains, prepared_unit_domain,
    reset_issue1387_path,
};
use serde_json::json;

#[path = "support/issue1387_entity_assoc.rs"]
mod issue1387_entity_assoc;

const GRAPH_ID: &str = "issue1387-game-entity-assoc";
const K: usize = 2;

#[test]
fn issue1387_structured_entity_assoc_graph_persists_knn_fsv() {
    let root = fsv_root();
    reset_issue1387_path(&root);
    fs::create_dir_all(&root).expect("create issue1387 fsv root");

    let happy = happy_all_game_domains(&root.join("happy-all-game-domains"));
    let empty = edge_empty_domains(&root.join("edge-empty-domains"));
    let singleton = edge_single_entity(&root.join("edge-single-entity"));
    let duplicate = edge_duplicate_cx(&root.join("edge-duplicate-cx"));
    let missing_slot = edge_missing_slot_vector(&root.join("edge-missing-slot-vector"));
    let bad_config = edge_invalid_k(&root.join("edge-invalid-k"));

    let readback = json!({
        "issue": 1387,
        "source_of_truth": "Aster Graph CF node/edge/report rows, PlainGraph AssocGraph queries, Ledger CF rows, and decoded Graph CF bytes read back after commit",
        "happy": happy,
        "edges": {
            "empty_domains": empty,
            "single_entity": singleton,
            "duplicate_cx": duplicate,
            "missing_slot_vector": missing_slot,
            "invalid_k": bad_config,
        },
    });
    let readback_path = root.join("issue1387-entity-assoc-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    assert_eq!(readback["happy"]["node_count"], 7);
    assert_eq!(readback["happy"]["directed_edge_count"], 14);
    assert_eq!(readback["happy"]["after"]["graph_rows"], 36);
    assert_eq!(
        readback["happy"]["after"]["ledger_rows"],
        readback["happy"]["expected_ledger_rows"]
    );
    assert_eq!(readback["happy"]["report_readback_exists"], true);
    assert_eq!(readback["happy"]["decoded_report_matches_committed"], true);
    assert_eq!(readback["happy"]["sample_node_readback_exists"], true);
    assert_eq!(readback["happy"]["decoded_sample_node_valid"], true);
    assert_eq!(readback["happy"]["sample_edge_readback_exists"], true);
    assert_eq!(readback["happy"]["decoded_sample_edge_valid"], true);
    assert_eq!(readback["happy"]["assoc_graph_node_count"], 7);
    assert_eq!(readback["happy"]["assoc_graph_edge_count"], 14);
    assert_eq!(readback["happy"]["all_plain_neighbors_have_k_edges"], true);
    assert_edge_preserved(
        &readback["edges"]["empty_domains"],
        CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN,
    );
    assert_edge_preserved(
        &readback["edges"]["single_entity"],
        CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN,
    );
    assert_edge_preserved(
        &readback["edges"]["duplicate_cx"],
        CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN,
    );
    assert_edge_preserved(
        &readback["edges"]["missing_slot_vector"],
        CALYX_LOOM_SLOT_MISSING,
    );
    assert_edge_preserved(
        &readback["edges"]["invalid_k"],
        CALYX_LOOM_ENTITY_ASSOC_INVALID_CONFIG,
    );

    println!("ISSUE1387_FSV_ROOT={}", root.display());
    println!("ISSUE1387_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_all_game_domains(root: &Path) -> serde_json::Value {
    reset_issue1387_path(root);
    fs::create_dir_all(root).unwrap();
    let vault = create_vault(&root.join("vault"));
    let before = aggregate_state(&vault);
    let domains = prepared_all_domains(&vault);
    let inputs = domain_inputs(&domains);
    let config = StructuredEntityAssocGraphConfig {
        graph_id: GRAPH_ID.to_string(),
        k: K,
        min_weight: 0.0,
        slot_sketch_dim: 16,
        entity_sketch_dim: 128,
    };
    let commit = materialize_structured_entity_assoc_graph(&vault, &inputs, config).unwrap();
    let after = aggregate_state(&vault);
    let expected_edge_rows = commit.report.directed_edge_count * 2;
    let expected_graph_rows = commit.report.node_count + expected_edge_rows + 1;
    let expected_ledger_rows = before.ledger_rows + domains.len() + 1;
    assert_eq!(after.graph_rows, expected_graph_rows);
    assert_eq!(after.ledger_rows, expected_ledger_rows);

    let report_key = structured_entity_assoc_report_key(GRAPH_ID).unwrap();
    assert_eq!(report_key, commit.report_key);
    let report_row = vault
        .read_cf_at(commit.committed_seq, ColumnFamily::Graph, &report_key)
        .unwrap();
    let decoded_report =
        decode_structured_entity_assoc_report(report_row.as_ref().unwrap()).unwrap();

    let cx_ids = all_cx_ids(&domains);
    let sample_node = commit.sample_node_key.as_ref().and_then(|key| {
        vault
            .read_cf_at(commit.committed_seq, ColumnFamily::Graph, key)
            .unwrap()
    });
    let decoded_node = sample_node
        .as_ref()
        .map(|bytes| decode_structured_entity_assoc_node(bytes).unwrap());
    let sample_edge = commit.sample_edge_key.as_ref().and_then(|key| {
        vault
            .read_cf_at(commit.committed_seq, ColumnFamily::Graph, key)
            .unwrap()
    });
    let decoded_edge = sample_edge
        .as_ref()
        .map(|bytes| decode_structured_entity_assoc_edge(bytes).unwrap());

    let plain = PlainGraph::new(&vault, &commit.collection).unwrap();
    let assoc = plain.assoc_graph(commit.committed_seq).unwrap();
    let neighbor_readbacks = neighbor_readbacks(&vault, &plain, commit.committed_seq, &cx_ids);
    let plain_neighbor_counts = neighbor_readbacks
        .iter()
        .map(|readback| readback.1.len())
        .collect::<Vec<_>>();

    json!({
        "before": before,
        "after": after,
        "expected_graph_rows": expected_graph_rows,
        "expected_edge_rows": expected_edge_rows,
        "expected_ledger_rows": expected_ledger_rows,
        "node_count": commit.report.node_count,
        "directed_edge_count": commit.report.directed_edge_count,
        "rows_written": commit.rows_written,
        "node_rows_written": commit.node_rows_written,
        "edge_rows_written": commit.edge_rows_written,
        "report_row_written": commit.report_row_written,
        "verified_node_rows": commit.verified_node_rows,
        "verified_edge_rows": commit.verified_edge_rows,
        "report_key_blake3": hex(blake3::hash(&report_key).as_bytes()),
        "report_value_blake3": commit.report_value_blake3,
        "report_readback_exists": report_row.is_some(),
        "decoded_report_matches_committed": decoded_report == commit.report,
        "sample_node_readback_exists": sample_node.is_some(),
        "decoded_sample_node_valid": decoded_node.as_ref().is_some_and(|node| {
            cx_ids.contains(&node.cx_id) && node.entity_sketch_dim == 128 && node.slot_count > 0
        }),
        "sample_edge_readback_exists": sample_edge.is_some(),
        "decoded_sample_edge_valid": decoded_edge.as_ref().is_some_and(|edge| {
            cx_ids.contains(&edge.src)
                && cx_ids.contains(&edge.dst)
                && edge.src != edge.dst
                && edge.rank >= 1
                && edge.rank <= K
                && edge.weight.is_finite()
                && (0.0..=1.0).contains(&edge.weight)
        }),
        "assoc_graph_node_count": assoc.node_count(),
        "assoc_graph_edge_count": assoc.edge_count(),
        "first_node_out_degree": assoc.out_degree(*cx_ids.iter().next().unwrap()).unwrap(),
        "plain_neighbor_counts": plain_neighbor_counts,
        "all_plain_neighbors_have_k_edges": neighbor_readbacks.iter().all(|(_, edges)| edges.len() == K),
        "all_plain_neighbor_edges_decode": neighbor_readbacks.iter().all(|(src, edges)| {
            edges.iter().all(|edge| {
                edge.src == *src
                    && cx_ids.contains(&edge.dst)
                    && edge.src != edge.dst
                    && edge.rank >= 1
                    && edge.rank <= K
                    && edge.weight.is_finite()
                    && (0.0..=1.0).contains(&edge.weight)
            })
        }),
        "neighbor_readbacks": neighbor_readbacks,
        "domains": domains.iter().map(|domain| json!({
            "domain": domain.domain,
            "ingest_ids": domain.ids,
            "ingest_measured_slots": domain.measured_slot_count,
            "panel_version": domain.panel.version,
        })).collect::<Vec<_>>(),
        "report": decoded_report,
    })
}

fn edge_empty_domains(root: &Path) -> serde_json::Value {
    reset_issue1387_path(root);
    fs::create_dir_all(root).unwrap();
    let vault = create_vault(&root.join("vault"));
    let before = aggregate_state(&vault);
    let error = materialize_structured_entity_assoc_graph(
        &vault,
        &[],
        StructuredEntityAssocGraphConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_single_entity(root: &Path) -> serde_json::Value {
    let (vault, domains) = prepared_unit_domain(root);
    let inputs = domain_inputs(&domains);
    let before = aggregate_state(&vault);
    let error = materialize_structured_entity_assoc_graph(
        &vault,
        &inputs,
        StructuredEntityAssocGraphConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_duplicate_cx(root: &Path) -> serde_json::Value {
    let (vault, domains) = prepared_unit_domain(root);
    let dup = vec![
        StructuredEntityAssocDomain {
            domain: "game-unit-duplicate-a",
            panel: &domains[0].panel,
            cx_ids: &domains[0].ids,
        },
        StructuredEntityAssocDomain {
            domain: "game-unit-duplicate-b",
            panel: &domains[0].panel,
            cx_ids: &domains[0].ids,
        },
    ];
    let before = aggregate_state(&vault);
    let error =
        materialize_structured_entity_assoc_graph(&vault, &dup, Default::default()).unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_missing_slot_vector(root: &Path) -> serde_json::Value {
    let (vault, mut domains) = prepared_unit_domain(root);
    let mut extra = domains[0].panel.slots[0].clone();
    extra.slot_id = SlotId::new(1387);
    extra.slot_key = SlotKey::new(extra.slot_id, "issue1387.synthetic_missing_slot");
    extra.state = SlotState::Active;
    domains[0].panel.slots.push(extra);
    let inputs = domain_inputs(&domains);
    let before = aggregate_state(&vault);
    let error = materialize_structured_entity_assoc_graph(
        &vault,
        &inputs,
        StructuredEntityAssocGraphConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_invalid_k(root: &Path) -> serde_json::Value {
    let (vault, domains) = prepared_unit_domain(root);
    let inputs = domain_inputs(&domains);
    let before = aggregate_state(&vault);
    let error = materialize_structured_entity_assoc_graph(
        &vault,
        &inputs,
        StructuredEntityAssocGraphConfig {
            k: 0,
            ..StructuredEntityAssocGraphConfig::default()
        },
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}
