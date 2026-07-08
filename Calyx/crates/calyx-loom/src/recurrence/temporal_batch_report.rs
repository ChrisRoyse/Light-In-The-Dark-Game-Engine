//! Report rows for temporal lead-lag batch materialization.

use calyx_core::{CalyxError, CxId, Result, Seq};
use serde::{Deserialize, Serialize};

use crate::error::{CALYX_LOOM_TEMPORAL_BATCH_INVALID_CONFIG, loom_error};
use crate::recurrence::LeadLagResult;

const DEFAULT_REPORT_ID: &str = "game-temporal-lead-lag";
const DEFAULT_WINDOW_SECS: u64 = 120;
const REPORT_PREFIX: &[u8] = b"calyx_loom\0temporal_lead_lag_report\0v1\0";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemporalLeadLagConfig {
    pub report_id: String,
    pub window_secs: u64,
}

impl Default for TemporalLeadLagConfig {
    fn default() -> Self {
        Self {
            report_id: DEFAULT_REPORT_ID.to_string(),
            window_secs: DEFAULT_WINDOW_SECS,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TemporalLeadLagCommit {
    pub report_id: String,
    pub committed_seq: Seq,
    pub rows_written: usize,
    pub xterm_rows_written: usize,
    pub report_row_written: bool,
    pub verified_xterm_rows: usize,
    pub report_key: Vec<u8>,
    pub report_value_blake3: String,
    pub sample_xterm_key: Option<Vec<u8>>,
    pub report: TemporalLeadLagReport,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TemporalLeadLagReport {
    pub schema: String,
    pub report_id: String,
    pub source_snapshot: Seq,
    pub window_secs: u64,
    pub pair_count: usize,
    pub xterm_row_count: usize,
    pub pairs: Vec<TemporalLeadLagPairReport>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TemporalLeadLagPairReport {
    pub label: String,
    pub cx_a: CxId,
    pub cx_b: CxId,
    pub lead_lag_secs: f64,
    pub n_pairs: usize,
    pub proximity_window_secs: u64,
    pub xterm_key_blake3: String,
}

impl TemporalLeadLagPairReport {
    pub(crate) fn new(label: String, result: &LeadLagResult, xterm_key: &[u8]) -> Self {
        Self {
            label,
            cx_a: result.cx_a,
            cx_b: result.cx_b,
            lead_lag_secs: result.lead_lag_secs,
            n_pairs: result.n_pairs,
            proximity_window_secs: result.proximity_window_secs,
            xterm_key_blake3: blake3::hash(xterm_key).to_hex().to_string(),
        }
    }

    pub(crate) fn lead_lag_result(&self) -> LeadLagResult {
        LeadLagResult {
            cx_a: self.cx_a,
            cx_b: self.cx_b,
            lead_lag_secs: self.lead_lag_secs,
            n_pairs: self.n_pairs,
            proximity_window_secs: self.proximity_window_secs,
        }
    }
}

pub(crate) fn validate_temporal_lead_lag_config(config: &TemporalLeadLagConfig) -> Result<String> {
    if config.window_secs == 0 {
        return Err(loom_error(
            CALYX_LOOM_TEMPORAL_BATCH_INVALID_CONFIG,
            "temporal lead-lag window_secs must be greater than zero",
        ));
    }
    validate_report_id(&config.report_id)
}

pub fn temporal_lead_lag_report_key(report_id: &str) -> Result<Vec<u8>> {
    let report_id = validate_report_id(report_id)?;
    let bytes = report_id.as_bytes();
    let len = u32::try_from(bytes.len()).map_err(|_| {
        loom_error(
            CALYX_LOOM_TEMPORAL_BATCH_INVALID_CONFIG,
            format!(
                "temporal lead-lag report id is too large: {} bytes",
                bytes.len()
            ),
        )
    })?;
    let mut key = Vec::with_capacity(REPORT_PREFIX.len() + 4 + bytes.len());
    key.extend_from_slice(REPORT_PREFIX);
    key.extend_from_slice(&len.to_be_bytes());
    key.extend_from_slice(bytes);
    Ok(key)
}

pub(crate) fn encode_temporal_lead_lag_report(report: &TemporalLeadLagReport) -> Result<Vec<u8>> {
    serde_json::to_vec(report).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("encode temporal lead-lag report: {error}"))
    })
}

pub fn decode_temporal_lead_lag_report(bytes: &[u8]) -> Result<TemporalLeadLagReport> {
    serde_json::from_slice(bytes).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("decode temporal lead-lag report: {error}"))
    })
}

fn validate_report_id(report_id: &str) -> Result<String> {
    let report_id = report_id.trim();
    if report_id.is_empty()
        || report_id.len() > 96
        || report_id
            .bytes()
            .any(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'))
    {
        return Err(loom_error(
            CALYX_LOOM_TEMPORAL_BATCH_INVALID_CONFIG,
            "temporal lead-lag report id must be ASCII [A-Za-z0-9_-] and <=96 bytes",
        ));
    }
    Ok(report_id.to_string())
}
