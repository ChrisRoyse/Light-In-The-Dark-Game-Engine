use calyx_aster::cf::{ColumnFamily, ledger_key};
use calyx_aster::collection::{
    Collection, CollectionMode, DedupPolicy, IsolationLevel, RetentionPolicy, Schema,
    TemporalPolicy, TenantId, TxnPolicy,
};
use calyx_aster::layers::KvLayer;
use calyx_aster::vault::AsterVault;
use calyx_core::CalyxError;
use calyx_ledger::{
    AuthoredArtifactRecord, EntryKind, LedgerCfStore, LedgerEntry, REPRODUCE_PAYLOAD_TAG,
    SubjectId, VerifyResult, find_latest_authored_artifact, verify_chain,
};
use serde::Serialize;
use serde_json::Value;

use super::{ledger_entries, open_vault, resolve_cli_vault};
use crate::cf_read::hex_bytes;
use crate::cmd::Subcommand;
use crate::error::{CliError, CliResult};
use crate::ledger_store::AsterLedgerCfStore;
use crate::output::print_json;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReproduceArgs {
    pub vault: String,
    pub answer_id: String,
}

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

pub(crate) fn parse(rest: &[String]) -> CliResult<Subcommand> {
    match rest {
        [vault, answer_id] => Ok(Subcommand::Reproduce(ReproduceArgs {
            vault: vault.clone(),
            answer_id: answer_id.clone(),
        })),
        _ => Err(CliError::usage("reproduce requires <vault> <answer_id>")),
    }
}

pub(crate) fn run(args: ReproduceArgs) -> CliResult {
    let resolved = resolve_cli_vault(&args.vault)?;
    let store = AsterLedgerCfStore::open(&resolved.path)?;
    verify_full_chain(&store)?;
    let vault = open_vault(&resolved)?;
    let entries = ledger_entries(&resolved.path)?;
    let artifact_id = parse_artifact_id(&args.answer_id)?;
    let report = if let Some(report) = reproduce_authored_artifact(&vault, &entries, &artifact_id)?
    {
        report
    } else {
        reproduce_report(&entries, &artifact_id)?
    };
    print_json(&report)?;
    if report.bit_parity {
        Ok(())
    } else {
        Err(CalyxError::reproduce_drift_exceeded(format!(
            "original_hash={} reproduced_hash={}",
            report.original_hash, report.reproduced_hash
        ))
        .into())
    }
}

fn reproduce_authored_artifact(
    vault: &AsterVault,
    entries: &[LedgerEntry],
    artifact_id: &[u8],
) -> CliResult<Option<ReproduceOut>> {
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

pub(super) fn reproduce_report(
    entries: &[LedgerEntry],
    artifact_id: &[u8],
) -> CliResult<ReproduceOut> {
    if let Some(payload) = latest_reproduce_payload(entries, artifact_id) {
        return reproduce_from_payload(artifact_id, &payload);
    }
    if entries.iter().any(|entry| {
        entry.kind == EntryKind::Answer
            && matches!(&entry.subject, SubjectId::Query(id) if id == artifact_id)
    }) {
        return Err(CalyxError::reproduce_nondeterministic(format!(
            "answer_id {} has no reproduce_v1 ledger row",
            hex_bytes(artifact_id)
        ))
        .into());
    }
    Err(CalyxError::vault_access_denied(format!(
        "artifact_id {} not found",
        hex_bytes(artifact_id)
    ))
    .into())
}

fn verify_full_chain(store: &AsterLedgerCfStore) -> CliResult {
    let to = store
        .scan()?
        .into_iter()
        .map(|row| row.seq)
        .max()
        .map_or(0, |seq| seq.saturating_add(1));
    match verify_chain(store, 0..to)? {
        VerifyResult::Intact { .. } => Ok(()),
        VerifyResult::Broken { at_seq, .. } => Err(CalyxError::ledger_chain_broken(format!(
            "ledger chain broken at seq={at_seq}"
        ))
        .into()),
        VerifyResult::Corrupt { at_seq, reason } => Err(CalyxError::ledger_corrupt(format!(
            "ledger corrupt at seq={at_seq}: {reason}"
        ))
        .into()),
    }
}

fn source_commit_seq(vault: &AsterVault, record: &AuthoredArtifactRecord) -> CliResult<u64> {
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
) -> CliResult<Option<Vec<u8>>> {
    let collection = kv_collection(&record.collection, record.tenant)?;
    Ok(KvLayer::new(vault).kv_get_at(
        source_commit_seq,
        &collection,
        record.namespace,
        record.object_name.as_bytes(),
    )?)
}

fn latest_reproduce_payload(entries: &[LedgerEntry], artifact_id: &[u8]) -> Option<Value> {
    for entry in entries.iter().rev() {
        if !matches!(&entry.subject, SubjectId::Query(id) if id == artifact_id) {
            continue;
        }
        let payload = json_payload(entry);
        if entry.kind == EntryKind::Admin
            && payload.get("type").and_then(Value::as_str) == Some(REPRODUCE_PAYLOAD_TAG)
        {
            return Some(payload);
        }
    }
    None
}

fn reproduce_from_payload(artifact_id: &[u8], payload: &Value) -> CliResult<ReproduceOut> {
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
        artifact_id: hex_bytes(artifact_id),
        ledger_status: "reported",
        source_commit_seq: None,
        ledger_seq: None,
        source_of_truth: "Existing reproduce_v1 Admin ledger payload",
    })
}

fn kv_collection(name: &str, tenant: u64) -> CliResult<Collection> {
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

fn parse_artifact_id(raw: &str) -> CliResult<Vec<u8>> {
    if raw.is_empty() {
        return Err(CliError::usage("answer_id must not be empty"));
    }
    if raw.len().is_multiple_of(2)
        && raw.bytes().all(|byte| byte.is_ascii_hexdigit())
        && let Some(bytes) = decode_hex(raw)
    {
        return Ok(bytes);
    }
    Ok(raw.as_bytes().to_vec())
}

fn decode_hex(value: &str) -> Option<Vec<u8>> {
    value
        .as_bytes()
        .chunks_exact(2)
        .map(|chunk| Some((hex_value(chunk[0])? << 4) | hex_value(chunk[1])?))
        .collect()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn json_payload(entry: &LedgerEntry) -> Value {
    serde_json::from_slice(&entry.payload).unwrap_or_else(|_| serde_json::json!({}))
}

fn hash_json(value: &Value) -> CliResult<String> {
    let bytes = serde_json::to_vec(value)?;
    Ok(hex_bytes(blake3::hash(&bytes).as_bytes()))
}
