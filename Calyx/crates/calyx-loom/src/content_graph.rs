//! Durable content relationship graph for import-time dedup and more-like-this.

#[path = "content_graph_support.rs"]
mod content_graph_support;

use std::collections::BTreeMap;

use calyx_aster::plain_graph::PlainGraph;
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, Constellation, CxId, Result, Seq, SlotId};
use serde::{Deserialize, Serialize};

use crate::cross_term::{agreement_scalar, agreement_weight};
use crate::error::{
    CALYX_LOOM_CONTENT_GRAPH_INVALID_CONFIG, CALYX_LOOM_CONTENT_GRAPH_INVALID_ITEM,
    CALYX_LOOM_CONTENT_GRAPH_ITEM_EXISTS, loom_error,
};
use content_graph_support::{
    compare_edges, decode_edge_row, edge_type, encode_json, first_duplicate, item_from_node_bytes,
    missing_item, node_from_item, verify_edge, verify_node,
};

pub const CONTENT_GRAPH_COLLECTION: &str = "loom.content.relationships.v1";
pub const CONTENT_GRAPH_DUPLICATE_EDGE: &str = "duplicate";
pub const CONTENT_GRAPH_SIMILAR_EDGE: &str = "similar";

pub(super) const NODE_SCHEMA: &str = "calyx.loom.content_graph.node.v1";
pub(super) const EDGE_SCHEMA: &str = "calyx.loom.content_graph.edge.v1";
const DEFAULT_SCAN_LIMIT: usize = 4096;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContentGraphConfig {
    pub duplicate_threshold: f32,
    pub similar_threshold: f32,
    pub max_neighbors: usize,
}

