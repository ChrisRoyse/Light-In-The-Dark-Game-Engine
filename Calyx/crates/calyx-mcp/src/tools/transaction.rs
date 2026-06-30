//! Atomic authoring transaction MCP tools backed by Aster CrossModelTxn.

mod artifact;
mod schema;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::collection::{
    Collection, CollectionMode, DedupPolicy, IsolationLevel, RetentionPolicy, Schema,
    TemporalPolicy, TenantId, TxnPolicy,
};
use calyx_aster::layers::KvLayer;
use calyx_aster::layers::kv;
use calyx_aster::txn::TxnHandle;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{CalyxError, Seq};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::protocol::ToolDef;
use crate::schema::{array_schema, integer_schema, object_schema, string_schema};
use crate::server::{McpServer, Tool, ToolError, ToolResult};
use crate::tools::vault::store::{ResolvedVault, home_dir, resolve_vault_info, vault_salt};

use self::schema::{decode, def, operation_schema};

const MAX_TXN_OPS: usize = 100;
const MAX_STATE_KEYS: usize = 200;
const DEFAULT_COST_CAP_MS: u32 = 1_000;
const DEFAULT_TIMEOUT_MS: u64 = 2_000;

const CALYX_TRANSACTION_EMPTY: &str = "CALYX_TRANSACTION_EMPTY";
const CALYX_TRANSACTION_TOO_LARGE: &str = "CALYX_TRANSACTION_TOO_LARGE";
const CALYX_TRANSACTION_DUPLICATE_TARGET: &str = "CALYX_TRANSACTION_DUPLICATE_TARGET";
const CALYX_TRANSACTION_CONFLICT: &str = "CALYX_TRANSACTION_CONFLICT";
const CALYX_TRANSACTION_READBACK_MISMATCH: &str = "CALYX_TRANSACTION_READBACK_MISMATCH";
const CALYX_TRANSACTION_LEDGER_READBACK_MISMATCH: &str =
    "CALYX_TRANSACTION_LEDGER_READBACK_MISMATCH";

type SharedHub = Arc<Mutex<TransactionHub>>;

pub fn register(server: &mut McpServer) -> Result<(), CalyxError> {
    let hub = Arc::new(Mutex::new(TransactionHub::default()));
    server.register(Box::new(ApplyTool(Arc::clone(&hub))))?;
    server.register(Box::new(StateTool))?;
    Ok(())
}

struct ApplyTool(SharedHub);
struct StateTool;

