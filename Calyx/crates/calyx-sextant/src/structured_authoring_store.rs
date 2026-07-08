use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, CxId, Result, Seq};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::Serialize;

use crate::error::{CALYX_SEXTANT_STRUCTURED_AUTHORING_READBACK, sextant_error};
use crate::structured_authoring_types::{
    STRUCTURED_AUTHORING_KEY_PREFIX, StructuredAuthoringOperation, StructuredAuthoringRow,
    StructuredAuthoringRun, StructuredAuthoringStatus,
};

const STRUCTURED_AUTHORING_ACTOR: &str = "calyx-sextant-structured-authoring";

#[derive(Serialize)]
struct StructuredAuthoringLedgerPayload<'a> {
    schema_id: &'static str,
    event: &'static str,
    action_id: &'a str,
    operation: StructuredAuthoringOperation,
    subject_cx_id: CxId,
    source_snapshot_seq: Seq,
    selected_slots: &'a [calyx_core::SlotId],
    k: usize,
    status: StructuredAuthoringStatus,
    hit_count: usize,
    row_digest: &'a str,
}

pub fn structured_authoring_key(action_id: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(STRUCTURED_AUTHORING_KEY_PREFIX.len() + 32);
    key.extend_from_slice(STRUCTURED_AUTHORING_KEY_PREFIX);
    key.extend_from_slice(blake3::hash(action_id.as_bytes()).as_bytes());
    key
}

pub fn read_structured_authoring_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<StructuredAuthoringRow>>
where
    C: Clock,
{
    vault
        .read_cf_at(snapshot, ColumnFamily::Graph, key)?
        .map(|bytes| decode_row(&bytes))
        .transpose()
}

pub(crate) fn persist_structured_authoring_row<C>(
    vault: &AsterVault<C>,
    key: Vec<u8>,
    row: StructuredAuthoringRow,
    source_snapshot: Seq,
) -> Result<StructuredAuthoringRun>
where
    C: Clock,
{
    let bytes = encode_row(&row)?;
    let row_blake3 = blake3::hash(&bytes).to_hex().to_string();
    let payload = StructuredAuthoringLedgerPayload {
        schema_id: "structured_authoring_v1",
        event: "structured_authoring_op_materialized",
        action_id: &row.action_id,
        operation: row.operation,
        subject_cx_id: row.subject_cx_id,
        source_snapshot_seq: source_snapshot,
        selected_slots: &row.selected_slots,
        k: row.k,
        status: row.status,
        hit_count: row.hits.len(),
        row_digest: &row_blake3,
    };
    let payload = serde_json::to_vec(&payload).map_err(|error| {
        sextant_error(
            CALYX_SEXTANT_STRUCTURED_AUTHORING_READBACK,
            format!("encode structured-authoring ledger payload: {error}"),
        )
    })?;
    RedactionPolicy::check_payload(&payload)?;
    let write_seq = vault.write_cf_batch_with_ledger_entry(
        [(ColumnFamily::Graph, key.clone(), bytes.clone())],
        EntryKind::Answer,
        SubjectId::Query(blake3::hash(&key).as_bytes().to_vec()),
        payload,
        ActorId::Service(STRUCTURED_AUTHORING_ACTOR.to_string()),
    )?;
    vault.flush()?;
    let readback = vault
        .read_cf_at(write_seq, ColumnFamily::Graph, &key)?
        .ok_or_else(|| readback_error("structured-authoring Graph row missing after write"))?;
    if readback != bytes {
        return Err(readback_error(
            "structured-authoring Graph row bytes differed after write",
        ));
    }
    let ledger_rows_at_write = vault.scan_cf_at(write_seq, ColumnFamily::Ledger)?.len();
    Ok(StructuredAuthoringRun {
        key_hex: hex_bytes(&key),
        key,
        write_seq,
        row,
        graph_bytes_len: bytes.len(),
        graph_bytes_blake3: row_blake3,
        ledger_rows_at_write,
    })
}

pub(crate) fn row_preimage_digest(row: &StructuredAuthoringRow) -> Result<String> {
    let mut clone = row.clone();
    clone.lowered_artifact.row_preimage_blake3.clear();
    Ok(blake3::hash(&encode_row(&clone)?).to_hex().to_string())
}

pub(crate) fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn encode_row(row: &StructuredAuthoringRow) -> Result<Vec<u8>> {
    serde_json::to_vec_pretty(row).map_err(|error| {
        sextant_error(
            CALYX_SEXTANT_STRUCTURED_AUTHORING_READBACK,
            format!("encode structured-authoring row: {error}"),
        )
    })
}

fn decode_row(bytes: &[u8]) -> Result<StructuredAuthoringRow> {
    serde_json::from_slice(bytes).map_err(|error| {
        sextant_error(
            CALYX_SEXTANT_STRUCTURED_AUTHORING_READBACK,
            format!("decode structured-authoring row: {error}"),
        )
    })
}

fn readback_error(message: impl Into<String>) -> calyx_core::CalyxError {
    sextant_error(CALYX_SEXTANT_STRUCTURED_AUTHORING_READBACK, message)
}
