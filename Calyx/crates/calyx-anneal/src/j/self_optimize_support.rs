use calyx_aster::cf::{ColumnFamily, full_content_hash};
use calyx_aster::vault::AsterVault;
use calyx_core::{CalyxError, Clock, Result, Seq};
use serde_json::{Value, json};

use crate::{
    ANNEAL_REPORT_TAG, AnnealLedgerAction, AnnealLedgerEntry, ChangeId, DEFAULT_GROWTH_WINDOW,
    GradientEntryReadback, GrowthSample, GrowthSummary, IntelligenceGradient, IntelligenceReport,
    MetricSnapshot, ReportAvailability, anneal_growth_key, anneal_report_key, decode_growth_row,
    decode_intelligence_report_row, encode_anneal_ledger_payload, to_json,
};

use super::self_optimize::{
    ANNEAL_SELF_OPTIMIZATION_KEY_PREFIX, ANNEAL_SELF_OPTIMIZATION_SCHEMA,
    ANNEAL_SELF_OPTIMIZATION_TAG, CALYX_ANNEAL_SELF_OPTIMIZE_INVALID_CONFIG,
    CALYX_ANNEAL_SELF_OPTIMIZE_NO_GAIN, CALYX_ANNEAL_SELF_OPTIMIZE_VERIFY_FAILED, ISSUE,
    StructuredPanelJMetrics, StructuredPanelSelfOptimizeRequest, StructuredPanelTuning,
    StructuredSelfOptimizationRecord, StructuredSelfOptimizationRun,
};

pub fn structured_self_optimization_key(
    ts: u64,
    domain: &str,
    record: &StructuredSelfOptimizationRecord,
) -> Vec<u8> {
    let mut key = Vec::new();
    key.extend_from_slice(ANNEAL_SELF_OPTIMIZATION_KEY_PREFIX);
    key.extend_from_slice(&ts.to_be_bytes());
    key.extend_from_slice(domain.as_bytes());
    key.push(0);
    key.extend_from_slice(hex_prefix(&record_hash(record), 16).as_bytes());
    key
}

pub fn read_structured_self_optimization_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<StructuredSelfOptimizationRecord>>
where
    C: Clock,
{
    let Some(bytes) = vault.read_cf_at(snapshot, ColumnFamily::AnnealOperators, key)? else {
        return Ok(None);
    };
    decode_structured_self_optimization(&bytes).map(Some)
}

pub fn decode_structured_self_optimization_rows(
    rows: Vec<(Vec<u8>, Vec<u8>)>,
) -> Result<Vec<StructuredSelfOptimizationRun>> {
    let mut out = Vec::new();
    for (key, value) in rows {
        if !key.starts_with(ANNEAL_SELF_OPTIMIZATION_KEY_PREFIX) {
            continue;
        }
        let record = decode_structured_self_optimization(&value)?;
        out.push(StructuredSelfOptimizationRun {
            source_snapshot_seq: record.source_snapshot_seq,
            write_seq: record.written_at_seq,
            value_digest_hex: hex32(&full_content_hash([value.as_slice()])),
            key,
            record,
        });
    }
    out.sort_by(|left, right| left.key.cmp(&right.key));
    Ok(out)
}

pub fn encode_structured_self_optimization(
    record: &StructuredSelfOptimizationRecord,
) -> Result<Vec<u8>> {
    validate_record(record)?;
    serde_json::to_vec_pretty(&json!({
        "tag": ANNEAL_SELF_OPTIMIZATION_TAG,
        "type": "structured_panel_self_optimization",
        "record": record,
    }))
    .map_err(|error| verify_failed(format!("encode structured self-optimization row: {error}")))
}

pub fn decode_structured_self_optimization(
    bytes: &[u8],
) -> Result<StructuredSelfOptimizationRecord> {
    let row: Value = serde_json::from_slice(bytes).map_err(|error| {
        verify_failed(format!("decode structured self-optimization row: {error}"))
    })?;
    match row.get("tag").and_then(Value::as_str) {
        Some(ANNEAL_SELF_OPTIMIZATION_TAG) => {}
        Some(other) => {
            return Err(verify_failed(format!(
                "unexpected self-optimization tag {other}"
            )));
        }
        None => {
            return Err(verify_failed(
                "structured self-optimization row missing tag",
            ));
        }
    }
    let record = serde_json::from_value::<StructuredSelfOptimizationRecord>(
        row.get("record")
            .ok_or_else(|| verify_failed("structured self-optimization row missing record"))?
            .clone(),
    )
    .map_err(|error| {
        verify_failed(format!(
            "decode structured self-optimization record: {error}"
        ))
    })?;
    validate_record(&record)?;
    Ok(record)
}