impl Tool for ApplyTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.transaction.apply",
            "apply an atomic authoring transaction",
            "commit up to 100 KV object edits all-or-nothing after checking the caller's observed vault seq",
            object_schema(&[
                ("vault", string_schema(), true),
                ("collection", string_schema(), true),
                ("expected_seq", integer_schema(), true),
                ("namespace", integer_schema(), false),
                ("tenant", integer_schema(), false),
                ("cost_cap_ms", integer_schema(), false),
                ("timeout_ms", integer_schema(), false),
                ("operations", array_schema(operation_schema()), true),
            ]),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: ApplyArgs = decode("calyx.transaction.apply", params)?;
        let prepared = prepare_operations(&args)?;
        let (resolved, vault) = open_requested_vault(&args.vault)?;
        let collection = kv_collection(&args.collection, args.tenant.unwrap_or_default())?;
        let before_seq = vault.latest_seq();
        if before_seq != args.expected_seq {
            return Err(conflict(args.expected_seq, before_seq).into());
        }
        let keys = prepared
            .iter()
            .map(|op| op.key().to_string())
            .collect::<Vec<_>>();
        let before = read_kv_entries(
            &vault,
            &collection,
            args.namespace.unwrap_or_default(),
            &keys,
            before_seq,
        )?;
        let artifact_plan = artifact::plan(&resolved, &collection, &args, before_seq, &prepared)?;
        let handle = self.handle(&resolved)?;
        let mut txn = handle.begin_on(
            &vault,
            IsolationLevel::Serializable,
            Some(args.cost_cap_ms.unwrap_or(DEFAULT_COST_CAP_MS)),
            Duration::from_millis(args.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS)),
        )?;
        for (index, op) in prepared.iter().enumerate() {
            let result = match op {
                PreparedOperation::Put { key, value, .. } => txn.kv_set(
                    &vault,
                    &collection,
                    args.namespace.unwrap_or_default(),
                    key.as_bytes(),
                    value,
                    None,
                ),
                PreparedOperation::Delete { key } => txn.kv_delete(
                    &vault,
                    &collection,
                    args.namespace.unwrap_or_default(),
                    key.as_bytes(),
                ),
            };
            if let Err(error) = result {
                return Err(add_op_context(index, error).into());
            }
        }
        if vault.latest_seq() != before_seq {
            txn.rollback()?;
            return Err(conflict(args.expected_seq, vault.latest_seq()).into());
        }
        let staged_rows = txn.batch_len();
        let commit_seq = txn.commit_with_ledger_entry(
            &vault,
            calyx_ledger::EntryKind::Admin,
            artifact_plan.subject.clone(),
            artifact_plan.payload.clone(),
            calyx_ledger::ActorId::Service("calyx-transaction-apply".to_string()),
        )?;
        vault.flush()?;
        let after = read_kv_entries(
            &vault,
            &collection,
            args.namespace.unwrap_or_default(),
            &keys,
            commit_seq,
        )?;
        verify_readback(&prepared, &after, commit_seq)?;
        let artifact_provenance =
            artifact::verify_readback(&resolved.path, &vault, commit_seq, &artifact_plan)?;
        Ok(json!({
            "status": "committed",
            "vault_id": resolved.vault_id.to_string(),
            "vault": resolved.name,
            "collection": collection.name,
            "collection_id": format!("{:016x}", kv::collection_id(&collection)),
            "namespace": args.namespace.unwrap_or_default(),
            "tenant": args.tenant.unwrap_or_default(),
            "expected_seq": args.expected_seq,
            "before_seq": before_seq,
            "commit_seq": commit_seq,
            "operation_count": prepared.len(),
            "staged_rows": staged_rows,
            "source_of_truth": "Aster KV CF rows read through calyx.transaction.state semantics after commit",
            "before": before,
            "after": after,
            "artifact_provenance": artifact_provenance,
        }))
    }

    fn requires_authn(&self) -> bool {
        true
    }
}

impl ApplyTool {
    fn handle(&self, resolved: &ResolvedVault) -> ToolResult<TxnHandle> {
        let mut hub = self
            .0
            .lock()
            .map_err(|_| CalyxError::backpressure("transaction hub lock poisoned"))?;
        Ok(hub.handle(resolved))
    }
}

impl Tool for StateTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.transaction.state",
            "read transactional authoring KV state",
            "inspect committed KV object rows by collection, namespace, and key at latest or a supplied snapshot",
            object_schema(&[
                ("vault", string_schema(), true),
                ("collection", string_schema(), true),
                ("keys", array_schema(string_schema()), true),
                ("namespace", integer_schema(), false),
                ("tenant", integer_schema(), false),
                ("snapshot_seq", integer_schema(), false),
            ]),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: StateArgs = decode("calyx.transaction.state", params)?;
        validate_state_keys(&args.keys)?;
        let (resolved, vault) = open_requested_vault(&args.vault)?;
        let latest_seq = vault.latest_seq();
        let snapshot = args.snapshot_seq.unwrap_or(latest_seq);
        if snapshot > latest_seq {
            return Err(transaction_error(
                CALYX_TRANSACTION_CONFLICT,
                format!("snapshot_seq {snapshot} is ahead of latest_seq {latest_seq}"),
                "read a snapshot that exists in the vault",
            )
            .into());
        }
        let collection = kv_collection(&args.collection, args.tenant.unwrap_or_default())?;
        let entries = read_kv_entries(
            &vault,
            &collection,
            args.namespace.unwrap_or_default(),
            &args.keys,
            snapshot,
        )?;
        Ok(json!({
            "vault_id": resolved.vault_id.to_string(),
            "vault": resolved.name,
            "collection": collection.name,
            "collection_id": format!("{:016x}", kv::collection_id(&collection)),
            "namespace": args.namespace.unwrap_or_default(),
            "tenant": args.tenant.unwrap_or_default(),
            "snapshot_seq": snapshot,
            "latest_seq": latest_seq,
            "source_of_truth": "Aster KV CF rows read at snapshot_seq",
            "entries": entries,
        }))
    }

    fn requires_authn(&self) -> bool {
        false
    }
}

