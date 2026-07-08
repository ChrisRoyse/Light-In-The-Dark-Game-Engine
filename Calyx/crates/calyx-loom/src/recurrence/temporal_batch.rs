//! Durable batch materialization for temporal lead-lag cross terms.

use std::collections::BTreeSet;

use calyx_aster::cf::{ColumnFamily, temporal_xterm_key};
use calyx_aster::vault::AsterVault;
use calyx_core::{CalyxError, Clock, CxId, Result, Seq};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde_json::json;

use crate::error::{
    CALYX_LOOM_SERIES_READ_ERROR, CALYX_LOOM_TEMPORAL_BATCH_EMPTY,
    CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR, CALYX_LOOM_TEMPORAL_BATCH_VERIFY_FAILED, loom_error,
};
use crate::recurrence::temporal_batch_report::{
    TemporalLeadLagCommit, TemporalLeadLagConfig, TemporalLeadLagPairReport, TemporalLeadLagReport,
    decode_temporal_lead_lag_report, encode_temporal_lead_lag_report, temporal_lead_lag_report_key,
    validate_temporal_lead_lag_config,
};
use crate::recurrence::{
    SeriesStore, decode_lead_lag_result, encode_lead_lag_result, lead_lag_secs,
};

const LEDGER_ACTOR: &str = "calyx-loom-temporal-lead-lag";

#[derive(Clone, Copy, Debug)]
pub struct TemporalLeadLagPair<'a> {
    pub label: &'a str,
    pub cx_a: CxId,
    pub cx_b: CxId,
}

struct MaterializedTemporalPair {
    report: TemporalLeadLagPairReport,
    key: Vec<u8>,
    value: Vec<u8>,
}

pub fn materialize_temporal_lead_lag_xterms<C>(
    vault: &AsterVault<C>,
    pairs: &[TemporalLeadLagPair<'_>],
    config: TemporalLeadLagConfig,
) -> Result<TemporalLeadLagCommit>
where
    C: Clock,
{
    let report_id = validate_temporal_lead_lag_config(&config)?;
    validate_pairs(pairs)?;
    let snapshot = vault.latest_seq();
    let materialized = materialize_pairs(vault, pairs, config.window_secs)?;
    if materialized.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_TEMPORAL_BATCH_EMPTY,
            "temporal lead-lag batch produced no xterm rows",
        ));
    }

    let report = TemporalLeadLagReport {
        schema: "calyx.temporal_lead_lag_report.v1".to_string(),
        report_id: report_id.clone(),
        source_snapshot: snapshot,
        window_secs: config.window_secs,
        pair_count: materialized.len(),
        xterm_row_count: materialized.len(),
        pairs: materialized
            .iter()
            .map(|pair| pair.report.clone())
            .collect(),
    };
    let report_key = temporal_lead_lag_report_key(&report_id)?;
    let report_value = encode_temporal_lead_lag_report(&report)?;
    let sample_xterm_key = materialized.first().map(|pair| pair.key.clone());
    let mut pending_rows = pending_temporal_rows(vault, snapshot, &materialized)?;
    let report_row_written = append_report_row(
        vault,
        snapshot,
        &report_key,
        &report_value,
        &mut pending_rows,
    )?;
    let xterm_rows_written = pending_rows
        .iter()
        .filter(|(cf, _, _)| *cf == ColumnFamily::TemporalXTerm)
        .count();

    let committed_seq = if pending_rows.is_empty() {
        snapshot
    } else {
        let payload = ledger_payload(&report, xterm_rows_written, report_row_written)?;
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
        &materialized,
        &report_key,
        &report_value,
        &report,
    )?;

    Ok(TemporalLeadLagCommit {
        report_id,
        committed_seq,
        rows_written: pending_rows.len(),
        xterm_rows_written,
        report_row_written,
        verified_xterm_rows: materialized.len(),
        report_key,
        report_value_blake3: hash_hex(&report_value),
        sample_xterm_key,
        report,
    })
}

fn validate_pairs(pairs: &[TemporalLeadLagPair<'_>]) -> Result<()> {
    if pairs.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR,
            "temporal lead-lag batch requires at least one pair",
        ));
    }
    let mut labels = BTreeSet::new();
    let mut keys = BTreeSet::new();
    for pair in pairs {
        let label = validate_pair_label(pair.label)?;
        if pair.cx_a == pair.cx_b {
            return Err(loom_error(
                CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR,
                format!("temporal lead-lag pair {label} cannot target itself"),
            ));
        }
        if !labels.insert(label.clone()) {
            return Err(loom_error(
                CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR,
                format!("duplicate temporal lead-lag pair label {label}"),
            ));
        }
        if !keys.insert((pair.cx_a, pair.cx_b)) {
            return Err(loom_error(
                CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR,
                format!("duplicate temporal lead-lag pair {label}"),
            ));
        }
    }
    Ok(())
}

