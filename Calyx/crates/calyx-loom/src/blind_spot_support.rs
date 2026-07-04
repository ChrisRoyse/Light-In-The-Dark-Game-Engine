//! Private durable-row helpers for blind-spot materialization.

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{CalyxError, Clock, Result, Seq};
use calyx_ledger::RedactionPolicy;
use serde_json::json;

use crate::blind_spot::{BlindSpotAlertRow, BlindSpotReport, blind_spot_alert_key, validate_id};
use crate::error::{
    CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG, CALYX_LOOM_BLIND_SPOT_VERIFY_FAILED, loom_error,
};

pub(crate) fn alert_rows(report: &BlindSpotReport) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    report
        .alerts
        .iter()
        .map(|alert| {
            Ok((
                blind_spot_alert_key(&report.report_id, alert.rank)?,
                encode_blind_spot_alert(alert)?,
            ))
        })
        .collect()
}

pub(crate) fn pending_alert_rows<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    rows: &[(Vec<u8>, Vec<u8>)],
) -> Result<Vec<(ColumnFamily, Vec<u8>, Vec<u8>)>>
where
    C: Clock,
{
    let mut pending = Vec::new();
    for (key, value) in rows {
        match vault.read_cf_at(snapshot, ColumnFamily::Graph, key)? {
            Some(existing) if existing == *value => {}
            _ => pending.push((ColumnFamily::Graph, key.clone(), value.clone())),
        }
    }
    Ok(pending)
}

pub(crate) fn append_report_row<C>(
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

pub(crate) fn verify_source_of_truth<C>(
    vault: &AsterVault<C>,
    seq: Seq,
    alert_rows: &[(Vec<u8>, Vec<u8>)],
    report_key: &[u8],
    report_value: &[u8],
    report: &BlindSpotReport,
) -> Result<()>
where
    C: Clock,
{
    for (key, expected) in alert_rows {
        let actual = verify_graph_row(vault, seq, key, expected, "blind-spot alert")?;
        let decoded = decode_blind_spot_alert(&actual)?;
        let expected_decoded = decode_blind_spot_alert(expected)?;
        if decoded != expected_decoded {
            return Err(verify_failed("blind-spot alert decoded mismatch"));
        }
    }
    let actual_report =
        verify_graph_row(vault, seq, report_key, report_value, "blind-spot report")?;
    let decoded_report = decode_blind_spot_report(&actual_report)?;
    if decoded_report != *report {
        return Err(verify_failed("blind-spot report decoded mismatch"));
    }
    Ok(())
}

fn verify_graph_row<C>(
    vault: &AsterVault<C>,
    seq: Seq,
    key: &[u8],
    expected: &[u8],
    label: &str,
) -> Result<Vec<u8>>
where
    C: Clock,
{
    let actual = vault
        .read_cf_at(seq, ColumnFamily::Graph, key)?
        .ok_or_else(|| verify_failed(format!("missing {label} {}", hash_hex(key))))?;
    if actual != expected {
        return Err(verify_failed(format!(
            "{label} {} failed byte readback",
            hash_hex(key)
        )));
    }
    Ok(actual)
}

pub(crate) fn ledger_payload(
    report: &BlindSpotReport,
    alert_rows_written: usize,
    report_row_written: bool,
) -> Result<Vec<u8>> {
    let payload = serde_json::to_vec(&json!({
        "mode": "blind spot materialization",
        "report_id_hash": hash_hex(report.report_id.as_bytes()),
        "source_snapshot": report.source_snapshot,
        "input_hash": blind_spot_input_hash(report),
        "output_cfs": ["graph"],
        "observation_count": report.observation_count,
        "detected_alert_count": report.detected_alert_count,
        "alert_rows_written": alert_rows_written,
        "report_row_written": report_row_written,
    }))
    .map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("encode blind-spot ledger: {error}"))
    })?;
    RedactionPolicy::check_payload(&payload)?;
    Ok(payload)
}

fn blind_spot_input_hash(report: &BlindSpotReport) -> String {
    let mut hasher = blake3::Hasher::new();
    for alert in &report.alerts {
        hasher.update(alert.label.as_bytes());
        hasher.update(alert.alert.cx_id.as_bytes());
        hasher.update(&alert.alert.a.get().to_be_bytes());
        hasher.update(&alert.alert.b.get().to_be_bytes());
        hasher.update(&alert.alert.delta.to_be_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

pub(crate) fn scoped_key(prefix: &[u8], report_id: &str, rank: Option<usize>) -> Result<Vec<u8>> {
    let report_id = validate_id(report_id, CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG, "report id")?;
    let bytes = report_id.as_bytes();
    let len = u32::try_from(bytes.len()).map_err(|_| {
        loom_error(
            CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG,
            format!("blind-spot report id is too large: {} bytes", bytes.len()),
        )
    })?;
    let mut key = Vec::with_capacity(prefix.len() + 4 + bytes.len() + 8);
    key.extend_from_slice(prefix);
    key.extend_from_slice(&len.to_be_bytes());
    key.extend_from_slice(bytes);
    if let Some(rank) = rank {
        let rank = u64::try_from(rank).map_err(|_| {
            loom_error(
                CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG,
                "blind-spot alert rank does not fit u64",
            )
        })?;
        key.extend_from_slice(&rank.to_be_bytes());
    }
    Ok(key)
}

pub(crate) fn encode_blind_spot_report(report: &BlindSpotReport) -> Result<Vec<u8>> {
    serde_json::to_vec(report).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("encode blind-spot report: {error}"))
    })
}

fn encode_blind_spot_alert(alert: &BlindSpotAlertRow) -> Result<Vec<u8>> {
    serde_json::to_vec(alert).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("encode blind-spot alert: {error}"))
    })
}

pub fn decode_blind_spot_report(bytes: &[u8]) -> Result<BlindSpotReport> {
    serde_json::from_slice(bytes).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("decode blind-spot report: {error}"))
    })
}

pub fn decode_blind_spot_alert(bytes: &[u8]) -> Result<BlindSpotAlertRow> {
    serde_json::from_slice(bytes).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!("decode blind-spot alert: {error}"))
    })
}

pub(crate) fn report_subject(report_id: &str) -> Vec<u8> {
    blake3::hash(format!("blind-spot:{report_id}").as_bytes())
        .as_bytes()
        .to_vec()
}

fn verify_failed(message: impl Into<String>) -> CalyxError {
    loom_error(CALYX_LOOM_BLIND_SPOT_VERIFY_FAILED, message)
}

pub(crate) fn hash_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}
