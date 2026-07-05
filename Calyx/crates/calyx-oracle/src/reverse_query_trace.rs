//! Durable reverse-query cause traces over Aster source rows.

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{AnchorValue, Clock, Seq, content_address};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Cause, DomainId, OracleError, reverse_query};

pub const REVERSE_QUERY_TRACE_KEY_PREFIX: &[u8] = b"oracle-reverse-query-trace/v1";
pub const REVERSE_QUERY_TRACE_SCHEMA: &str = "calyx.oracle.reverse_query_trace.v1";

const ACTOR: &str = "calyx-oracle-reverse-query-trace";
const ISSUE: u64 = 1_407;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReverseQueryTraceRow {
    pub schema: String,
    pub issue: u64,
    pub domain: DomainId,
    pub answer: AnchorValue,
    pub answer_digest: String,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub cause_count: usize,
    pub grounded_count: usize,
    pub provisional_count: usize,
    pub causes: Vec<Cause>,
    pub lowered_artifact: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReverseQueryTraceRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub row: ReverseQueryTraceRow,
    pub value_digest_hex: String,
}

pub fn reverse_query_trace_key(
    domain: &DomainId,
    answer: &AnchorValue,
) -> Result<Vec<u8>, OracleError> {
    let answer_label = answer_label(answer)?;
    let mut key = Vec::new();
    key.extend_from_slice(REVERSE_QUERY_TRACE_KEY_PREFIX);
    push_len_prefixed(&mut key, domain.as_str().as_bytes());
    key.extend_from_slice(&content_address([answer_label.as_bytes()]));
    Ok(key)
}

pub fn materialize_reverse_query_trace<C>(
    vault: &AsterVault<C>,
    answer: AnchorValue,
    domain: DomainId,
    clock: &dyn Clock,
) -> Result<ReverseQueryTraceRun, OracleError>
where
    C: Clock,
{
    let answer_label = answer_label(&answer)?;
    let source_snapshot_seq = vault.latest_seq();
    let causes = reverse_query(vault, &answer, domain.clone(), clock)?;
    let key = reverse_query_trace_key(&domain, &answer)?;
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let lowered_artifact = lowered_artifact(&domain, &answer, &causes);
    let row = ReverseQueryTraceRow {
        schema: REVERSE_QUERY_TRACE_SCHEMA.to_string(),
        issue: ISSUE,
        domain,
        answer,
        answer_digest: hex_bytes(&content_address([answer_label.as_bytes()])),
        source_snapshot_seq,
        written_at_seq: predicted_write_seq,
        cause_count: causes.len(),
        grounded_count: causes.iter().filter(|cause| !cause.provisional).count(),
        provisional_count: causes.iter().filter(|cause| cause.provisional).count(),
        causes,
        lowered_artifact,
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
    let readback = read_reverse_query_trace_at(vault, write_seq, &key)?.ok_or_else(|| {
        OracleError::ArtifactCodec {
            detail: "reverse query trace row was absent after write".to_string(),
        }
    })?;
    if readback != row {
        return Err(OracleError::ArtifactCodec {
            detail: "reverse query trace readback differed".to_string(),
        });
    }
    Ok(ReverseQueryTraceRun {
        key,
        source_snapshot_seq,
        write_seq,
        row,
        value_digest_hex: hex_bytes(&content_address([value.as_slice()])),
    })
}

pub fn read_reverse_query_trace_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<ReverseQueryTraceRow>, OracleError>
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

fn lowered_artifact(domain: &DomainId, answer: &AnchorValue, causes: &[Cause]) -> Value {
    json!({
        "kind": "reverse_query_cause_trace",
        "domain": domain,
        "answer": answer,
        "causes": causes,
    })
}

fn ledger_payload(row: &ReverseQueryTraceRow) -> Result<Vec<u8>, OracleError> {
    let value = serde_json::to_vec(&json!({
        "mode": "reverse_query_trace",
        "domain": &row.domain,
        "answer_digest": &row.answer_digest,
        "causes": row.cause_count,
        "grounded": row.grounded_count,
        "provisional": row.provisional_count,
        "source_snapshot_seq": row.source_snapshot_seq,
        "written_at_seq": row.written_at_seq,
    }))
    .map_err(codec_error)?;
    RedactionPolicy::check_payload(&value).map_err(|_| OracleError::LedgerWriteFailure)?;
    Ok(value)
}

fn subject_hash(key: &[u8], row: &ReverseQueryTraceRow) -> Vec<u8> {
    content_address([
        key,
        row.domain.as_str().as_bytes(),
        row.answer_digest.as_bytes(),
    ])
    .to_vec()
}

fn answer_label(answer: &AnchorValue) -> Result<String, OracleError> {
    serde_json::to_string(answer).map_err(codec_error)
}

fn oracle_runtime(error: calyx_core::CalyxError) -> OracleError {
    OracleError::ArtifactCodec {
        detail: format!("{}: {}", error.code, error.message),
    }
}

fn codec_error(error: serde_json::Error) -> OracleError {
    OracleError::ArtifactCodec {
        detail: format!("reverse query trace JSON codec: {error}"),
    }
}

fn push_len_prefixed(key: &mut Vec<u8>, value: &[u8]) {
    key.extend_from_slice(&(value.len() as u32).to_be_bytes());
    key.extend_from_slice(value);
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
