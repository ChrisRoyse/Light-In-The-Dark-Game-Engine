//! Durable periodicity and recurrence-hazard materialization from Aster series.

use std::collections::BTreeSet;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::dedup::EpochSecs;
use calyx_aster::vault::AsterVault;
use calyx_core::{CalyxError, Clock, CxId, Result, Seq};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::estimate::{EstimatorKind, MiEstimate, TrustTag};
use crate::periodicity::{
    AutocorrelationReport, PeriodicityReport, PeriodogramConfig, autocorrelation, bin_event_counts,
    lomb_scargle_with_config,
};
use crate::recurrence_hazard::{
    CusumConfig, CusumReport, InterEventHazardReport, inter_event_hazard_from_series,
    recurrence_rate_cusum_from_series,
};
use crate::store::{AssayCacheKey, AssayStore, AssaySubject};

pub const CALYX_RECURRENCE_SCHEDULE_INVALID_CONFIG: &str =
    "CALYX_RECURRENCE_SCHEDULE_INVALID_CONFIG";
pub const CALYX_RECURRENCE_SCHEDULE_VERIFY_FAILED: &str = "CALYX_RECURRENCE_SCHEDULE_VERIFY_FAILED";
const DEFAULT_CORPUS_SHARD: &str = "game-event-schedule";
const ACTOR: &str = "calyx-assay-structured-recurrence-schedule";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredRecurrenceScheduleSeries {
    pub label: String,
    pub cx_id: CxId,
    pub now: EpochSecs,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredRecurrenceScheduleConfig {
    pub corpus_shard: String,
    pub panel_version: u32,
    pub bin_secs: u64,
    pub max_bins: usize,
    pub alpha: f64,
    pub periodogram: PeriodogramConfig,
    pub cusum: CusumConfig,
}

impl Default for StructuredRecurrenceScheduleConfig {
    fn default() -> Self {
        Self {
            corpus_shard: DEFAULT_CORPUS_SHARD.to_string(),
            panel_version: 1,
            bin_secs: 1,
            max_bins: 20_000,
            alpha: crate::DEFAULT_OVERDUE_ALPHA,
            periodogram: PeriodogramConfig::default(),
            cusum: CusumConfig::with_baseline(10),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredRecurrenceScheduleSeriesRow {
    pub series: StructuredRecurrenceScheduleSeries,
    pub occurrence_count: usize,
    pub bin_count: usize,
    pub periodicity: PeriodicityReport,
    pub autocorrelation: AutocorrelationReport,
    pub hazard: InterEventHazardReport,
    pub cusum: CusumReport,
    pub periodicity_assay_blake3: String,
    pub hazard_assay_blake3: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredRecurrenceScheduleRun {
    pub cache_key: AssayCacheKey,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub persisted_rows: usize,
    pub series_count: usize,
    pub rows: Vec<StructuredRecurrenceScheduleSeriesRow>,
}

pub fn materialize_structured_recurrence_schedule<C>(
    vault: &AsterVault<C>,
    series: &[StructuredRecurrenceScheduleSeries],
    config: StructuredRecurrenceScheduleConfig,
) -> Result<StructuredRecurrenceScheduleRun>
where
    C: Clock,
{
    validate_config(&config)?;
    validate_series_targets(series)?;
    let source_snapshot_seq = vault.latest_seq();
    let cache_key = AssayCacheKey::scoped(
        config.panel_version,
        config.corpus_shard.clone(),
        vault.vault_id(),
        calyx_core::AnchorKind::Label("recurrence_schedule".to_string()),
    );
    let mut store = AssayStore::default();
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let mut rows = Vec::with_capacity(series.len());

    for target in series {
        let recurrence = calyx_aster::recurrence::read_series(vault, target.cx_id)?;
        let times = event_times(&recurrence)?;
        let (centres, counts) = bin_event_counts(&times, config.bin_secs as f64)?;
        if centres.len() > config.max_bins {
            return Err(config_error(format!(
                "recurrence schedule series {} produced {} bins, exceeding max_bins {}",
                target.label,
                centres.len(),
                config.max_bins
            )));
        }
        let periodicity = lomb_scargle_with_config(&centres, &counts, &config.periodogram)?;
        let autocorrelation = autocorrelation(&centres, &counts)?;
        let hazard = inter_event_hazard_from_series(&recurrence, target.now, config.alpha)?;
        let cusum = recurrence_rate_cusum_from_series(&recurrence, &config.cusum)?;
        let periodicity_subject = AssaySubject::TemporalPeriodicity {
            event: target.cx_id,
        };
        let hazard_subject = AssaySubject::TemporalHazard {
            event: target.cx_id,
        };
        store.put_with_payload(
            cache_key.clone(),
            periodicity_subject,
            periodicity_estimate(&periodicity),
            format!(
                "{ACTOR} periodicity={} source_snapshot_seq={source_snapshot_seq}",
                target.label
            ),
            predicted_write_seq,
            periodicity_payload(
                target,
                &periodicity,
                &autocorrelation,
                &config,
                source_snapshot_seq,
                centres.len(),
            )?,
        );
        store.put_with_payload(
            cache_key.clone(),
            hazard_subject,
            hazard_estimate(&hazard, &cusum),
            format!(
                "{ACTOR} hazard={} source_snapshot_seq={source_snapshot_seq}",
                target.label
            ),
            predicted_write_seq,
            hazard_payload(target, &hazard, &cusum, &config, source_snapshot_seq)?,
        );
        rows.push(StructuredRecurrenceScheduleSeriesRow {
            series: target.clone(),
            occurrence_count: recurrence.occurrences.len(),
            bin_count: centres.len(),
            periodicity,
            autocorrelation,
            hazard,
            cusum,
            periodicity_assay_blake3: String::new(),
            hazard_assay_blake3: String::new(),
        });
    }

    let commit_rows = store.aster_rows_for_commit()?;
    let persisted_rows = commit_rows.len();
    let write_seq = vault.write_cf_batch_with_ledger_entry(
        commit_rows,
        EntryKind::Assay,
        SubjectId::Query(subject_hash(&cache_key, series)),
        ledger_payload(&cache_key, series, persisted_rows)?,
        ActorId::Service(ACTOR.to_string()),
    )?;
    vault.flush()?;

    let loaded = AssayStore::load_from_vault(vault)?;
    for row in &mut rows {
        let periodicity_subject = AssaySubject::TemporalPeriodicity {
            event: row.series.cx_id,
        };
        let hazard_subject = AssaySubject::TemporalHazard {
            event: row.series.cx_id,
        };
        let loaded_periodicity = loaded
            .get(&cache_key, &periodicity_subject)
            .ok_or_else(|| {
                verify_failed(format!("missing periodicity row {}", row.series.label))
            })?;
        let loaded_hazard = loaded
            .get(&cache_key, &hazard_subject)
            .ok_or_else(|| verify_failed(format!("missing hazard row {}", row.series.label)))?;
        verify_periodicity_payload(loaded_periodicity, &row.periodicity, &row.autocorrelation)?;
        verify_hazard_payload(loaded_hazard, &row.hazard, &row.cusum)?;
        row.periodicity_assay_blake3 = assay_row_hash(vault, write_seq, loaded_periodicity)?;
        row.hazard_assay_blake3 = assay_row_hash(vault, write_seq, loaded_hazard)?;
    }

    Ok(StructuredRecurrenceScheduleRun {
        cache_key,
        source_snapshot_seq,
        write_seq,
        persisted_rows,
        series_count: series.len(),
        rows,
    })
}

fn event_times(series: &calyx_aster::recurrence::RecurrenceSeries) -> Result<Vec<f64>> {
    if series.occurrences.is_empty() {
        return Err(CalyxError::assay_insufficient_samples(
            "recurrence schedule requires a non-empty recurrence series",
        ));
    }
    let mut times: Vec<f64> = series
        .occurrences
        .iter()
        .map(|occurrence| occurrence.t_k.0 as f64)
        .collect();
    times.sort_by(f64::total_cmp);
    Ok(times)
}

fn validate_config(config: &StructuredRecurrenceScheduleConfig) -> Result<()> {
    if config.corpus_shard.trim().is_empty()
        || config.panel_version == 0
        || config.bin_secs == 0
        || config.max_bins == 0
        || !config.alpha.is_finite()
        || !(0.0..1.0).contains(&config.alpha)
    {
        return Err(config_error(
            "recurrence schedule requires non-empty corpus_shard, panel_version > 0, bin_secs > 0, max_bins > 0, and alpha in [0,1)",
        ));
    }
    Ok(())
}

fn validate_series_targets(series: &[StructuredRecurrenceScheduleSeries]) -> Result<()> {
    if series.is_empty() {
        return Err(config_error(
            "recurrence schedule requires at least one event series",
        ));
    }
    let mut labels = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for target in series {
        validate_label(&target.label)?;
        if !labels.insert(target.label.clone()) || !ids.insert(target.cx_id) {
            return Err(config_error(format!(
                "duplicate recurrence schedule series {}",
                target.label
            )));
        }
    }
    Ok(())
}

fn validate_label(label: &str) -> Result<()> {
    if label.trim().is_empty()
        || label.len() > 96
        || label
            .bytes()
            .any(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'))
    {
        return Err(config_error(
            "recurrence schedule labels must be ASCII [A-Za-z0-9_-] and <=96 bytes",
        ));
    }
    Ok(())
}

fn periodicity_estimate(report: &PeriodicityReport) -> MiEstimate {
    let dominant = report.dominant();
    MiEstimate::point(
        dominant.map(|peak| peak.power as f32).unwrap_or(0.0),
        report.n_samples,
        EstimatorKind::Periodicity,
        match dominant {
            Some(peak) if peak.false_alarm_probability <= 0.05 => TrustTag::Trusted,
            _ => TrustTag::Provisional,
        },
    )
}

fn hazard_estimate(hazard: &InterEventHazardReport, cusum: &CusumReport) -> MiEstimate {
    let surprise_bits = (-hazard.survival.max(f64::MIN_POSITIVE).log2())
        .min(64.0)
        .max(0.0) as f32;
    MiEstimate::point(
        surprise_bits,
        hazard.n_gaps,
        EstimatorKind::RecurrenceHazard,
        if hazard.overdue || cusum.change_point.is_some() {
            TrustTag::Trusted
        } else {
            TrustTag::Provisional
        },
    )
}

fn periodicity_payload(
    target: &StructuredRecurrenceScheduleSeries,
    periodicity: &PeriodicityReport,
    autocorrelation: &AutocorrelationReport,
    config: &StructuredRecurrenceScheduleConfig,
    source_snapshot_seq: Seq,
    bin_count: usize,
) -> Result<serde_json::Value> {
    Ok(json!({
        "schema": "calyx.structured_recurrence_periodicity.v1",
        "issue": 1397,
        "source": ACTOR,
        "source_snapshot_seq": source_snapshot_seq,
        "series": target,
        "bin_secs": config.bin_secs,
        "bin_count": bin_count,
        "periodicity": periodicity,
        "autocorrelation": autocorrelation,
    }))
}

fn hazard_payload(
    target: &StructuredRecurrenceScheduleSeries,
    hazard: &InterEventHazardReport,
    cusum: &CusumReport,
    config: &StructuredRecurrenceScheduleConfig,
    source_snapshot_seq: Seq,
) -> Result<serde_json::Value> {
    Ok(json!({
        "schema": "calyx.structured_recurrence_hazard.v1",
        "issue": 1397,
        "source": ACTOR,
        "source_snapshot_seq": source_snapshot_seq,
        "series": target,
        "alpha": config.alpha,
        "cusum_config": config.cusum,
        "hazard": hazard,
        "cusum": cusum,
    }))
}

fn verify_periodicity_payload(
    row: &crate::store::AssayRow,
    periodicity: &PeriodicityReport,
    autocorrelation: &AutocorrelationReport,
) -> Result<()> {
    let payload = row
        .payload
        .as_ref()
        .ok_or_else(|| verify_failed("missing periodicity payload"))?;
    let loaded_periodicity = payload
        .get("periodicity")
        .ok_or_else(|| verify_failed("periodicity payload missing report"))?;
    let loaded_autocorrelation = payload
        .get("autocorrelation")
        .ok_or_else(|| verify_failed("periodicity payload missing autocorrelation"))?;
    if loaded_periodicity != &expected_json(periodicity)?
        || loaded_autocorrelation != &expected_json(autocorrelation)?
    {
        return Err(verify_failed("periodicity payload readback differed"));
    }
    Ok(())
}

fn verify_hazard_payload(
    row: &crate::store::AssayRow,
    hazard: &InterEventHazardReport,
    cusum: &CusumReport,
) -> Result<()> {
    let payload = row
        .payload
        .as_ref()
        .ok_or_else(|| verify_failed("missing hazard payload"))?;
    let loaded_hazard = payload
        .get("hazard")
        .ok_or_else(|| verify_failed("hazard payload missing report"))?;
    let loaded_cusum = payload
        .get("cusum")
        .ok_or_else(|| verify_failed("hazard payload missing cusum"))?;
    if loaded_hazard != &expected_json(hazard)? || loaded_cusum != &expected_json(cusum)? {
        return Err(verify_failed("hazard payload readback differed"));
    }
    Ok(())
}

fn expected_json<T: Serialize>(value: &T) -> Result<serde_json::Value> {
    let bytes = serde_json::to_vec(value).map_err(verify_json_error)?;
    serde_json::from_slice(&bytes).map_err(verify_json_error)
}

fn verify_json_error(error: serde_json::Error) -> CalyxError {
    verify_failed(format!("round-trip expected payload JSON: {error}"))
}

fn ledger_payload(
    cache_key: &AssayCacheKey,
    series: &[StructuredRecurrenceScheduleSeries],
    persisted_rows: usize,
) -> Result<Vec<u8>> {
    let value = serde_json::to_vec(&json!({
        "mode": "ph",
        "panel_version": cache_key.panel_version,
        "corpus_shard": cache_key.corpus_shard,
        "output_cfs": ["assay"],
        "persisted_rows": persisted_rows,
        "series_count": series.len(),
        "series_hash": blake3::hash(&subject_hash(cache_key, series)).to_hex().to_string(),
    }))
    .map_err(|error| CalyxError::aster_corrupt_shard(format!("encode schedule ledger: {error}")))?;
    RedactionPolicy::check_payload(&value)?;
    Ok(value)
}

fn assay_row_hash<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    expected: &crate::store::AssayRow,
) -> Result<String>
where
    C: Clock,
{
    for (_, value) in vault.scan_cf_at(snapshot, ColumnFamily::Assay)? {
        let decoded: crate::store::AssayRow = serde_json::from_slice(&value)
            .map_err(|error| verify_failed(format!("decode Assay row for hash: {error}")))?;
        if &decoded == expected {
            return Ok(blake3::hash(&value).to_hex().to_string());
        }
    }
    Err(verify_failed("could not find matching raw Assay row bytes"))
}

fn subject_hash(
    cache_key: &AssayCacheKey,
    series: &[StructuredRecurrenceScheduleSeries],
) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(cache_key.corpus_shard.as_bytes());
    hasher.update(&cache_key.panel_version.to_be_bytes());
    for target in series {
        hasher.update(target.label.as_bytes());
        hasher.update(target.cx_id.as_bytes());
        hasher.update(&target.now.0.to_be_bytes());
    }
    hasher.finalize().as_bytes().to_vec()
}

fn config_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECURRENCE_SCHEDULE_INVALID_CONFIG,
        message: message.into(),
        remediation: "provide bounded recurrence series, positive binning, valid hazard alpha, and unique event ids",
    }
}

fn verify_failed(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECURRENCE_SCHEDULE_VERIFY_FAILED,
        message: message.into(),
        remediation: "re-read Aster Recurrence, Assay, and Ledger CF rows and recompute recurrence schedule reports",
    }
}
