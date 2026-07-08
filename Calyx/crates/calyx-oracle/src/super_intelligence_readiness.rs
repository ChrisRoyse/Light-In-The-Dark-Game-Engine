//! Durable six-tier super-intelligence readiness gates per game domain.

use std::collections::BTreeSet;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, Panel, Seq, content_address};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::honesty_gate::SufficiencyAssay;
use crate::super_intel::{KernelRecallSource, OracleConsistencySource, ShortCircuit};
use crate::super_intel_full::{
    CalibrationSource, GoodhartDefenseSource, MistakeClosureSource, SuperIntelligenceRequest,
    measure_super_intelligence_tiers,
};
use crate::{DomainId, OracleError, SuperIntelReport, Tier};

pub const SUPER_INTELLIGENCE_READINESS_KEY_PREFIX: &[u8] =
    b"oracle-super-intelligence-readiness/v1";
pub const SUPER_INTELLIGENCE_READINESS_SCHEMA: &str =
    "calyx.oracle.super_intelligence_readiness.v1";

const ACTOR: &str = "calyx-oracle-super-intelligence-readiness";
const ISSUE: u64 = 1_412;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuperIntelligenceDomainPlan {
    pub domain: DomainId,
    pub panel_version: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SuperIntelligenceDomainReadiness {
    pub domain: DomainId,
    pub panel_version: u64,
    pub held_out_count: usize,
    pub tier_count: usize,
    pub passed_tiers: usize,
    pub failed_tiers: usize,
    pub overall_ready: bool,
    pub failing_tier: Option<Tier>,
    pub cheapest_fix: Option<String>,
    pub report: SuperIntelReport,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SuperIntelligenceReadinessRow {
    pub schema: String,
    pub issue: u64,
    pub gate_id: String,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub domain_count: usize,
    pub ready_domain_count: usize,
    pub blocked_domain_count: usize,
    pub overall_ready: bool,
    pub domains: Vec<SuperIntelligenceDomainReadiness>,
    pub lowered_artifact: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SuperIntelligenceReadinessRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub row: SuperIntelligenceReadinessRow,
    pub value_digest_hex: String,
}

pub struct SuperIntelligenceDomainRequest<'a, O, A, K, C, G, M> {
    pub oracle: &'a O,
    pub assay: &'a A,
    pub kernel: &'a K,
    pub calibration: &'a C,
    pub goodhart: &'a G,
    pub mistakes: &'a M,
    pub panel: &'a Panel,
    pub domain: DomainId,
    pub held_out: &'a crate::HeldOutSplit,
}

pub fn super_intelligence_readiness_key(
    gate_id: &str,
    domains: &[SuperIntelligenceDomainPlan],
) -> Result<Vec<u8>, OracleError> {
    validate_gate_id(gate_id)?;
    validate_domain_plans(domains)?;
    let mut key = Vec::new();
    key.extend_from_slice(SUPER_INTELLIGENCE_READINESS_KEY_PREFIX);
    push_len_prefixed(&mut key, gate_id.trim().as_bytes());
    for plan in domains {
        push_len_prefixed(&mut key, plan.domain.as_str().as_bytes());
        key.extend_from_slice(&plan.panel_version.to_be_bytes());
    }
    Ok(key)
}

pub fn materialize_super_intelligence_readiness<C, O, A, K, Cal, G, M>(
    vault: &AsterVault<C>,
    gate_id: &str,
    domains: &[SuperIntelligenceDomainRequest<'_, O, A, K, Cal, G, M>],
    clock: &dyn Clock,
    short_circuit: ShortCircuit,
) -> Result<SuperIntelligenceReadinessRun, OracleError>
where
    C: Clock,
    O: OracleConsistencySource,
    A: SufficiencyAssay,
    K: KernelRecallSource,
    Cal: CalibrationSource,
    G: GoodhartDefenseSource,
    M: MistakeClosureSource,
{
    validate_gate_id(gate_id)?;
    if domains.is_empty() {
        return Err(invalid_input(
            "readiness gate requires at least one game domain",
        ));
    }
    let plans = domains
        .iter()
        .map(|request| SuperIntelligenceDomainPlan {
            domain: request.domain.clone(),
            panel_version: request.panel.version as u64,
        })
        .collect::<Vec<_>>();
    validate_domain_plans(&plans)?;

    let source_snapshot_seq = vault.latest_seq();
    let mut readiness = Vec::with_capacity(domains.len());
    for request in domains {
        let report = measure_super_intelligence_tiers(SuperIntelligenceRequest {
            oracle: request.oracle,
            assay: request.assay,
            kernel: request.kernel,
            calibration: request.calibration,
            goodhart: request.goodhart,
            mistakes: request.mistakes,
            panel: request.panel,
            domain: request.domain.clone(),
            held_out: request.held_out,
            clock,
            short_circuit,
        })?;
        readiness.push(domain_readiness(request, report));
    }

    let key = super_intelligence_readiness_key(gate_id, &plans)?;
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let row = readiness_row(gate_id, source_snapshot_seq, predicted_write_seq, readiness);
    let value = serde_json::to_vec(&row).map_err(codec_error)?;
    let write_seq = vault
        .write_cf_batch_with_ledger_entry(
            [(ColumnFamily::Graph, key.clone(), value.clone())],
            EntryKind::Assay,
            SubjectId::Query(subject_hash(&key, &row)),
            ledger_payload(&row, clock)?,
            ActorId::Service(ACTOR.to_string()),
        )
        .map_err(|_| OracleError::LedgerWriteFailure)?;
    vault.flush().map_err(|_| OracleError::LedgerWriteFailure)?;
    let readback =
        read_super_intelligence_readiness_at(vault, write_seq, &key)?.ok_or_else(|| {
            OracleError::ArtifactCodec {
                detail: "super-intelligence readiness row was absent after write".to_string(),
            }
        })?;
    if readback != row {
        return Err(OracleError::ArtifactCodec {
            detail: "super-intelligence readiness readback differed".to_string(),
        });
    }
    Ok(SuperIntelligenceReadinessRun {
        key,
        source_snapshot_seq,
        write_seq,
        row,
        value_digest_hex: hex_bytes(&content_address([value.as_slice()])),
    })
}

pub fn read_super_intelligence_readiness_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<SuperIntelligenceReadinessRow>, OracleError>
where
    C: Clock,
{
    let Some(bytes) = vault
        .read_cf_at(snapshot, ColumnFamily::Graph, key)
        .map_err(oracle_runtime)?
    else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(codec_error)
}

fn domain_readiness<O, A, K, C, G, M>(
    request: &SuperIntelligenceDomainRequest<'_, O, A, K, C, G, M>,
    report: SuperIntelReport,
) -> SuperIntelligenceDomainReadiness {
    SuperIntelligenceDomainReadiness {
        domain: request.domain.clone(),
        panel_version: request.panel.version as u64,
        held_out_count: request.held_out.held_out_count(),
        tier_count: report.tiers.len(),
        passed_tiers: report.passed_count(),
        failed_tiers: report.failed_count(),
        overall_ready: report.overall,
        failing_tier: report.failing_tier,
        cheapest_fix: report.cheapest_fix.clone(),
        report,
    }
}

fn readiness_row(
    gate_id: &str,
    source_snapshot_seq: Seq,
    written_at_seq: Seq,
    domains: Vec<SuperIntelligenceDomainReadiness>,
) -> SuperIntelligenceReadinessRow {
    let ready_domain_count = domains.iter().filter(|domain| domain.overall_ready).count();
    let blocked_domain_count = domains.len().saturating_sub(ready_domain_count);
    let overall_ready = !domains.is_empty() && blocked_domain_count == 0;
    SuperIntelligenceReadinessRow {
        schema: SUPER_INTELLIGENCE_READINESS_SCHEMA.to_string(),
        issue: ISSUE,
        gate_id: gate_id.trim().to_string(),
        source_snapshot_seq,
        written_at_seq,
        domain_count: domains.len(),
        ready_domain_count,
        blocked_domain_count,
        overall_ready,
        lowered_artifact: lowered_artifact(overall_ready, &domains),
        domains,
    }
}

fn lowered_artifact(overall_ready: bool, domains: &[SuperIntelligenceDomainReadiness]) -> Value {
    json!({
        "kind": "super_intelligence_readiness_gate",
        "overall_ready": overall_ready,
        "domains": domains.iter().map(|domain| {
            json!({
                "domain": domain.domain,
                "ready": domain.overall_ready,
                "failing_tier": domain.failing_tier,
                "passed_tiers": domain.passed_tiers,
                "failed_tiers": domain.failed_tiers,
            })
        }).collect::<Vec<_>>(),
    })
}

fn ledger_payload(
    row: &SuperIntelligenceReadinessRow,
    clock: &dyn Clock,
) -> Result<Vec<u8>, OracleError> {
    let value = serde_json::to_vec(&json!({
        "mode": "super_intelligence_readiness",
        "gate_id": row.gate_id,
        "domain_count": row.domain_count,
        "ready_domains": row.ready_domain_count,
        "blocked_domains": row.blocked_domain_count,
        "overall_ready": row.overall_ready,
        "source_snapshot_seq": row.source_snapshot_seq,
        "written_at_seq": row.written_at_seq,
        "domains": row.domains.iter().map(|domain| {
            json!({
                "domain": domain.domain,
                "ready": domain.overall_ready,
                "failing_tier": domain.failing_tier,
            })
        }).collect::<Vec<_>>(),
        "ts": clock.now(),
    }))
    .map_err(codec_error)?;
    RedactionPolicy::check_payload(&value).map_err(|_| OracleError::LedgerWriteFailure)?;
    Ok(value)
}

fn subject_hash(key: &[u8], row: &SuperIntelligenceReadinessRow) -> Vec<u8> {
    let mut domain_bytes = Vec::new();
    for domain in &row.domains {
        domain_bytes.extend_from_slice(domain.domain.as_str().as_bytes());
        domain_bytes.extend_from_slice(&domain.panel_version.to_be_bytes());
        domain_bytes.push(u8::from(domain.overall_ready));
    }
    content_address([
        key,
        row.gate_id.as_bytes(),
        domain_bytes.as_slice(),
        &row.written_at_seq.to_be_bytes(),
    ])
    .to_vec()
}

fn validate_domain_plans(domains: &[SuperIntelligenceDomainPlan]) -> Result<(), OracleError> {
    if domains.is_empty() {
        return Err(invalid_input(
            "readiness key requires at least one game domain",
        ));
    }
    let mut seen = BTreeSet::new();
    for plan in domains {
        let domain = plan.domain.as_str().trim();
        if domain.is_empty() {
            return Err(invalid_input("game domain id cannot be empty"));
        }
        if !seen.insert(domain.to_string()) {
            return Err(invalid_input(format!("duplicate game domain id: {domain}")));
        }
    }
    Ok(())
}

fn validate_gate_id(gate_id: &str) -> Result<(), OracleError> {
    if gate_id.trim().is_empty() {
        return Err(invalid_input("readiness gate id cannot be empty"));
    }
    Ok(())
}

fn invalid_input(detail: impl Into<String>) -> OracleError {
    OracleError::ReadinessInvalidInput {
        detail: detail.into(),
    }
}

fn oracle_runtime(error: calyx_core::CalyxError) -> OracleError {
    OracleError::ArtifactCodec {
        detail: format!("{}: {}", error.code, error.message),
    }
}

fn codec_error(error: serde_json::Error) -> OracleError {
    OracleError::ArtifactCodec {
        detail: format!("super-intelligence readiness JSON codec: {error}"),
    }
}

fn push_len_prefixed(key: &mut Vec<u8>, value: &[u8]) {
    key.extend_from_slice(&(value.len() as u32).to_be_bytes());
    key.extend_from_slice(value);
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
