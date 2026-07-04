//! Report rows and keys for durable structured-domain Loom materialization.

use std::collections::BTreeMap;

use calyx_core::{CalyxError, CxId, Result, Seq};
use serde::{Deserialize, Serialize};

use crate::abundance::AbundanceReport;
use crate::error::{CALYX_LOOM_DOMAIN_INVALID, loom_error};
use crate::structured_sketch::SlotSketchInputShape;

const REPORT_PREFIX: &[u8] = b"calyx_loom\0structured_domain_abundance\0v1\0";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredDomainLoomCommit {
    pub domain: String,
    pub committed_seq: Seq,
    pub rows_written: usize,
    pub xterm_rows_written: usize,
    pub report_row_written: bool,
    pub verified_xterm_rows: usize,
    pub report_key: Vec<u8>,
    pub report_value_blake3: String,
    pub sample_xterm_key: Option<Vec<u8>>,
    pub report: StructuredDomainLoomReport,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredDomainLoomReport {
    pub domain: String,
    pub panel_version: u32,
    pub source_snapshot: Seq,
    pub source_cx_ids: Vec<CxId>,
    pub n_lenses: usize,
    pub n_constellations: usize,
    pub c_n2_upper_bound: usize,
    pub dda_signals_per_constellation: usize,
    pub dda_signals_total: usize,
    pub slot_sketch_dim: usize,
    pub cross_term_kind_count: usize,
    pub plan_entries_per_constellation: usize,
    pub eager_plan_entries_per_constellation: usize,
    pub completed_plan_entries_per_constellation: usize,
    pub logical_pair_xterms: usize,
    pub physical_xterm_rows: usize,
    pub measured_count: usize,
    pub xterm_kind_counts: BTreeMap<String, usize>,
    pub slot_shapes: BTreeMap<String, SlotSketchInputShape>,
    pub abundance: AbundanceReport,
}

pub fn structured_loom_report_key(domain: &str, panel_version: u32) -> Result<Vec<u8>> {
    let domain = normalize_domain(domain)?;
    let domain_bytes = domain.as_bytes();
    let len = u32::try_from(domain_bytes.len()).map_err(|_| {
        loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            format!("domain name is too large: {} bytes", domain_bytes.len()),
        )
    })?;
    let mut key = Vec::with_capacity(REPORT_PREFIX.len() + 8 + domain_bytes.len());
    key.extend_from_slice(REPORT_PREFIX);
    key.extend_from_slice(&panel_version.to_be_bytes());
    key.extend_from_slice(&len.to_be_bytes());
    key.extend_from_slice(domain_bytes);
    Ok(key)
}

pub fn decode_structured_domain_loom_report(value: &[u8]) -> Result<StructuredDomainLoomReport> {
    serde_json::from_slice(value)
        .map_err(|error| CalyxError::aster_corrupt_shard(format!("decode Loom report: {error}")))
}

pub(crate) fn normalize_domain(domain: &str) -> Result<String> {
    let domain = domain.trim();
    if domain.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured Loom domain must be non-empty",
        ));
    }
    Ok(domain.to_string())
}