pub(super) fn verify_readback<C: Clock>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
    record: &StructuredSelfOptimizationRecord,
    growth_seq: u64,
) -> Result<()> {
    let loaded = read_structured_self_optimization_at(vault, snapshot, key)?
        .ok_or_else(|| verify_failed("structured self-optimization row missing after write"))?;
    if &loaded != record {
        return Err(verify_failed(
            "structured self-optimization row readback differed",
        ));
    }
    let before = read_report(vault, snapshot, record.report_before.ts)?
        .ok_or_else(|| verify_failed("before intelligence report missing after write"))?;
    let after = read_report(vault, snapshot, record.report_after.ts)?
        .ok_or_else(|| verify_failed("after intelligence report missing after write"))?;
    if before != record.report_before || after != record.report_after {
        return Err(verify_failed("intelligence report readback differed"));
    }
    let growth_before = read_growth(vault, snapshot, record.growth_before.ts, growth_seq)?;
    let growth_after = read_growth(
        vault,
        snapshot,
        record.growth_after.ts,
        growth_seq.saturating_add(1),
    )?;
    if growth_before != record.growth_before || growth_after != record.growth_after {
        return Err(verify_failed("growth sample readback differed"));
    }
    Ok(())
}

pub(super) fn validate_request(request: &StructuredPanelSelfOptimizeRequest) -> Result<()> {
    validate_domain(&request.domain)?;
    if request.panel_len == 0 || request.max_growth_samples < 2 {
        return Err(invalid_config(
            "structured self-optimization requires panel_len > 0 and max_growth_samples >= 2",
        ));
    }
    if request.candidate_actions.is_empty() {
        return Err(invalid_config(
            "structured self-optimization requires candidate actions",
        ));
    }
    validate_tuning(&request.before_config)?;
    validate_tuning(&request.after_config)?;
    validate_metrics(&request.before_metrics)?;
    validate_metrics(&request.after_metrics)
}

fn validate_record(record: &StructuredSelfOptimizationRecord) -> Result<()> {
    if record.schema != ANNEAL_SELF_OPTIMIZATION_SCHEMA || record.issue != ISSUE {
        return Err(verify_failed(
            "structured self-optimization schema or issue mismatch",
        ));
    }
    validate_domain(&record.domain)?;
    validate_tuning(&record.prior_config)?;
    validate_tuning(&record.candidate_config)?;
    validate_available(&record.report_before, "before")?;
    validate_available(&record.report_after, "after")?;
    finite_delta(record.delta_j)?;
    if record.delta_j <= 0.0 {
        return Err(no_gain(record.delta_j));
    }
    Ok(())
}

fn validate_tuning(config: &StructuredPanelTuning) -> Result<()> {
    if config.fusion_weights.is_empty() || config.fusion_weights.len() > 64 {
        return Err(invalid_config(
            "fusion_weights must contain 1..=64 finite non-negative weights",
        ));
    }
    let mut positive = false;
    for weight in &config.fusion_weights {
        if !weight.is_finite() || *weight < 0.0 {
            return Err(invalid_config(
                "fusion weight must be finite and non-negative",
            ));
        }
        positive |= *weight > 0.0;
    }
    if !positive || !(2..=16).contains(&config.quant_bits) || !(0.0..=1.0).contains(&config.tau) {
        return Err(invalid_config(
            "structured tuning requires a positive fusion weight, quant_bits 2..=16, and tau in [0,1]",
        ));
    }
    Ok(())
}

fn validate_metrics(metrics: &StructuredPanelJMetrics) -> Result<()> {
    for (name, value) in [
        ("mutual_info_panel_anchor", metrics.mutual_info_panel_anchor),
        ("n_eff", metrics.n_eff),
        ("panel_sufficiency", metrics.panel_sufficiency),
        ("kernel_recall", metrics.kernel_recall),
        ("oracle_accuracy", metrics.oracle_accuracy),
        ("mistake_rate", metrics.mistake_rate),
        ("compression_yield", metrics.compression_yield),
        ("coverage", metrics.coverage),
        ("dpi_ceiling", metrics.dpi_ceiling),
    ] {
        if !value.is_finite() || value < 0.0 {
            return Err(invalid_config(format!(
                "{name} must be finite and non-negative"
            )));
        }
    }
    Ok(())
}

