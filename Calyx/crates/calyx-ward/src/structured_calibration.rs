//! Durable conformal tau calibration for structured panels.

use std::collections::BTreeSet;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, Seq, SlotId};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::calibrate::{CalibrationInput, ESTIMATOR, SlotKind, calibrate};
use crate::error::WardError;
use crate::profile::GuardProfile;

const ACTOR: &str = "calyx-ward-structured-panel-calibration";
const KEY_PREFIX: &[u8] = b"structured-panel-calibration/v1";

/// One structured panel's lowered calibration corpus and profile template.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelCalibrationConfig {
    pub panel_id: String,
    pub lowered_panel: Value,
    pub profile_template: GuardProfile,
    pub inputs: Vec<CalibrationInput>,
    pub alpha: f32,
}

/// Score-range summary for the source calibration corpus.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelScoreSummary {
    pub count: usize,
    pub min: Option<f32>,
    pub max: Option<f32>,
}

/// Per-slot calibration readback persisted under the panel row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelSlotCalibrationRow {
    pub slot: SlotId,
    pub slot_kind: SlotKind,
    pub target_far: f32,
    pub good_scores: StructuredPanelScoreSummary,
    pub bad_scores: StructuredPanelScoreSummary,
    pub tau: f32,
    pub far: f32,
    pub frr: f32,
    pub confidence: f32,
    pub estimator: String,
    pub corpus_hash: String,
}

/// Aster Guard CF row containing the calibrated structured-panel profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelCalibrationRow {
    pub schema: String,
    pub issue: u64,
    pub panel_id: String,
    pub lowered_panel_blake3: String,
    pub lowered_panel: Value,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub alpha: f32,
    pub estimator: String,
    pub slot_count: usize,
    pub profile: GuardProfile,
    pub slots: Vec<StructuredPanelSlotCalibrationRow>,
}

/// Materialization result for a structured-panel calibration run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelCalibrationRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub row: StructuredPanelCalibrationRow,
    pub value_blake3: String,
}

/// Deterministic Aster Guard CF key for a structured-panel calibration row.
pub fn structured_panel_calibration_key(
    config: &StructuredPanelCalibrationConfig,
) -> Result<Vec<u8>, WardError> {
    validate_config(config)?;
    let lowered_panel_bytes = panel_bytes(&config.lowered_panel)?;
    let mut key = Vec::new();
    key.extend_from_slice(KEY_PREFIX);
    push_len_prefixed(&mut key, config.panel_id.as_bytes());
    key.extend_from_slice(config.profile_template.guard_id.as_uuid().as_bytes());
    key.extend_from_slice(&config.profile_template.panel_version.to_be_bytes());
    key.extend_from_slice(&config.alpha.to_bits().to_be_bytes());
    key.extend_from_slice(blake3::hash(&lowered_panel_bytes).as_bytes());
    key.extend_from_slice(&input_set_hash(config));
    Ok(key)
}