fn validate_pair_label(label: &str) -> Result<String> {
    let label = label.trim();
    if label.is_empty()
        || label.len() > 96
        || label
            .bytes()
            .any(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'))
    {
        return Err(loom_error(
            CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR,
            "temporal lead-lag pair labels must be ASCII [A-Za-z0-9_-] and <=96 bytes",
        ));
    }
    Ok(label.to_string())
}

fn materialize_pairs<C>(
    vault: &AsterVault<C>,
    pairs: &[TemporalLeadLagPair<'_>],
    window_secs: u64,
) -> Result<Vec<MaterializedTemporalPair>>
where
    C: Clock,
{
    let store = SeriesStore::new(vault);
    pairs
        .iter()
        .map(|pair| {
            let label = validate_pair_label(pair.label)?;
            let series_a = store
                .read_series(pair.cx_a)
                .map_err(|error| series_read_error(pair.cx_a, error))?;
            let series_b = store
                .read_series(pair.cx_b)
                .map_err(|error| series_read_error(pair.cx_b, error))?;
            let result = lead_lag_secs(&series_a, &series_b, window_secs).ok_or_else(|| {
                loom_error(
                    CALYX_LOOM_TEMPORAL_BATCH_EMPTY,
                    format!("temporal lead-lag pair {label} produced no result"),
                )
            })?;
            let key = temporal_xterm_key(pair.cx_a, pair.cx_b);
            let value = encode_lead_lag_result(&result)?;
            let report = TemporalLeadLagPairReport::new(label, &result, &key);
            Ok(MaterializedTemporalPair { report, key, value })
        })
        .collect()
}

fn pending_temporal_rows<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    pairs: &[MaterializedTemporalPair],
) -> Result<Vec<(ColumnFamily, Vec<u8>, Vec<u8>)>>
where
    C: Clock,
{
    let mut pending = Vec::new();
    for pair in pairs {
        match vault.read_cf_at(snapshot, ColumnFamily::TemporalXTerm, &pair.key)? {
            Some(existing) if existing == pair.value => {}
            _ => pending.push((
                ColumnFamily::TemporalXTerm,
                pair.key.clone(),
                pair.value.clone(),
            )),
        }
    }
    Ok(pending)
}

fn append_report_row<C>(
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
    pairs: &[MaterializedTemporalPair],
    report_key: &[u8],
    report_value: &[u8],
    report: &TemporalLeadLagReport,
) -> Result<()>
where
    C: Clock,
{
    for pair in pairs {
        let actual = vault
            .read_cf_at(seq, ColumnFamily::TemporalXTerm, &pair.key)?
            .ok_or_else(|| {
                verify_failed(format!("missing temporal xterm {}", hash_hex(&pair.key)))
            })?;
        if actual != pair.value {
            return Err(verify_failed(format!(
                "temporal xterm {} failed byte readback",
                hash_hex(&pair.key)
            )));
        }
        let decoded = decode_lead_lag_result(&actual)?;
        if decoded != pair.report.lead_lag_result() {
            return Err(verify_failed("temporal xterm decoded mismatch"));
        }
    }
    let actual_report = vault
        .read_cf_at(seq, ColumnFamily::Graph, report_key)?
        .ok_or_else(|| verify_failed(format!("missing report {}", hash_hex(report_key))))?;
    if actual_report != report_value {
        return Err(verify_failed("temporal lead-lag report byte mismatch"));
    }
    let decoded_report = decode_temporal_lead_lag_report(&actual_report)?;
    if decoded_report != *report {
        return Err(verify_failed("temporal lead-lag report decoded mismatch"));
    }
    Ok(())
}

fn ledger_payload(
    report: &TemporalLeadLagReport,
    xterm_rows_written: usize,
    report_row_written: bool,
) -> Result<Vec<u8>> {
    let payload = serde_json::to_vec(&json!({
        "mode": "temporal lead lag batch",
        "report_id_hash": hash_hex(report.report_id.as_bytes()),
        "source_snapshot": report.source_snapshot,
        "input_hash": source_pairs_hash(&report.pairs),
        "output_cfs": ["temporal_xterm", "graph"],
        "pair_count": report.pair_count,
        "xterm_rows_written": xterm_rows_written,
        "report_row_written": report_row_written,
    }))
    .map_err(|error| CalyxError::aster_corrupt_shard(format!("encode lead-lag ledger: {error}")))?;
    RedactionPolicy::check_payload(&payload)?;
    Ok(payload)
}

fn source_pairs_hash(pairs: &[TemporalLeadLagPairReport]) -> String {
    let mut hasher = blake3::Hasher::new();
    for pair in pairs {
        hasher.update(pair.label.as_bytes());
        hasher.update(pair.cx_a.as_bytes());
        hasher.update(pair.cx_b.as_bytes());
        hasher.update(&pair.lead_lag_secs.to_be_bytes());
        hasher.update(&(pair.n_pairs as u64).to_be_bytes());
        hasher.update(&pair.proximity_window_secs.to_be_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

fn report_subject(report_id: &str) -> Vec<u8> {
    blake3::hash(format!("temporal-lead-lag:{report_id}").as_bytes())
        .as_bytes()
        .to_vec()
}

fn series_read_error(cx_id: CxId, error: CalyxError) -> CalyxError {
    loom_error(
        CALYX_LOOM_SERIES_READ_ERROR,
        format!(
            "read recurrence series for {cx_id} failed with {}: {}",
            error.code, error.message
        ),
    )
}

fn verify_failed(message: impl Into<String>) -> CalyxError {
    loom_error(CALYX_LOOM_TEMPORAL_BATCH_VERIFY_FAILED, message)
}

fn hash_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}
