//! Durable Ward guard for AI/agent-authored structured content.

use std::collections::BTreeMap;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, CxId, Seq, SlotId};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::WardError;
use crate::guard::{DEFAULT_TAU, ProducedSlots, guard, validate_non_inert_profile};
use crate::profile::{GuardId, GuardProfile, NoveltyAction};
use crate::query::TrustedRegion;
use crate::verdict::SlotVerdict;

const ACTOR: &str = "calyx-ward-structured-content-guard";
const KEY_PREFIX: &[u8] = b"structured-content-guard/v1";

/// Structured content candidate authored by an AI agent and lowered before use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredContentGuardInput {
    pub content_id: CxId,
    pub agent_id: String,
    pub artifact_kind: String,
    pub lowered_artifact: Value,
    pub produced_slots: ProducedSlots,
    pub trusted_regions: Vec<TrustedRegion>,
    pub high_stakes: bool,
}

/// Per-slot G_tau threshold persisted with the guard decision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredContentGuardTau {
    pub slot: SlotId,
    pub tau: f32,
}

/// Guard outcome for the structured artifact.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum StructuredContentGuardDecision {
    Accepted {
        nearest_cx: CxId,
        gap: f32,
        per_slot: Vec<SlotVerdict>,
    },
    NewRegion {
        nearest_cx: Option<CxId>,
        gap: Option<f32>,
        per_slot: Vec<SlotVerdict>,
    },
    Refused {
        nearest_cx: Option<CxId>,
        gap: Option<f32>,
        per_slot: Vec<SlotVerdict>,
        action: NoveltyAction,
        reason: String,
    },
}

impl StructuredContentGuardDecision {
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted { .. })
    }

    pub const fn status_label(&self) -> &'static str {
        match self {
            Self::Accepted { .. } => "accepted",
            Self::NewRegion { .. } => "new_region",
            Self::Refused { .. } => "refused",
        }
    }

    pub fn per_slot(&self) -> &[SlotVerdict] {
        match self {
            Self::Accepted { per_slot, .. }
            | Self::NewRegion { per_slot, .. }
            | Self::Refused { per_slot, .. } => per_slot,
        }
    }
}

/// Aster Guard CF row for one structured-content guard decision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredContentGuardRow {
    pub schema: String,
    pub issue: u64,
    pub guard_surface: String,
    pub content_id: CxId,
    pub agent_id: String,
    pub artifact_kind: String,
    pub lowered_artifact_blake3: String,
    pub lowered_artifact: Value,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub guard_id: GuardId,
    pub panel_version: u64,
    pub domain: String,
    pub high_stakes: bool,
    pub required_slots: Vec<SlotId>,
    pub g_tau: Vec<StructuredContentGuardTau>,
    pub produced_slot_count: usize,
    pub trusted_region_count: usize,
    pub decision: StructuredContentGuardDecision,
}

/// Materialization result with the deterministic Guard CF key and readback hash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredContentGuardRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub row: StructuredContentGuardRow,
    pub value_blake3: String,
}

/// Deterministic key for the structured content guard row.
pub fn structured_content_guard_key(
    profile: &GuardProfile,
    input: &StructuredContentGuardInput,
) -> Result<Vec<u8>, WardError> {
    validate_structured_content_request(profile, input)?;
    let lowered_artifact_bytes = artifact_bytes(&input.lowered_artifact)?;
    let mut key = Vec::new();
    key.extend_from_slice(KEY_PREFIX);
    key.extend_from_slice(input.content_id.as_bytes());
    key.extend_from_slice(profile.guard_id.as_uuid().as_bytes());
    key.extend_from_slice(&profile.panel_version.to_be_bytes());
    push_len_prefixed(&mut key, input.artifact_kind.as_bytes());
    key.extend_from_slice(blake3::hash(&lowered_artifact_bytes).as_bytes());
    Ok(key)
}

