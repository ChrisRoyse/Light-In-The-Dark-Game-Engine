use calyx_aster::cf::{ColumnFamily, ledger_key};
use calyx_aster::collection::{
    Collection, CollectionMode, DedupPolicy, IsolationLevel, RetentionPolicy, Schema,
    TemporalPolicy, TenantId, TxnPolicy,
};
use calyx_aster::layers::KvLayer;
use calyx_aster::structured_lowering::STRUCTURED_LOWERING_REPRODUCE_PAYLOAD_TYPE;
use calyx_aster::vault::AsterVault;
use calyx_core::CalyxError;
use calyx_ledger::{
    AuthoredArtifactRecord, EntryKind, LedgerEntry, REPRODUCE_PAYLOAD_TAG, SubjectId,
    find_latest_authored_artifact,
};
use serde::Serialize;
use serde_json::Value;

use super::core;
use super::ids::{hex, parse_answer_id};
use crate::server::ToolResult;

#[derive(Debug, Serialize)]
pub(super) struct ReproduceOut {
    pub(super) bit_parity: bool,
    pub(super) original_hash: String,
    pub(super) reproduced_hash: String,
    payload_type: &'static str,
    artifact_id: String,
    ledger_status: &'static str,
    source_commit_seq: Option<u64>,
    ledger_seq: Option<u64>,
    source_of_truth: &'static str,
}

pub(super) fn reproduce(vault: &str, artifact_id: &str) -> ToolResult<ReproduceOut> {
    let resolved = core::resolve_requested_vault(vault)?;
    let store = super::open_ledger_view(&resolved.path)?;
    core::verify_chain_for_store(&store, None, None)?;
    let vault = core::open_vault(&resolved)?;
    let entries = core::ledger_entries(&resolved.path)?;
    let artifact_id = parse_answer_id(artifact_id)?;
    if let Some(report) = reproduce_structured_lowered_artifact(&vault, &artifact_id)? {
        return Ok(report);
    }
    if let Some(report) = reproduce_authored_artifact(&vault, &entries, &artifact_id)? {
        return Ok(report);
    }
    reproduce_report(&entries, &artifact_id)
}

fn reproduce_structured_lowered_artifact(
    vault: &AsterVault,
    artifact_id: &[u8],
) -> ToolResult<Option<ReproduceOut>> {
    if artifact_id.len() != 32 {
        return Ok(None);
    }
    let artifact_id = hex(artifact_id);
    if vault
        .get_structured_lowered_artifact(vault.latest_seq(), &artifact_id)?
        .is_none()
    {
        return Ok(None);
    }
    let report = vault.reproduce_structured_lowered_artifact(vault.latest_seq(), &artifact_id)?;
    Ok(Some(ReproduceOut {
        bit_parity: report.bit_parity,
        original_hash: report.original_hash,
        reproduced_hash: report.reproduced_hash,
        payload_type: STRUCTURED_LOWERING_REPRODUCE_PAYLOAD_TYPE,
        artifact_id: report.artifact_id,
        ledger_status: "intact",
        source_commit_seq: Some(report.source_commit_seq),
        ledger_seq: Some(report.ledger_ref.seq),
        source_of_truth: "Aster Ledger CF hash-chain plus Aster Graph CF structured lowered artifact row read at the ledger commit seq",
    }))
}

pub(super) fn reproduce_report(
    entries: &[LedgerEntry],
    artifact_id: &[u8],
) -> ToolResult<ReproduceOut> {
    if let Some(payload) = latest_reproduce_payload(entries, artifact_id)? {
        return reproduce_from_payload(artifact_id, &payload);
    }
    if entries.iter().any(|entry| {
        entry.kind == EntryKind::Answer
            && matches!(&entry.subject, SubjectId::Query(id) if id == artifact_id)
    }) {
        return Err(CalyxError::reproduce_nondeterministic(format!(
            "answer_id {} has no reproduce_v1 ledger row",
            hex(artifact_id)
        ))
        .into());
    }
    Err(
        CalyxError::vault_access_denied(format!("artifact_id {} not found", hex(artifact_id)))
            .into(),
    )
}