pub(super) fn validate_available(report: &IntelligenceReport, label: &str) -> Result<()> {
    if !matches!(report.availability, ReportAvailability::Available) || !report.j.is_finite() {
        return Err(verify_failed(format!(
            "{label} intelligence report unavailable"
        )));
    }
    Ok(())
}

fn validate_domain(domain: &str) -> Result<()> {
    if domain.trim().is_empty()
        || domain.len() > 96
        || domain
            .bytes()
            .any(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'))
    {
        return Err(invalid_config(
            "structured self-optimization domain must be ASCII [A-Za-z0-9_-] and <=96 bytes",
        ));
    }
    Ok(())
}

pub(super) fn lowered_artifact(domain: &str, gradient: &IntelligenceGradient) -> Value {
    json!({
        "kind": "structured_panel_self_optimization",
        "domain": domain,
        "next_best_action": gradient.next_best_action(),
        "gradient_top": gradient.top_readback(8),
        "reversible": true,
        "rollback_source": "prior_config",
    })
}

pub(super) fn encode_report_row(report: &IntelligenceReport) -> Result<Vec<u8>> {
    serde_json::to_vec_pretty(&json!({
        "tag": ANNEAL_REPORT_TAG,
        "report": to_json(report),
    }))
    .map_err(|error| verify_failed(format!("encode intelligence report row: {error}")))
}

fn read_report<C: Clock>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    ts: u64,
) -> Result<Option<IntelligenceReport>> {
    let Some(bytes) =
        vault.read_cf_at(snapshot, ColumnFamily::AnnealReport, &anneal_report_key(ts))?
    else {
        return Ok(None);
    };
    decode_intelligence_report_row(&bytes).map(Some)
}

fn read_growth<C: Clock>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    ts: u64,
    seq: u64,
) -> Result<GrowthSample> {
    let key = anneal_growth_key(ts, seq);
    let bytes = vault
        .read_cf_at(snapshot, ColumnFamily::AnnealGrowth, &key)?
        .ok_or_else(|| verify_failed("growth row missing after write"))?;
    let (_, sample) = decode_growth_row(&bytes)?;
    Ok(sample)
}

pub(super) fn read_growth_samples<C: Clock>(
    vault: &AsterVault<C>,
    snapshot: Seq,
) -> Result<Vec<(u64, GrowthSample)>> {
    let mut rows = vault
        .scan_cf_at(snapshot, ColumnFamily::AnnealGrowth)?
        .into_iter()
        .map(|(_, value)| decode_growth_row(&value))
        .collect::<Result<Vec<_>>>()?;
    rows.sort_by_key(|(seq, sample)| (sample.ts, *seq));
    Ok(rows)
}

pub(super) fn next_growth_seq(existing: &[(u64, GrowthSample)]) -> u64 {
    existing
        .iter()
        .map(|(seq, _)| *seq)
        .max()
        .unwrap_or(0)
        .saturating_add(1)
}

pub(super) fn growth_summary(
    existing: Vec<(u64, GrowthSample)>,
    before: &GrowthSample,
    after: &GrowthSample,
) -> GrowthSummary {
    let mut samples = existing
        .into_iter()
        .map(|(_, sample)| sample)
        .collect::<Vec<_>>();
    samples.push(before.clone());
    samples.push(after.clone());
    let slope = slope_recent(&samples, DEFAULT_GROWTH_WINDOW);
    GrowthSummary {
        samples_count: samples.len(),
        j_first: samples.first().map(|sample| sample.j),
        j_last: samples.last().map(|sample| sample.j),
        j_max: samples.iter().map(|sample| sample.j).reduce(f64::max),
        slope_recent: slope,
        is_rising: slope.is_some_and(|value| value > 0.0) && after.delta_j > 0.0,
    }
}

fn slope_recent(samples: &[GrowthSample], window: usize) -> Option<f64> {
    let n = window.min(samples.len());
    if n < 2 {
        return None;
    }
    let ys = samples[samples.len() - n..]
        .iter()
        .map(|sample| sample.j)
        .collect::<Vec<_>>();
    let n_f = ys.len() as f64;
    let sum_x = (0..ys.len()).map(|index| index as f64).sum::<f64>();
    let sum_y = ys.iter().sum::<f64>();
    let sum_x2 = (0..ys.len())
        .map(|index| (index as f64).powi(2))
        .sum::<f64>();
    let sum_xy = ys
        .iter()
        .enumerate()
        .map(|(index, value)| index as f64 * value)
        .sum::<f64>();
    let denominator = n_f * sum_x2 - sum_x * sum_x;
    (denominator != 0.0).then_some((n_f * sum_xy - sum_x * sum_y) / denominator)
}