/// Evaluates and persists a structured-content guard decision in Aster.
pub fn guard_structured_content<C>(
    vault: &AsterVault<C>,
    profile: &GuardProfile,
    input: StructuredContentGuardInput,
) -> Result<StructuredContentGuardRun, WardError>
where
    C: Clock,
{
    validate_structured_content_request(profile, &input)?;
    let lowered_artifact_bytes = artifact_bytes(&input.lowered_artifact)?;
    let lowered_artifact_blake3 = blake3::hash(&lowered_artifact_bytes).to_hex().to_string();
    let source_snapshot_seq = vault.latest_seq();
    let verdict = evaluate_structured_content(profile, &input)?;
    let decision = decision_from_verdict(verdict);
    let key = structured_content_guard_key(profile, &input)?;
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let row = StructuredContentGuardRow {
        schema: "calyx.structured_content_guard.v1".to_string(),
        issue: 1403,
        guard_surface: "ai_agent_structured_content".to_string(),
        content_id: input.content_id,
        agent_id: input.agent_id,
        artifact_kind: input.artifact_kind,
        lowered_artifact_blake3,
        lowered_artifact: input.lowered_artifact,
        source_snapshot_seq,
        written_at_seq: predicted_write_seq,
        guard_id: profile.guard_id,
        panel_version: profile.panel_version,
        domain: profile.domain.clone(),
        high_stakes: input.high_stakes,
        required_slots: normalized_required_slots(profile),
        g_tau: g_tau(profile),
        produced_slot_count: input.produced_slots.len(),
        trusted_region_count: input.trusted_regions.len(),
        decision,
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
    let readback = read_structured_content_guard_at(vault, write_seq, &key)?.ok_or_else(|| {
        WardError::StructuredGuardNotFound {
            detail: "structured content guard row was absent after write".to_string(),
        }
    })?;
    if readback != row {
        return Err(WardError::StructuredGuardCodec {
            detail: "structured content guard readback differed".to_string(),
        });
    }
    Ok(StructuredContentGuardRun {
        key,
        source_snapshot_seq,
        write_seq,
        row,
        value_blake3: blake3::hash(&value).to_hex().to_string(),
    })
}

/// Reads a structured-content guard row from the Aster Guard CF.
pub fn read_structured_content_guard_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<StructuredContentGuardRow>, WardError>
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

fn validate_structured_content_request(
    profile: &GuardProfile,
    input: &StructuredContentGuardInput,
) -> Result<(), WardError> {
    if input.agent_id.trim().is_empty() {
        return Err(WardError::InvalidInput {
            reason: "structured content guard requires non-empty agent_id".to_string(),
        });
    }
    if input.artifact_kind.trim().is_empty() {
        return Err(WardError::InvalidInput {
            reason: "structured content guard requires non-empty artifact_kind".to_string(),
        });
    }
    validate_lowered_artifact(&input.lowered_artifact)?;
    validate_non_inert_profile(profile)?;
    validate_required_tau(profile)?;
    validate_slot_vectors("produced_slots", &input.produced_slots)?;
    for region in &input.trusted_regions {
        validate_slot_vectors("trusted_region.slots", &region.slots)?;
    }
    Ok(())
}

fn validate_lowered_artifact(value: &Value) -> Result<(), WardError> {
    match value {
        Value::Object(map) if !map.is_empty() => Ok(()),
        Value::Array(items) if !items.is_empty() => Ok(()),
        _ => Err(WardError::InvalidInput {
            reason:
                "structured content guard requires lowered_artifact to be a non-empty object or array"
                    .to_string(),
        }),
    }
}

fn validate_required_tau(profile: &GuardProfile) -> Result<(), WardError> {
    for slot in normalized_required_slots(profile) {
        let tau = profile.tau_for(&slot).unwrap_or(DEFAULT_TAU);
        if !tau.is_finite() || !(0.0..=1.0).contains(&tau) {
            return Err(WardError::InvalidInput {
                reason: format!(
                    "structured content guard tau for slot {} must be finite and in [0,1]",
                    slot.get()
                ),
            });
        }
    }
    Ok(())
}

fn validate_slot_vectors(
    label: &'static str,
    slots: &BTreeMap<SlotId, Vec<f32>>,
) -> Result<(), WardError> {
    for (slot, vector) in slots {
        if vector.is_empty() {
            return Err(WardError::InvalidInput {
                reason: format!("{label} slot {} vector is empty", slot.get()),
            });
        }
        if vector.iter().any(|value| !value.is_finite()) {
            return Err(WardError::InvalidInput {
                reason: format!("{label} slot {} vector contains NaN or Inf", slot.get()),
            });
        }
    }
    Ok(())
}

fn evaluate_structured_content(
    profile: &GuardProfile,
    input: &StructuredContentGuardInput,
) -> Result<StructuredQueryVerdict, WardError> {
    if input.trusted_regions.is_empty() {
        guard(
            profile,
            &input.produced_slots,
            &input.produced_slots,
            input.high_stakes,
        )?;
        return Ok(StructuredQueryVerdict::Ood {
            nearest_cx: None,
            gap: None,
            per_slot: Vec::new(),
            action: profile.novelty_action.clone(),
        });
    }

    let mut best_pass = None;
    let mut best_ood = None;
    for region in &input.trusted_regions {
        let verdict = guard(
            profile,
            &input.produced_slots,
            &region.slots,
            input.high_stakes,
        )?;
        let candidate = Candidate {
            cx_id: region.cx_id,
            margin: nearest_margin(&verdict.per_slot),
            per_slot: verdict.per_slot,
        };
        if verdict.overall_pass {
            keep_best(&mut best_pass, candidate);
        } else {
            keep_best(&mut best_ood, candidate);
        }
    }

    if let Some(candidate) = best_pass {
        return Ok(StructuredQueryVerdict::Pass {
            nearest_cx: candidate.cx_id,
            gap: 0.0,
            per_slot: candidate.per_slot,
        });
    }

    if let Some(candidate) = best_ood {
        return Ok(StructuredQueryVerdict::Ood {
            nearest_cx: Some(candidate.cx_id),
            gap: Some((-candidate.margin).max(0.0)),
            per_slot: candidate.per_slot,
            action: profile.novelty_action.clone(),
        });
    }

    Ok(StructuredQueryVerdict::Ood {
        nearest_cx: None,
        gap: None,
        per_slot: Vec::new(),
        action: profile.novelty_action.clone(),
    })
}

fn decision_from_verdict(verdict: StructuredQueryVerdict) -> StructuredContentGuardDecision {
    match verdict {
        StructuredQueryVerdict::Pass {
            nearest_cx,
            gap,
            per_slot,
        } => StructuredContentGuardDecision::Accepted {
            nearest_cx,
            gap,
            per_slot,
        },
        StructuredQueryVerdict::Ood {
            nearest_cx,
            gap,
            per_slot,
            action: NoveltyAction::NewRegion,
        } => StructuredContentGuardDecision::NewRegion {
            nearest_cx,
            gap,
            per_slot,
        },
        StructuredQueryVerdict::Ood {
            nearest_cx,
            gap,
            per_slot,
            action,
        } => StructuredContentGuardDecision::Refused {
            nearest_cx,
            gap,
            per_slot,
            action,
            reason: if nearest_cx.is_some() {
                "outside_per_slot_guard_tau".to_string()
            } else {
                "no_trusted_region".to_string()
            },
        },
    }
}

#[derive(Clone, Debug)]
enum StructuredQueryVerdict {
    Pass {
        nearest_cx: CxId,
        gap: f32,
        per_slot: Vec<SlotVerdict>,
    },
    Ood {
        nearest_cx: Option<CxId>,
        gap: Option<f32>,
        per_slot: Vec<SlotVerdict>,
        action: NoveltyAction,
    },
}

#[derive(Clone, Debug)]
struct Candidate {
    cx_id: CxId,
    margin: f32,
    per_slot: Vec<SlotVerdict>,
}

fn keep_best(best: &mut Option<Candidate>, candidate: Candidate) {
    if best
        .as_ref()
        .is_none_or(|existing| candidate.margin > existing.margin)
    {
        *best = Some(candidate);
    }
}

fn nearest_margin(per_slot: &[SlotVerdict]) -> f32 {
    per_slot
        .iter()
        .map(|slot| slot.cos - slot.tau)
        .reduce(f32::min)
        .unwrap_or(0.0)
}

fn normalized_required_slots(profile: &GuardProfile) -> Vec<SlotId> {
    let mut slots = profile.required_slots.clone();
    slots.sort_unstable();
    slots.dedup();
    slots
}

fn g_tau(profile: &GuardProfile) -> Vec<StructuredContentGuardTau> {
    normalized_required_slots(profile)
        .into_iter()
        .map(|slot| StructuredContentGuardTau {
            slot,
            tau: profile.tau_for(&slot).unwrap_or(DEFAULT_TAU),
        })
        .collect()
}

fn artifact_bytes(value: &Value) -> Result<Vec<u8>, WardError> {
    serde_json::to_vec(value).map_err(codec_error)
}

fn ledger_payload(row: &StructuredContentGuardRow) -> Result<Vec<u8>, WardError> {
    let value = serde_json::to_vec(&json!({
        "ward_provenance": "structured_content_guard_v1",
        "content_id": row.content_id.to_string(),
        "guard_id": row.guard_id.to_string(),
        "agent_id": row.agent_id,
        "artifact_kind": row.artifact_kind,
        "status": row.decision.status_label(),
        "lowered_artifact_hash": row.lowered_artifact_blake3,
        "panel_version": row.panel_version,
        "high_stakes": row.high_stakes,
        "per_slot": row.decision.per_slot().iter().map(|slot| json!({
            "slot": slot.slot.get(),
            "cos": slot.cos,
            "tau": slot.tau,
            "pass": slot.pass,
        })).collect::<Vec<_>>(),
    }))
    .map_err(codec_error)?;
    RedactionPolicy::check_payload(&value).map_err(ward_runtime)?;
    Ok(value)
}

fn subject_hash(key: &[u8], row: &StructuredContentGuardRow) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(key);
    hasher.update(row.content_id.as_bytes());
    hasher.update(row.guard_id.as_uuid().as_bytes());
    hasher.update(row.lowered_artifact_blake3.as_bytes());
    hasher.update(row.decision.status_label().as_bytes());
    for slot in row.decision.per_slot() {
        hasher.update(&slot.slot.get().to_be_bytes());
        hasher.update(&slot.cos.to_bits().to_be_bytes());
        hasher.update(&slot.tau.to_bits().to_be_bytes());
        hasher.update(&[u8::from(slot.pass)]);
    }
    hasher.finalize().as_bytes().to_vec()
}

fn push_len_prefixed(key: &mut Vec<u8>, value: &[u8]) {
    key.extend_from_slice(&(value.len() as u32).to_be_bytes());
    key.extend_from_slice(value);
}

fn codec_error(error: serde_json::Error) -> WardError {
    WardError::StructuredGuardCodec {
        detail: format!("structured content guard JSON codec: {error}"),
    }
}

fn ward_runtime(error: calyx_core::CalyxError) -> WardError {
    WardError::Runtime {
        reason: format!("{}: {}", error.code, error.message),
    }
}
