use std::path::Path;

use calyx_aster::cf::{ColumnFamily, ledger_key};
use calyx_aster::ledger_view::AsterLedgerCfStore;
use calyx_aster::vault::AsterVault;
use calyx_core::CalyxError;
use calyx_ledger::{
    AUTHORED_ARTIFACT_PAYLOAD_TAG, EntryKind, LedgerCfStore, SubjectId, authored_artifact_id,
    authored_artifact_subject, decode,
};
use serde_json::{Value, json};

use super::{
    ApplyArgs, CALYX_TRANSACTION_LEDGER_READBACK_MISMATCH, PreparedOperation, ToolResult,
    transaction_error,
};
use crate::tools::vault::store::ResolvedVault;
use calyx_aster::collection::Collection;

pub(super) struct ArtifactLedgerPlan {
    pub(super) subject: SubjectId,
    pub(super) payload: Vec<u8>,
    pub(super) payload_hash: String,
    pub(super) subject_bytes: Vec<u8>,
    pub(super) records: Vec<Value>,
}

pub(super) fn plan(
    resolved: &ResolvedVault,
    collection: &Collection,
    args: &ApplyArgs,
    before_seq: u64,
    prepared: &[PreparedOperation],
) -> ToolResult<ArtifactLedgerPlan> {
    let namespace = args.namespace.unwrap_or_default();
    let tenant = args.tenant.unwrap_or_default();
    let artifact_ids = prepared
        .iter()
        .map(|op| authored_artifact_id(&collection.name, namespace, tenant, op.key()))
        .collect::<Vec<_>>();
    let records = prepared
        .iter()
        .zip(artifact_ids.iter())
        .map(|(op, artifact_id)| record(collection, namespace, tenant, op, artifact_id))
        .collect::<Vec<_>>();
    let subject_bytes = authored_artifact_subject(
        &resolved.vault_id.as_ulid().to_bytes(),
        before_seq,
        &artifact_ids,
    );
    let payload_value = json!({
        "type": AUTHORED_ARTIFACT_PAYLOAD_TAG,
        "source": "calyx.transaction.apply",
        "vault_id": resolved.vault_id.to_string(),
        "vault": resolved.name,
        "collection": collection.name,
        "collection_id": format!("{:016x}", calyx_aster::layers::kv::collection_id(collection)),
        "namespace": namespace,
        "tenant": tenant,
        "snapshot_seq": before_seq,
        "artifact_count": records.len(),
        "artifacts": records,
    });
    let payload = serde_json::to_vec(&payload_value).map_err(|error| {
        CalyxError::ledger_corrupt(format!("encode artifact ledger payload: {error}"))
    })?;
    let payload_hash = blake3::hash(&payload).to_hex().to_string();
    Ok(ArtifactLedgerPlan {
        subject: SubjectId::Query(subject_bytes.clone()),
        payload,
        payload_hash,
        subject_bytes,
        records,
    })
}

pub(super) fn verify_readback(
    path: &Path,
    vault: &AsterVault,
    commit_seq: u64,
    plan: &ArtifactLedgerPlan,
) -> ToolResult<Value> {
    let store = AsterLedgerCfStore::open(path)?;
    for row in store.scan()? {
        let entry = decode(&row.bytes)?;
        let subject_matches =
            matches!(&entry.subject, SubjectId::Query(bytes) if bytes == &plan.subject_bytes);
        if entry.kind != EntryKind::Admin
            || !subject_matches
            || blake3::hash(&entry.payload).to_hex().to_string() != plan.payload_hash
        {
            continue;
        }
        let row_seq =
            vault.seq_for_key_at(commit_seq, ColumnFamily::Ledger, &ledger_key(entry.seq))?;
        if row_seq != Some(commit_seq) {
            return Err(transaction_error(
                CALYX_TRANSACTION_LEDGER_READBACK_MISMATCH,
                format!(
                    "artifact ledger seq {} row_seq {:?} did not match KV commit_seq {commit_seq}",
                    entry.seq, row_seq
                ),
                "inspect Aster Ledger CF and transaction WAL group commit rows",
            )
            .into());
        }
        return Ok(json!({
            "status": "ledger_recorded",
            "payload_type": AUTHORED_ARTIFACT_PAYLOAD_TAG,
            "ledger_seq": entry.seq,
            "ledger_entry_hash": hex(&entry.entry_hash),
            "payload_hash": plan.payload_hash,
            "row_seq": row_seq,
            "artifact_count": plan.records.len(),
            "source_of_truth": "Aster Ledger CF row re-read after the atomic KV+Ledger commit",
            "artifacts": plan.records,
        }));
    }
    Err(transaction_error(
        CALYX_TRANSACTION_LEDGER_READBACK_MISMATCH,
        "artifact ledger row was not found after transaction commit",
        "inspect Aster Ledger CF, ledger hook, and WAL group commit state",
    )
    .into())
}

fn record(
    collection: &Collection,
    namespace: u64,
    tenant: u64,
    op: &PreparedOperation,
    artifact_id: &[u8; 32],
) -> Value {
    match op {
        PreparedOperation::Put { key, value, .. } => json!({
            "artifact_id": hex(artifact_id),
            "collection": collection.name,
            "namespace": namespace,
            "tenant": tenant,
            "object_name": key,
            "op": "put",
            "present": true,
            "payload_bytes": value.len(),
            "payload_hash": blake3::hash(value).to_hex().to_string(),
        }),
        PreparedOperation::Delete { key } => json!({
            "artifact_id": hex(artifact_id),
            "collection": collection.name,
            "namespace": namespace,
            "tenant": tenant,
            "object_name": key,
            "op": "delete",
            "present": false,
            "payload_bytes": null,
            "payload_hash": null,
        }),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
