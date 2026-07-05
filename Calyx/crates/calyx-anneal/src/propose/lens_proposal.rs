use calyx_assay::PanelResourceBudget;
use calyx_aster::cf::{ColumnFamily, full_content_hash};
use calyx_aster::vault::AsterVault;
use calyx_core::{CalyxError, Clock, LensId, Result, Seq};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use calyx_registry::SwapController;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    AnnealLedgerAction, AnnealLedgerEntry, ChangeId, MetricSnapshot, encode_anneal_ledger_payload,
};

use super::{
    AnchorId, AssayAttribution, CALYX_ASSAY_INVALID_METRIC, CandidateLens,
    DEFAULT_DEFICIT_THRESHOLD_BITS, DeficitLocalizer, DeficitMap, LensHotAdder, LensProfiler,
    PairNMI, ProposalOutcome, ProposalSubstrate, ProposalTerminalState, ProposeLens,
    ProposeLensRequest, describe, describe_gate_outcome, has_deficit,
};

pub const ANNEAL_LENS_PROPOSAL_TAG: &str = "anneal_lens_proposal_v1";
pub const ANNEAL_LENS_PROPOSAL_SCHEMA: &str = "calyx.anneal.lens_proposal.v1";
pub const ANNEAL_LENS_PROPOSAL_KEY_PREFIX: &[u8] = b"lens/v1/";
pub const CALYX_ANNEAL_LENS_PROPOSAL_INVALID_RECORD: &str =
    "CALYX_ANNEAL_LENS_PROPOSAL_INVALID_RECORD";
pub const CALYX_ANNEAL_LENS_PROPOSAL_NO_DEFICIT: &str = "CALYX_ANNEAL_LENS_PROPOSAL_NO_DEFICIT";

const ISSUE: u64 = 1_410;
const ACTOR: &str = "calyx-anneal-autonomous-propose-lens";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutonomousLensProposalRecord {
    pub schema: String,
    pub issue: u64,
    pub proposal_id: String,
    pub anchor_id: AnchorId,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub deficit: DeficitMap,
    pub outcome: ProposalOutcome,
    pub lowered_artifact: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutonomousLensProposalRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub record: AutonomousLensProposalRecord,
    pub value_digest_hex: String,
}

pub struct AutonomousProposeLensRequest<'a> {
    pub anchor: &'a AnchorId,
    pub controller: &'a mut SwapController,
    pub substrate: &'a mut dyn ProposalSubstrate,
    pub assay: &'a dyn AssayAttribution,
    pub hot_add: &'a mut dyn LensHotAdder,
    pub profiler: &'a dyn LensProfiler,
    pub nmi: &'a dyn PairNMI,
    pub corpus: &'a [calyx_core::Constellation],
    pub resource_budget: Option<PanelResourceBudget>,
}

pub fn materialize_autonomous_lens_proposal<C>(
    vault: &AsterVault<C>,
    request: AutonomousProposeLensRequest<'_>,
    clock: &dyn Clock,
) -> Result<AutonomousLensProposalRun>
where
    C: Clock,
{
    let source_snapshot_seq = vault.latest_seq();
    let panel_lenses = panel_lens_ids(request.controller.panel());
    let deficit =
        DeficitLocalizer::new(clock).localize(request.assay, request.anchor, &panel_lenses)?;
    if !has_deficit(&deficit, DEFAULT_DEFICIT_THRESHOLD_BITS) {
        return Err(no_deficit(request.anchor, &deficit));
    }

    let mut engine = ProposeLens::new(clock);
    if let Some(budget) = request.resource_budget {
        engine = engine.with_resource_budget(budget);
    }
    let outcome = engine.propose_lens(ProposeLensRequest {
        anchor: request.anchor,
        controller: request.controller,
        substrate: request.substrate,
        assay: request.assay,
        hot_add: request.hot_add,
        profiler: request.profiler,
        nmi: request.nmi,
        corpus: request.corpus,
    })?;
    validate_outcome(&outcome)?;

    let proposal_hash = proposal_hash(request.anchor, &deficit, &outcome)?;
    let proposal_id = hex_prefix(&proposal_hash, 16);
    let key = autonomous_lens_proposal_key(clock.now(), &proposal_id);
    let written_at_seq = vault.latest_seq().saturating_add(1);
    let record = AutonomousLensProposalRecord {
        schema: ANNEAL_LENS_PROPOSAL_SCHEMA.to_string(),
        issue: ISSUE,
        proposal_id,
        anchor_id: request.anchor.clone(),
        source_snapshot_seq,
        written_at_seq,
        lowered_artifact: lowered_artifact(&deficit, &outcome),
        deficit,
        outcome,
    };
    let value = encode_autonomous_lens_proposal(&record)?;
    let record = decode_autonomous_lens_proposal(&value)?;
    let value = encode_autonomous_lens_proposal(&record)?;
    let payload = ledger_payload(&key, &record, clock)?;
    RedactionPolicy::check_payload(&payload)?;
    let write_seq = vault.write_cf_batch_with_ledger_entry(
        [(ColumnFamily::AnnealOperators, key.clone(), value.clone())],
        EntryKind::Anneal,
        SubjectId::Kernel(subject_hash(&key, &record).to_vec()),
        payload,
        ActorId::Service(ACTOR.to_string()),
    )?;
    vault.flush()?;
    let readback = read_autonomous_lens_proposal_at(vault, write_seq, &key)?.ok_or_else(|| {
        invalid_record("autonomous lens proposal row was absent after durable write")
    })?;
    if readback != record {
        return Err(invalid_record(format!(
            "autonomous lens proposal row readback differed from computed record: {}",
            readback_diff(&record, &readback)
        )));
    }
    Ok(AutonomousLensProposalRun {
        key,
        source_snapshot_seq,
        write_seq,
        record,
        value_digest_hex: hex32(&full_content_hash([value.as_slice()])),
    })
}

