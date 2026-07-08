//! Report rows and payloads for structured entity association graphs.

use calyx_core::{CalyxError, CxId, Result, Seq};
use serde::{Deserialize, Serialize};

use crate::error::{CALYX_LOOM_ENTITY_ASSOC_INVALID_CONFIG, loom_error};

pub const STRUCTURED_ENTITY_ASSOC_GRAPH_COLLECTION_PREFIX: &str = "loom.structured.entity_assoc.v1";
pub const STRUCTURED_ENTITY_ASSOC_EDGE_TYPE: &str = "knn";

const DEFAULT_GRAPH_ID: &str = "game-structured-entities";
const DEFAULT_K: usize = 2;
const DEFAULT_MIN_WEIGHT: f32 = 0.0;
const DEFAULT_SLOT_SKETCH_DIM: usize = 16;
const DEFAULT_ENTITY_SKETCH_DIM: usize = 128;
const REPORT_PREFIX: &[u8] = b"calyx_loom\0structured_entity_assoc_report\0v1\0";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredEntityAssocGraphConfig {
    pub graph_id: String,
    pub k: usize,
    pub min_weight: f32,
    pub slot_sketch_dim: usize,
    pub entity_sketch_dim: usize,
}

impl Default for StructuredEntityAssocGraphConfig {
    fn default() -> Self {
        Self {
            graph_id: DEFAULT_GRAPH_ID.to_string(),
            k: DEFAULT_K,
            min_weight: DEFAULT_MIN_WEIGHT,
            slot_sketch_dim: DEFAULT_SLOT_SKETCH_DIM,
            entity_sketch_dim: DEFAULT_ENTITY_SKETCH_DIM,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredEntityAssocGraphCommit {
    pub graph_id: String,
    pub collection: String,
    pub committed_seq: Seq,
    pub rows_written: usize,
    pub node_rows_written: usize,
    pub edge_rows_written: usize,
    pub report_row_written: bool,
    pub verified_node_rows: usize,
    pub verified_edge_rows: usize,
    pub report_key: Vec<u8>,
    pub report_value_blake3: String,
    pub sample_node_key: Option<Vec<u8>>,
    pub sample_edge_key: Option<Vec<u8>>,
    pub report: StructuredEntityAssocGraphReport,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredEntityAssocGraphReport {
    pub schema: String,
    pub graph_id: String,
    pub collection: String,
    pub edge_type: String,
    pub source_snapshot: Seq,
    pub domains: Vec<StructuredEntityAssocDomainReport>,
    pub node_count: usize,
    pub directed_edge_count: usize,
    pub graph_row_count: usize,
    pub k: usize,
    pub min_weight: f32,
    pub slot_sketch_dim: usize,
    pub entity_sketch_dim: usize,
    pub top_edges: Vec<StructuredEntityAssocReportEdge>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredEntityAssocDomainReport {
    pub domain: String,
    pub panel_version: u32,
    pub cx_ids: Vec<CxId>,
    pub active_slot_count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredEntityAssocNode {
    pub schema: String,
    pub cx_id: CxId,
    pub domain: String,
    pub panel_version: u32,
    pub slot_count: usize,
    pub entity_sketch_dim: usize,
    pub source_slot_keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredEntityAssocReportEdge {
    pub schema: String,
    pub src: CxId,
    pub dst: CxId,
    pub src_domain: String,
    pub dst_domain: String,
    pub rank: usize,
    pub raw_cosine: f32,
    pub weight: f32,
}

pub(crate) fn validate_structured_entity_assoc_config(
    config: &StructuredEntityAssocGraphConfig,
) -> Result<()> {
    if config.graph_id.trim().is_empty()
        || config.k == 0
        || config.slot_sketch_dim < 4
        || config.entity_sketch_dim < 8
        || !(0.0..=1.0).contains(&config.min_weight)
        || !config.min_weight.is_finite()
    {
        return Err(loom_error(
            CALYX_LOOM_ENTITY_ASSOC_INVALID_CONFIG,
            "entity association graph config must be finite and non-empty",
        ));
    }
    collection_name(&config.graph_id)?;
    Ok(())
}

pub fn structured_entity_assoc_report_key(graph_id: &str) -> Result<Vec<u8>> {
    let graph_id = validate_graph_id(graph_id)?;
    let bytes = graph_id.as_bytes();
    let len = u32::try_from(bytes.len()).map_err(|_| {
        loom_error(
            CALYX_LOOM_ENTITY_ASSOC_INVALID_CONFIG,
            format!("graph id is too large: {} bytes", bytes.len()),
        )
    })?;
    let mut key = Vec::with_capacity(REPORT_PREFIX.len() + 4 + bytes.len());
    key.extend_from_slice(REPORT_PREFIX);
    key.extend_from_slice(&len.to_be_bytes());
    key.extend_from_slice(bytes);
    Ok(key)
}

pub(crate) fn collection_name(graph_id: &str) -> Result<String> {
    let graph_id = validate_graph_id(graph_id)?;
    Ok(format!(
        "{STRUCTURED_ENTITY_ASSOC_GRAPH_COLLECTION_PREFIX}.{graph_id}"
    ))
}

pub(crate) fn encode_structured_entity_assoc_report(
    report: &StructuredEntityAssocGraphReport,
) -> Result<Vec<u8>> {
    serde_json::to_vec(report).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("encode entity association report: {error}"))
    })
}

pub(crate) fn encode_structured_entity_assoc_node(
    node: &StructuredEntityAssocNode,
) -> Result<Vec<u8>> {
    serde_json::to_vec(node).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("encode entity association node: {error}"))
    })
}

pub(crate) fn encode_structured_entity_assoc_edge(
    edge: &StructuredEntityAssocReportEdge,
) -> Result<Vec<u8>> {
    serde_json::to_vec(edge).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("encode entity association edge: {error}"))
    })
}

pub fn decode_structured_entity_assoc_report(
    bytes: &[u8],
) -> Result<StructuredEntityAssocGraphReport> {
    serde_json::from_slice(bytes).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("decode entity association report: {error}"))
    })
}

pub fn decode_structured_entity_assoc_node(bytes: &[u8]) -> Result<StructuredEntityAssocNode> {
    serde_json::from_slice(bytes).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("decode entity association node: {error}"))
    })
}

pub fn decode_structured_entity_assoc_edge(
    bytes: &[u8],
) -> Result<StructuredEntityAssocReportEdge> {
    serde_json::from_slice(bytes).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("decode entity association edge: {error}"))
    })
}

fn validate_graph_id(graph_id: &str) -> Result<String> {
    let graph_id = graph_id.trim();
    if graph_id.is_empty()
        || graph_id.len() > 96
        || graph_id
            .bytes()
            .any(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'))
    {
        return Err(loom_error(
            CALYX_LOOM_ENTITY_ASSOC_INVALID_CONFIG,
            "entity association graph id must be ASCII [A-Za-z0-9_-] and <=96 bytes",
        ));
    }
    Ok(graph_id.to_string())
}
