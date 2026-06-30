use calyx_aster::cf::ColumnFamily;
use calyx_aster::plain_graph::{GraphEdgeCommit, PlainGraph};
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, CxId, Result, Seq, SlotId};
use serde::{Deserialize, Serialize};

use super::{
    CONTENT_GRAPH_DUPLICATE_EDGE, CONTENT_GRAPH_SIMILAR_EDGE, ContentGraphItem,
    ContentRelationshipEdge, ContentRelationshipKind, EDGE_SCHEMA, NODE_SCHEMA, validate_item,
};
use crate::error::{
    CALYX_LOOM_CONTENT_GRAPH_ITEM_MISSING, CALYX_LOOM_CONTENT_GRAPH_ROW_CORRUPT,
    CALYX_LOOM_CONTENT_GRAPH_VERIFY_FAILED, loom_error,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct ContentGraphNode {
    schema: String,
    cx_id: CxId,
    asset_id: String,
    title: String,
    slots: Vec<ContentGraphSlot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ContentGraphSlot {
    slot_id: SlotId,
    dense: Vec<f32>,
}

pub(super) fn verify_node<C>(
    graph: &PlainGraph<'_, C>,
    snapshot: Seq,
    id: CxId,
    expected: &ContentGraphNode,
) -> Result<()>
where
    C: Clock,
{
    let actual = graph
        .get_node(snapshot, id)?
        .ok_or_else(|| verify_failed(format!("node {id} missing after write")))?;
    let decoded: ContentGraphNode = decode_json(&actual, "content graph node")?;
    if &decoded == expected {
        Ok(())
    } else {
        Err(verify_failed(format!("node {id} readback mismatch")))
    }
}

pub(super) fn verify_edge<C>(
    graph: &PlainGraph<'_, C>,
    vault: &AsterVault<C>,
    snapshot: Seq,
    edge_type: &str,
    expected: &ContentRelationshipEdge,
    commit: &GraphEdgeCommit,
) -> Result<()>
where
    C: Clock,
{
    let actual = graph
        .get_edge(snapshot, expected.src, edge_type, expected.dst)?
        .ok_or_else(|| {
            verify_failed(format!("edge {} -> {} missing", expected.src, expected.dst))
        })?;
    let decoded: ContentRelationshipEdge = decode_json(&actual, "content graph edge")?;
    if &decoded != expected {
        return Err(verify_failed(format!(
            "edge {} -> {} readback mismatch",
            expected.src, expected.dst
        )));
    }
    let reverse = vault
        .read_cf_at(snapshot, ColumnFamily::Graph, &commit.reverse_key)?
        .ok_or_else(|| verify_failed("reverse graph edge missing"))?;
    if reverse == commit.edge_key {
        Ok(())
    } else {
        Err(verify_failed(
            "reverse graph edge does not point at forward key",
        ))
    }
}

pub(super) fn decode_edge_row(source: CxId, bytes: &[u8]) -> Result<ContentRelationshipEdge> {
    let edge: ContentRelationshipEdge = decode_json(bytes, "content graph edge")?;
    if edge.schema != EDGE_SCHEMA || (edge.src != source && edge.dst != source) {
        return Err(loom_error(
            CALYX_LOOM_CONTENT_GRAPH_ROW_CORRUPT,
            format!("content relationship row does not belong to source {source}"),
        ));
    }
    Ok(edge)
}

pub(super) fn node_from_item(item: &ContentGraphItem) -> ContentGraphNode {
    ContentGraphNode {
        schema: NODE_SCHEMA.to_string(),
        cx_id: item.cx_id,
        asset_id: item.asset_id.clone(),
        title: item.title.clone(),
        slots: item
            .slots
            .iter()
            .map(|(slot_id, dense)| ContentGraphSlot {
                slot_id: *slot_id,
                dense: dense.clone(),
            })
            .collect(),
    }
}

pub(super) fn item_from_node(
    expected_id: CxId,
    node: ContentGraphNode,
) -> Result<ContentGraphItem> {
    if node.schema != NODE_SCHEMA || node.cx_id != expected_id {
        return Err(loom_error(
            CALYX_LOOM_CONTENT_GRAPH_ROW_CORRUPT,
            format!("content graph node key {expected_id} does not match payload"),
        ));
    }
    let item = ContentGraphItem {
        cx_id: node.cx_id,
        asset_id: node.asset_id,
        title: node.title,
        slots: node
            .slots
            .into_iter()
            .map(|slot| (slot.slot_id, slot.dense))
            .collect(),
    };
    validate_item(&item)?;
    Ok(item)
}

pub(super) fn item_from_node_bytes(expected_id: CxId, bytes: &[u8]) -> Result<ContentGraphItem> {
    let node: ContentGraphNode = decode_json(bytes, "content graph node")?;
    item_from_node(expected_id, node)
}

pub(super) fn encode_json<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|error| {
        loom_error(
            CALYX_LOOM_CONTENT_GRAPH_ROW_CORRUPT,
            format!("encode content graph row: {error}"),
        )
    })
}

fn decode_json<T: for<'de> Deserialize<'de>>(bytes: &[u8], label: &str) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|error| {
        loom_error(
            CALYX_LOOM_CONTENT_GRAPH_ROW_CORRUPT,
            format!("decode {label}: {error}"),
        )
    })
}

pub(super) fn edge_type(relation: ContentRelationshipKind) -> &'static str {
    match relation {
        ContentRelationshipKind::Duplicate => CONTENT_GRAPH_DUPLICATE_EDGE,
        ContentRelationshipKind::Similar => CONTENT_GRAPH_SIMILAR_EDGE,
    }
}

pub(super) fn compare_edges(
    left: &ContentRelationshipEdge,
    right: &ContentRelationshipEdge,
) -> std::cmp::Ordering {
    right
        .score
        .total_cmp(&left.score)
        .then_with(|| relation_rank(left.relation).cmp(&relation_rank(right.relation)))
        .then_with(|| left.dst.cmp(&right.dst))
        .then_with(|| left.src.cmp(&right.src))
}

pub(super) fn first_duplicate(
    edges: &[ContentRelationshipEdge],
) -> Option<&ContentRelationshipEdge> {
    edges
        .iter()
        .find(|edge| edge.relation == ContentRelationshipKind::Duplicate)
}

fn relation_rank(relation: ContentRelationshipKind) -> u8 {
    match relation {
        ContentRelationshipKind::Duplicate => 0,
        ContentRelationshipKind::Similar => 1,
    }
}

pub(super) fn missing_item(id: CxId) -> calyx_core::CalyxError {
    loom_error(
        CALYX_LOOM_CONTENT_GRAPH_ITEM_MISSING,
        format!("content graph item {id} is absent"),
    )
}

fn verify_failed(message: impl Into<String>) -> calyx_core::CalyxError {
    loom_error(CALYX_LOOM_CONTENT_GRAPH_VERIFY_FAILED, message)
}
