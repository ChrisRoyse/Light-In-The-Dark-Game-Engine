//! Reproduce support for structured lowered artifacts.

use crate::cf::{ColumnFamily, ledger_key};
use crate::vault::AsterVault;
use calyx_core::{CalyxError, Clock, LedgerRef, Result, Seq};
use calyx_ledger::{EntryKind, LedgerEntry, SubjectId, decode as decode_ledger};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::core::{
    StructuredLoweredArtifactRecord, decode_structured_lowered_artifact,
    structured_lowered_artifact_key,
};
use super::support::{artifact_id_bytes, hex};

pub const STRUCTURED_LOWERING_REPRODUCE_PAYLOAD_TYPE: &str =
    "calyx.structured_lowered_artifact.reproduce.v1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredLoweringReproduceReport {
    pub bit_parity: bool,
    pub artifact_id: String,
    pub original_hash: String,
    pub reproduced_hash: String,
    pub payload_blake3: String,
    pub ledger_ref: LedgerRef,
    pub ledger_entry_hash: String,
    pub source_commit_seq: Seq,
    pub payload_type: String,
    pub source_of_truth: String,
}

impl<C> AsterVault<C>
where
    C: Clock,
{
    pub fn reproduce_structured_lowered_artifact(
        &self,
        snapshot: Seq,
        artifact_id: &str,
    ) -> Result<StructuredLoweringReproduceReport> {
        let key = structured_lowered_artifact_key(artifact_id)?;
        let current_bytes = self
            .read_cf_at(snapshot, ColumnFamily::Graph, &key)?
            .ok_or_else(|| {
                CalyxError::reproduce_nondeterministic(format!(
                    "structured lowered artifact {artifact_id} not found"
                ))
            })?;
        let current = decode_for_reproduce(&current_bytes)?;
        let ledger_bytes = self
            .read_cf_at(
                snapshot,
                ColumnFamily::Ledger,
                &ledger_key(current.ledger_ref.seq),
            )?
            .ok_or_else(|| {
                CalyxError::reproduce_nondeterministic(format!(
                    "structured lowered artifact {artifact_id} LedgerRef seq {} is missing",
                    current.ledger_ref.seq
                ))
            })?;
        let ledger_entry = decode_ledger(&ledger_bytes).map_err(|error| {
            CalyxError::reproduce_drift_exceeded(format!("decode LedgerRef row failed: {error}"))
        })?;
        verify_ledger_entry(artifact_id, &current, &ledger_entry)?;
        let source_commit_seq = self
            .seq_for_key_at(
                snapshot,
                ColumnFamily::Ledger,
                &ledger_key(current.ledger_ref.seq),
            )?
            .ok_or_else(|| {
                CalyxError::reproduce_nondeterministic(format!(
                    "structured lowered artifact {artifact_id} LedgerRef seq {} has no Aster commit",
                    current.ledger_ref.seq
                ))
            })?;
        let source_bytes = self
            .read_cf_at(source_commit_seq, ColumnFamily::Graph, &key)?
            .ok_or_else(|| {
                CalyxError::reproduce_nondeterministic(format!(
                    "structured lowered artifact {artifact_id} Graph row missing at ledger commit seq {source_commit_seq}"
                ))
            })?;
        let reproduced = decode_for_reproduce(&source_bytes)?;
        let original_hash = hex(blake3::hash(&current_bytes).as_bytes());
        let reproduced_hash = hex(blake3::hash(&source_bytes).as_bytes());
        let bit_parity = current == reproduced && original_hash == reproduced_hash;
        if !bit_parity {
            return Err(CalyxError::reproduce_drift_exceeded(format!(
                "structured lowered artifact {artifact_id} original_hash={original_hash} reproduced_hash={reproduced_hash}"
            )));
        }
        Ok(StructuredLoweringReproduceReport {
            bit_parity,
            artifact_id: artifact_id.to_string(),
            original_hash,
            reproduced_hash,
            payload_blake3: current.payload_blake3,
            ledger_ref: current.ledger_ref,
            ledger_entry_hash: hex(&ledger_entry.entry_hash),
            source_commit_seq,
            payload_type: STRUCTURED_LOWERING_REPRODUCE_PAYLOAD_TYPE.to_string(),
            source_of_truth:
                "Aster Graph CF primary row plus Aster Ledger CF row at the recorded LedgerRef"
                    .to_string(),
        })
    }
}

fn decode_for_reproduce(bytes: &[u8]) -> Result<StructuredLoweredArtifactRecord> {
    decode_structured_lowered_artifact(bytes).map_err(|error| {
        CalyxError::reproduce_drift_exceeded(format!(
            "decode structured lowered artifact failed: {}",
            error.message
        ))
    })
}

fn verify_ledger_entry(
    artifact_id: &str,
    record: &StructuredLoweredArtifactRecord,
    entry: &LedgerEntry,
) -> Result<()> {
    if entry.seq != record.ledger_ref.seq || entry.entry_hash != record.ledger_ref.hash {
        return Err(CalyxError::reproduce_drift_exceeded(format!(
            "structured lowered artifact {artifact_id} LedgerRef does not match Ledger CF row"
        )));
    }
    if !entry.verify() {
        return Err(CalyxError::reproduce_drift_exceeded(format!(
            "structured lowered artifact {artifact_id} Ledger entry hash does not verify"
        )));
    }
    if entry.kind != EntryKind::Answer {
        return Err(CalyxError::reproduce_nondeterministic(format!(
            "structured lowered artifact {artifact_id} LedgerRef points to {} not Answer",
            entry.kind
        )));
    }
    let expected_subject = artifact_id_bytes(artifact_id)?.to_vec();
    if !matches!(&entry.subject, SubjectId::Query(bytes) if bytes == &expected_subject) {
        return Err(CalyxError::reproduce_nondeterministic(format!(
            "structured lowered artifact {artifact_id} Ledger subject does not match artifact id"
        )));
    }
    let payload = serde_json::from_slice::<Value>(&entry.payload).map_err(|error| {
        CalyxError::reproduce_drift_exceeded(format!("decode structured lowering payload: {error}"))
    })?;
    verify_payload(artifact_id, record, &payload)
}

fn verify_payload(
    artifact_id: &str,
    record: &StructuredLoweredArtifactRecord,
    payload: &Value,
) -> Result<()> {
    let expected = serde_json::json!({
        "mode": "structured_lowering",
        "artifact_id": artifact_id,
        "kind": record.kind.as_str(),
        "domain": record.domain,
        "producer": record.producer,
        "source_snapshot_seq": record.source_snapshot_seq,
        "written_at_seq": record.written_at_seq,
        "source_cx_ids": record.source_cx_ids,
        "source_fingerprints": record.source_fingerprints,
        "payload_blake3": record.payload_blake3,
        "artifact_blake3": record.artifact_blake3,
    });
    if payload == &expected {
        Ok(())
    } else {
        Err(CalyxError::reproduce_drift_exceeded(format!(
            "structured lowered artifact {artifact_id} Ledger payload differs from Graph row"
        )))
    }
}