/// Calibrates a structured panel through Ward's conformal_quantile_v1 path and persists it.
pub fn calibrate_structured_panel<C>(
    vault: &AsterVault<C>,
    config: StructuredPanelCalibrationConfig,
    clock: &dyn Clock,
) -> Result<StructuredPanelCalibrationRun, WardError>
where
    C: Clock,
{
    validate_config(&config)?;
    let lowered_panel_bytes = panel_bytes(&config.lowered_panel)?;
    let lowered_panel_blake3 = blake3::hash(&lowered_panel_bytes).to_hex().to_string();
    let source_snapshot_seq = vault.latest_seq();
    let profile = calibrate(
        config.profile_template.clone(),
        config.inputs.clone(),
        config.alpha,
        clock,
    )?;
    let slots = slot_rows(&profile, &config.inputs)?;
    let key = structured_panel_calibration_key(&config)?;
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let row = StructuredPanelCalibrationRow {
        schema: "calyx.structured_panel_calibration.v1".to_string(),
        issue: 1404,
        panel_id: config.panel_id,
        lowered_panel_blake3,
        lowered_panel: config.lowered_panel,
        source_snapshot_seq,
        written_at_seq: predicted_write_seq,
        alpha: config.alpha,
        estimator: ESTIMATOR.to_string(),
        slot_count: slots.len(),
        profile,
        slots,
    };
    let value = serde_json::to_vec(&row).map_err(codec_error)?;
    let write_seq = vault
        .write_cf_batch_with_ledger_entry(
            [(ColumnFamily::Guard, key.clone(), value.clone())],
            EntryKind::Guard,
            SubjectId::Guard(subject_hash(&key, &row)),
            ledger_payload(&row)?,
            ActorId::Service(ACTOR.to_string()),
        )
        .map_err(ward_runtime)?;
    vault.flush().map_err(ward_runtime)?;
    let readback =
        read_structured_panel_calibration_at(vault, write_seq, &key)?.ok_or_else(|| {
            WardError::StructuredGuardNotFound {
                detail: "structured panel calibration row was absent after write".to_string(),
            }
        })?;
    if readback != row {
        return Err(WardError::StructuredGuardCodec {
            detail: "structured panel calibration readback differed".to_string(),
        });
    }
    Ok(StructuredPanelCalibrationRun {
        key,
        source_snapshot_seq,
        write_seq,
        row,
        value_blake3: blake3::hash(&value).to_hex().to_string(),
    })
}

/// Reads one structured-panel calibration row from the Aster Guard CF.
pub fn read_structured_panel_calibration_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<StructuredPanelCalibrationRow>, WardError>
where
    C: Clock,
{
    let Some(bytes) = vault
        .read_cf_at(snapshot, ColumnFamily::Guard, key)
        .map_err(ward_runtime)?
    else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(codec_error)
}

fn validate_config(config: &StructuredPanelCalibrationConfig) -> Result<(), WardError> {
    if config.panel_id.trim().is_empty() {
        return Err(WardError::InvalidCalibrationInput {
            reason: "structured panel calibration requires non-empty panel_id",
        });
    }
    if config.profile_template.panel_version == 0 {
        return Err(WardError::InvalidCalibrationInput {
            reason: "structured panel calibration requires panel_version > 0",
        });
    }
    validate_lowered_panel(&config.lowered_panel)?;
    if config.inputs.is_empty() {
        return Err(WardError::InvalidCalibrationInput {
            reason: "structured panel calibration requires at least one slot input",
        });
    }
    let mut slots = BTreeSet::new();
    for input in &config.inputs {
        if !slots.insert(input.slot) {
            return Err(WardError::InvalidCalibrationInput {
                reason: "structured panel calibration requires unique input slots",
            });
        }
    }
    Ok(())
}

fn validate_lowered_panel(value: &Value) -> Result<(), WardError> {
    match value {
        Value::Object(map) if !map.is_empty() => Ok(()),
        Value::Array(items) if !items.is_empty() => Ok(()),
        _ => Err(WardError::InvalidInput {
            reason:
                "structured panel calibration requires lowered_panel to be a non-empty object or array"
                    .to_string(),
        }),
    }
}

fn slot_rows(
    profile: &GuardProfile,
    inputs: &[CalibrationInput],
) -> Result<Vec<StructuredPanelSlotCalibrationRow>, WardError> {
    let profile_meta =
        profile
            .calibration
            .as_ref()
            .ok_or_else(|| WardError::StructuredGuardCodec {
                detail: "structured panel calibration produced profile without metadata"
                    .to_string(),
            })?;
    let mut inputs = inputs.iter().collect::<Vec<_>>();
    inputs.sort_by_key(|input| input.slot);
    inputs
        .into_iter()
        .map(|input| {
            let tau =
                profile
                    .tau_for(&input.slot)
                    .ok_or_else(|| WardError::StructuredGuardCodec {
                        detail: format!("calibrated profile missing tau for slot {}", input.slot),
                    })?;
            let meta = profile_meta.per_slot.get(&input.slot).ok_or_else(|| {
                WardError::StructuredGuardCodec {
                    detail: format!(
                        "calibrated profile missing per-slot metadata for slot {}",
                        input.slot
                    ),
                }
            })?;
            Ok(StructuredPanelSlotCalibrationRow {
                slot: input.slot,
                slot_kind: input.slot_kind,
                target_far: input.target_far,
                good_scores: score_summary(&input.good_scores),
                bad_scores: score_summary(&input.bad_scores),
                tau,
                far: meta.far,
                frr: meta.frr,
                confidence: meta.confidence,
                estimator: meta.estimator.clone(),
                corpus_hash: hex(&meta.corpus_hash),
            })
        })
        .collect()
}

