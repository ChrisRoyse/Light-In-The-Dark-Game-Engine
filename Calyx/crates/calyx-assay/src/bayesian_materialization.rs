//! Durable Bayesian posterior materialization from structured Aster rows.

use std::collections::BTreeSet;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{CalyxError, Clock, CxId, Modality, Result, Seq, VaultStore};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::bayesian::{BetaBernoulli, GammaPoisson};
use crate::estimate::{EstimatorKind, MiEstimate, TrustTag};
use crate::recurrence_anchor::Domain;
use crate::store::{AssayCacheKey, AssayStore, AssaySubject};

pub const CALYX_BAYESIAN_POSTERIOR_INVALID_CONFIG: &str = "CALYX_BAYESIAN_POSTERIOR_INVALID_CONFIG";
pub const CALYX_BAYESIAN_POSTERIOR_VERIFY_FAILED: &str = "CALYX_BAYESIAN_POSTERIOR_VERIFY_FAILED";
pub const BAYES_EVENT_COUNT_SCALAR: &str = "bayes.event_count";
pub const BAYES_EXPOSURE_SCALAR: &str = "bayes.exposure_interval";
pub const BAYES_SUCCESS_COUNT_SCALAR: &str = "bayes.consistency_successes";
pub const BAYES_FAILURE_COUNT_SCALAR: &str = "bayes.consistency_failures";

const DEFAULT_CORPUS_SHARD: &str = "structured-game-bayesian-posteriors";
const ACTOR: &str = "calyx-assay-structured-bayesian-posterior";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredBayesianPosteriorConfig {
    pub corpus_shard: String,
    pub panel_version: u32,
    pub max_rows: usize,
    pub rate_prior_alpha: f64,
    pub rate_prior_beta: f64,
    pub consistency_prior_alpha: f64,
    pub consistency_prior_beta: f64,
    pub credible_mass: f64,
    pub reliability_threshold: f64,
    pub reliability_confidence: f64,
    pub event_count_scalar: String,
    pub exposure_scalar: String,
    pub success_count_scalar: String,
    pub failure_count_scalar: String,
}

