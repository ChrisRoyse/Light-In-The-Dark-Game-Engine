//! Durable between-entity kNN association graph for structured game data.

use std::collections::{BTreeMap, BTreeSet};

use calyx_aster::plain_graph::PlainGraph;
use calyx_aster::vault::AsterVault;
use calyx_core::{CalyxError, Clock, CxId, Panel, Result, Seq, SlotId, SlotState, VaultStore};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde_json::json;

use crate::cross_term::{agreement_scalar, agreement_weight};
use crate::error::{
    CALYX_LOOM_ENTITY_ASSOC_GRAPH_EMPTY, CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN,
    CALYX_LOOM_SLOT_MISSING, loom_error,
};
use crate::structured_assoc_report::{
    STRUCTURED_ENTITY_ASSOC_EDGE_TYPE, StructuredEntityAssocDomainReport,
    StructuredEntityAssocGraphCommit, StructuredEntityAssocGraphConfig,
    StructuredEntityAssocGraphReport, StructuredEntityAssocNode, StructuredEntityAssocReportEdge,
    collection_name, decode_structured_entity_assoc_edge, decode_structured_entity_assoc_node,
    decode_structured_entity_assoc_report, encode_structured_entity_assoc_edge,
    encode_structured_entity_assoc_node, encode_structured_entity_assoc_report,
    structured_entity_assoc_report_key, validate_structured_entity_assoc_config,
};
use crate::structured_assoc_support::{
    add_entity_feature, append_pending_graph_rows, append_report_row, count_matching_rows,
    hash_hex, normalize_entity_embedding, pending_graph_rows, report_subject, source_domains_hash,
    verify_failed, verify_row,
};
use crate::structured_report::normalize_domain;
use crate::structured_sketch::sketch_slot_vector;

const LEDGER_ACTOR: &str = "calyx-loom-structured-entity-assoc";

pub struct StructuredEntityAssocDomain<'a> {
    pub domain: &'a str,
    pub panel: &'a Panel,
    pub cx_ids: &'a [CxId],
}

struct EntityNodeBuild {
    payload: StructuredEntityAssocNode,
    embedding: Vec<f32>,
}

