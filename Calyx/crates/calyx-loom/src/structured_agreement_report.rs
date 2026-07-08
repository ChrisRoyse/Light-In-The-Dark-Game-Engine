//! Report rows and keys for structured agreement graph materialization.

use std::collections::BTreeMap;

use calyx_core::{CalyxError, CxId, Result, Seq, SlotId};
use serde::{Deserialize, Serialize};

use crate::cross_term::canonical_pair;
use crate::error::{CALYX_LOOM_DOMAIN_INVALID, loom_error};
use crate::structured_report::normalize_domain;

const DEFAULT_SKETCH_DIM: usize = 64;
const DEFAULT_MIN_WEIGHT: f32 = 0.35;
const DEFAULT_TOP_N: usize = 32;
const REPORT_PREFIX: &[u8] = b"calyx_loom\0structured_agreement_graph\0v1\0";
pub(crate) const EDGE_PREFIX: &[u8] = b"calyx_loom\0structured_agreement_edge\0v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredAgreementGraphConfig {
    pub cache_capacity: usize,
    pub slot_sketch_dim: usize,
    pub min_weight: f32,
    pub top_n: usize,
}

impl Default for StructuredAgreementGraphConfig {
    fn default() -> Self {
        Self {
            cache_capacity: 4_096,
            slot_sketch_dim: DEFAULT_SKETCH_DIM,
            min_weight: DEFAULT_MIN_WEIGHT,
            top_n: DEFAULT_TOP_N,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredAgreementGraphCommit {
    pub domain: String,
    pub committed_seq: Seq,
    pub rows_written: usize,
    pub xterm_rows_written: usize,
    pub edge_rows_written: usize,
    pub report_row_written: bool,
    pub verified_xterm_rows: usize,
    pub verified_edge_rows: usize,
    pub report_key: Vec<u8>,
    pub report_value_blake3: String,
    pub sample_edge_key: Option<Vec<u8>>,
    pub sample_xterm_key: Option<Vec<u8>>,
    pub report: StructuredAgreementGraphReport,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredAgreementGraphReport {
    pub schema: String,
    pub domain: String,
    pub panel_version: u32,
    pub source_snapshot: Seq,
    pub source_cx_ids: Vec<CxId>,
    pub n_lenses: usize,
    pub n_constellations: usize,
    pub candidate_edge_count: usize,
    pub edge_count: usize,
    pub source_xterm_rows: usize,
    pub slot_sketch_dim: usize,
    pub min_weight: f32,
    pub top_n: usize,
    pub slot_keys: BTreeMap<String, String>,
    pub top_edges: Vec<StructuredAgreementGraphEdge>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredAgreementGraphEdge {
    pub rank: usize,
    pub a: SlotId,
    pub b: SlotId,
    pub a_key: String,
    pub b_key: String,
    pub raw_mean_agreement: f32,
    pub mean_agreement: f32,
    pub agreement_weight: f32,
    pub support_n: usize,
}

pub fn structured_agreement_graph_report_key(domain: &str, panel_version: u32) -> Result<Vec<u8>> {
    scoped_key(REPORT_PREFIX, domain, panel_version, None)
}

pub fn structured_agreement_graph_edge_key(
    domain: &str,
    panel_version: u32,
    a: SlotId,
    b: SlotId,
) -> Result<Vec<u8>> {
    let (a, b) = canonical_pair(a, b);
    scoped_key(EDGE_PREFIX, domain, panel_version, Some((a, b)))
}

pub fn decode_structured_agreement_graph_report(
    value: &[u8],
) -> Result<StructuredAgreementGraphReport> {
    serde_json::from_slice(value).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("decode structured agreement graph: {error}"))
    })
}

pub fn decode_structured_agreement_graph_edge(
    value: &[u8],
) -> Result<StructuredAgreementGraphEdge> {
    serde_json::from_slice(value).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("decode structured agreement edge: {error}"))
    })
}

pub(crate) fn encode_structured_agreement_graph_report(
    report: &StructuredAgreementGraphReport,
) -> Result<Vec<u8>> {
    serde_json::to_vec(report).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("encode structured agreement graph: {error}"))
    })
}

pub(crate) fn validate_structured_agreement_graph_config(
    config: StructuredAgreementGraphConfig,
) -> Result<()> {
    if config.cache_capacity == 0 {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured agreement graph cache_capacity must be greater than zero",
        ));
    }
    if config.slot_sketch_dim < 4 {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured agreement graph slot_sketch_dim must be at least 4",
        ));
    }
    if !(0.0..=1.0).contains(&config.min_weight) || !config.min_weight.is_finite() {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured agreement graph min_weight must be finite and within [0, 1]",
        ));
    }
    if config.top_n == 0 {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured agreement graph top_n must be greater than zero",
        ));
    }
    Ok(())
}

fn scoped_key(
    prefix: &[u8],
    domain: &str,
    panel_version: u32,
    edge: Option<(SlotId, SlotId)>,
) -> Result<Vec<u8>> {
    let domain = normalize_domain(domain)?;
    let domain_bytes = domain.as_bytes();
    let len = u32::try_from(domain_bytes.len()).map_err(|_| {
        loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            format!("domain name is too large: {} bytes", domain_bytes.len()),
        )
    })?;
    let mut key = Vec::with_capacity(prefix.len() + 8 + domain_bytes.len() + 4);
    key.extend_from_slice(prefix);
    key.extend_from_slice(&panel_version.to_be_bytes());
    key.extend_from_slice(&len.to_be_bytes());
    key.extend_from_slice(domain_bytes);
    if let Some((a, b)) = edge {
        key.extend_from_slice(&a.get().to_be_bytes());
        key.extend_from_slice(&b.get().to_be_bytes());
    }
    Ok(key)
}
