//! Durable structured editor autofill rows for Oracle completion.

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, Constellation, CxId, LedgerRef, LensId, Panel, Seq, content_address};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    AnnealConfig, COMPLETION_LEDGER_TAG, CompletionLedger, CompletionLedgerPayload,
    CompletionRegion, CompletionResult, DomainId, OracleError, OracleSelfConsistency, SlotSet,
    SufficiencyAssay, VaultSufficiencyAssay, complete_with_assay_and_region,
};

pub const COMPLETION_AUTOFILL_KEY_PREFIX: &[u8] = b"oracle-completion-autofill/v1";
pub const COMPLETION_AUTOFILL_SCHEMA: &str = "calyx.oracle.completion_autofill.v1";

const ACTOR: &str = "calyx-oracle-completion-autofill";
const ISSUE: u64 = 1_408;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompletionAutofillRow {
    pub schema: String,
    pub issue: u64,
    pub domain: DomainId,
    pub cx_id: CxId,
    pub panel_version: u64,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub clamp: Vec<String>,
    pub free: Vec<String>,
    pub measured_count: usize,
    pub inferred_count: usize,
    pub provisional_count: usize,
    pub result: CompletionResult,
    pub lowered_artifact: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompletionAutofillRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub row: CompletionAutofillRow,
    pub value_digest_hex: String,
}

pub fn completion_autofill_key(
    domain: &DomainId,
    cx: &Constellation,
    panel: &Panel,
    clamp: &SlotSet,
    free: &SlotSet,
) -> Vec<u8> {
    let mut key = Vec::new();
    key.extend_from_slice(COMPLETION_AUTOFILL_KEY_PREFIX);
    push_len_prefixed(&mut key, domain.as_str().as_bytes());
    key.extend_from_slice(cx.cx_id.as_bytes());
    key.extend_from_slice(&panel.version.to_be_bytes());
    push_lens_set(&mut key, clamp);
    push_lens_set(&mut key, free);
    key
}