pub fn materialize_structured_entity_assoc_graph<C>(
    vault: &AsterVault<C>,
    domains: &[StructuredEntityAssocDomain<'_>],
    config: StructuredEntityAssocGraphConfig,
) -> Result<StructuredEntityAssocGraphCommit>
where
    C: Clock,
{
    validate_structured_entity_assoc_config(&config)?;
    let snapshot = vault.latest_seq();
    let collection = collection_name(&config.graph_id)?;
    let graph = PlainGraph::new(vault, &collection)?;
    let (nodes, domain_reports) = load_entity_nodes(vault, domains, snapshot, &config)?;
    if nodes.len() < 2 {
        return Err(loom_error(
            CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN,
            "entity association graph requires at least two structured entities",
        ));
    }

    let edges = build_knn_edges(&nodes, &config)?;
    let report = StructuredEntityAssocGraphReport {
        schema: "calyx.structured_entity_assoc_graph.v1".to_string(),
        graph_id: config.graph_id.clone(),
        collection: collection.clone(),
        edge_type: STRUCTURED_ENTITY_ASSOC_EDGE_TYPE.to_string(),
        source_snapshot: snapshot,
        domains: domain_reports,
        node_count: nodes.len(),
        directed_edge_count: edges.len(),
        graph_row_count: nodes.len() + edges.len() * 2 + 1,
        k: config.k,
        min_weight: config.min_weight,
        slot_sketch_dim: config.slot_sketch_dim,
        entity_sketch_dim: config.entity_sketch_dim,
        top_edges: top_report_edges(&edges, config.k),
    };

    let node_rows = node_rows(&graph, &nodes)?;
    let edge_rows = edge_rows(&graph, &edges)?;
    let report_key = structured_entity_assoc_report_key(&config.graph_id)?;
    let report_value = encode_structured_entity_assoc_report(&report)?;
    let sample_node_key = node_rows.first().map(|(key, _)| key.clone());
    let sample_edge_key = edge_rows.first().map(|(key, _)| key.clone());

    let mut pending_rows = pending_graph_rows(vault, snapshot, &node_rows)?;
    append_pending_graph_rows(vault, snapshot, &edge_rows, &mut pending_rows)?;
    let report_row_written = append_report_row(
        vault,
        snapshot,
        &report_key,
        &report_value,
        &mut pending_rows,
    )?;
    let node_rows_written = count_matching_rows(&pending_rows, &node_rows);
    let edge_rows_written = count_matching_rows(&pending_rows, &edge_rows);

    let committed_seq = if pending_rows.is_empty() {
        snapshot
    } else {
        let payload = ledger_payload(
            &report,
            node_rows_written,
            edge_rows_written,
            report_row_written,
            &report_key,
            &report_value,
        )?;
        let seq = vault.write_cf_batch_with_ledger_entry(
            pending_rows.clone(),
            EntryKind::Measure,
            SubjectId::Query(report_subject(&config.graph_id)),
            payload,
            ActorId::Service(LEDGER_ACTOR.to_string()),
        )?;
        vault.flush()?;
        seq
    };

    verify_source_of_truth(
        vault,
        &graph,
        committed_seq,
        &node_rows,
        &edge_rows,
        &report_key,
        &report_value,
        &report,
    )?;

    Ok(StructuredEntityAssocGraphCommit {
        graph_id: config.graph_id,
        collection,
        committed_seq,
        rows_written: pending_rows.len(),
        node_rows_written,
        edge_rows_written,
        report_row_written,
        verified_node_rows: node_rows.len(),
        verified_edge_rows: edge_rows.len(),
        report_key,
        report_value_blake3: hash_hex(&report_value),
        sample_node_key,
        sample_edge_key,
        report,
    })
}

fn load_entity_nodes<C>(
    vault: &AsterVault<C>,
    domains: &[StructuredEntityAssocDomain<'_>],
    snapshot: Seq,
    config: &StructuredEntityAssocGraphConfig,
) -> Result<(Vec<EntityNodeBuild>, Vec<StructuredEntityAssocDomainReport>)>
where
    C: Clock,
{
    if domains.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN,
            "entity association graph requires at least one domain",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut nodes = Vec::new();
    let mut reports = Vec::new();
    for input in domains {
        let domain = normalize_domain(input.domain)?;
        let slots = active_panel_slots(input.panel)?;
        if input.cx_ids.is_empty() {
            return Err(loom_error(
                CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN,
                format!("domain {domain} has no cx ids"),
            ));
        }
        for cx_id in input.cx_ids {
            if !seen.insert(*cx_id) {
                return Err(loom_error(
                    CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN,
                    format!("duplicate entity association cx id {cx_id}"),
                ));
            }
            let cx = vault.get(*cx_id, snapshot)?;
            if cx.panel_version != input.panel.version {
                return Err(loom_error(
                    CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN,
                    format!("domain {domain} cx {cx_id} panel version mismatch"),
                ));
            }
            let (embedding, slot_keys) = entity_embedding(&domain, &slots, &cx.slots, config)?;
            nodes.push(EntityNodeBuild {
                payload: StructuredEntityAssocNode {
                    schema: "calyx.structured_entity_assoc.node.v1".to_string(),
                    cx_id: *cx_id,
                    domain: domain.clone(),
                    panel_version: input.panel.version,
                    slot_count: slot_keys.len(),
                    entity_sketch_dim: config.entity_sketch_dim,
                    source_slot_keys: slot_keys,
                },
                embedding,
            });
        }
        reports.push(StructuredEntityAssocDomainReport {
            domain,
            panel_version: input.panel.version,
            cx_ids: input.cx_ids.to_vec(),
            active_slot_count: slots.len(),
        });
    }
    Ok((nodes, reports))
}

fn active_panel_slots(panel: &Panel) -> Result<Vec<(SlotId, String)>> {
    let slots = panel
        .slots
        .iter()
        .filter(|slot| slot.state == SlotState::Active)
        .map(|slot| (slot.slot_id, slot.slot_key.key().to_string()))
        .collect::<Vec<_>>();
    if panel.version == 0 || slots.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN,
            "entity association graph panels need a version and active slots",
        ));
    }
    Ok(slots)
}