pub(super) fn action_labels(entries: &[GradientEntryReadback]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| format!("{:?}", entry.action))
        .collect()
}

pub(super) fn ledger_payload(
    key: &[u8],
    record: &StructuredSelfOptimizationRecord,
    value: &[u8],
    report_after: &[u8],
    clock: &dyn Clock,
) -> Result<Vec<u8>> {
    let candidate_hash = full_content_hash([value, report_after]);
    let prior_hash = full_content_hash([
        record.domain.as_bytes(),
        &record.j_before.j.to_bits().to_be_bytes(),
        &record.report_before.ts.to_be_bytes(),
    ]);
    let entry = AnnealLedgerEntry {
        action: AnnealLedgerAction::AutotunePromote,
        change_id: ChangeId(change_id_from_hash(&candidate_hash)),
        artifact_id: format!("structured-self-opt-{}", hex_prefix(&candidate_hash, 16)),
        prior_ptr_hash: prior_hash,
        candidate_ptr_hash: candidate_hash,
        metrics: MetricSnapshot::empty(clock.now()),
        ts: clock.now(),
        description: format!(
            "structured_self_optimize domain={} delta_j={:.6} j_before={:.6} j_after={:.6}",
            record.domain, record.delta_j, record.j_before.j, record.j_after.j
        ),
        fault: None,
        proposal: None,
        details: Some(json!({
            "mode": "structured_self_optimize",
            "issue": ISSUE,
            "schema": ANNEAL_SELF_OPTIMIZATION_SCHEMA,
            "domain": record.domain,
            "delta_j": record.delta_j,
            "row_key_blake3_16": hex_prefix(&full_content_hash([key]), 16),
            "source_snapshot_seq": record.source_snapshot_seq,
            "written_at_seq": record.written_at_seq,
            "output_cfs": ["anneal_operators", "anneal_report", "anneal_growth"],
            "growth_samples": 2,
            "report_rows": 2,
        })),
        prev_hash: None,
    };
    encode_anneal_ledger_payload(&entry)
}

pub(super) fn finite_delta(delta: f64) -> Result<f64> {
    if delta.is_finite() {
        Ok(delta)
    } else {
        Err(invalid_config(format!(
            "delta_j must be finite, got {delta}"
        )))
    }
}

pub(super) fn subject_hash(key: &[u8], record: &StructuredSelfOptimizationRecord) -> [u8; 32] {
    full_content_hash([
        key,
        record.domain.as_bytes(),
        &record.j_after.j.to_bits().to_be_bytes(),
    ])
}

fn record_hash(record: &StructuredSelfOptimizationRecord) -> [u8; 32] {
    full_content_hash([
        record.domain.as_bytes(),
        &record.j_before.j.to_bits().to_be_bytes(),
        &record.j_after.j.to_bits().to_be_bytes(),
        &record.report_after.ts.to_be_bytes(),
    ])
}

fn change_id_from_hash(hash: &[u8; 32]) -> u64 {
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&hash[..8]);
    u64::from_be_bytes(bytes).max(1)
}

fn hex_prefix(bytes: &[u8; 32], len: usize) -> String {
    hex32(bytes).chars().take(len).collect()
}

fn hex32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn invalid_config(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_ANNEAL_SELF_OPTIMIZE_INVALID_CONFIG,
        message: message.into(),
        remediation: "provide finite grounded J metrics, reversible tuning configs, and accepted gradient candidates",
    }
}

pub(super) fn no_gain(delta_j: f64) -> CalyxError {
    CalyxError {
        code: CALYX_ANNEAL_SELF_OPTIMIZE_NO_GAIN,
        message: format!(
            "structured self-optimization candidate did not improve J: delta_j={delta_j:.6}"
        ),
        remediation: "reject the candidate and keep the prior reversible panel tuning active",
    }
}

fn verify_failed(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_ANNEAL_SELF_OPTIMIZE_VERIFY_FAILED,
        message: message.into(),
        remediation: "re-read Aster AnnealOperators, AnnealReport, AnnealGrowth, and Ledger CF rows before trusting the self-optimization result",
    }
}