pub fn autonomous_lens_proposal_key(ts: u64, proposal_id: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(ANNEAL_LENS_PROPOSAL_KEY_PREFIX.len() + 8 + proposal_id.len());
    key.extend_from_slice(ANNEAL_LENS_PROPOSAL_KEY_PREFIX);
    key.extend_from_slice(&ts.to_be_bytes());
    key.extend_from_slice(proposal_id.as_bytes());
    key
}

pub fn read_autonomous_lens_proposal_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<AutonomousLensProposalRecord>>
where
    C: Clock,
{
    let Some(bytes) = vault.read_cf_at(snapshot, ColumnFamily::AnnealOperators, key)? else {
        return Ok(None);
    };
    decode_autonomous_lens_proposal(&bytes).map(Some)
}

pub fn encode_autonomous_lens_proposal(record: &AutonomousLensProposalRecord) -> Result<Vec<u8>> {
    validate_record(record)?;
    serde_json::to_vec_pretty(&json!({
        "tag": ANNEAL_LENS_PROPOSAL_TAG,
        "type": "add_lens",
        "name": proposal_name(&record.outcome),
        "rationale": proposal_rationale(&record.outcome),
        "record": record,
    }))
    .map_err(|error| invalid_record(format!("encode autonomous lens proposal row: {error}")))
}

pub fn decode_autonomous_lens_proposal(bytes: &[u8]) -> Result<AutonomousLensProposalRecord> {
    let row: Value = serde_json::from_slice(bytes)
        .map_err(|error| invalid_record(format!("decode autonomous lens proposal row: {error}")))?;
    match row.get("tag").and_then(Value::as_str) {
        Some(ANNEAL_LENS_PROPOSAL_TAG) => {}
        Some(other) => {
            return Err(invalid_record(format!(
                "unexpected lens proposal tag {other}"
            )));
        }
        None => return Err(invalid_record("autonomous lens proposal row missing tag")),
    }
    let record = serde_json::from_value::<AutonomousLensProposalRecord>(
        row.get("record")
            .ok_or_else(|| invalid_record("autonomous lens proposal row missing record"))?
            .clone(),
    )
    .map_err(|error| invalid_record(format!("decode autonomous lens proposal record: {error}")))?;
    validate_record(&record)?;
    Ok(record)
}