impl Default for ContentGraphConfig {
    fn default() -> Self {
        Self {
            duplicate_threshold: 0.97,
            similar_threshold: 0.75,
            max_neighbors: 16,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContentGraphItem {
    pub cx_id: CxId,
    pub asset_id: String,
    pub title: String,
    pub slots: BTreeMap<SlotId, Vec<f32>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlotAgreement {
    pub slot_id: SlotId,
    pub cosine: f32,
    pub weight: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentRelationshipKind {
    Duplicate,
    Similar,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContentRelationshipEdge {
    pub schema: String,
    pub relation: ContentRelationshipKind,
    pub src: CxId,
    pub dst: CxId,
    pub src_asset_id: String,
    pub dst_asset_id: String,
    pub score: f32,
    pub shared_slots: Vec<SlotAgreement>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContentGraphImportReport {
    pub imported: CxId,
    pub snapshot_before: Seq,
    pub snapshot_after: Seq,
    pub compared_items: usize,
    pub written_edges: usize,
    pub duplicate: Option<ContentRelationshipEdge>,
    pub neighbors: Vec<ContentRelationshipEdge>,
}

pub fn content_item_from_constellation(
    cx: &Constellation,
    asset_id: impl Into<String>,
    title: impl Into<String>,
) -> Result<ContentGraphItem> {
    let slots = cx
        .slots
        .iter()
        .filter_map(|(slot, vector)| vector.as_dense().map(|dense| (*slot, dense.to_vec())))
        .collect::<BTreeMap<_, _>>();
    let item = ContentGraphItem {
        cx_id: cx.cx_id,
        asset_id: asset_id.into(),
        title: title.into(),
        slots,
    };
    validate_item(&item)?;
    Ok(item)
}

pub fn import_content_graph_item<C>(
    vault: &AsterVault<C>,
    item: ContentGraphItem,
    config: &ContentGraphConfig,
) -> Result<ContentGraphImportReport>
where
    C: Clock,
{
    config.validate()?;
    validate_item(&item)?;
    let graph = PlainGraph::new(vault, CONTENT_GRAPH_COLLECTION)?;
    let before = vault.latest_seq();
    if graph.get_node(before, item.cx_id)?.is_some() {
        return Err(loom_error(
            CALYX_LOOM_CONTENT_GRAPH_ITEM_EXISTS,
            format!("content graph item {} already exists", item.cx_id),
        ));
    }

    let existing = load_items(&graph, before)?;
    let candidates = scored_candidates(&item, &existing, config)?;
    let selected: Vec<_> = candidates
        .iter()
        .take(config.max_neighbors)
        .cloned()
        .collect();

    let expected_node = node_from_item(&item);
    graph.put_node(item.cx_id, &encode_json(&expected_node)?)?;
    verify_node(&graph, vault.latest_seq(), item.cx_id, &expected_node)?;

    let mut commits = Vec::with_capacity(selected.len());
    for edge in &selected {
        let edge_type = edge_type(edge.relation);
        let value = encode_json(edge)?;
        let commit = graph.put_edge(edge.src, edge_type, edge.dst, &value)?;
        verify_edge(&graph, vault, commit.seq, edge_type, edge, &commit)?;
        commits.push(commit);
    }

    let after = vault.latest_seq();
    let neighbors = more_like_this_at(vault, after, item.cx_id, config.max_neighbors)?;
    let duplicate = first_duplicate(&neighbors).cloned();

    Ok(ContentGraphImportReport {
        imported: item.cx_id,
        snapshot_before: before,
        snapshot_after: after,
        compared_items: existing.len(),
        written_edges: commits.len(),
        duplicate,
        neighbors,
    })
}

pub fn more_like_this<C>(
    vault: &AsterVault<C>,
    source: CxId,
    limit: usize,
) -> Result<Vec<ContentRelationshipEdge>>
where
    C: Clock,
{
    more_like_this_at(vault, vault.latest_seq(), source, limit)
}

fn more_like_this_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    source: CxId,
    limit: usize,
) -> Result<Vec<ContentRelationshipEdge>>
where
    C: Clock,
{
    if limit == 0 {
        return Err(loom_error(
            CALYX_LOOM_CONTENT_GRAPH_INVALID_CONFIG,
            "more_like_this limit must be greater than zero",
        ));
    }
    let graph = PlainGraph::new(vault, CONTENT_GRAPH_COLLECTION)?;
    graph
        .get_node(snapshot, source)?
        .ok_or_else(|| missing_item(source))?;
    let mut out = Vec::new();
    for edge_type in [CONTENT_GRAPH_DUPLICATE_EDGE, CONTENT_GRAPH_SIMILAR_EDGE] {
        let rows = graph.out_neighbors(snapshot, source, Some(edge_type), DEFAULT_SCAN_LIMIT)?;
        for row in rows {
            out.push(decode_edge_row(source, &row.value)?);
        }
        let rows = graph.in_neighbors(snapshot, source, Some(edge_type), DEFAULT_SCAN_LIMIT)?;
        for row in rows {
            out.push(decode_edge_row(source, &row.value)?);
        }
    }
    out.sort_by(compare_edges);
    out.truncate(limit);
    Ok(out)
}

fn load_items<C>(graph: &PlainGraph<'_, C>, snapshot: Seq) -> Result<Vec<ContentGraphItem>>
where
    C: Clock,
{
    let projection = graph.csr_projection(snapshot)?;
    projection
        .nodes
        .into_iter()
        .map(|id| {
            let bytes = graph
                .get_node(snapshot, id)?
                .ok_or_else(|| missing_item(id))?;
            item_from_node_bytes(id, &bytes)
        })
        .collect()
}

fn scored_candidates(
    item: &ContentGraphItem,
    existing: &[ContentGraphItem],
    config: &ContentGraphConfig,
) -> Result<Vec<ContentRelationshipEdge>> {
    let mut candidates = Vec::new();
    for candidate in existing {
        if let Some(edge) = relationship_edge(item, candidate, config)? {
            candidates.push(edge);
        }
    }
    candidates.sort_by(compare_edges);
    Ok(candidates)
}

fn relationship_edge(
    src: &ContentGraphItem,
    dst: &ContentGraphItem,
    config: &ContentGraphConfig,
) -> Result<Option<ContentRelationshipEdge>> {
    let mut agreements = Vec::new();
    for (slot, left) in &src.slots {
        let Some(right) = dst.slots.get(slot) else {
            continue;
        };
        let cosine = agreement_scalar(left, right)?;
        agreements.push(SlotAgreement {
            slot_id: *slot,
            cosine,
            weight: agreement_weight(cosine)?,
        });
    }
    if agreements.is_empty() {
        return Ok(None);
    }
    let score = agreements.iter().map(|slot| slot.cosine).sum::<f32>() / agreements.len() as f32;
    let relation = if score >= config.duplicate_threshold {
        ContentRelationshipKind::Duplicate
    } else if score >= config.similar_threshold {
        ContentRelationshipKind::Similar
    } else {
        return Ok(None);
    };
    Ok(Some(ContentRelationshipEdge {
        schema: EDGE_SCHEMA.to_string(),
        relation,
        src: src.cx_id,
        dst: dst.cx_id,
        src_asset_id: src.asset_id.clone(),
        dst_asset_id: dst.asset_id.clone(),
        score,
        shared_slots: agreements,
    }))
}

fn validate_item(item: &ContentGraphItem) -> Result<()> {
    if item.asset_id.trim().is_empty() || item.title.trim().is_empty() || item.slots.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_CONTENT_GRAPH_INVALID_ITEM,
            format!(
                "content graph item {} is missing id, title, or slots",
                item.cx_id
            ),
        ));
    }
    for (slot, vector) in &item.slots {
        validate_vector(*slot, vector)?;
    }
    Ok(())
}

fn validate_vector(slot: SlotId, vector: &[f32]) -> Result<()> {
    if vector.is_empty() || vector.iter().any(|value| !value.is_finite()) {
        return Err(loom_error(
            CALYX_LOOM_CONTENT_GRAPH_INVALID_ITEM,
            format!("slot {slot} must contain finite dense values"),
        ));
    }
    if vector.iter().map(|value| value * value).sum::<f32>() <= f32::EPSILON {
        return Err(loom_error(
            CALYX_LOOM_CONTENT_GRAPH_INVALID_ITEM,
            format!("slot {slot} must be non-zero"),
        ));
    }
    Ok(())
}

impl ContentGraphConfig {
    pub fn validate(&self) -> Result<()> {
        if self.max_neighbors == 0
            || !self.duplicate_threshold.is_finite()
            || !self.similar_threshold.is_finite()
            || !(-1.0..=1.0).contains(&self.duplicate_threshold)
            || !(-1.0..=1.0).contains(&self.similar_threshold)
            || self.duplicate_threshold < self.similar_threshold
        {
            return Err(loom_error(
                CALYX_LOOM_CONTENT_GRAPH_INVALID_CONFIG,
                "content graph thresholds must be finite, ordered, and in -1.0..=1.0",
            ));
        }
        Ok(())
    }
}
