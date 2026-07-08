//! Durable agreement graph materialization for structured game panels.

use std::collections::{BTreeMap, BTreeSet};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{CalyxError, Clock, CxId, Panel, Result, Seq, SlotId, SlotState, VaultStore};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde_json::json;

use crate::LoomStore;
use crate::error::{
    CALYX_LOOM_AGREEMENT_GRAPH_EMPTY, CALYX_LOOM_DOMAIN_INVALID, CALYX_LOOM_SLOT_MISSING,
    CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH, loom_error,
};
use crate::structured_agreement_report::{
    EDGE_PREFIX, StructuredAgreementGraphCommit, StructuredAgreementGraphConfig,
    StructuredAgreementGraphEdge, StructuredAgreementGraphReport,
    decode_structured_agreement_graph_edge, decode_structured_agreement_graph_report,
    encode_structured_agreement_graph_report, structured_agreement_graph_edge_key,
    structured_agreement_graph_report_key, validate_structured_agreement_graph_config,
};
use crate::structured_report::normalize_domain;
use crate::structured_sketch::sketch_slot_vector;

const LEDGER_ACTOR: &str = "calyx-loom-structured-agreement";

pub fn materialize_structured_agreement_graph<C>(
    vault: &AsterVault<C>,
    domain: &str,
    panel: &Panel,
    cx_ids: &[CxId],
    config: StructuredAgreementGraphConfig,
) -> Result<StructuredAgreementGraphCommit>
where
    C: Clock,
{
    validate_structured_agreement_graph_config(config)?;
    let domain = normalize_domain(domain)?;
    let active_slots = active_panel_slots(panel)?;
    ensure_unique_cx_ids(cx_ids)?;

    let snapshot = vault.latest_seq();
    let mut store = LoomStore::new(config.cache_capacity);
    let slot_keys = active_slots
        .iter()
        .map(|(slot, key)| (slot.to_string(), key.clone()))
        .collect::<BTreeMap<_, _>>();

    for cx_id in cx_ids {
        let cx = vault.get(*cx_id, snapshot)?;
        if cx.panel_version != panel.version {
            return Err(loom_error(
                CALYX_LOOM_DOMAIN_INVALID,
                format!(
                    "domain {domain} cx {cx_id} panel version {} does not match panel {}",
                    cx.panel_version, panel.version
                ),
            ));
        }
        let mut slots = BTreeMap::new();
        for (slot_id, slot_key) in &active_slots {
            let vector = cx.slots.get(slot_id).ok_or_else(|| {
                loom_error(
                    CALYX_LOOM_SLOT_MISSING,
                    format!("domain {domain} cx {cx_id} missing slot {slot_id}"),
                )
            })?;
            let (sketch, _) =
                sketch_slot_vector(*slot_id, slot_key, vector, config.slot_sketch_dim)?;
            slots.insert(*slot_id, sketch);
        }
        store.weave(*cx_id, &slots)?;
    }

    let xterm_rows = store.xterm_kv_rows()?;
    let top_edges = strongest_edges(&store, &slot_keys, config)?;
    let report = StructuredAgreementGraphReport {
        schema: "calyx.structured_agreement_graph.v1".to_string(),
        domain: domain.clone(),
        panel_version: panel.version,
        source_snapshot: snapshot,
        source_cx_ids: cx_ids.to_vec(),
        n_lenses: active_slots.len(),
        n_constellations: cx_ids.len(),
        candidate_edge_count: store.agreement_graph()?.len(),
        edge_count: top_edges.len(),
        source_xterm_rows: xterm_rows.len(),
        slot_sketch_dim: config.slot_sketch_dim,
        min_weight: config.min_weight,
        top_n: config.top_n,
        slot_keys,
        top_edges,
    };

    let report_key = structured_agreement_graph_report_key(&domain, panel.version)?;
    let report_value = encode_structured_agreement_graph_report(&report)?;
    let edge_rows = edge_kv_rows(&domain, panel.version, &report.top_edges)?;
    let sample_edge_key = edge_rows.first().map(|(key, _)| key.clone());
    let sample_xterm_key = xterm_rows.first().map(|(key, _)| key.clone());

    let mut pending_rows = pending_xterm_rows(vault, snapshot, &xterm_rows)?;
    append_graph_rows(vault, snapshot, &edge_rows, &mut pending_rows)?;
    let report_row_written = append_graph_report_row(
        vault,
        snapshot,
        &report_key,
        &report_value,
        &mut pending_rows,
    )?;

    let xterm_rows_written = pending_rows
        .iter()
        .filter(|(cf, _, _)| *cf == ColumnFamily::XTerm)
        .count();
    let edge_rows_written = pending_rows
        .iter()
        .filter(|(cf, key, _)| *cf == ColumnFamily::Graph && key.starts_with(EDGE_PREFIX))
        .count();
    let committed_seq = if pending_rows.is_empty() {
        snapshot
    } else {
        let payload = ledger_payload(
            &report,
            xterm_rows_written,
            edge_rows_written,
            report_row_written,
            &report_key,
            &report_value,
        )?;
        let seq = vault.write_cf_batch_with_ledger_entry(
            pending_rows.clone(),
            EntryKind::Measure,
            SubjectId::Query(report_subject(&domain, panel.version)),
            payload,
            ActorId::Service(LEDGER_ACTOR.to_string()),
        )?;
        vault.flush()?;
        seq
    };

    verify_source_of_truth(
        vault,
        committed_seq,
        &xterm_rows,
        &edge_rows,
        &report_key,
        &report_value,
        &report,
    )?;

    Ok(StructuredAgreementGraphCommit {
        domain,
        committed_seq,
        rows_written: pending_rows.len(),
        xterm_rows_written,
        edge_rows_written,
        report_row_written,
        verified_xterm_rows: xterm_rows.len(),
        verified_edge_rows: edge_rows.len(),
        report_key,
        report_value_blake3: hash_hex(&report_value),
        sample_edge_key,
        sample_xterm_key,
        report,
    })
}