fn reproduce_authored_artifact(
    vault: &AsterVault,
    entries: &[LedgerEntry],
    artifact_id: &[u8],
) -> ToolResult<Option<ReproduceOut>> {
    let Some(record) = find_latest_authored_artifact(entries, artifact_id)? else {
        return Ok(None);
    };
    let source_commit_seq = source_commit_seq(vault, &record)?;
    let reproduced = read_artifact_payload(vault, &record, source_commit_seq)?;
    let reproduced_hash = reproduced
        .as_ref()
        .map(|bytes| blake3::hash(bytes).to_hex().to_string());
    let original_hash = record
        .payload_hash
        .clone()
        .unwrap_or_else(|| "absent".to_string());
    let actual_hash = reproduced_hash
        .clone()
        .unwrap_or_else(|| "absent".to_string());
    let bit_parity = if record.present {
        record.payload_hash.as_ref() == reproduced_hash.as_ref()
    } else {
        reproduced.is_none()
    };
    Ok(Some(ReproduceOut {
        bit_parity,
        original_hash,
        reproduced_hash: actual_hash,
        payload_type: calyx_ledger::AUTHORED_ARTIFACT_PAYLOAD_TAG,
        artifact_id: record.artifact_id,
        ledger_status: "intact",
        source_commit_seq: Some(source_commit_seq),
        ledger_seq: Some(record.ledger_seq),
        source_of_truth: "Aster Ledger CF hash-chain plus Aster KV CF row read at the ledger commit seq",
    }))
}

fn source_commit_seq(vault: &AsterVault, record: &AuthoredArtifactRecord) -> ToolResult<u64> {
    vault
        .seq_for_key_at(
            vault.latest_seq(),
            ColumnFamily::Ledger,
            &ledger_key(record.ledger_seq),
        )?
        .ok_or_else(|| {
            CalyxError::ledger_corrupt(format!(
                "ledger seq {} was not physically present in Aster Ledger CF",
                record.ledger_seq
            ))
            .into()
        })
}

fn read_artifact_payload(
    vault: &AsterVault,
    record: &AuthoredArtifactRecord,
    source_commit_seq: u64,
) -> ToolResult<Option<Vec<u8>>> {
    let collection = kv_collection(&record.collection, record.tenant)?;
    Ok(KvLayer::new(vault).kv_get_at(
        source_commit_seq,
        &collection,
        record.namespace,
        record.object_name.as_bytes(),
    )?)
}

fn latest_reproduce_payload(
    entries: &[LedgerEntry],
    artifact_id: &[u8],
) -> ToolResult<Option<Value>> {
    for entry in entries.iter().rev() {
        if !matches!(&entry.subject, SubjectId::Query(id) if id == artifact_id) {
            continue;
        }
        let payload = json_payload(entry);
        if entry.kind == EntryKind::Admin
            && payload.get("type").and_then(Value::as_str) == Some(REPRODUCE_PAYLOAD_TAG)
        {
            return Ok(Some(payload));
        }
    }
    Ok(None)
}

fn reproduce_from_payload(artifact_id: &[u8], payload: &Value) -> ToolResult<ReproduceOut> {
    let original = payload
        .get("original_hits")
        .ok_or_else(|| CalyxError::ledger_corrupt("reproduce payload missing original_hits"))?;
    let reproduced = payload
        .get("reproduced_hits")
        .ok_or_else(|| CalyxError::ledger_corrupt("reproduce payload missing reproduced_hits"))?;
    let original_hash = hash_json(original)?;
    let reproduced_hash = hash_json(reproduced)?;
    Ok(ReproduceOut {
        bit_parity: payload.get("reproduced").and_then(Value::as_bool) == Some(true)
            && original_hash == reproduced_hash,
        original_hash,
        reproduced_hash,
        payload_type: REPRODUCE_PAYLOAD_TAG,
        artifact_id: hex(artifact_id),
        ledger_status: "reported",
        source_commit_seq: None,
        ledger_seq: None,
        source_of_truth: "Existing reproduce_v1 Admin ledger payload",
    })
}

fn kv_collection(name: &str, tenant: u64) -> ToolResult<Collection> {
    let collection = Collection {
        name: name.to_string(),
        mode: CollectionMode::KV,
        schema: Some(Schema::SchemaLess),
        panel: None,
        indexes: Vec::new(),
        dedup: DedupPolicy::Off,
        temporal: TemporalPolicy::default(),
        retention: RetentionPolicy::Forever,
        txn_policy: TxnPolicy {
            isolation: IsolationLevel::Serializable,
            cost_cap_ms: Some(1_000),
        },
        tenant: TenantId(tenant),
    };
    collection.validate()?;
    Ok(collection)
}

fn json_payload(entry: &LedgerEntry) -> Value {
    serde_json::from_slice(&entry.payload).unwrap_or_else(|_| serde_json::json!({}))
}

fn hash_json(value: &Value) -> ToolResult<String> {
    let bytes = serde_json::to_vec(value)
        .map_err(|err| CalyxError::ledger_corrupt(format!("encode json hash: {err}")))?;
    Ok(hex(blake3::hash(&bytes).as_bytes()))
}