fn entity_embedding(
    domain: &str,
    active_slots: &[(SlotId, String)],
    vectors: &BTreeMap<SlotId, calyx_core::SlotVector>,
    config: &StructuredEntityAssocGraphConfig,
) -> Result<(Vec<f32>, Vec<String>)> {
    let mut out = vec![0.0_f32; config.entity_sketch_dim];
    out[0] = 1.0;
    let scale = (active_slots.len() as f32).sqrt().recip();
    let mut slot_keys = Vec::new();
    for (slot_id, slot_key) in active_slots {
        let vector = vectors.get(slot_id).ok_or_else(|| {
            loom_error(
                CALYX_LOOM_SLOT_MISSING,
                format!("domain {domain} missing slot {slot_id}"),
            )
        })?;
        let (sketch, _) = sketch_slot_vector(*slot_id, slot_key, vector, config.slot_sketch_dim)?;
        for (component, value) in sketch
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, value)| *value != 0.0)
        {
            add_entity_feature(&mut out, domain, slot_key, component, value * scale)?;
        }
        slot_keys.push(slot_key.clone());
    }
    normalize_entity_embedding(domain, &mut out)?;
    Ok((out, slot_keys))
}

fn build_knn_edges(
    nodes: &[EntityNodeBuild],
    config: &StructuredEntityAssocGraphConfig,
) -> Result<Vec<StructuredEntityAssocReportEdge>> {
    let mut edges = Vec::new();
    for src in nodes {
        let mut candidates = Vec::new();
        for dst in nodes {
            if src.payload.cx_id == dst.payload.cx_id {
                continue;
            }
            let raw = agreement_scalar(&src.embedding, &dst.embedding)?;
            let weight = agreement_weight(raw)?;
            if weight >= config.min_weight {
                candidates.push((dst, raw, weight));
            }
        }
        candidates.sort_by(|left, right| {
            right
                .2
                .total_cmp(&left.2)
                .then_with(|| left.0.payload.cx_id.cmp(&right.0.payload.cx_id))
        });
        for (rank, (dst, raw, weight)) in candidates.into_iter().take(config.k).enumerate() {
            edges.push(StructuredEntityAssocReportEdge {
                schema: "calyx.structured_entity_assoc.edge.v1".to_string(),
                src: src.payload.cx_id,
                dst: dst.payload.cx_id,
                src_domain: src.payload.domain.clone(),
                dst_domain: dst.payload.domain.clone(),
                rank: rank + 1,
                raw_cosine: raw,
                weight,
            });
        }
    }
    if edges.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_ENTITY_ASSOC_GRAPH_EMPTY,
            "entity association graph produced no kNN edges",
        ));
    }
    Ok(edges)
}

fn node_rows<C>(
    graph: &PlainGraph<'_, C>,
    nodes: &[EntityNodeBuild],
) -> Result<Vec<(Vec<u8>, Vec<u8>)>>
where
    C: Clock,
{
    nodes
        .iter()
        .map(|node| {
            Ok((
                graph.node_key(node.payload.cx_id),
                encode_structured_entity_assoc_node(&node.payload)?,
            ))
        })
        .collect()
}

fn edge_rows<C>(
    graph: &PlainGraph<'_, C>,
    edges: &[StructuredEntityAssocReportEdge],
) -> Result<Vec<(Vec<u8>, Vec<u8>)>>
where
    C: Clock,
{
    let mut rows = Vec::with_capacity(edges.len() * 2);
    for edge in edges {
        let out_key = graph.edge_out_key(edge.src, STRUCTURED_ENTITY_ASSOC_EDGE_TYPE, edge.dst)?;
        let in_key = graph.edge_in_key(edge.dst, STRUCTURED_ENTITY_ASSOC_EDGE_TYPE, edge.src)?;
        rows.push((out_key.clone(), encode_structured_entity_assoc_edge(edge)?));
        rows.push((in_key, out_key));
    }
    Ok(rows)
}

