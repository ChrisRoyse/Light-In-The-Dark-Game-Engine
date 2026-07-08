//! Durable transfer-entropy materialization from Aster recurrence series.

use std::collections::BTreeSet;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::dedup::EpochSecs;
use calyx_aster::vault::AsterVault;
use calyx_core::{CalyxError, Clock, CxId, FixedClock, Result, Seq};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::estimate::{EstimatorKind, MiEstimate, TrustTag};
use crate::store::{AssayCacheKey, AssayStore, AssaySubject};
use crate::transfer_entropy::{
    Direction, TEResult, TransferEntropyConfig, transfer_entropy_with_config,
};

pub const CALYX_TE_INVALID_CONFIG: &str = "CALYX_TE_INVALID_CONFIG";
pub const CALYX_TE_VERIFY_FAILED: &str = "CALYX_TE_VERIFY_FAILED";
const DEFAULT_CORPUS_SHARD: &str = "structured-game-event-transfer-entropy";
const DEFAULT_MAX_BINS: usize = 20_000;
const ACTOR: &str = "calyx-assay-structured-transfer-entropy";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredTransferEntropyPair {
    pub label: String,
    pub cx_a: CxId,
    pub cx_b: CxId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredTransferEntropyConfig {
    pub corpus_shard: String,
    pub panel_version: u32,
    pub lag_bins: usize,
    pub bin_secs: u64,
    pub max_bins: usize,
    pub te: TransferEntropyConfig,
}

impl Default for StructuredTransferEntropyConfig {
    fn default() -> Self {
        Self {
            corpus_shard: DEFAULT_CORPUS_SHARD.to_string(),
            panel_version: 1,
            lag_bins: 1,
            bin_secs: 1,
            max_bins: DEFAULT_MAX_BINS,
            te: TransferEntropyConfig::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredTransferEntropyPairRow {
    pub pair: StructuredTransferEntropyPair,
    pub result: TEResult,
    pub stream_a_occurrences: usize,
    pub stream_b_occurrences: usize,
    pub bin_count: usize,
    pub assay_value_blake3: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredTransferEntropyRun {
    pub cache_key: AssayCacheKey,
    pub source_snapshot_seq: Seq,
    pub te_write_seq: Seq,
    pub persisted_rows: usize,
    pub pair_count: usize,
    pub rows: Vec<StructuredTransferEntropyPairRow>,
}

pub fn materialize_structured_transfer_entropy<C>(
    vault: &AsterVault<C>,
    pairs: &[StructuredTransferEntropyPair],
    config: StructuredTransferEntropyConfig,
) -> Result<StructuredTransferEntropyRun>
where
    C: Clock,
{
    validate_config(&config)?;
    validate_pairs(pairs)?;
    let source_snapshot_seq = vault.latest_seq();
    let cache_key = AssayCacheKey::scoped(
        config.panel_version,
        config.corpus_shard.clone(),
        vault.vault_id(),
        calyx_core::AnchorKind::Label("transfer_entropy".to_string()),
    );
    let mut store = AssayStore::default();
    let mut rows = Vec::with_capacity(pairs.len());
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    for pair in pairs {
        let (stream_a, stream_b, bin_count, a_occurrences, b_occurrences) =
            binned_streams(vault, pair, &config)?;
        let result = transfer_entropy_with_config(
            &stream_a,
            &stream_b,
            config.lag_bins,
            &FixedClock::new(source_snapshot_seq),
            &config.te,
        )?;
        if result.provisional {
            return Err(CalyxError::assay_insufficient_samples(format!(
                "structured transfer entropy pair {} is provisional: {:?}",
                pair.label, result.error_code
            )));
        }
        let estimate = te_estimate(&result);
        let payload = payload(pair, &result, &config, source_snapshot_seq, bin_count)?;
        store.put_with_payload(
            cache_key.clone(),
            AssaySubject::TemporalPair {
                a: pair.cx_a,
                b: pair.cx_b,
            },
            estimate,
            format!(
                "{ACTOR} pair={} source_snapshot_seq={source_snapshot_seq}",
                pair.label
            ),
            predicted_write_seq,
            payload,
        );
        rows.push(StructuredTransferEntropyPairRow {
            pair: pair.clone(),
            result,
            stream_a_occurrences: a_occurrences,
            stream_b_occurrences: b_occurrences,
            bin_count,
            assay_value_blake3: String::new(),
        });
    }
    let commit_rows = store.aster_rows_for_commit()?;
    let persisted_rows = commit_rows.len();
    let te_write_seq = vault.write_cf_batch_with_ledger_entry(
        commit_rows,
        EntryKind::Assay,
        SubjectId::Query(subject_hash(&cache_key, pairs)),
        ledger_payload(&cache_key, pairs, persisted_rows)?,
        ActorId::Service(ACTOR.to_string()),
    )?;
    vault.flush()?;
    let loaded = AssayStore::load_from_vault(vault)?;
    for row in &mut rows {
        let subject = AssaySubject::TemporalPair {
            a: row.pair.cx_a,
            b: row.pair.cx_b,
        };
        let loaded_row = loaded
            .get(&cache_key, &subject)
            .ok_or_else(|| verify_failed(format!("missing Assay CF row for {}", row.pair.label)))?;
        let payload = loaded_row
            .payload
            .as_ref()
            .ok_or_else(|| verify_failed(format!("missing payload for {}", row.pair.label)))?;
        let loaded_result = payload
            .get("transfer_entropy")
            .cloned()
            .ok_or_else(|| verify_failed(format!("payload lacks TE result for {}", row.pair.label)))
            .and_then(|value| {
                serde_json::from_value::<TEResult>(value).map_err(|error| {
                    verify_failed(format!("decode TE payload for {}: {error}", row.pair.label))
                })
            })?;
        if loaded_result != row.result {
            return Err(verify_failed(format!(
                "TE result payload readback differed for {}",
                row.pair.label
            )));
        }
        row.assay_value_blake3 = assay_row_hash(vault, te_write_seq, &cache_key, &subject)?;
    }

    Ok(StructuredTransferEntropyRun {
        cache_key,
        source_snapshot_seq,
        te_write_seq,
        persisted_rows,
        pair_count: pairs.len(),
        rows,
    })
}

fn validate_config(config: &StructuredTransferEntropyConfig) -> Result<()> {
    if config.corpus_shard.trim().is_empty()
        || config.panel_version == 0
        || config.lag_bins == 0
        || config.bin_secs == 0
        || config.max_bins == 0
    {
        return Err(config_error(
            "structured transfer entropy requires non-empty corpus_shard, panel_version > 0, lag_bins > 0, bin_secs > 0, and max_bins > 0",
        ));
    }
    Ok(())
}

fn validate_pairs(pairs: &[StructuredTransferEntropyPair]) -> Result<()> {
    if pairs.is_empty() {
        return Err(config_error(
            "structured transfer entropy requires at least one event pair",
        ));
    }
    let mut labels = BTreeSet::new();
    let mut keys = BTreeSet::new();
    for pair in pairs {
        validate_label(&pair.label)?;
        if pair.cx_a == pair.cx_b {
            return Err(config_error(format!(
                "structured transfer entropy pair {} cannot target itself",
                pair.label
            )));
        }
        if !labels.insert(pair.label.clone()) || !keys.insert((pair.cx_a, pair.cx_b)) {
            return Err(config_error(format!(
                "duplicate structured transfer entropy pair {}",
                pair.label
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
            "structured transfer entropy pair labels must be ASCII [A-Za-z0-9_-] and <=96 bytes",
        ));
    }
    Ok(())
}

type BinnedStreams = (Vec<(u64, f32)>, Vec<(u64, f32)>, usize, usize, usize);

fn binned_streams<C>(
    vault: &AsterVault<C>,
    pair: &StructuredTransferEntropyPair,
    config: &StructuredTransferEntropyConfig,
) -> Result<BinnedStreams>
where
    C: Clock,
{
    let a = calyx_aster::recurrence::read_series(vault, pair.cx_a)?;
    let b = calyx_aster::recurrence::read_series(vault, pair.cx_b)?;
    if a.occurrences.is_empty() || b.occurrences.is_empty() {
        return Err(CalyxError::assay_insufficient_samples(format!(
            "structured transfer entropy pair {} requires non-empty recurrence series",
            pair.label
        )));
    }
    let min_t = min_time(&a.occurrences, &b.occurrences)?;
    let max_t = max_time(&a.occurrences, &b.occurrences)?;
    let min_u = min_t.to_u64()?;
    let max_u = max_t.to_u64()?;
    let span = max_u
        .checked_sub(min_u)
        .ok_or_else(|| config_error("structured transfer entropy time span underflow"))?;
    let bins = usize::try_from(span / config.bin_secs)
        .ok()
        .and_then(|value| value.checked_add(1))
        .ok_or_else(|| config_error("structured transfer entropy bin span overflows usize"))?;
    if bins > config.max_bins {
        return Err(config_error(format!(
            "structured transfer entropy bin count {bins} exceeds max_bins {}",
            config.max_bins
        )));
    }
    let mut left = vec![0.0_f32; bins];
    let mut right = vec![0.0_f32; bins];
    mark_bins(&mut left, &a.occurrences, min_t, config.bin_secs)?;
    mark_bins(&mut right, &b.occurrences, min_t, config.bin_secs)?;
    Ok((
        left.into_iter()
            .enumerate()
            .map(|(idx, value)| (idx as u64, value))
            .collect(),
        right
            .into_iter()
            .enumerate()
            .map(|(idx, value)| (idx as u64, value))
            .collect(),
        bins,
        a.occurrences.len(),
        b.occurrences.len(),
    ))
}

fn min_time(
    left: &[calyx_aster::recurrence::Occurrence],
    right: &[calyx_aster::recurrence::Occurrence],
) -> Result<EpochSecs> {
    left.iter()
        .chain(right)
        .map(|occurrence| occurrence.t_k)
        .min()
        .ok_or_else(|| CalyxError::assay_insufficient_samples("empty recurrence series"))
}

fn max_time(
    left: &[calyx_aster::recurrence::Occurrence],
    right: &[calyx_aster::recurrence::Occurrence],
) -> Result<EpochSecs> {
    left.iter()
        .chain(right)
        .map(|occurrence| occurrence.t_k)
        .max()
        .ok_or_else(|| CalyxError::assay_insufficient_samples("empty recurrence series"))
}

fn mark_bins(
    bins: &mut [f32],
    occurrences: &[calyx_aster::recurrence::Occurrence],
    min_t: EpochSecs,
    bin_secs: u64,
) -> Result<()> {
    for occurrence in occurrences {
        let delta = occurrence
            .t_k
            .to_u64()?
            .checked_sub(min_t.to_u64()?)
            .ok_or_else(|| config_error("structured transfer entropy occurrence before min_t"))?;
        let idx = usize::try_from(delta / bin_secs)
            .map_err(|_| config_error("structured transfer entropy bin index overflow"))?;
        let Some(value) = bins.get_mut(idx) else {
            return Err(config_error(
                "structured transfer entropy bin index out of range",
            ));
        };
        *value += occurrence_value(occurrence)?;
    }
    Ok(())
}

fn occurrence_value(occurrence: &calyx_aster::recurrence::Occurrence) -> Result<f32> {
    if occurrence.context.bytes.is_empty() {
        return Ok(1.0);
    }
    let text = std::str::from_utf8(&occurrence.context.bytes).map_err(|error| {
        config_error(format!(
            "structured transfer entropy occurrence context must be UTF-8 when present: {error}"
        ))
    })?;
    let Some(value) = text.strip_prefix("v=") else {
        return Ok(1.0);
    };
    let value = value.parse::<f32>().map_err(|error| {
        config_error(format!(
            "structured transfer entropy occurrence context value is not f32: {error}"
        ))
    })?;
    if !value.is_finite() {
        return Err(config_error(
            "structured transfer entropy occurrence context value must be finite",
        ));
    }
    Ok(value)
}

fn te_estimate(result: &TEResult) -> MiEstimate {
    MiEstimate::new(
        result.t_a_to_b,
        result.ci_95.0,
        result.ci_95.1,
        result.n_samples,
        EstimatorKind::TransferEntropy,
        match result.dominant_direction {
            Direction::AToB | Direction::BToA => TrustTag::Trusted,
            Direction::Unclear => TrustTag::Provisional,
        },
    )
}

fn payload(
    pair: &StructuredTransferEntropyPair,
    result: &TEResult,
    config: &StructuredTransferEntropyConfig,
    source_snapshot_seq: Seq,
    bin_count: usize,
) -> Result<serde_json::Value> {
    Ok(json!({
        "schema": "calyx.structured_transfer_entropy.v1",
        "issue": 1395,
        "source": ACTOR,
        "source_snapshot_seq": source_snapshot_seq,
        "pair": pair,
        "lag_bins": config.lag_bins,
        "bin_secs": config.bin_secs,
        "bin_count": bin_count,
        "transfer_entropy": result,
    }))
}

fn ledger_payload(
    cache_key: &AssayCacheKey,
    pairs: &[StructuredTransferEntropyPair],
    persisted_rows: usize,
) -> Result<Vec<u8>> {
    let value = serde_json::to_vec(&json!({
        "mode": ACTOR,
        "panel_version": cache_key.panel_version,
        "corpus_shard": cache_key.corpus_shard,
        "output_cfs": ["assay"],
        "persisted_rows": persisted_rows,
        "pair_count": pairs.len(),
        "pair_hash": hash_pairs(pairs),
    }))
    .map_err(|error| CalyxError::aster_corrupt_shard(format!("encode TE ledger: {error}")))?;
    RedactionPolicy::check_payload(&value)?;
    Ok(value)
}

fn assay_row_hash<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    cache_key: &AssayCacheKey,
    subject: &AssaySubject,
) -> Result<String>
where
    C: Clock,
{
    let expected = AssayStore::load_from_vault(vault)?
        .get(cache_key, subject)
        .cloned()
        .ok_or_else(|| verify_failed("missing loaded Assay row for hash readback"))?;
    let rows = vault.scan_cf_at(snapshot, ColumnFamily::Assay)?;
    for (_, value) in rows {
        let decoded: crate::store::AssayRow = serde_json::from_slice(&value)
            .map_err(|error| verify_failed(format!("decode Assay row for hash: {error}")))?;
        if decoded == expected {
            return Ok(blake3::hash(&value).to_hex().to_string());
        }
    }
    Err(verify_failed("could not find matching raw Assay row bytes"))
}

fn subject_hash(cache_key: &AssayCacheKey, pairs: &[StructuredTransferEntropyPair]) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(cache_key.corpus_shard.as_bytes());
    hasher.update(&cache_key.panel_version.to_be_bytes());
    for pair in pairs {
        hasher.update(pair.label.as_bytes());
        hasher.update(pair.cx_a.as_bytes());
        hasher.update(pair.cx_b.as_bytes());
    }
    hasher.finalize().as_bytes().to_vec()
}

fn hash_pairs(pairs: &[StructuredTransferEntropyPair]) -> String {
    blake3::hash(&subject_hash(
        &AssayCacheKey {
            vault_id: None,
            anchor: calyx_core::AnchorKind::Label("transfer_entropy".to_string()),
            panel_version: 0,
            corpus_shard: "pairs".to_string(),
        },
        pairs,
    ))
    .to_hex()
    .to_string()
}

fn config_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_TE_INVALID_CONFIG,
        message: message.into(),
        remediation: "provide bounded recurrence series, a positive lag/bin config, and unique event pairs",
    }
}

fn verify_failed(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_TE_VERIFY_FAILED,
        message: message.into(),
        remediation: "re-read Aster Assay CF rows and recompute transfer entropy from recurrence source rows",
    }
}