fn score_summary(scores: &[f32]) -> StructuredPanelScoreSummary {
    StructuredPanelScoreSummary {
        count: scores.len(),
        min: scores
            .iter()
            .copied()
            .min_by(|left, right| left.total_cmp(right)),
        max: scores
            .iter()
            .copied()
            .max_by(|left, right| left.total_cmp(right)),
    }
}

fn panel_bytes(value: &Value) -> Result<Vec<u8>, WardError> {
    serde_json::to_vec(value).map_err(codec_error)
}

fn input_set_hash(config: &StructuredPanelCalibrationConfig) -> [u8; 32] {
    let mut inputs = config.inputs.iter().collect::<Vec<_>>();
    inputs.sort_by_key(|input| input.slot);
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"calyx-structured-panel-calibration-inputs-v1");
    for input in inputs {
        hasher.update(&input.slot.get().to_be_bytes());
        hasher.update(&[input.slot_kind as u8]);
        hasher.update(&input.target_far.to_bits().to_be_bytes());
        for score in &input.good_scores {
            hasher.update(&score.to_bits().to_be_bytes());
        }
        hasher.update(&[0xff]);
        for score in &input.bad_scores {
            hasher.update(&score.to_bits().to_be_bytes());
        }
        hasher.update(&[0xfe]);
    }
    *hasher.finalize().as_bytes()
}

fn ledger_payload(row: &StructuredPanelCalibrationRow) -> Result<Vec<u8>, WardError> {
    let value = serde_json::to_vec(&json!({
        "ward_provenance": "structured_panel_calibration_v1",
        "panel_id": row.panel_id,
        "guard_id": row.profile.guard_id.to_string(),
        "panel_version": row.profile.panel_version,
        "estimator": row.estimator,
        "alpha": row.alpha,
        "slot_count": row.slot_count,
        "lowered_panel_hash": row.lowered_panel_blake3,
        "slots": row.slots.iter().map(|slot| json!({
            "slot": slot.slot.get(),
            "slot_kind": slot.slot_kind.label(),
            "target_far": slot.target_far,
            "tau": slot.tau,
            "far": slot.far,
            "frr": slot.frr,
            "corpus_hash": slot.corpus_hash,
        })).collect::<Vec<_>>(),
    }))
    .map_err(codec_error)?;
    RedactionPolicy::check_payload(&value).map_err(ward_runtime)?;
    Ok(value)
}

fn subject_hash(key: &[u8], row: &StructuredPanelCalibrationRow) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(key);
    hasher.update(row.panel_id.as_bytes());
    hasher.update(row.profile.guard_id.as_uuid().as_bytes());
    hasher.update(row.lowered_panel_blake3.as_bytes());
    for slot in &row.slots {
        hasher.update(&slot.slot.get().to_be_bytes());
        hasher.update(&slot.tau.to_bits().to_be_bytes());
        hasher.update(slot.corpus_hash.as_bytes());
    }
    hasher.finalize().as_bytes().to_vec()
}

fn push_len_prefixed(key: &mut Vec<u8>, value: &[u8]) {
    key.extend_from_slice(&(value.len() as u32).to_be_bytes());
    key.extend_from_slice(value);
}

fn codec_error(error: serde_json::Error) -> WardError {
    WardError::StructuredGuardCodec {
        detail: format!("structured panel calibration JSON codec: {error}"),
    }
}

fn ward_runtime(error: calyx_core::CalyxError) -> WardError {
    WardError::Runtime {
        reason: format!("{}: {}", error.code, error.message),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