impl Default for StructuredBayesianPosteriorConfig {
    fn default() -> Self {
        Self {
            corpus_shard: DEFAULT_CORPUS_SHARD.to_string(),
            panel_version: 1,
            max_rows: 20_000,
            rate_prior_alpha: 1.0,
            rate_prior_beta: 1.0,
            consistency_prior_alpha: 1.0,
            consistency_prior_beta: 1.0,
            credible_mass: 0.95,
            reliability_threshold: 0.70,
            reliability_confidence: 0.85,
            event_count_scalar: BAYES_EVENT_COUNT_SCALAR.to_string(),
            exposure_scalar: BAYES_EXPOSURE_SCALAR.to_string(),
            success_count_scalar: BAYES_SUCCESS_COUNT_SCALAR.to_string(),
            failure_count_scalar: BAYES_FAILURE_COUNT_SCALAR.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredBayesianObservations {
    pub source_rows: usize,
    pub event_count: u64,
    pub exposure_interval: f64,
    pub consistency_successes: u64,
    pub consistency_failures: u64,
    pub source_cx_ids: Vec<CxId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredBayesianPosteriorReport {
    pub domain: Domain,
    pub observations: StructuredBayesianObservations,
    pub gamma_poisson: GammaPoisson,
    pub beta_bernoulli: BetaBernoulli,
    pub mean_rate: f64,
    pub rate_credible_interval: (f64, f64),
    pub next_occurrence_expected: f64,
    pub mean_consistency: f64,
    pub consistency_credible_interval: (f64, f64),
    pub reliability_probability: f64,
    pub reliable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredBayesianPosteriorRun {
    pub cache_key: AssayCacheKey,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub persisted_rows: usize,
    pub report: StructuredBayesianPosteriorReport,
    pub assay_value_blake3: String,
}

pub fn materialize_structured_bayesian_posterior<C>(
    vault: &AsterVault<C>,
    domain: Domain,
    config: StructuredBayesianPosteriorConfig,
) -> Result<StructuredBayesianPosteriorRun>
where
    C: Clock,
{
    validate_config(&config)?;
    validate_domain(&domain, config.max_rows)?;
    let source_snapshot_seq = vault.latest_seq();
    let observations = read_observations(vault, source_snapshot_seq, &domain, &config)?;
    let report = posterior_report(domain.clone(), observations, &config)?;
    let cache_key = AssayCacheKey::scoped(
        config.panel_version,
        config.corpus_shard.clone(),
        vault.vault_id(),
        domain.outcome_anchor.clone(),
    );
    let subject = AssaySubject::BayesianPosterior {
        domain_id: domain.id.clone(),
    };
    let mut store = AssayStore::default();
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    store.put_with_payload(
        cache_key.clone(),
        subject.clone(),
        posterior_estimate(&report),
        format!(
            "{ACTOR} domain={} source_snapshot_seq={source_snapshot_seq}",
            domain.id
        ),
        predicted_write_seq,
        payload(&report, &config, source_snapshot_seq)?,
    );
    let commit_rows = store.aster_rows_for_commit()?;
    let persisted_rows = commit_rows.len();
    let write_seq = vault.write_cf_batch_with_ledger_entry(
        commit_rows,
        EntryKind::Assay,
        SubjectId::Query(subject_hash(&cache_key, &domain)),
        ledger_payload(&cache_key, &report, persisted_rows)?,
        ActorId::Service(ACTOR.to_string()),
    )?;
    vault.flush()?;

    let loaded = AssayStore::load_from_vault(vault)?;
    let loaded_row = loaded.get(&cache_key, &subject).ok_or_else(|| {
        verify_failed(format!("missing Bayesian posterior row for {}", domain.id))
    })?;
    verify_payload(loaded_row, &report)?;

    Ok(StructuredBayesianPosteriorRun {
        cache_key,
        source_snapshot_seq,
        write_seq,
        persisted_rows,
        report,
        assay_value_blake3: assay_row_hash(vault, write_seq, loaded_row)?,
    })
}

fn posterior_report(
    domain: Domain,
    observations: StructuredBayesianObservations,
    config: &StructuredBayesianPosteriorConfig,
) -> Result<StructuredBayesianPosteriorReport> {
    let mut gamma_poisson = GammaPoisson::new(config.rate_prior_alpha, config.rate_prior_beta)?;
    gamma_poisson.update(observations.event_count, observations.exposure_interval)?;
    let mut beta_bernoulli = BetaBernoulli::new(
        config.consistency_prior_alpha,
        config.consistency_prior_beta,
    )?;
    beta_bernoulli.update(
        observations.consistency_successes,
        observations.consistency_failures,
    )?;
    let rate_credible_interval = gamma_poisson.credible_interval(config.credible_mass)?;
    let consistency_credible_interval = beta_bernoulli.credible_interval(config.credible_mass)?;
    let reliability_probability =
        beta_bernoulli.reliability_probability(config.reliability_threshold)?;
    let reliable =
        beta_bernoulli.is_reliable(config.reliability_threshold, config.reliability_confidence)?;
    Ok(StructuredBayesianPosteriorReport {
        domain,
        observations,
        gamma_poisson,
        beta_bernoulli,
        mean_rate: gamma_poisson.mean_rate(),
        rate_credible_interval,
        next_occurrence_expected: gamma_poisson.next_occurrence_expected(),
        mean_consistency: beta_bernoulli.mean_consistency(),
        consistency_credible_interval,
        reliability_probability,
        reliable,
    })
}

fn read_observations<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    domain: &Domain,
    config: &StructuredBayesianPosteriorConfig,
) -> Result<StructuredBayesianObservations>
where
    C: Clock,
{
    let mut observations = StructuredBayesianObservations {
        source_rows: 0,
        event_count: 0,
        exposure_interval: 0.0,
        consistency_successes: 0,
        consistency_failures: 0,
        source_cx_ids: Vec::with_capacity(domain.cx_ids.len()),
    };
    for cx_id in &domain.cx_ids {
        let row = vault.get(*cx_id, snapshot)?;
        if row.panel_version != config.panel_version || row.modality != Modality::Structured {
            return Err(config_error(format!(
                "Bayesian posterior row {cx_id} must be structured panel_version {}",
                config.panel_version
            )));
        }
        observations.event_count = add_count(
            observations.event_count,
            count_scalar(&row, &config.event_count_scalar)?,
            "event_count",
        )?;
        observations.exposure_interval = add_exposure(
            observations.exposure_interval,
            positive_scalar(&row, &config.exposure_scalar)?,
        )?;
        observations.consistency_successes = add_count(
            observations.consistency_successes,
            count_scalar(&row, &config.success_count_scalar)?,
            "consistency_successes",
        )?;
        observations.consistency_failures = add_count(
            observations.consistency_failures,
            count_scalar(&row, &config.failure_count_scalar)?,
            "consistency_failures",
        )?;
        observations.source_rows += 1;
        observations.source_cx_ids.push(*cx_id);
    }
    Ok(observations)
}

fn add_count(left: u64, right: u64, field: &str) -> Result<u64> {
    left.checked_add(right)
        .ok_or_else(|| config_error(format!("Bayesian posterior {field} count overflowed")))
}

fn add_exposure(left: f64, right: f64) -> Result<f64> {
    let sum = left + right;
    if !sum.is_finite() {
        return Err(config_error(
            "Bayesian posterior exposure interval sum overflowed",
        ));
    }
    Ok(sum)
}

fn count_scalar(cx: &calyx_core::Constellation, field: &str) -> Result<u64> {
    let value = scalar(cx, field)?;
    if value < 0.0 || value.fract() != 0.0 || value > u64::MAX as f64 {
        return Err(config_error(format!(
            "Bayesian posterior scalar {field} for {} must be a non-negative integer",
            cx.cx_id
        )));
    }
    Ok(value as u64)
}

fn positive_scalar(cx: &calyx_core::Constellation, field: &str) -> Result<f64> {
    let value = scalar(cx, field)?;
    if value <= 0.0 {
        return Err(config_error(format!(
            "Bayesian posterior scalar {field} for {} must be positive",
            cx.cx_id
        )));
    }
    Ok(value)
}

fn scalar(cx: &calyx_core::Constellation, field: &str) -> Result<f64> {
    cx.scalars.get(field).copied().ok_or_else(|| {
        config_error(format!(
            "Bayesian posterior row {} missing scalar {field}",
            cx.cx_id
        ))
    })
}

fn posterior_estimate(report: &StructuredBayesianPosteriorReport) -> MiEstimate {
    let miss_probability = (1.0 - report.reliability_probability).clamp(f64::MIN_POSITIVE, 1.0);
    let reliability_bits = (-miss_probability.log2()).min(64.0) as f32;
    MiEstimate::point(
        reliability_bits,
        report.observations.source_rows,
        EstimatorKind::BayesianPosterior,
        if report.reliable {
            TrustTag::Trusted
        } else {
            TrustTag::Provisional
        },
    )
}

fn payload(
    report: &StructuredBayesianPosteriorReport,
    config: &StructuredBayesianPosteriorConfig,
    source_snapshot_seq: Seq,
) -> Result<serde_json::Value> {
    Ok(json!({
        "schema": "calyx.structured_bayesian_posterior.v1",
        "issue": 1398,
        "source": ACTOR,
        "source_snapshot_seq": source_snapshot_seq,
        "posterior_report": report,
        "config": {
            "credible_mass": config.credible_mass,
            "reliability_threshold": config.reliability_threshold,
            "reliability_confidence": config.reliability_confidence,
            "event_count_scalar": config.event_count_scalar,
            "exposure_scalar": config.exposure_scalar,
            "success_count_scalar": config.success_count_scalar,
            "failure_count_scalar": config.failure_count_scalar,
        },
    }))
}

fn verify_payload(
    row: &crate::store::AssayRow,
    expected: &StructuredBayesianPosteriorReport,
) -> Result<()> {
    let payload = row
        .payload
        .as_ref()
        .ok_or_else(|| verify_failed("missing Bayesian posterior payload"))?;
    let loaded = payload
        .get("posterior_report")
        .ok_or_else(|| verify_failed("Bayesian posterior payload missing report"))?;
    if loaded != &expected_json(expected)? {
        return Err(verify_failed(
            "Bayesian posterior payload readback differed",
        ));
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

fn validate_config(config: &StructuredBayesianPosteriorConfig) -> Result<()> {
    let valid_probs = (0.0..1.0).contains(&config.credible_mass)
        && (0.0..=1.0).contains(&config.reliability_threshold)
        && (0.0..=1.0).contains(&config.reliability_confidence);
    if config.corpus_shard.trim().is_empty()
        || config.panel_version == 0
        || config.max_rows == 0
        || !positive(config.rate_prior_alpha)
        || !positive(config.rate_prior_beta)
        || !positive(config.consistency_prior_alpha)
        || !positive(config.consistency_prior_beta)
        || !valid_probs
        || !valid_field(&config.event_count_scalar)
        || !valid_field(&config.exposure_scalar)
        || !valid_field(&config.success_count_scalar)
        || !valid_field(&config.failure_count_scalar)
    {
        return Err(config_error(
            "Bayesian posterior requires scoped config, positive priors, valid probabilities, and non-empty scalar names",
        ));
    }
    Ok(())
}

fn validate_domain(domain: &Domain, max_rows: usize) -> Result<()> {
    validate_label(&domain.id)?;
    if domain.cx_ids.is_empty() {
        return Err(config_error(
            "Bayesian posterior requires at least one source constellation",
        ));
    }
    if domain.cx_ids.len() > max_rows {
        return Err(config_error(format!(
            "Bayesian posterior source row count {} exceeds max_rows {max_rows}",
            domain.cx_ids.len()
        )));
    }
    let mut seen = BTreeSet::new();
    for cx_id in &domain.cx_ids {
        if !seen.insert(*cx_id) {
            return Err(config_error(format!(
                "Bayesian posterior domain {} contains duplicate source {cx_id}",
                domain.id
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
            "Bayesian posterior domain ids must be ASCII [A-Za-z0-9_-] and <=96 bytes",
        ));
    }
    Ok(())
}

fn valid_field(field: &str) -> bool {
    !field.trim().is_empty() && field.len() <= 128
}

fn positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

fn ledger_payload(
    cache_key: &AssayCacheKey,
    report: &StructuredBayesianPosteriorReport,
    persisted_rows: usize,
) -> Result<Vec<u8>> {
    let value = serde_json::to_vec(&json!({
        "mode": "bp",
        "panel_version": cache_key.panel_version,
        "corpus_shard": cache_key.corpus_shard,
        "output_cfs": ["assay"],
        "persisted_rows": persisted_rows,
        "source_rows": report.observations.source_rows,
        "domain_hash": blake3::hash(&subject_hash(cache_key, &report.domain)).to_hex().to_string(),
    }))
    .map_err(|error| CalyxError::aster_corrupt_shard(format!("encode Bayesian ledger: {error}")))?;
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

fn subject_hash(cache_key: &AssayCacheKey, domain: &Domain) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(cache_key.corpus_shard.as_bytes());
    hasher.update(&cache_key.panel_version.to_be_bytes());
    hasher.update(domain.id.as_bytes());
    let anchor = serde_json::to_vec(&domain.outcome_anchor).expect("anchor kind serializes");
    hasher.update(&anchor);
    for cx_id in &domain.cx_ids {
        hasher.update(cx_id.as_bytes());
    }
    hasher.finalize().as_bytes().to_vec()
}

fn config_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_BAYESIAN_POSTERIOR_INVALID_CONFIG,
        message: message.into(),
        remediation: "provide structured Aster rows with finite Bayesian count/exposure scalars and unique bounded domain ids",
    }
}

fn verify_failed(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_BAYESIAN_POSTERIOR_VERIFY_FAILED,
        message: message.into(),
        remediation: "re-read Aster Base, Assay, and Ledger CF rows and recompute Bayesian posterior reports",
    }
}