fn strongest_edges(
    store: &LoomStore,
    slot_keys: &BTreeMap<String, String>,
    config: StructuredAgreementGraphConfig,
) -> Result<Vec<StructuredAgreementGraphEdge>> {
    let mut edges = store.agreement_graph()?;
    edges.sort_by(|left, right| {
        right
            .agreement_weight
            .total_cmp(&left.agreement_weight)
            .then_with(|| right.n.cmp(&left.n))
            .then_with(|| left.a.cmp(&right.a))
            .then_with(|| left.b.cmp(&right.b))
    });
    let mut out = Vec::new();
    for edge in edges
        .into_iter()
        .filter(|edge| edge.agreement_weight >= config.min_weight)
        .take(config.top_n)
    {
        out.push(StructuredAgreementGraphEdge {
            rank: out.len() + 1,
            a: edge.a,
            b: edge.b,
            a_key: slot_label(slot_keys, edge.a)?,
            b_key: slot_label(slot_keys, edge.b)?,
            raw_mean_agreement: edge.raw_mean_agreement,
            mean_agreement: edge.mean_agreement,
            agreement_weight: edge.agreement_weight,
            support_n: edge.n,
        });
    }
    if out.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_AGREEMENT_GRAPH_EMPTY,
            format!(
                "no agreement edges met min_weight {} and top_n {}",
                config.min_weight, config.top_n
            ),
        ));
    }
    Ok(out)
}

fn slot_label(slot_keys: &BTreeMap<String, String>, slot: SlotId) -> Result<String> {
    slot_keys.get(&slot.to_string()).cloned().ok_or_else(|| {
        loom_error(
            CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
            format!("agreement graph edge references unknown slot {slot}"),
        )
    })
}

fn edge_kv_rows(
    domain: &str,
    panel_version: u32,
    edges: &[StructuredAgreementGraphEdge],
) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    edges
        .iter()
        .map(|edge| {
            Ok((
                structured_agreement_graph_edge_key(domain, panel_version, edge.a, edge.b)?,
                serde_json::to_vec(edge).map_err(|error| {
                    CalyxError::aster_corrupt_shard(format!(
                        "encode structured agreement edge: {error}"
                    ))
                })?,
            ))
        })
        .collect()
}

fn pending_xterm_rows<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    rows: &[(Vec<u8>, Vec<u8>)],
) -> Result<Vec<(ColumnFamily, Vec<u8>, Vec<u8>)>>
where
    C: Clock,
{
    let mut pending = Vec::new();
    for (key, value) in rows {
        match vault.read_cf_at(snapshot, ColumnFamily::XTerm, key)? {
            Some(existing) if existing == *value => {}
            Some(_) => {
                return Err(loom_error(
                    CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
                    format!(
                        "existing agreement xterm row {} differs from computed row",
                        hash_hex(key)
                    ),
                ));
            }
            None => pending.push((ColumnFamily::XTerm, key.clone(), value.clone())),
        }
    }
    Ok(pending)
}

fn append_graph_rows<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    rows: &[(Vec<u8>, Vec<u8>)],
    pending: &mut Vec<(ColumnFamily, Vec<u8>, Vec<u8>)>,
) -> Result<()>
where
    C: Clock,
{
    for (key, value) in rows {
        match vault.read_cf_at(snapshot, ColumnFamily::Graph, key)? {
            Some(existing) if existing == *value => {}
            _ => pending.push((ColumnFamily::Graph, key.clone(), value.clone())),
        }
    }
    Ok(())
}

fn append_graph_report_row<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
    value: &[u8],
    pending: &mut Vec<(ColumnFamily, Vec<u8>, Vec<u8>)>,
) -> Result<bool>
where
    C: Clock,
{
    match vault.read_cf_at(snapshot, ColumnFamily::Graph, key)? {
        Some(existing) if existing == value => Ok(false),
        _ => {
            pending.push((ColumnFamily::Graph, key.to_vec(), value.to_vec()));
            Ok(true)
        }
    }
}