#[derive(Default)]
struct TransactionHub {
    handles: HashMap<String, TxnHandle>,
}

impl TransactionHub {
    fn handle(&mut self, resolved: &ResolvedVault) -> TxnHandle {
        self.handles
            .entry(resolved.vault_id.to_string())
            .or_insert_with(|| TxnHandle::new(resolved.vault_id))
            .clone()
    }
}

#[derive(Deserialize)]
struct ApplyArgs {
    vault: String,
    collection: String,
    expected_seq: Seq,
    namespace: Option<u64>,
    tenant: Option<u64>,
    cost_cap_ms: Option<u32>,
    timeout_ms: Option<u64>,
    operations: Vec<TxnOperation>,
}

#[derive(Deserialize)]
struct StateArgs {
    vault: String,
    collection: String,
    keys: Vec<String>,
    namespace: Option<u64>,
    tenant: Option<u64>,
    snapshot_seq: Option<Seq>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum TxnOperation {
    Put { key: String, value: Value },
    Delete { key: String },
}

enum PreparedOperation {
    Put {
        key: String,
        value: Vec<u8>,
        json: Value,
    },
    Delete {
        key: String,
    },
}

impl PreparedOperation {
    fn key(&self) -> &str {
        match self {
            Self::Put { key, .. } | Self::Delete { key } => key,
        }
    }
}

fn prepare_operations(args: &ApplyArgs) -> ToolResult<Vec<PreparedOperation>> {
    if args.operations.is_empty() {
        return Err(transaction_error(
            CALYX_TRANSACTION_EMPTY,
            "transaction must contain at least one operation",
            "send one or more put/delete operations",
        )
        .into());
    }
    if args.operations.len() > MAX_TXN_OPS {
        return Err(transaction_error(
            CALYX_TRANSACTION_TOO_LARGE,
            format!(
                "transaction has {} operations; maximum is {MAX_TXN_OPS}",
                args.operations.len()
            ),
            "split the authoring edit into smaller transactions",
        )
        .into());
    }
    let mut seen = BTreeSet::new();
    let mut prepared = Vec::with_capacity(args.operations.len());
    for (index, op) in args.operations.iter().enumerate() {
        let key = match op {
            TxnOperation::Put { key, .. } | TxnOperation::Delete { key } => key,
        };
        if !seen.insert(key.as_str()) {
            return Err(transaction_error(
                CALYX_TRANSACTION_DUPLICATE_TARGET,
                format!("operation {index} repeats key `{key}` in one atomic transaction"),
                "merge duplicate edits before submitting the transaction",
            )
            .into());
        }
        match op {
            TxnOperation::Put { key, value } => {
                let bytes = serde_json::to_vec(value).map_err(|error| {
                    ToolError::invalid_params(format!(
                        "operation {index} value is not serializable JSON: {error}"
                    ))
                })?;
                prepared.push(PreparedOperation::Put {
                    key: key.clone(),
                    value: bytes,
                    json: value.clone(),
                });
            }
            TxnOperation::Delete { key } => {
                prepared.push(PreparedOperation::Delete { key: key.clone() })
            }
        }
    }
    Ok(prepared)
}

fn validate_state_keys(keys: &[String]) -> ToolResult<()> {
    if keys.is_empty() {
        return Err(ToolError::invalid_params(
            "calyx.transaction.state requires at least one key",
        ));
    }
    if keys.len() > MAX_STATE_KEYS {
        return Err(transaction_error(
            CALYX_TRANSACTION_TOO_LARGE,
            format!(
                "state read has {} keys; maximum is {MAX_STATE_KEYS}",
                keys.len()
            ),
            "split the readback into smaller key sets",
        )
        .into());
    }
    let mut seen = BTreeSet::new();
    for (index, key) in keys.iter().enumerate() {
        if !seen.insert(key.as_str()) {
            return Err(transaction_error(
                CALYX_TRANSACTION_DUPLICATE_TARGET,
                format!("state key {index} repeats `{key}`"),
                "read each key once per state call",
            )
            .into());
        }
    }
    Ok(())
}

fn read_kv_entries(
    vault: &AsterVault,
    collection: &Collection,
    namespace: u64,
    keys: &[String],
    snapshot: Seq,
) -> ToolResult<Vec<Value>> {
    let kv_layer = KvLayer::new(vault);
    let mut entries = Vec::with_capacity(keys.len());
    for key in keys {
        let key_bytes = key.as_bytes();
        let full_key = kv::kv_key(collection, namespace, key_bytes);
        let row_seq = vault.seq_for_key_at(snapshot, ColumnFamily::Kv, &full_key)?;
        let raw = vault.read_cf_at(snapshot, ColumnFamily::Kv, &full_key)?;
        let payload = kv_layer.kv_get_at(snapshot, collection, namespace, key_bytes)?;
        let value_json = payload
            .as_ref()
            .map(|bytes| {
                serde_json::from_slice::<Value>(bytes).map_err(|error| {
                    CalyxError::aster_corrupt_shard(format!(
                        "decode transaction JSON payload for key `{key}` at seq {snapshot}: {error}"
                    ))
                })
            })
            .transpose()?;
        entries.push(json!({
            "key": key,
            "present": payload.is_some(),
            "row_seq": row_seq,
            "value": value_json,
            "payload_bytes": payload.as_ref().map(Vec::len),
            "payload_hash": payload.as_ref().map(|bytes| blake3::hash(bytes).to_hex().to_string()),
            "raw_present": raw.is_some(),
            "raw_value_bytes": raw.as_ref().map(Vec::len),
            "raw_value_hash": raw.as_ref().map(|bytes| blake3::hash(bytes).to_hex().to_string()),
        }));
    }
    Ok(entries)
}

fn verify_readback(
    ops: &[PreparedOperation],
    entries: &[Value],
    commit_seq: Seq,
) -> ToolResult<()> {
    for (op, entry) in ops.iter().zip(entries) {
        let row_seq = entry["row_seq"].as_u64();
        match op {
            PreparedOperation::Put { key, json, .. } => {
                if row_seq != Some(commit_seq) {
                    return Err(transaction_error(
                        CALYX_TRANSACTION_READBACK_MISMATCH,
                        format!(
                            "key `{key}` row_seq {:?} did not match commit_seq {commit_seq}",
                            row_seq
                        ),
                        "inspect the Aster KV CF and WAL for transaction commit drift",
                    )
                    .into());
                }
                if entry["present"] != true || entry["value"] != *json {
                    return Err(transaction_error(
                        CALYX_TRANSACTION_READBACK_MISMATCH,
                        format!("key `{key}` did not read back the committed JSON value"),
                        "inspect the Aster KV CF row for this transaction",
                    )
                    .into());
                }
            }
            PreparedOperation::Delete { key } => {
                if entry["present"] != false {
                    return Err(transaction_error(
                        CALYX_TRANSACTION_READBACK_MISMATCH,
                        format!("key `{key}` remained visible after transactional delete"),
                        "inspect the Aster KV tombstone and MVCC read path",
                    )
                    .into());
                }
            }
        }
    }
    Ok(())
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
            cost_cap_ms: Some(DEFAULT_COST_CAP_MS),
        },
        tenant: TenantId(tenant),
    };
    collection.validate()?;
    Ok(collection)
}

fn open_requested_vault(vault: &str) -> ToolResult<(ResolvedVault, AsterVault)> {
    let home = home_dir()?;
    let resolved = resolve_vault_info(&home, vault)?;
    let vault = AsterVault::open(
        &resolved.path,
        resolved.vault_id,
        vault_salt(resolved.vault_id, &resolved.name),
        VaultOptions::default(),
    )?;
    Ok((resolved, vault))
}

fn conflict(expected: Seq, actual: Seq) -> CalyxError {
    transaction_error(
        CALYX_TRANSACTION_CONFLICT,
        format!("expected_seq {expected} does not match current vault seq {actual}"),
        "read calyx.transaction.state again and retry from the observed latest_seq",
    )
}

fn add_op_context(index: usize, error: CalyxError) -> CalyxError {
    CalyxError {
        code: error.code,
        message: format!("transaction operation {index} failed: {}", error.message),
        remediation: error.remediation,
    }
}

fn transaction_error(
    code: &'static str,
    message: impl Into<String>,
    remediation: &'static str,
) -> CalyxError {
    CalyxError {
        code,
        message: message.into(),
        remediation,
    }
}
