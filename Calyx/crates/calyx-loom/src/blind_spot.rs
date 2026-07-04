//! Cross-lens anomaly detector and durable alert materialization.

use std::collections::BTreeSet;

use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, CxId, Result, Seq, SlotId};
use calyx_ledger::{ActorId, EntryKind, SubjectId};
use serde::{Deserialize, Serialize};

use crate::blind_spot_support::{
    alert_rows, append_report_row, encode_blind_spot_report, hash_hex, ledger_payload,
    pending_alert_rows, report_subject, scoped_key, verify_source_of_truth,
};
pub use crate::blind_spot_support::{decode_blind_spot_alert, decode_blind_spot_report};
use crate::error::{
    CALYX_LOOM_BLIND_SPOT_EMPTY, CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG,
    CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION, loom_error,
};

const LEDGER_ACTOR: &str = "calyx-loom-blind-spot";
const DEFAULT_REPORT_ID: &str = "game-blind-spots";
const REPORT_PREFIX: &[u8] = b"calyx_loom\0blind_spot_report\0v1\0";
const ALERT_PREFIX: &[u8] = b"calyx_loom\0blind_spot_alert\0v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Low,
    Medium,
    High,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlindSpotAlert {
    pub cx_id: CxId,
    pub a: SlotId,
    pub b: SlotId,
    pub delta: f32,
    pub severity: Severity,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlindSpotMaterializationConfig {
    pub report_id: String,
    pub min_severity: Severity,
    pub max_alerts: usize,
}

impl Default for BlindSpotMaterializationConfig {
    fn default() -> Self {
        Self {
            report_id: DEFAULT_REPORT_ID.to_string(),
            min_severity: Severity::Low,
            max_alerts: 128,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlindSpotObservation {
    pub label: String,
    pub cx_id: CxId,
    pub a: SlotId,
    pub b: SlotId,
    pub lens_a_similarity: f32,
    pub lens_b_neighbor_mean: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlindSpotAlertRow {
    pub schema: String,
    pub label: String,
    pub rank: usize,
    pub alert: BlindSpotAlert,
    pub lens_a_similarity: f32,
    pub lens_b_neighbor_mean: f32,
    pub rank_score: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlindSpotReport {
    pub schema: String,
    pub report_id: String,
    pub source_snapshot: Seq,
    pub observation_count: usize,
    pub detected_alert_count: usize,
    pub severity_filtered_count: usize,
    pub alert_count: usize,
    pub min_severity: Severity,
    pub max_alerts: usize,
    pub alerts: Vec<BlindSpotAlertRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlindSpotMaterializationCommit {
    pub report_id: String,
    pub committed_seq: Seq,
    pub rows_written: usize,
    pub alert_rows_written: usize,
    pub report_row_written: bool,
    pub verified_alert_rows: usize,
    pub report_key: Vec<u8>,
    pub report_value_blake3: String,
    pub sample_alert_key: Option<Vec<u8>>,
    pub report: BlindSpotReport,
}

pub fn detect_blind_spot(
    cx_id: CxId,
    a: SlotId,
    b: SlotId,
    lens_a_similarity: f32,
    lens_b_neighbor_mean: f32,
) -> Option<BlindSpotAlert> {
    let delta = lens_a_similarity - lens_b_neighbor_mean;
    if delta < 0.5 {
        return None;
    }
    let severity = if delta >= 0.8 {
        Severity::High
    } else if delta >= 0.65 {
        Severity::Medium
    } else {
        Severity::Low
    };
    Some(BlindSpotAlert {
        cx_id,
        a,
        b,
        delta,
        severity,
    })
}

pub fn materialize_blind_spot_alerts<C>(
    vault: &AsterVault<C>,
    observations: &[BlindSpotObservation],
    config: BlindSpotMaterializationConfig,
) -> Result<BlindSpotMaterializationCommit>
where
    C: Clock,
{
    let report_id = validate_config(&config)?;
    let snapshot = vault.latest_seq();
    let (mut alerts, detected_alert_count, severity_filtered_count) =
        build_alerts(observations, config.min_severity)?;
    if alerts.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_BLIND_SPOT_EMPTY,
            "blind-spot materialization produced no alerts",
        ));
    }
    alerts.truncate(config.max_alerts);
    for (index, alert) in alerts.iter_mut().enumerate() {
        alert.rank = index + 1;
    }
    let report = BlindSpotReport {
        schema: "calyx.blind_spot_report.v1".to_string(),
        report_id: report_id.clone(),
        source_snapshot: snapshot,
        observation_count: observations.len(),
        detected_alert_count,
        severity_filtered_count,
        alert_count: alerts.len(),
        min_severity: config.min_severity,
        max_alerts: config.max_alerts,
        alerts,
    };
    let alert_rows = alert_rows(&report)?;
    let report_key = blind_spot_report_key(&report_id)?;
    let report_value = encode_blind_spot_report(&report)?;
    let sample_alert_key = alert_rows.first().map(|(key, _)| key.clone());
    let mut pending_rows = pending_alert_rows(vault, snapshot, &alert_rows)?;
    let report_row_written = append_report_row(
        vault,
        snapshot,
        &report_key,
        &report_value,
        &mut pending_rows,
    )?;
    let alert_rows_written = pending_rows.len() - usize::from(report_row_written);
    let committed_seq = if pending_rows.is_empty() {
        snapshot
    } else {
        let payload = ledger_payload(&report, alert_rows_written, report_row_written)?;
        let seq = vault.write_cf_batch_with_ledger_entry(
            pending_rows.clone(),
            EntryKind::Measure,
            SubjectId::Query(report_subject(&report_id)),
            payload,
            ActorId::Service(LEDGER_ACTOR.to_string()),
        )?;
        vault.flush()?;
        seq
    };
    verify_source_of_truth(
        vault,
        committed_seq,
        &alert_rows,
        &report_key,
        &report_value,
        &report,
    )?;
    Ok(BlindSpotMaterializationCommit {
        report_id,
        committed_seq,
        rows_written: pending_rows.len(),
        alert_rows_written,
        report_row_written,
        verified_alert_rows: alert_rows.len(),
        report_key,
        report_value_blake3: hash_hex(&report_value),
        sample_alert_key,
        report,
    })
}

pub fn blind_spot_report_key(report_id: &str) -> Result<Vec<u8>> {
    scoped_key(REPORT_PREFIX, report_id, None)
}

pub fn blind_spot_alert_key(report_id: &str, rank: usize) -> Result<Vec<u8>> {
    scoped_key(ALERT_PREFIX, report_id, Some(rank))
}

fn build_alerts(
    observations: &[BlindSpotObservation],
    min_severity: Severity,
) -> Result<(Vec<BlindSpotAlertRow>, usize, usize)> {
    validate_observations(observations)?;
    let mut detected = 0usize;
    let mut filtered = 0usize;
    let mut rows = Vec::new();
    for observation in observations {
        let Some(alert) = detect_blind_spot(
            observation.cx_id,
            observation.a,
            observation.b,
            observation.lens_a_similarity,
            observation.lens_b_neighbor_mean,
        ) else {
            continue;
        };
        detected += 1;
        if severity_rank(alert.severity) < severity_rank(min_severity) {
            filtered += 1;
            continue;
        }
        rows.push(BlindSpotAlertRow {
            schema: "calyx.blind_spot_alert.v1".to_string(),
            label: observation.label.clone(),
            rank: 0,
            rank_score: alert.delta,
            alert,
            lens_a_similarity: observation.lens_a_similarity,
            lens_b_neighbor_mean: observation.lens_b_neighbor_mean,
        });
    }
    rows.sort_by(|left, right| {
        right
            .rank_score
            .total_cmp(&left.rank_score)
            .then_with(|| {
                left.alert
                    .cx_id
                    .as_bytes()
                    .cmp(right.alert.cx_id.as_bytes())
            })
            .then_with(|| left.alert.a.get().cmp(&right.alert.a.get()))
            .then_with(|| left.alert.b.get().cmp(&right.alert.b.get()))
    });
    Ok((rows, detected, filtered))
}

fn validate_config(config: &BlindSpotMaterializationConfig) -> Result<String> {
    if config.max_alerts == 0 {
        return Err(loom_error(
            CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG,
            "blind-spot max_alerts must be greater than zero",
        ));
    }
    validate_id(
        &config.report_id,
        CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG,
        "report id",
    )
}

fn validate_observations(observations: &[BlindSpotObservation]) -> Result<()> {
    if observations.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION,
            "blind-spot materialization requires at least one observation",
        ));
    }
    let mut labels = BTreeSet::new();
    for observation in observations {
        let label = validate_id(
            &observation.label,
            CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION,
            "observation label",
        )?;
        if !labels.insert(label) {
            return Err(loom_error(
                CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION,
                "duplicate blind-spot observation label",
            ));
        }
        validate_metric("lens_a_similarity", observation.lens_a_similarity)?;
        validate_metric("lens_b_neighbor_mean", observation.lens_b_neighbor_mean)?;
    }
    Ok(())
}

fn validate_metric(field: &'static str, value: f32) -> Result<()> {
    if value.is_finite() && (0.0..=1.0).contains(&value) {
        Ok(())
    } else {
        Err(loom_error(
            CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION,
            format!("{field} must be finite and in [0,1]"),
        ))
    }
}

pub(crate) fn validate_id(value: &str, code: &'static str, label: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 96
        || value
            .bytes()
            .any(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'))
    {
        return Err(loom_error(
            code,
            format!("blind-spot {label} must be ASCII [A-Za-z0-9_-] and <=96 bytes"),
        ));
    }
    Ok(value.to_string())
}

fn severity_rank(severity: Severity) -> u8 {
    match severity {
        Severity::Low => 1,
        Severity::Medium => 2,
        Severity::High => 3,
    }
}