pub fn decode_autonomous_lens_proposal_rows(
    rows: Vec<(Vec<u8>, Vec<u8>)>,
) -> Result<Vec<AutonomousLensProposalRun>> {
    let mut out = Vec::new();
    for (key, value) in rows {
        if !key.starts_with(ANNEAL_LENS_PROPOSAL_KEY_PREFIX) {
            continue;
        }
        let record = decode_autonomous_lens_proposal(&value)?;
        out.push(AutonomousLensProposalRun {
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

fn ledger_payload(
    key: &[u8],
    record: &AutonomousLensProposalRecord,
    clock: &dyn Clock,
) -> Result<Vec<u8>> {
    let hash = proposal_hash(&record.anchor_id, &record.deficit, &record.outcome)?;
    let entry = AnnealLedgerEntry {
        action: AnnealLedgerAction::Propose,
        change_id: record
            .outcome
            .change_id
            .unwrap_or_else(|| ChangeId(change_id_from_hash(&hash))),
        artifact_id: format!("lens-proposal-{}", record.proposal_id),
        prior_ptr_hash: full_content_hash([b"autonomous-lens-proposal-prior".as_slice(), &hash]),
        candidate_ptr_hash: hash,
        metrics: MetricSnapshot::empty(clock.now()),
        ts: clock.now(),
        description: format!(
            "autonomous_propose_lens anchor={} state={} admitted={} deficit_bits={:.6}",
            record.anchor_id,
            terminal_label(&record.outcome.terminal_state),
            record.outcome.admitted,
            record.deficit.total_bits_deficit
        ),
        fault: None,
        proposal: None,
        details: Some(json!({
            "mode": "autonomous_propose_lens",
            "schema": ANNEAL_LENS_PROPOSAL_SCHEMA,
            "issue": ISSUE,
            "proposal_id": record.proposal_id,
            "row_key_blake3_16": hex_prefix(&full_content_hash([key]), 16),
            "anchor_id": record.anchor_id,
            "terminal_state": terminal_label(&record.outcome.terminal_state),
            "admitted": record.outcome.admitted,
            "candidate": proposal_name(&record.outcome),
            "source_snapshot_seq": record.source_snapshot_seq,
            "written_at_seq": record.written_at_seq,
        })),
        prev_hash: None,
    };
    encode_anneal_ledger_payload(&entry)
}

fn lowered_artifact(deficit: &DeficitMap, outcome: &ProposalOutcome) -> Value {
    json!({
        "kind": "autonomous_lens_proposal",
        "deficit_total_bits": deficit.total_bits_deficit,
        "top_gap": deficit.top_gaps.first(),
        "candidate": outcome.candidate,
        "candidate_description": proposal_rationale(outcome),
        "gate_outcome": outcome.gate_outcome,
        "terminal_state": terminal_label(&outcome.terminal_state),
        "admitted": outcome.admitted,
        "sufficiency_before": outcome.sufficiency_before,
        "sufficiency_after": outcome.sufficiency_after,
        "hot_add": outcome.hot_add,
    })
}

fn validate_record(record: &AutonomousLensProposalRecord) -> Result<()> {
    if record.schema != ANNEAL_LENS_PROPOSAL_SCHEMA {
        return Err(invalid_record("autonomous lens proposal schema mismatch"));
    }
    if record.issue != ISSUE {
        return Err(invalid_record("autonomous lens proposal issue mismatch"));
    }
    if record.proposal_id.trim().is_empty() {
        return Err(invalid_record(
            "autonomous lens proposal_id must not be empty",
        ));
    }
    validate_deficit(&record.deficit)?;
    validate_outcome(&record.outcome)
}

fn readback_diff(
    expected: &AutonomousLensProposalRecord,
    actual: &AutonomousLensProposalRecord,
) -> String {
    format!(
        "schema={} issue={} proposal_id={} anchor={} source_seq={} written_seq={} deficit_equal={} outcome_equal={} lowered_equal={} candidate={} gate={} suff_before={} suff_after={} admitted={} change_id={} hot_add={} terminal={}",
        expected.schema == actual.schema,
        expected.issue == actual.issue,
        expected.proposal_id == actual.proposal_id,
        expected.anchor_id == actual.anchor_id,
        expected.source_snapshot_seq == actual.source_snapshot_seq,
        expected.written_at_seq == actual.written_at_seq,
        expected.deficit == actual.deficit,
        expected.outcome == actual.outcome,
        expected.lowered_artifact == actual.lowered_artifact,
        expected.outcome.candidate == actual.outcome.candidate,
        expected.outcome.gate_outcome == actual.outcome.gate_outcome,
        expected.outcome.sufficiency_before == actual.outcome.sufficiency_before,
        expected.outcome.sufficiency_after == actual.outcome.sufficiency_after,
        expected.outcome.admitted == actual.outcome.admitted,
        expected.outcome.change_id == actual.outcome.change_id,
        expected.outcome.hot_add == actual.outcome.hot_add,
        expected.outcome.terminal_state == actual.outcome.terminal_state
    )
}

fn validate_deficit(deficit: &DeficitMap) -> Result<()> {
    validate_metric("deficit.total_bits_deficit", deficit.total_bits_deficit)?;
    for gap in &deficit.top_gaps {
        validate_metric("deficit.entropy_h", gap.entropy_h)?;
        validate_metric("deficit.mutual_info_i", gap.mutual_info_i)?;
        validate_metric("deficit.gap", gap.gap)?;
        if gap.mutual_info_i > gap.entropy_h + 1e-12 {
            return Err(invalid_record(format!(
                "deficit anchor '{}' violates DPI: I={} > H={}",
                gap.anchor_class, gap.mutual_info_i, gap.entropy_h
            )));
        }
    }
    Ok(())
}

fn validate_outcome(outcome: &ProposalOutcome) -> Result<()> {
    validate_metric("outcome.sufficiency_before", outcome.sufficiency_before)?;
    if let Some(after) = outcome.sufficiency_after {
        validate_metric("outcome.sufficiency_after", after)?;
    }
    if matches!(outcome.terminal_state, ProposalTerminalState::NoDeficit) {
        return Err(no_deficit_state());
    }
    Ok(())
}

fn validate_metric(name: &'static str, value: f64) -> Result<()> {
    if !value.is_finite() || value < -1e-12 {
        return Err(CalyxError {
            code: CALYX_ASSAY_INVALID_METRIC,
            message: format!("{name} must be finite and non-negative, got {value}"),
            remediation: "re-measure sufficiency before persisting autonomous lens proposal",
        });
    }
    Ok(())
}

fn panel_lens_ids(panel: &calyx_core::Panel) -> Vec<LensId> {
    panel
        .slots
        .iter()
        .filter(|slot| slot.state != calyx_core::SlotState::Retired)
        .map(|slot| slot.lens_id)
        .collect()
}

fn proposal_hash(
    anchor: &AnchorId,
    deficit: &DeficitMap,
    outcome: &ProposalOutcome,
) -> Result<[u8; 32]> {
    let bytes = serde_json::to_vec(&(anchor, deficit, outcome))
        .map_err(|error| invalid_record(format!("hash autonomous lens proposal: {error}")))?;
    Ok(full_content_hash([
        b"autonomous-lens-proposal-v1".as_slice(),
        bytes.as_slice(),
    ]))
}

fn subject_hash(key: &[u8], record: &AutonomousLensProposalRecord) -> [u8; 32] {
    full_content_hash([
        key,
        record.anchor_id.as_str().as_bytes(),
        record.proposal_id.as_bytes(),
    ])
}

fn proposal_name(outcome: &ProposalOutcome) -> String {
    match &outcome.candidate {
        Some(CandidateLens::Algorithmic { kind, .. }) => format!("algorithmic::{kind:?}"),
        Some(CandidateLens::Commission { spec }) => format!("commission::{}", spec.axis),
        None => "none".to_string(),
    }
}

fn proposal_rationale(outcome: &ProposalOutcome) -> String {
    let Some(candidate) = outcome.candidate.as_ref() else {
        return "no candidate synthesized".to_string();
    };
    match &outcome.gate_outcome {
        Some(gate) => format!("{}; {}", describe(candidate), describe_gate_outcome(gate)),
        None => describe(candidate),
    }
}

fn terminal_label(state: &ProposalTerminalState) -> &'static str {
    match state {
        ProposalTerminalState::NoDeficit => "no_deficit",
        ProposalTerminalState::GateRejected => "gate_rejected",
        ProposalTerminalState::HotAddFailed { .. } => "hot_add_failed",
        ProposalTerminalState::SubstrateReverted { .. } => "substrate_reverted",
        ProposalTerminalState::NoSufficiencyGain => "no_sufficiency_gain",
        ProposalTerminalState::Admitted => "admitted",
    }
}

fn change_id_from_hash(hash: &[u8; 32]) -> u64 {
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&hash[..8]);
    u64::from_be_bytes(bytes).max(1)
}

fn no_deficit(anchor: &AnchorId, deficit: &DeficitMap) -> CalyxError {
    CalyxError {
        code: CALYX_ANNEAL_LENS_PROPOSAL_NO_DEFICIT,
        message: format!(
            "anchor {anchor} deficit {:.6} is not above threshold {:.6}",
            deficit.total_bits_deficit, DEFAULT_DEFICIT_THRESHOLD_BITS
        ),
        remediation: "do not propose a new lens until panel sufficiency leaves a positive deficit",
    }
}

fn no_deficit_state() -> CalyxError {
    CalyxError {
        code: CALYX_ANNEAL_LENS_PROPOSAL_NO_DEFICIT,
        message: "autonomous lens proposal cannot persist NoDeficit terminal state".to_string(),
        remediation: "skip writes when no sufficiency deficit is present",
    }
}

fn invalid_record(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_ANNEAL_LENS_PROPOSAL_INVALID_RECORD,
        message: message.into(),
        remediation: "repair or quarantine invalid autonomous lens proposal row",
    }
}

fn hex_prefix(bytes: &[u8; 32], len: usize) -> String {
    hex32(bytes).chars().take(len).collect()
}

fn hex32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
