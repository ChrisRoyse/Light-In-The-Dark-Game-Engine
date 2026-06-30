use std::collections::{BTreeMap, BTreeSet};

use calyx_aster::collection::{
    Collection, CollectionMode, DedupPolicy, IsolationLevel, RetentionPolicy, Schema,
    TemporalPolicy, TenantId, TxnPolicy,
};
use calyx_aster::layers::KvLayer;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{CalyxError, Seq};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::schema::{array_schema, integer_schema, object_schema, string_schema};
use crate::server::{ToolError, ToolResult};
use crate::tools::vault::store::{ResolvedVault, home_dir, resolve_vault_info, vault_salt};

use super::schema::version_fields;
use super::{
    CALYX_HISTORY_INVALID_VERSION, CALYX_HISTORY_LIMIT_EXCEEDED, CALYX_HISTORY_NON_UTF8_KEY,
    CALYX_HISTORY_RESTORE_TOO_LARGE, DEFAULT_HISTORY_LIMIT, HISTORY_COST_CAP_MS, HISTORY_LEASE_MS,
    MAX_HISTORY_ROWS, MAX_RESTORE_OPS,
};

#[derive(Deserialize)]
pub(super) struct VaultArgs {
    pub(super) vault: String,
}

#[derive(Deserialize)]
pub(super) struct StateArgs {
    pub(super) vault: String,
    pub(super) collection: String,
    pub(super) namespace: Option<u64>,
    pub(super) tenant: Option<u64>,
    pub(super) snapshot_seq: Option<Seq>,
    pub(super) as_of_millis: Option<u64>,
    pub(super) keys: Option<Vec<String>>,
    pub(super) limit: Option<usize>,
}

#[derive(Deserialize)]
pub(super) struct DiffArgs {
    pub(super) vault: String,
    pub(super) collection: String,
    pub(super) namespace: Option<u64>,
    pub(super) tenant: Option<u64>,
    pub(super) base_snapshot_seq: Option<Seq>,
    pub(super) base_as_of_millis: Option<u64>,
    pub(super) target_snapshot_seq: Option<Seq>,
    pub(super) target_as_of_millis: Option<u64>,
    pub(super) keys: Option<Vec<String>>,
    pub(super) limit: Option<usize>,
}

#[derive(Deserialize)]
pub(super) struct RestoreArgs {
    pub(super) vault: String,
    pub(super) collection: String,
    pub(super) namespace: Option<u64>,
    pub(super) tenant: Option<u64>,
    pub(super) expected_seq: Seq,
    pub(super) source_snapshot_seq: Option<Seq>,
    pub(super) source_as_of_millis: Option<u64>,
    pub(super) limit: Option<usize>,
}

#[derive(Clone, Copy)]
pub(super) struct VersionSpec {
    snapshot_seq: Option<Seq>,
    as_of_millis: Option<u64>,
}

impl VersionSpec {
    pub(super) fn new(
        snapshot_seq: Option<Seq>,
        as_of_millis: Option<u64>,
        label: &str,
    ) -> ToolResult<Self> {
        match (snapshot_seq, as_of_millis) {
            (Some(_), Some(_)) | (None, None) => Err(history_error(
                CALYX_HISTORY_INVALID_VERSION,
                format!("{label} version requires exactly one of snapshot_seq or as_of_millis"),
                "send exactly one version selector",
            )
            .into()),
            _ => Ok(Self {
                snapshot_seq,
                as_of_millis,
            }),
        }
    }