#[allow(clippy::too_many_arguments)]
pub fn materialize_completion_autofill<C, R>(
    vault: &AsterVault<C>,
    cx: &Constellation,
    panel: &Panel,
    domain: DomainId,
    clamp: SlotSet,
    free: SlotSet,
    region: &R,
    self_consistency: OracleSelfConsistency,
    anneal: &dyn AnnealConfig,
    clock: &dyn Clock,
) -> Result<CompletionAutofillRun, OracleError>
where
    C: Clock,
    R: CompletionRegion,
{
    let assay = VaultSufficiencyAssay::new(vault);
    materialize_completion_autofill_with_assay_and_region(
        vault,
        &assay,
        cx,
        panel,
        domain,
        clamp,
        free,
        region,
        self_consistency,
        anneal,
        clock,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn materialize_completion_autofill_with_assay_and_region<C, A, R>(
    vault: &AsterVault<C>,
    assay: &A,
    cx: &Constellation,
    panel: &Panel,
    domain: DomainId,
    clamp: SlotSet,
    free: SlotSet,
    region: &R,
    self_consistency: OracleSelfConsistency,
    anneal: &dyn AnnealConfig,
    clock: &dyn Clock,
) -> Result<CompletionAutofillRun, OracleError>
where
    C: Clock,
    A: SufficiencyAssay,
    R: CompletionRegion,
{
    let source_snapshot_seq = vault.latest_seq();
    let ledger = AsterAutofillCompletionLedger { vault };
    let result = complete_with_assay_and_region(
        assay,
        &ledger,
        cx,
        panel,
        domain.clone(),
        clamp.clone(),
        free.clone(),
        region,
        self_consistency,
        anneal,
        clock,
    )?;
    let key = completion_autofill_key(&domain, cx, panel, &clamp, &free);
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let row = CompletionAutofillRow {
        schema: COMPLETION_AUTOFILL_SCHEMA.to_string(),
        issue: ISSUE,
        domain: domain.clone(),
        cx_id: cx.cx_id,
        panel_version: panel.version as u64,
        source_snapshot_seq,
        written_at_seq: predicted_write_seq,
        clamp: sorted_lens_strings(&clamp),
        free: sorted_lens_strings(&free),
        measured_count: result.measured_slots().len(),
        inferred_count: result.inferred_slots().len(),
        provisional_count: result.provisional_slots().len(),
        lowered_artifact: lowered_artifact(&domain, cx, &result),
        result,
    };
    let value = serde_json::to_vec(&row).map_err(codec_error)?;
    let write_seq = vault
        .write_cf_batch_with_ledger_entry(
            [(ColumnFamily::Graph, key.clone(), value.clone())],
            EntryKind::Answer,
            SubjectId::Query(subject_hash(&key, &row)),
            ledger_payload(&row)?,
            ActorId::Service(ACTOR.to_string()),
        )
        .map_err(|_| OracleError::LedgerWriteFailure)?;
    vault.flush().map_err(|_| OracleError::LedgerWriteFailure)?;
    let readback = read_completion_autofill_at(vault, write_seq, &key)?.ok_or_else(|| {
        OracleError::ArtifactCodec {
            detail: "completion autofill row was absent after write".to_string(),
        }
    })?;
    if readback != row {
        return Err(OracleError::ArtifactCodec {
            detail: "completion autofill readback differed".to_string(),
        });
    }
    Ok(CompletionAutofillRun {
        key,
        source_snapshot_seq,
        write_seq,
        row,
        value_digest_hex: hex_bytes(&content_address([value.as_slice()])),
    })
}

pub fn read_completion_autofill_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<CompletionAutofillRow>, OracleError>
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

struct AsterAutofillCompletionLedger<'a, C>
where
    C: Clock,
{
    vault: &'a AsterVault<C>,
}

impl<C> CompletionLedger for AsterAutofillCompletionLedger<'_, C>
where
    C: Clock,
{
    fn append_completion(
        &self,
        payload: CompletionLedgerPayload,
    ) -> Result<LedgerRef, OracleError> {
        let subject = SubjectId::Query(completion_subject(&payload).to_vec());
        let bytes = serde_json::to_vec(&payload).map_err(|_| OracleError::LedgerWriteFailure)?;
        self.vault
            .append_ledger_entry(
                EntryKind::Answer,
                subject,
                bytes,
                ActorId::Service(ACTOR.to_string()),
            )
            .map_err(|_| OracleError::LedgerWriteFailure)
    }
}

fn lowered_artifact(domain: &DomainId, cx: &Constellation, result: &CompletionResult) -> Value {
    json!({
        "kind": "structured_completion_autofill",
        "domain": domain,
        "cx_id": cx.cx_id,
        "confidence": result.confidence,
        "converged": result.converged,
        "energy": result.energy,
        "filled_slots": result.filled_cx,
    })
}

fn ledger_payload(row: &CompletionAutofillRow) -> Result<Vec<u8>, OracleError> {
    let value = serde_json::to_vec(&json!({
        "mode": "completion_autofill",
        "domain": &row.domain,
        "cx_id": row.cx_id,
        "panel_version": row.panel_version,
        "measured": row.measured_count,
        "inferred": row.inferred_count,
        "provisional": row.provisional_count,
        "source_snapshot_seq": row.source_snapshot_seq,
        "written_at_seq": row.written_at_seq,
    }))
    .map_err(codec_error)?;
    RedactionPolicy::check_payload(&value).map_err(|_| OracleError::LedgerWriteFailure)?;
    Ok(value)
}

fn completion_subject(payload: &CompletionLedgerPayload) -> [u8; 16] {
    let mut slot_bytes = Vec::new();
    for lens in payload.clamp.iter().chain(payload.free.iter()) {
        slot_bytes.extend_from_slice(lens.as_bytes());
        slot_bytes.push(0);
    }
    content_address([
        COMPLETION_LEDGER_TAG.as_bytes(),
        payload.domain_id.as_bytes(),
        payload.cx_id.as_bytes(),
        slot_bytes.as_slice(),
    ])
}

fn subject_hash(key: &[u8], row: &CompletionAutofillRow) -> Vec<u8> {
    content_address([
        key,
        row.domain.as_str().as_bytes(),
        row.cx_id.as_bytes(),
        &row.panel_version.to_be_bytes(),
    ])
    .to_vec()
}

fn push_lens_set(key: &mut Vec<u8>, lenses: &SlotSet) {
    for lens in sorted_lenses(lenses) {
        key.extend_from_slice(lens.as_bytes());
    }
}

fn sorted_lens_strings(ids: &SlotSet) -> Vec<String> {
    sorted_lenses(ids)
        .into_iter()
        .map(|lens| lens.to_string())
        .collect()
}

fn sorted_lenses(ids: &SlotSet) -> Vec<LensId> {
    let mut sorted = ids.iter().copied().collect::<Vec<_>>();
    sorted.sort_unstable();
    sorted
}

fn push_len_prefixed(key: &mut Vec<u8>, value: &[u8]) {
    key.extend_from_slice(&(value.len() as u32).to_be_bytes());
    key.extend_from_slice(value);
}

fn oracle_runtime(error: calyx_core::CalyxError) -> OracleError {
    OracleError::ArtifactCodec {
        detail: format!("{}: {}", error.code, error.message),
    }
}

fn codec_error(error: serde_json::Error) -> OracleError {
    OracleError::ArtifactCodec {
        detail: format!("completion autofill JSON codec: {error}"),
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
