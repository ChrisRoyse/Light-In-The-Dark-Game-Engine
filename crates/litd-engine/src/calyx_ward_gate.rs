//! Engine-side Ward grounding and envelope gate for Calyx-authored content.

use std::collections::BTreeSet;

use litd_hash::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    calyx_agent_runtime::EngineCalyxAgentActivation,
    calyx_content::{
        ENGINE_CALYX_CONTENT_READBACK_SCHEMA, EngineContentConstellationReadback, EngineContentKind,
    },
    calyx_persistence::{
        EngineCalyxDatabase, EngineCalyxDatabaseReadback, EngineCalyxPersistenceError,
        EngineCalyxRecord, EngineCalyxRecordKind,
    },
    math::Fixed,
    sim_order::SimOrderKind,
};

pub const ENGINE_CALYX_WARD_GATE_SCHEMA: &str = "litd.engine.calyx_ward_gate.v1";
pub const ENGINE_CALYX_WARD_GATE_READBACK_SCHEMA: &str = "litd.engine.calyx_ward_gate_readback.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineCalyxWardPolicy {
    pub policy_id: String,
    pub allowed_terms: Vec<String>,
    pub blocked_terms: Vec<String>,
    pub min_grounding_refs: usize,
    pub min_matched_terms: usize,
    pub max_move_units_per_tick: u32,
    pub allow_teleport: bool,
    pub max_scale_milli: u32,
    pub max_emissive_milli: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineCalyxWardSubjectKind {
    Content,
    AgentActivation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineCalyxWardSubject {
    pub subject_id: String,
    pub kind: EngineCalyxWardSubjectKind,
    pub content_kind: Option<EngineContentKind>,
    pub text: String,
    pub grounding_refs: Vec<String>,
    pub provenance_refs: Vec<String>,
    pub movement_units_per_tick: u32,
    pub teleport_requested: bool,
    pub scale_milli: u32,
    pub emissive_milli: u32,
    pub source_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineCalyxWardVerdict {
    pub subject_id: String,
    pub kind: EngineCalyxWardSubjectKind,
    pub admitted: bool,
    pub lowering_allowed: bool,
    pub code: String,
    pub reasons: Vec<String>,
    pub matched_terms: Vec<String>,
    pub blocked_terms: Vec<String>,
    pub grounding_refs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineCalyxWardGateReadback {
    pub schema: String,
    pub gate_id: String,
    pub policy: EngineCalyxWardPolicy,
    pub subject_count: usize,
    pub admitted_count: usize,
    pub refused_count: usize,
    pub fail_closed: bool,
    pub verdicts: Vec<EngineCalyxWardVerdict>,
    pub gate_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineCalyxWardGateStoredReadback {
    pub schema: String,
    pub database: EngineCalyxDatabaseReadback,
    pub gate: EngineCalyxWardGateReadback,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EngineCalyxWardGateError {
    #[error("engine Calyx Ward field {field} is invalid: {reason}")]
    InvalidInput { field: String, reason: String },
    #[error("engine Calyx Ward persistence failed: {0}")]
    Persistence(#[from] EngineCalyxPersistenceError),
    #[error("engine Calyx Ward codec failed: {0}")]
    Codec(String),
}

pub fn ward_subject_from_content(
    readback: &EngineContentConstellationReadback,
) -> Result<EngineCalyxWardSubject, EngineCalyxWardGateError> {
    if readback.schema != ENGINE_CALYX_CONTENT_READBACK_SCHEMA {
        return invalid(
            "readback.schema",
            format!("expected {ENGINE_CALYX_CONTENT_READBACK_SCHEMA}"),
        );
    }
    if readback.input_sha256.trim().is_empty() || readback.source_path.trim().is_empty() {
        return invalid("readback.provenance", "content provenance must be intact");
    }
    let mut text = format!(
        "{} {} {}",
        readback.kind.as_str(),
        readback.id,
        readback.display_name
    );
    append_json_text(&readback.payload, &mut text);
    let mut grounding_refs = vec![
        readback.source_path.clone(),
        readback.database.sha256.clone(),
    ];
    grounding_refs.extend(
        readback
            .constellation
            .anchors
            .iter()
            .map(|anchor| anchor.source.clone()),
    );
    Ok(EngineCalyxWardSubject {
        subject_id: format!("content/{}", readback.id),
        kind: EngineCalyxWardSubjectKind::Content,
        content_kind: Some(readback.kind),
        text,
        grounding_refs: normalize_refs(grounding_refs)?,
        provenance_refs: vec![format!("calyx://content/{}", readback.cx_id)],
        movement_units_per_tick: 0,
        teleport_requested: false,
        scale_milli: 1000,
        emissive_milli: 0,
        source_fingerprint: readback.input_sha256.clone(),
    })
}

pub fn ward_subject_from_agent_activation(
    activation: &EngineCalyxAgentActivation,
) -> Result<EngineCalyxWardSubject, EngineCalyxWardGateError> {
    let movement_units_per_tick = movement_units(&activation.lowered_order.kind)?;
    Ok(EngineCalyxWardSubject {
        subject_id: format!("agent_activation/{}", activation.activation_id),
        kind: EngineCalyxWardSubjectKind::AgentActivation,
        content_kind: Some(EngineContentKind::Agent),
        text: activation.prompt.clone(),
        grounding_refs: normalize_refs(activation.provenance_refs.clone())?,
        provenance_refs: activation.provenance_refs.clone(),
        movement_units_per_tick,
        teleport_requested: false,
        scale_milli: 1000,
        emissive_milli: 0,
        source_fingerprint: activation.order_fingerprint.to_string(),
    })
}

pub fn evaluate_calyx_ward_gate(
    gate_id: impl Into<String>,
    policy: EngineCalyxWardPolicy,
    subjects: &[EngineCalyxWardSubject],
) -> Result<EngineCalyxWardGateReadback, EngineCalyxWardGateError> {
    let gate_id = gate_id.into();
    validate_policy(&policy)?;
    if gate_id.trim().is_empty() {
        return invalid("gate_id", "gate id must be non-empty");
    }
    if subjects.is_empty() {
        return invalid("subjects", "Ward gate requires at least one subject");
    }
    let mut verdicts = subjects
        .iter()
        .map(|subject| evaluate_subject(&policy, subject))
        .collect::<Result<Vec<_>, _>>()?;
    verdicts.sort_by(|left, right| left.subject_id.cmp(&right.subject_id));
    let admitted_count = verdicts.iter().filter(|verdict| verdict.admitted).count();
    let refused_count = verdicts.len().saturating_sub(admitted_count);
    let mut readback = EngineCalyxWardGateReadback {
        schema: ENGINE_CALYX_WARD_GATE_SCHEMA.to_string(),
        gate_id,
        policy,
        subject_count: subjects.len(),
        admitted_count,
        refused_count,
        fail_closed: refused_count > 0,
        verdicts,
        gate_fingerprint: String::new(),
    };
    readback.gate_fingerprint = gate_fingerprint(&readback)?;
    validate_gate_readback(&readback)?;
    Ok(readback)
}

pub fn store_calyx_ward_gate(
    database: &EngineCalyxDatabase,
    gate: &EngineCalyxWardGateReadback,
) -> Result<EngineCalyxWardGateStoredReadback, EngineCalyxWardGateError> {
    validate_gate_readback(gate)?;
    let record = EngineCalyxRecord::new(
        EngineCalyxRecordKind::WardGateLedger,
        gate.gate_id.clone(),
        serde_json::to_value(gate).map_err(codec_failed)?,
        json!({
            "source_schema": ENGINE_CALYX_WARD_GATE_SCHEMA,
            "gate_id": gate.gate_id,
            "gate_fingerprint": gate.gate_fingerprint,
            "admitted_count": gate.admitted_count,
            "refused_count": gate.refused_count
        }),
    );
    parse_stored_gate(database.put_record(&record)?)
}

pub fn read_calyx_ward_gate(
    database: &EngineCalyxDatabase,
    gate_id: &str,
) -> Result<EngineCalyxWardGateStoredReadback, EngineCalyxWardGateError> {
    if gate_id.trim().is_empty() {
        return invalid("gate_id", "gate id must be non-empty");
    }
    parse_stored_gate(database.get_record(EngineCalyxRecordKind::WardGateLedger, gate_id)?)
}

pub fn validate_gate_readback(
    gate: &EngineCalyxWardGateReadback,
) -> Result<(), EngineCalyxWardGateError> {
    if gate.schema != ENGINE_CALYX_WARD_GATE_SCHEMA {
        return invalid(
            "schema",
            format!("expected {ENGINE_CALYX_WARD_GATE_SCHEMA}"),
        );
    }
    if gate.subject_count != gate.verdicts.len()
        || gate.admitted_count + gate.refused_count != gate.subject_count
    {
        return invalid("counts", "gate counts must match verdicts");
    }
    if gate
        .verdicts
        .iter()
        .any(|verdict| verdict.admitted != verdict.lowering_allowed)
    {
        return invalid(
            "verdict.lowering_allowed",
            "only admitted content may lower",
        );
    }
    if gate.gate_fingerprint != gate_fingerprint(gate)? {
        return invalid("gate_fingerprint", "gate fingerprint mismatch");
    }
    Ok(())
}

fn evaluate_subject(
    policy: &EngineCalyxWardPolicy,
    subject: &EngineCalyxWardSubject,
) -> Result<EngineCalyxWardVerdict, EngineCalyxWardGateError> {
    validate_subject(subject)?;
    let terms = token_set(&subject.text);
    let allowed = normalize_refs(policy.allowed_terms.clone())?
        .into_iter()
        .collect::<BTreeSet<_>>();
    let blocked_policy = normalize_refs(policy.blocked_terms.clone())?
        .into_iter()
        .collect::<BTreeSet<_>>();
    let matched_terms = terms.intersection(&allowed).cloned().collect::<Vec<_>>();
    let blocked_terms = terms
        .intersection(&blocked_policy)
        .cloned()
        .collect::<Vec<_>>();
    let mut reasons = Vec::new();
    if !blocked_terms.is_empty() {
        reasons.push("out-of-domain blocked terms present".to_string());
    }
    if subject.grounding_refs.len() < policy.min_grounding_refs {
        reasons.push("insufficient grounding refs".to_string());
    }
    if matched_terms.len() < policy.min_matched_terms {
        reasons.push("insufficient matched grounded terms".to_string());
    }
    if subject.teleport_requested && !policy.allow_teleport {
        reasons.push("teleport is outside Ward movement envelope".to_string());
    }
    if subject.movement_units_per_tick > policy.max_move_units_per_tick {
        reasons.push("movement exceeds Ward envelope".to_string());
    }
    if subject.scale_milli > policy.max_scale_milli
        || subject.emissive_milli > policy.max_emissive_milli
    {
        reasons.push("visual envelope exceeded".to_string());
    }
    let admitted = reasons.is_empty();
    let code = if admitted {
        "LITD-WARD-ADMITTED"
    } else if !blocked_terms.is_empty() {
        "LITD-WARD-REFUSED-OOD"
    } else if subject.movement_units_per_tick > policy.max_move_units_per_tick
        || (subject.teleport_requested && !policy.allow_teleport)
        || subject.scale_milli > policy.max_scale_milli
        || subject.emissive_milli > policy.max_emissive_milli
    {
        "LITD-WARD-REFUSED-ENVELOPE"
    } else {
        "LITD-WARD-REFUSED-UNGROUNDED"
    };
    Ok(EngineCalyxWardVerdict {
        subject_id: subject.subject_id.clone(),
        kind: subject.kind,
        admitted,
        lowering_allowed: admitted,
        code: code.to_string(),
        reasons,
        matched_terms,
        blocked_terms,
        grounding_refs: subject.grounding_refs.clone(),
    })
}

fn validate_policy(policy: &EngineCalyxWardPolicy) -> Result<(), EngineCalyxWardGateError> {
    if policy.policy_id.trim().is_empty()
        || policy.allowed_terms.is_empty()
        || policy.min_grounding_refs == 0
        || policy.min_matched_terms == 0
        || policy.max_move_units_per_tick == 0
        || policy.max_scale_milli == 0
    {
        return invalid(
            "policy",
            "policy id, terms, thresholds, and envelopes are required",
        );
    }
    normalize_refs(policy.allowed_terms.clone())?;
    normalize_refs(policy.blocked_terms.clone())?;
    Ok(())
}

fn validate_subject(subject: &EngineCalyxWardSubject) -> Result<(), EngineCalyxWardGateError> {
    if subject.subject_id.trim().is_empty()
        || subject.text.trim().is_empty()
        || subject.source_fingerprint.trim().is_empty()
    {
        return invalid(
            "subject",
            "subject id, text, and source fingerprint are required",
        );
    }
    if subject
        .grounding_refs
        .iter()
        .any(|item| item.trim().is_empty())
    {
        return invalid("subject.grounding_refs", "grounding refs must be non-empty");
    }
    Ok(())
}

fn movement_units(kind: &SimOrderKind) -> Result<u32, EngineCalyxWardGateError> {
    match kind {
        SimOrderKind::SetVelocity(value)
        | SimOrderKind::SetAcceleration(value)
        | SimOrderKind::AddVelocity(value) => {
            let max_raw = [
                value.x.raw().unsigned_abs(),
                value.y.raw().unsigned_abs(),
                value.z.raw().unsigned_abs(),
            ]
            .into_iter()
            .max()
            .unwrap_or(0);
            Ok((max_raw / Fixed::ONE_RAW as u64) as u32)
        }
        SimOrderKind::ApplyAttack { .. } => Ok(0),
    }
}

fn gate_fingerprint(
    gate: &EngineCalyxWardGateReadback,
) -> Result<String, EngineCalyxWardGateError> {
    serde_json::to_vec(&json!({
        "schema": gate.schema,
        "gate_id": gate.gate_id,
        "policy": gate.policy,
        "subject_count": gate.subject_count,
        "verdicts": gate.verdicts,
    }))
    .map(|bytes| sha256_hex(&bytes))
    .map_err(codec_failed)
}

fn parse_stored_gate(
    database: EngineCalyxDatabaseReadback,
) -> Result<EngineCalyxWardGateStoredReadback, EngineCalyxWardGateError> {
    let gate = serde_json::from_value::<EngineCalyxWardGateReadback>(database.payload.clone())
        .map_err(codec_failed)?;
    validate_gate_readback(&gate)?;
    Ok(EngineCalyxWardGateStoredReadback {
        schema: ENGINE_CALYX_WARD_GATE_READBACK_SCHEMA.to_string(),
        database,
        gate,
    })
}

fn append_json_text(value: &Value, out: &mut String) {
    match value {
        Value::Null => {}
        Value::Bool(value) => out.push_str(if *value { " true" } else { " false" }),
        Value::Number(value) => out.push_str(&format!(" {value}")),
        Value::String(value) => out.push_str(&format!(" {value}")),
        Value::Array(values) => values.iter().for_each(|value| append_json_text(value, out)),
        Value::Object(values) => {
            for (key, value) in values {
                out.push_str(&format!(" {key}"));
                append_json_text(value, out);
            }
        }
    }
}

fn token_set(text: &str) -> BTreeSet<String> {
    text.split(|ch: char| !ch.is_ascii_alphanumeric())
        .map(|term| term.trim().to_ascii_lowercase())
        .filter(|term| term.len() >= 2)
        .collect()
}

fn normalize_refs(values: Vec<String>) -> Result<Vec<String>, EngineCalyxWardGateError> {
    let normalized = values
        .into_iter()
        .map(|item| item.trim().to_ascii_lowercase())
        .filter(|item| !item.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if normalized.is_empty() {
        return invalid("refs", "refs/terms must be non-empty");
    }
    Ok(normalized)
}

fn invalid<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineCalyxWardGateError> {
    Err(EngineCalyxWardGateError::InvalidInput {
        field: field.into(),
        reason: reason.into(),
    })
}

fn codec_failed(error: impl std::fmt::Display) -> EngineCalyxWardGateError {
    EngineCalyxWardGateError::Codec(error.to_string())
}
