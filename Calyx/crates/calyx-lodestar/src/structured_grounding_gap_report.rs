//! Durable structured-data grounding-gap reports over Aster world graphs.

use std::collections::BTreeMap;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::plain_graph::PlainGraph;
use calyx_aster::vault::AsterVault;
use calyx_core::{AnchorKind, Clock, CxId, Result as CoreResult, Seq};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::aster_bridge::AsterAssocNodeProps;
use crate::{
    GroundingGapReport, LodestarError, Result, groundedness_distance, grounding_gaps,
    read_structured_grounding_kernel_at,
};

const ACTOR: &str = "calyx-lodestar-structured-grounding-gap-report";
const KEY_PREFIX: &[u8] = b"structured-grounding-gap-report/v1";
const MISSING_ZONE: &str = "<missing-zone>";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredGroundingGapConfig {
    pub collection: String,
    pub kernel_key: Vec<u8>,
    pub anchor_kind: AnchorKind,
    pub max_anchor_distance: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredGroundingGapEntity {
    pub cx_id: CxId,
    pub label: Option<String>,
    pub kind: Option<String>,
    pub zone: Option<String>,
    pub grounded_distance: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredGroundingGapZone {
    pub zone: String,
    pub node_count: usize,
    pub direct_anchor_gap_count: usize,
    pub reachability_gap_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredGroundingGapRow {
    pub schema: String,
    pub issue: u64,
    pub collection: String,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub kernel_key_blake3: String,
    pub kernel_row_written_at_seq: Seq,
    pub graph_node_count: usize,
    pub graph_edge_count: usize,
    pub anchor_count: usize,
    pub max_anchor_distance: usize,
    pub direct_anchor_gaps: Vec<StructuredGroundingGapEntity>,
    pub reachability_gaps: Vec<StructuredGroundingGapEntity>,
    pub kernel_member_gaps: GroundingGapReport,
    pub zones: Vec<StructuredGroundingGapZone>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredGroundingGapRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub row: StructuredGroundingGapRow,
    pub value_blake3: String,
}

pub fn structured_grounding_gap_report_key(
    config: &StructuredGroundingGapConfig,
) -> Result<Vec<u8>> {
    validate_config(config)?;
    let mut key = Vec::new();
    key.extend_from_slice(KEY_PREFIX);
    push_len_prefixed(&mut key, config.collection.as_bytes());
    key.extend_from_slice(blake3::hash(&config.kernel_key).as_bytes());
    push_len_prefixed(&mut key, config.anchor_kind.grounding_key().as_bytes());
    key.extend_from_slice(&(config.max_anchor_distance as u64).to_be_bytes());
    Ok(key)
}

pub fn materialize_structured_grounding_gap_report<C>(
    vault: &AsterVault<C>,
    config: StructuredGroundingGapConfig,
) -> Result<StructuredGroundingGapRun>
where
    C: Clock,
{
    validate_config(&config)?;
    let source_snapshot_seq = vault.latest_seq();
    let kernel_row =
        read_structured_grounding_kernel_at(vault, source_snapshot_seq, &config.kernel_key)?
            .ok_or_else(|| LodestarError::KernelGroundingGapReportNotFound {
                detail: "structured grounding kernel row was not found for gap report".to_string(),
            })?;
    if kernel_row.collection != config.collection {
        return Err(LodestarError::KernelInvalidParams {
            detail: format!(
                "kernel row collection {} does not match requested collection {}",
                kernel_row.collection, config.collection
            ),
        });
    }

    let graph_store = PlainGraph::new(vault, &config.collection)?;
    let graph = graph_store.assoc_graph(source_snapshot_seq)?;
    if graph.is_empty() {
        return Err(LodestarError::KernelEmptyGraph);
    }
    let source = read_all_node_props(&graph_store, source_snapshot_seq, graph.node_ids())?;
    let anchors = source
        .iter()
        .filter_map(|(id, props)| props.anchors.contains(&config.anchor_kind).then_some(*id))
        .collect::<Vec<_>>();
    let distances = grounding_distances(&graph, &source, &anchors, config.max_anchor_distance)?;
    let direct_anchor_gaps = source
        .iter()
        .filter_map(|(id, props)| {
            (!props.anchors.contains(&config.anchor_kind))
                .then(|| entity(*id, props, distances[id]))
        })
        .collect::<Vec<_>>();
    let reachability_gaps = source
        .iter()
        .filter_map(|(id, props)| distances[id].is_none().then(|| entity(*id, props, None)))
        .collect::<Vec<_>>();
    let zones = zone_report(&source, &direct_anchor_gaps, &reachability_gaps);
    let kernel_member_gaps = grounding_gaps(
        &kernel_row.kernel,
        &graph,
        &anchors,
        config.max_anchor_distance,
    )?;

    let key = structured_grounding_gap_report_key(&config)?;
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let row = StructuredGroundingGapRow {
        schema: "calyx.structured_grounding_gap_report.v1".to_string(),
        issue: 1401,
        collection: config.collection,
        source_snapshot_seq,
        written_at_seq: predicted_write_seq,
        kernel_key_blake3: blake3::hash(&config.kernel_key).to_hex().to_string(),
        kernel_row_written_at_seq: kernel_row.written_at_seq,
        graph_node_count: graph.node_count(),
        graph_edge_count: graph.edge_count(),
        anchor_count: anchors.len(),
        max_anchor_distance: config.max_anchor_distance,
        direct_anchor_gaps,
        reachability_gaps,
        kernel_member_gaps,
        zones,
    };
    let value = serde_json::to_vec(&row).map_err(codec_error)?;
    let write_seq = vault.write_cf_batch_with_ledger_entry(
        [(ColumnFamily::Kernel, key.clone(), value.clone())],
        EntryKind::Kernel,
        SubjectId::Kernel(subject_hash(&key, &row)),
        ledger_payload(&row)?,
        ActorId::Service(ACTOR.to_string()),
    )?;
    vault.flush()?;
    let readback =
        read_structured_grounding_gap_report_at(vault, write_seq, &key)?.ok_or_else(|| {
            LodestarError::KernelGroundingGapReportNotFound {
                detail: "structured grounding-gap report row was absent after write".to_string(),
            }
        })?;
    if readback != row {
        return Err(LodestarError::KernelArtifactCodec {
            detail: "structured grounding-gap report readback differed".to_string(),
        });
    }
    Ok(StructuredGroundingGapRun {
        key,
        source_snapshot_seq,
        write_seq,
        row,
        value_blake3: blake3::hash(&value).to_hex().to_string(),
    })
}

pub fn read_structured_grounding_gap_report_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<StructuredGroundingGapRow>>
where
    C: Clock,
{
    let Some(bytes) = vault.read_cf_at(snapshot, ColumnFamily::Kernel, key)? else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(codec_error)
}

fn read_all_node_props<C: Clock>(
    graph: &PlainGraph<'_, C>,
    snapshot: Seq,
    ids: impl Iterator<Item = CxId>,
) -> Result<BTreeMap<CxId, AsterAssocNodeProps>> {
    let mut out = BTreeMap::new();
    for id in ids {
        let bytes =
            graph
                .get_node(snapshot, id)?
                .ok_or_else(|| LodestarError::KernelInvalidParams {
                    detail: format!("graph node {id} disappeared at snapshot {snapshot}"),
                })?;
        let props: AsterAssocNodeProps = serde_json::from_slice(&bytes).map_err(codec_error)?;
        out.insert(id, props);
    }
    Ok(out)
}

fn grounding_distances(
    graph: &calyx_paths::AssocGraph,
    source: &BTreeMap<CxId, AsterAssocNodeProps>,
    anchors: &[CxId],
    max_anchor_distance: usize,
) -> Result<BTreeMap<CxId, Option<usize>>> {
    let mut out = BTreeMap::new();
    for id in source.keys() {
        out.insert(
            *id,
            groundedness_distance(graph, *id, anchors, max_anchor_distance)?,
        );
    }
    Ok(out)
}

fn entity(
    cx_id: CxId,
    props: &AsterAssocNodeProps,
    grounded_distance: Option<usize>,
) -> StructuredGroundingGapEntity {
    StructuredGroundingGapEntity {
        cx_id,
        label: props.metadata.get("label").cloned(),
        kind: props.metadata.get("kind").cloned(),
        zone: props.metadata.get("zone").cloned(),
        grounded_distance,
    }
}

fn zone_report(
    source: &BTreeMap<CxId, AsterAssocNodeProps>,
    direct_gaps: &[StructuredGroundingGapEntity],
    reachability_gaps: &[StructuredGroundingGapEntity],
) -> Vec<StructuredGroundingGapZone> {
    let mut zones = BTreeMap::<String, StructuredGroundingGapZone>::new();
    for props in source.values() {
        let zone = zone_key(props.metadata.get("zone"));
        zones
            .entry(zone.clone())
            .or_insert(StructuredGroundingGapZone {
                zone,
                node_count: 0,
                direct_anchor_gap_count: 0,
                reachability_gap_count: 0,
            })
            .node_count += 1;
    }
    for gap in direct_gaps {
        let zone = zone_key(gap.zone.as_ref());
        if let Some(row) = zones.get_mut(&zone) {
            row.direct_anchor_gap_count += 1;
        }
    }
    for gap in reachability_gaps {
        let zone = zone_key(gap.zone.as_ref());
        if let Some(row) = zones.get_mut(&zone) {
            row.reachability_gap_count += 1;
        }
    }
    zones.into_values().collect()
}

fn zone_key(value: Option<&String>) -> String {
    value
        .filter(|zone| !zone.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| MISSING_ZONE.to_string())
}

fn validate_config(config: &StructuredGroundingGapConfig) -> Result<()> {
    if config.collection.trim().is_empty()
        || config.kernel_key.is_empty()
        || config.max_anchor_distance == 0
    {
        return Err(LodestarError::KernelInvalidParams {
            detail: "structured grounding-gap report requires collection, kernel_key, and max_anchor_distance > 0".to_string(),
        });
    }
    Ok(())
}

fn ledger_payload(row: &StructuredGroundingGapRow) -> CoreResult<Vec<u8>> {
    let value = serde_json::to_vec(&json!({
        "mode": "grounding_gap_report",
        "collection": row.collection,
        "nodes": row.graph_node_count,
        "anchors": row.anchor_count,
        "direct_anchor_gaps": row.direct_anchor_gaps.len(),
        "reachability_gaps": row.reachability_gaps.len(),
        "kernel_member_gaps": row.kernel_member_gaps.gaps.len(),
        "zones": row.zones.len(),
    }))
    .map_err(|error| {
        calyx_core::CalyxError::aster_corrupt_shard(format!("encode grounding-gap ledger: {error}"))
    })?;
    RedactionPolicy::check_payload(&value)?;
    Ok(value)
}

fn subject_hash(key: &[u8], row: &StructuredGroundingGapRow) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(key);
    for gap in &row.direct_anchor_gaps {
        hasher.update(gap.cx_id.as_bytes());
    }
    for gap in &row.reachability_gaps {
        hasher.update(gap.cx_id.as_bytes());
    }
    hasher.finalize().as_bytes().to_vec()
}

fn push_len_prefixed(key: &mut Vec<u8>, value: &[u8]) {
    key.extend_from_slice(&(value.len() as u32).to_be_bytes());
    key.extend_from_slice(value);
}

fn codec_error(error: serde_json::Error) -> LodestarError {
    LodestarError::KernelArtifactCodec {
        detail: format!("structured grounding-gap report JSON codec: {error}"),
    }
}