    pub(super) fn snapshot(snapshot_seq: Seq) -> Self {
        Self {
            snapshot_seq: Some(snapshot_seq),
            as_of_millis: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StateEntry {
    value: Value,
    payload: Vec<u8>,
    payload_hash: String,
}

pub(super) enum RestoreOp {
    Put { key: String, value: Vec<u8> },
    Delete { key: String },
}

pub(super) struct DiffOutput {
    pub(super) added: Vec<Value>,
    pub(super) removed: Vec<Value>,
    pub(super) modified: Vec<Value>,
    pub(super) unchanged_count: usize,
}

impl DiffOutput {
    pub(super) fn changed_count(&self) -> usize {
        self.added.len() + self.removed.len() + self.modified.len()
    }
}

pub(super) fn read_version_state(
    vault: &AsterVault,
    collection: &Collection,
    namespace: u64,
    spec: VersionSpec,
    keys: Option<&Vec<String>>,
    limit: usize,
) -> ToolResult<(Value, Vec<Value>, BTreeMap<String, StateEntry>)> {
    with_version(vault, spec, |version| {
        let (entries, map) = if let Some(keys) = keys {
            validate_keys(keys)?;
            read_keys(vault, collection, namespace, version.snapshot_seq, keys)?
        } else {
            read_namespace(vault, collection, namespace, version.snapshot_seq, limit)?
        };
        Ok((version.to_json(), entries, map))
    })
}

pub(super) fn diff_maps(
    base: &BTreeMap<String, StateEntry>,
    target: &BTreeMap<String, StateEntry>,
) -> DiffOutput {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut modified = Vec::new();
    let mut unchanged_count = 0;
    let keys = base
        .keys()
        .chain(target.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    for key in keys {
        match (base.get(&key), target.get(&key)) {
            (None, Some(after)) => added.push(json!({
                "key": key,
                "after": after.value,
                "after_hash": after.payload_hash,
            })),
            (Some(before), None) => removed.push(json!({
                "key": key,
                "before": before.value,
                "before_hash": before.payload_hash,
            })),
            (Some(before), Some(after)) if before.payload != after.payload => {
                modified.push(json!({
                    "key": key,
                    "before": before.value,
                    "after": after.value,
                    "before_hash": before.payload_hash,
                    "after_hash": after.payload_hash,
                }));
            }
            (Some(_), Some(_)) => unchanged_count += 1,
            (None, None) => {}
        }
    }
    DiffOutput {
        added,
        removed,
        modified,
        unchanged_count,
    }
}

pub(super) fn restore_ops(
    current: &BTreeMap<String, StateEntry>,
    source: &BTreeMap<String, StateEntry>,
) -> ToolResult<Vec<RestoreOp>> {
    let mut ops = Vec::new();
    let keys = current
        .keys()
        .chain(source.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    for key in keys {
        match (current.get(&key), source.get(&key)) {
            (None, Some(after)) => ops.push(RestoreOp::Put {
                key,
                value: after.payload.clone(),
            }),
            (Some(_), None) => ops.push(RestoreOp::Delete { key }),
            (Some(before), Some(after)) if before.payload != after.payload => {
                ops.push(RestoreOp::Put {
                    key,
                    value: after.payload.clone(),
                });
            }
            _ => {}
        }
    }
    if ops.len() > MAX_RESTORE_OPS {
        return Err(history_error(
            CALYX_HISTORY_RESTORE_TOO_LARGE,
            format!(
                "restore requires {} edits; maximum atomic restore size is {MAX_RESTORE_OPS}",
                ops.len()
            ),
            "restore a narrower key set or split the project namespace",
        )
        .into());
    }
    Ok(ops)
}

pub(super) fn checked_limit(limit: Option<usize>) -> ToolResult<usize> {
    let limit = limit.unwrap_or(DEFAULT_HISTORY_LIMIT);
    if limit == 0 || limit > MAX_HISTORY_ROWS {
        return Err(history_error(
            CALYX_HISTORY_LIMIT_EXCEEDED,
            format!("history limit must be 1..={MAX_HISTORY_ROWS}, got {limit}"),
            "choose a bounded positive history read limit",
        )
        .into());
    }
    Ok(limit)
}

pub(super) fn kv_collection(name: &str, tenant: u64) -> ToolResult<Collection> {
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
            cost_cap_ms: Some(HISTORY_COST_CAP_MS),
        },
        tenant: TenantId(tenant),
    };
    collection.validate()?;
    Ok(collection)
}

pub(super) fn open_requested_vault(vault: &str) -> ToolResult<(ResolvedVault, AsterVault)> {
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

pub(super) fn history_error(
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

pub(super) fn state_schema() -> Value {
    let mut fields = vec![
        ("vault", string_schema(), true),
        ("collection", string_schema(), true),
        ("namespace", integer_schema(), false),
        ("tenant", integer_schema(), false),
        ("keys", array_schema(string_schema()), false),
        ("limit", integer_schema(), false),
    ];
    fields.extend(version_fields());
    object_schema(&fields)
}

pub(super) fn diff_schema() -> Value {
    object_schema(&[
        ("vault", string_schema(), true),
        ("collection", string_schema(), true),
        ("namespace", integer_schema(), false),
        ("tenant", integer_schema(), false),
        ("base_snapshot_seq", integer_schema(), false),
        ("base_as_of_millis", integer_schema(), false),
        ("target_snapshot_seq", integer_schema(), false),
        ("target_as_of_millis", integer_schema(), false),
        ("keys", array_schema(string_schema()), false),
        ("limit", integer_schema(), false),
    ])
}

pub(super) fn restore_schema() -> Value {
    object_schema(&[
        ("vault", string_schema(), true),
        ("collection", string_schema(), true),
        ("expected_seq", integer_schema(), true),
        ("namespace", integer_schema(), false),
        ("tenant", integer_schema(), false),
        ("source_snapshot_seq", integer_schema(), false),
        ("source_as_of_millis", integer_schema(), false),
        ("limit", integer_schema(), false),
    ])
}

fn read_keys(
    vault: &AsterVault,
    collection: &Collection,
    namespace: u64,
    snapshot: Seq,
    keys: &[String],
) -> ToolResult<(Vec<Value>, BTreeMap<String, StateEntry>)> {
    let layer = KvLayer::new(vault);
    let mut entries = Vec::with_capacity(keys.len());
    let mut map = BTreeMap::new();
    for key in keys {
        let payload = layer.kv_get_at(snapshot, collection, namespace, key.as_bytes())?;
        let entry = entry_from_payload(key.clone(), payload)?;
        if let Some(state) = entry.1 {
            map.insert(key.clone(), state);
        }
        entries.push(entry.0);
    }
    Ok((entries, map))
}

fn read_namespace(
    vault: &AsterVault,
    collection: &Collection,
    namespace: u64,
    snapshot: Seq,
    limit: usize,
) -> ToolResult<(Vec<Value>, BTreeMap<String, StateEntry>)> {
    let layer = KvLayer::new(vault);
    let rows = layer.kv_namespace_at(snapshot, collection, namespace, limit.saturating_add(1))?;
    if rows.len() > limit {
        return Err(history_error(
            CALYX_HISTORY_LIMIT_EXCEEDED,
            format!("history state exceeded limit {limit}"),
            "increase limit up to the maximum or narrow the key set",
        )
        .into());
    }
    let mut entries = Vec::with_capacity(rows.len());
    let mut map = BTreeMap::new();
    for (key, payload) in rows {
        let key = String::from_utf8(key).map_err(|error| {
            history_error(
                CALYX_HISTORY_NON_UTF8_KEY,
                format!("project history key is not UTF-8: {error}"),
                "repair the authoring keyspace before exposing it through MCP",
            )
        })?;
        let entry = entry_from_payload(key.clone(), Some(payload))?;
        if let Some(state) = entry.1 {
            map.insert(key, state);
        }
        entries.push(entry.0);
    }
    Ok((entries, map))
}

fn entry_from_payload(
    key: String,
    payload: Option<Vec<u8>>,
) -> ToolResult<(Value, Option<StateEntry>)> {
    let Some(payload) = payload else {
        return Ok((
            json!({
                "key": key,
                "present": false,
                "value": Value::Null,
                "payload_hash": Value::Null,
                "payload_bytes": Value::Null,
            }),
            None,
        ));
    };
    let value = serde_json::from_slice::<Value>(&payload).map_err(|error| {
        CalyxError::aster_corrupt_shard(format!(
            "history payload for key `{key}` is not JSON: {error}"
        ))
    })?;
    let payload_hash = blake3::hash(&payload).to_hex().to_string();
    Ok((
        json!({
            "key": key,
            "present": true,
            "value": value,
            "payload_hash": payload_hash,
            "payload_bytes": payload.len(),
        }),
        Some(StateEntry {
            value,
            payload,
            payload_hash,
        }),
    ))
}

#[derive(Clone, Copy)]
struct ResolvedVersion {
    snapshot_seq: Seq,
    as_of_millis: Option<u64>,
    latest_seq: Seq,
}

impl ResolvedVersion {
    fn to_json(self) -> Value {
        json!({
            "snapshot_seq": self.snapshot_seq,
            "as_of_millis": self.as_of_millis,
            "latest_seq": self.latest_seq,
        })
    }
}

fn with_version<T>(
    vault: &AsterVault,
    spec: VersionSpec,
    read: impl FnOnce(ResolvedVersion) -> ToolResult<T>,
) -> ToolResult<T> {
    let latest_seq = vault.latest_seq();
    if let Some(t_millis) = spec.as_of_millis {
        let snapshot = vault.as_of(t_millis)?;
        let version = ResolvedVersion {
            snapshot_seq: snapshot.seqno(),
            as_of_millis: Some(t_millis),
            latest_seq,
        };
        return read(version);
    }
    let snapshot_seq = spec.snapshot_seq.expect("validated version spec");
    if snapshot_seq > latest_seq {
        return Err(history_error(
            CALYX_HISTORY_INVALID_VERSION,
            format!("snapshot_seq {snapshot_seq} is ahead of latest_seq {latest_seq}"),
            "read a version that exists in the vault timeline",
        )
        .into());
    }
    let _guard = LeaseGuard::new(vault, snapshot_seq);
    read(ResolvedVersion {
        snapshot_seq,
        as_of_millis: None,
        latest_seq,
    })
}

struct LeaseGuard<'a> {
    vault: &'a AsterVault,
    lease_id: u64,
}

impl<'a> LeaseGuard<'a> {
    fn new(vault: &'a AsterVault, snapshot_seq: Seq) -> Self {
        Self {
            vault,
            lease_id: vault.pin_reader_at(snapshot_seq, HISTORY_LEASE_MS),
        }
    }
}

impl Drop for LeaseGuard<'_> {
    fn drop(&mut self) {
        let _ = self.vault.release_reader(self.lease_id);
    }
}

fn validate_keys(keys: &[String]) -> ToolResult<()> {
    if keys.is_empty() || keys.len() > MAX_HISTORY_ROWS {
        return Err(history_error(
            CALYX_HISTORY_LIMIT_EXCEEDED,
            format!("key set must contain 1..={MAX_HISTORY_ROWS} keys"),
            "send a bounded non-empty key list",
        )
        .into());
    }
    let mut seen = BTreeSet::new();
    for key in keys {
        if !seen.insert(key.as_str()) {
            return Err(ToolError::invalid_params(format!(
                "duplicate history key `{key}`"
            )));
        }
    }
    Ok(())
}
