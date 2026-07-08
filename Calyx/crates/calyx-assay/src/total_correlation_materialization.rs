//! Durable interaction-information materialization from structured Aster rows.

use std::collections::BTreeSet;

use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, encode};
use calyx_core::{CalyxError, Clock, CxId, FixedClock, Modality, Result, Seq, SlotId, VaultStore};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::estimate::{EstimatorKind, MiEstimate, TrustTag};
use crate::store::{AssayCacheKey, AssayStore, AssaySubject};
use crate::total_correlation::{
    IIResult, TotalCorrelationConfig, interaction_information_with_config,
};

pub const CALYX_II_INVALID_CONFIG: &str = "CALYX_II_INVALID_CONFIG";
pub const CALYX_II_VERIFY_FAILED: &str = "CALYX_II_VERIFY_FAILED";
const DEFAULT_CORPUS_SHARD: &str = "structured-game-field-interaction-information";
const ACTOR: &str = "calyx-assay-structured-interaction-information";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredInteractionInformationTriple {
    pub label: String,
    pub slot_a: SlotId,
    pub slot_b: SlotId,
    pub slot_c: SlotId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredInteractionInformationConfig {
    pub corpus_shard: String,
    pub panel_version: u32,
    pub max_rows: usize,
    pub estimator: TotalCorrelationConfig,
}

impl Default for StructuredInteractionInformationConfig {
    fn default() -> Self {
        Self {
            corpus_shard: DEFAULT_CORPUS_SHARD.to_string(),
            panel_version: 1,
            max_rows: 20_000,
            estimator: TotalCorrelationConfig::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredInteractionInformationRun {
    pub cache_key: AssayCacheKey,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub persisted_rows: usize,
    pub result: IIResult,
    pub triple: StructuredInteractionInformationTriple,
    pub source_rows: usize,
    pub assay_value_blake3: String,
}

pub fn materialize_structured_interaction_information<C>(
    vault: &AsterVault<C>,
    triple: StructuredInteractionInformationTriple,
    config: StructuredInteractionInformationConfig,
) -> Result<StructuredInteractionInformationRun>
where
    C: Clock,
{
    validate_config(&config)?;
    validate_triple(&triple)?;
    let source_snapshot_seq = vault.latest_seq();
    let samples = slot_samples(vault, source_snapshot_seq, &triple, &config)?;
    let result = interaction_information_with_config(
        &samples.a,
        &samples.b,
        &samples.c,
        &FixedClock::new(source_snapshot_seq),
        &config.estimator,
    )?;
    if result.provisional {
        return Err(CalyxError::assay_insufficient_samples(format!(
            "structured interaction information triple {} is provisional: {:?}",
            triple.label, result.error_code
        )));
    }

    let cache_key = AssayCacheKey::scoped(
        config.panel_version,
        config.corpus_shard.clone(),
        vault.vault_id(),
        calyx_core::AnchorKind::Label("interaction_information".to_string()),
    );
    let subject = AssaySubject::SlotTriple {
        a: triple.slot_a,
        b: triple.slot_b,
        c: triple.slot_c,
    };
    let mut store = AssayStore::default();
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    store.put_with_payload(
        cache_key.clone(),
        subject.clone(),
        ii_estimate(&result),
        format!(
            "{ACTOR} triple={} source_snapshot_seq={source_snapshot_seq}",
            triple.label
        ),
        predicted_write_seq,
        payload(&triple, &result, &config, source_snapshot_seq, &samples)?,
    );
    let commit_rows = store.aster_rows_for_commit()?;
    let persisted_rows = commit_rows.len();
    let write_seq = vault.write_cf_batch_with_ledger_entry(
        commit_rows,
        EntryKind::Assay,
        SubjectId::Query(subject_hash(&cache_key, &triple)),
        ledger_payload(&cache_key, &triple, persisted_rows, samples.cx_ids.len())?,
        ActorId::Service(ACTOR.to_string()),
    )?;
    vault.flush()?;

    let loaded = AssayStore::load_from_vault(vault)?;
    let loaded_row = loaded
        .get(&cache_key, &subject)
        .ok_or_else(|| verify_failed(format!("missing Assay CF row for {}", triple.label)))?;
    let payload = loaded_row
        .payload
        .as_ref()
        .ok_or_else(|| verify_failed(format!("missing payload for {}", triple.label)))?;
    let loaded_result = payload
        .get("interaction_information")
        .cloned()
        .ok_or_else(|| verify_failed(format!("payload lacks II result for {}", triple.label)))
        .and_then(|value| {
            serde_json::from_value::<IIResult>(value).map_err(|error| {
                verify_failed(format!("decode II payload for {}: {error}", triple.label))
            })
        })?;
    if loaded_result != result {
        return Err(verify_failed(format!(
            "II result payload readback differed for {}",
            triple.label
        )));
    }

    Ok(StructuredInteractionInformationRun {
        cache_key,
        source_snapshot_seq,
        write_seq,
        persisted_rows,
        result,
        triple,
        source_rows: samples.cx_ids.len(),
        assay_value_blake3: assay_row_hash(vault, write_seq, loaded_row)?,
    })
}

#[derive(Clone, Debug, PartialEq)]
struct SlotSamples {
    cx_ids: Vec<CxId>,
    a: Vec<f32>,
    b: Vec<f32>,
    c: Vec<f32>,
}

fn slot_samples<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    triple: &StructuredInteractionInformationTriple,
    config: &StructuredInteractionInformationConfig,
) -> Result<SlotSamples>
where
    C: Clock,
{
    let mut rows = Vec::new();
    for (key, value) in vault.scan_cf_at(snapshot, ColumnFamily::Base)? {
        let cx = encode::decode_constellation_base(&value)?;
        if key != base_key(cx.cx_id) {
            return Err(CalyxError::aster_corrupt_shard(
                "Base CF key does not match constellation id",
            ));
        }
        if cx.panel_version == config.panel_version
            && cx.modality == Modality::Structured
            && cx.slots.contains_key(&triple.slot_a)
            && cx.slots.contains_key(&triple.slot_b)
            && cx.slots.contains_key(&triple.slot_c)
        {
            rows.push(cx.cx_id);
        }
    }
    rows.sort();
    if rows.len() > config.max_rows {
        return Err(config_error(format!(
            "structured interaction information source row count {} exceeds max_rows {}",
            rows.len(),
            config.max_rows
        )));
    }

    let mut samples = SlotSamples {
        cx_ids: Vec::with_capacity(rows.len()),
        a: Vec::with_capacity(rows.len()),
        b: Vec::with_capacity(rows.len()),
        c: Vec::with_capacity(rows.len()),
    };
    for cx_id in rows {
        let cx = vault.get(cx_id, snapshot)?;
        samples.a.push(slot_scalar(&cx, triple.slot_a)?);
        samples.b.push(slot_scalar(&cx, triple.slot_b)?);
        samples.c.push(slot_scalar(&cx, triple.slot_c)?);
        samples.cx_ids.push(cx_id);
    }
    Ok(samples)
}

fn slot_scalar(cx: &calyx_core::Constellation, slot: SlotId) -> Result<f32> {
    let vector = cx.slots.get(&slot).ok_or_else(|| {
        config_error(format!(
            "structured interaction information missing slot {slot} for {}",
            cx.cx_id
        ))
    })?;
    let Some(values) = vector.as_dense() else {
        return Err(config_error(format!(
            "structured interaction information requires dense slot {slot} for {}",
            cx.cx_id
        )));
    };
    if values.len() != 1 {
        return Err(config_error(format!(
            "structured interaction information requires one-dimensional slot {slot} for {}",
            cx.cx_id
        )));
    }
    let value = values[0];
    if !value.is_finite() {
        return Err(config_error(format!(
            "structured interaction information slot {slot} is non-finite for {}",
            cx.cx_id
        )));
    }
    Ok(value)
}

fn validate_config(config: &StructuredInteractionInformationConfig) -> Result<()> {
    if config.corpus_shard.trim().is_empty() || config.panel_version == 0 || config.max_rows == 0 {
        return Err(config_error(
            "structured interaction information requires non-empty corpus_shard, panel_version > 0, and max_rows > 0",
        ));
    }
    Ok(())
}

fn validate_triple(triple: &StructuredInteractionInformationTriple) -> Result<()> {
    validate_label(&triple.label)?;
    let slots = BTreeSet::from([triple.slot_a, triple.slot_b, triple.slot_c]);
    if slots.len() != 3 {
        return Err(config_error(
            "structured interaction information requires three distinct slots",
        ));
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
            "structured interaction information labels must be ASCII [A-Za-z0-9_-] and <=96 bytes",
        ));
    }
    Ok(())
}

fn ii_estimate(result: &IIResult) -> MiEstimate {
    MiEstimate::new(
        result.ii.abs(),
        result.ci_95.0.abs().min(result.ci_95.1.abs()),
        result.ci_95.0.abs().max(result.ci_95.1.abs()),
        result.n_samples,
        EstimatorKind::InteractionInformation,
        match result.sign {
            crate::IISign::Redundant | crate::IISign::Synergistic => TrustTag::Trusted,
            crate::IISign::Unclear => TrustTag::Provisional,
        },
    )
}

fn payload(
    triple: &StructuredInteractionInformationTriple,
    result: &IIResult,
    config: &StructuredInteractionInformationConfig,
    source_snapshot_seq: Seq,
    samples: &SlotSamples,
) -> Result<serde_json::Value> {
    Ok(json!({
        "schema": "calyx.structured_interaction_information.v1",
        "issue": 1396,
        "source": ACTOR,
        "source_snapshot_seq": source_snapshot_seq,
        "triple": triple,
        "config": config,
        "source_rows": samples.cx_ids.len(),
        "source_cx_hash": hash_cx_ids(&samples.cx_ids),
        "interaction_information": result,
    }))
}

fn ledger_payload(
    cache_key: &AssayCacheKey,
    triple: &StructuredInteractionInformationTriple,
    persisted_rows: usize,
    source_rows: usize,
) -> Result<Vec<u8>> {
    let value = serde_json::to_vec(&json!({
        "mode": "ii",
        "panel_version": cache_key.panel_version,
        "corpus_shard": cache_key.corpus_shard,
        "output_cfs": ["assay"],
        "persisted_rows": persisted_rows,
        "source_rows": source_rows,
        "triple_hash": blake3::hash(&subject_hash(cache_key, triple)).to_hex().to_string(),
    }))
    .map_err(|error| CalyxError::aster_corrupt_shard(format!("encode II ledger: {error}")))?;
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
    triple: &StructuredInteractionInformationTriple,
) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(cache_key.corpus_shard.as_bytes());
    hasher.update(&cache_key.panel_version.to_be_bytes());
    hasher.update(triple.label.as_bytes());
    hasher.update(&triple.slot_a.get().to_be_bytes());
    hasher.update(&triple.slot_b.get().to_be_bytes());
    hasher.update(&triple.slot_c.get().to_be_bytes());
    hasher.finalize().as_bytes().to_vec()
}

fn hash_cx_ids(ids: &[CxId]) -> String {
    let mut hasher = blake3::Hasher::new();
    for id in ids {
        hasher.update(id.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

fn config_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_II_INVALID_CONFIG,
        message: message.into(),
        remediation: "provide bounded structured rows with unique one-dimensional dense stat slots",
    }
}

fn verify_failed(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_II_VERIFY_FAILED,
        message: message.into(),
        remediation: "re-read Aster Base, Slot, Assay, and Ledger CF rows and recompute interaction information",
    }
}