fn verify_source_of_truth<C>(
    vault: &AsterVault<C>,
    seq: Seq,
    xterm_rows: &[(Vec<u8>, Vec<u8>)],
    edge_rows: &[(Vec<u8>, Vec<u8>)],
    report_key: &[u8],
    report_value: &[u8],
    report: &StructuredAgreementGraphReport,
) -> Result<()>
where
    C: Clock,
{
    for (key, expected) in xterm_rows {
        verify_row(
            vault,
            seq,
            ColumnFamily::XTerm,
            key,
            expected,
            "agreement xterm",
        )?;
    }
    for (key, expected) in edge_rows {
        let actual = verify_row(
            vault,
            seq,
            ColumnFamily::Graph,
            key,
            expected,
            "agreement edge",
        )?;
        let decoded = decode_structured_agreement_graph_edge(&actual)?;
        let expected_decoded = decode_structured_agreement_graph_edge(expected)?;
        if decoded != expected_decoded {
            return Err(loom_error(
                CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
                format!("agreement edge {} decoded state differs", hash_hex(key)),
            ));
        }
    }
    let actual_report = verify_row(
        vault,
        seq,
        ColumnFamily::Graph,
        report_key,
        report_value,
        "agreement report",
    )?;
    let decoded = decode_structured_agreement_graph_report(&actual_report)?;
    if decoded != *report {
        return Err(loom_error(
            CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
            "structured agreement graph report decoded state differs",
        ));
    }
    Ok(())
}

fn verify_row<C>(
    vault: &AsterVault<C>,
    seq: Seq,
    cf: ColumnFamily,
    key: &[u8],
    expected: &[u8],
    label: &str,
) -> Result<Vec<u8>>
where
    C: Clock,
{
    let actual = vault.read_cf_at(seq, cf, key)?.ok_or_else(|| {
        loom_error(
            CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
            format!("missing committed {label} row {}", hash_hex(key)),
        )
    })?;
    if actual != expected {
        return Err(loom_error(
            CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
            format!("{label} row {} failed readback", hash_hex(key)),
        ));
    }
    Ok(actual)
}

fn ledger_payload(
    report: &StructuredAgreementGraphReport,
    xterm_rows_written: usize,
    edge_rows_written: usize,
    report_row_written: bool,
    report_key: &[u8],
    report_value: &[u8],
) -> Result<Vec<u8>> {
    let payload = serde_json::to_vec(&json!({
        "mode": "structured agreement graph",
        "domain_hash": hash_hex(report.domain.as_bytes()),
        "panel_version": report.panel_version,
        "source_snapshot": report.source_snapshot,
        "input_hash": source_ids_hash(&report.source_cx_ids),
        "output_cfs": ["xterm", "graph"],
        "candidate_edge_count": report.candidate_edge_count,
        "edge_count": report.edge_count,
        "xterm_rows_written": xterm_rows_written,
        "edge_rows_written": edge_rows_written,
        "report_row_written": report_row_written,
        "report_key_hash": hash_hex(report_key),
        "report_hash": hash_hex(report_value),
    }))
    .map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("encode agreement ledger: {error}"))
    })?;
    RedactionPolicy::check_payload(&payload)?;
    Ok(payload)
}

fn active_panel_slots(panel: &Panel) -> Result<Vec<(SlotId, String)>> {
    if panel.version == 0 {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured agreement graph panel version must be greater than zero",
        ));
    }
    let slots = panel
        .slots
        .iter()
        .filter(|slot| slot.state == SlotState::Active)
        .map(|slot| (slot.slot_id, slot.slot_key.key().to_string()))
        .collect::<Vec<_>>();
    if slots.len() < 2 {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            format!(
                "structured agreement graph requires at least two active slots, found {}",
                slots.len()
            ),
        ));
    }
    Ok(slots)
}

fn ensure_unique_cx_ids(cx_ids: &[CxId]) -> Result<()> {
    if cx_ids.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured agreement graph requires at least one cx id",
        ));
    }
    let mut seen = BTreeSet::new();
    for cx_id in cx_ids {
        if !seen.insert(*cx_id) {
            return Err(loom_error(
                CALYX_LOOM_DOMAIN_INVALID,
                format!("duplicate structured agreement graph cx id {cx_id}"),
            ));
        }
    }
    Ok(())
}

fn report_subject(domain: &str, panel_version: u32) -> Vec<u8> {
    blake3::hash(format!("structured-agreement-graph:{domain}:{panel_version}").as_bytes())
        .as_bytes()
        .to_vec()
}

fn source_ids_hash(ids: &[CxId]) -> String {
    let mut hasher = blake3::Hasher::new();
    for id in ids {
        hasher.update(id.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

fn hash_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}