fn top_report_edges(
    edges: &[StructuredEntityAssocReportEdge],
    limit: usize,
) -> Vec<StructuredEntityAssocReportEdge> {
    let mut out = edges.to_vec();
    out.sort_by(|left, right| {
        right
            .weight
            .total_cmp(&left.weight)
            .then_with(|| left.src.cmp(&right.src))
            .then_with(|| left.dst.cmp(&right.dst))
    });
    out.truncate(limit.min(out.len()));
    out
}

fn verify_source_of_truth<C>(
    vault: &AsterVault<C>,
    graph: &PlainGraph<'_, C>,
    seq: Seq,
    node_rows: &[(Vec<u8>, Vec<u8>)],
    edge_rows: &[(Vec<u8>, Vec<u8>)],
    report_key: &[u8],
    report_value: &[u8],
    report: &StructuredEntityAssocGraphReport,
) -> Result<()>
where
    C: Clock,
{
    for (key, expected) in node_rows {
        let actual = verify_row(vault, seq, key, expected, "entity association node")?;
        let decoded = decode_structured_entity_assoc_node(&actual)?;
        let expected_decoded = decode_structured_entity_assoc_node(expected)?;
        if decoded != expected_decoded {
            return Err(verify_failed("entity association node decoded mismatch"));
        }
    }
    for pair in edge_rows.chunks(2) {
        let (edge_key, expected) = &pair[0];
        let actual = verify_row(vault, seq, edge_key, expected, "entity association edge")?;
        let decoded = decode_structured_entity_assoc_edge(&actual)?;
        let expected_decoded = decode_structured_entity_assoc_edge(expected)?;
        if decoded != expected_decoded {
            return Err(verify_failed("entity association edge decoded mismatch"));
        }
        let (reverse_key, expected_forward_key) = &pair[1];
        verify_row(
            vault,
            seq,
            reverse_key,
            expected_forward_key,
            "entity association reverse edge",
        )?;
    }
    let actual_report = verify_row(
        vault,
        seq,
        report_key,
        report_value,
        "entity association report",
    )?;
    let decoded_report = decode_structured_entity_assoc_report(&actual_report)?;
    if decoded_report != *report {
        return Err(verify_failed("entity association report decoded mismatch"));
    }
    let assoc = graph.assoc_graph(seq)?;
    if assoc.node_count() != report.node_count || assoc.edge_count() != report.directed_edge_count {
        return Err(verify_failed("PlainGraph AssocGraph count mismatch"));
    }
    Ok(())
}

fn ledger_payload(
    report: &StructuredEntityAssocGraphReport,
    node_rows_written: usize,
    edge_rows_written: usize,
    report_row_written: bool,
    report_key: &[u8],
    report_value: &[u8],
) -> Result<Vec<u8>> {
    let payload = serde_json::to_vec(&json!({
        "mode": "structured entity association graph",
        "graph_id_hash": hash_hex(report.graph_id.as_bytes()),
        "collection_hash": hash_hex(report.collection.as_bytes()),
        "source_snapshot": report.source_snapshot,
        "input_hash": source_domains_hash(&report.domains),
        "node_count": report.node_count,
        "directed_edge_count": report.directed_edge_count,
        "node_rows_written": node_rows_written,
        "edge_rows_written": edge_rows_written,
        "report_row_written": report_row_written,
        "report_key_hash": hash_hex(report_key),
        "report_hash": hash_hex(report_value),
    }))
    .map_err(|error| CalyxError::aster_corrupt_shard(format!("encode assoc ledger: {error}")))?;
    RedactionPolicy::check_payload(&payload)?;
    Ok(payload)
}
