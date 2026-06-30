//! Project history, diff, and restore tools over Aster MVCC snapshots.

mod schema;
mod support;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use calyx_aster::collection::IsolationLevel;
use calyx_aster::timetravel::read_all;
use calyx_aster::txn::TxnHandle;
use calyx_core::CalyxError;
use serde_json::{Value, json};

use crate::protocol::ToolDef;
use crate::schema::{object_schema, string_schema};
use crate::server::{McpServer, Tool, ToolResult};
use crate::tools::vault::store::ResolvedVault;

use self::schema::{decode, def};
use self::support::{
    DiffArgs, RestoreArgs, RestoreOp, StateArgs, VaultArgs, VersionSpec, checked_limit, diff_maps,
    diff_schema, history_error, kv_collection, open_requested_vault, read_version_state,
    restore_ops, restore_schema, state_schema,
};

const MAX_HISTORY_ROWS: usize = 1_000;
const MAX_RESTORE_OPS: usize = 100;
const DEFAULT_HISTORY_LIMIT: usize = 200;
const HISTORY_LEASE_MS: u64 = 60_000;
const HISTORY_COST_CAP_MS: u32 = 1_000;
const HISTORY_TIMEOUT_MS: u64 = 2_000;

const CALYX_HISTORY_INVALID_VERSION: &str = "CALYX_HISTORY_INVALID_VERSION";
const CALYX_HISTORY_LIMIT_EXCEEDED: &str = "CALYX_HISTORY_LIMIT_EXCEEDED";
const CALYX_HISTORY_NON_UTF8_KEY: &str = "CALYX_HISTORY_NON_UTF8_KEY";
const CALYX_HISTORY_CONFLICT: &str = "CALYX_HISTORY_CONFLICT";
const CALYX_HISTORY_RESTORE_TOO_LARGE: &str = "CALYX_HISTORY_RESTORE_TOO_LARGE";
const CALYX_HISTORY_READBACK_MISMATCH: &str = "CALYX_HISTORY_READBACK_MISMATCH";

type SharedHub = Arc<Mutex<HistoryHub>>;

pub fn register(server: &mut McpServer) -> Result<(), CalyxError> {
    let hub = Arc::new(Mutex::new(HistoryHub::default()));
    server.register(Box::new(TimelineTool))?;
    server.register(Box::new(StateTool))?;
    server.register(Box::new(DiffTool))?;
    server.register(Box::new(RestoreTool(hub)))?;
    Ok(())
}

struct TimelineTool;
struct StateTool;
struct DiffTool;
struct RestoreTool(SharedHub);

impl Tool for TimelineTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.history.timeline",
            "read the Aster MVCC project timeline",
            "list the time-index entries that map wall-clock commits to MVCC sequence numbers",
            object_schema(&[("vault", string_schema(), true)]),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: VaultArgs = decode("calyx.history.timeline", params)?;
        let (resolved, vault) = open_requested_vault(&args.vault)?;
        let entries = read_all(&vault)?;
        Ok(json!({
            "vault_id": resolved.vault_id.to_string(),
            "vault": resolved.name,
            "latest_seq": vault.latest_seq(),
            "entry_count": entries.len(),
            "source_of_truth": "Aster TimeIndex CF rows read at latest seq",
            "entries": entries.iter().map(|entry| json!({
                "millis": entry.millis,
                "seqno": entry.seqno,
            })).collect::<Vec<_>>(),
        }))
    }

    fn requires_authn(&self) -> bool {
        false
    }
}

impl Tool for StateTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.history.state",
            "read project KV state at one version",
            "time-travel to a snapshot/as-of timestamp and read committed authoring state",
            state_schema(),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: StateArgs = decode("calyx.history.state", params)?;
        let (resolved, vault) = open_requested_vault(&args.vault)?;
        let collection = kv_collection(&args.collection, args.tenant.unwrap_or_default())?;
        let spec = VersionSpec::new(args.snapshot_seq, args.as_of_millis, "state")?;
        let limit = checked_limit(args.limit)?;
        let (version, entries, _map) = read_version_state(
            &vault,
            &collection,
            args.namespace.unwrap_or_default(),
            spec,
            args.keys.as_ref(),
            limit,
        )?;
        Ok(json!({
            "vault_id": resolved.vault_id.to_string(),
            "vault": resolved.name,
            "collection": collection.name,
            "namespace": args.namespace.unwrap_or_default(),
            "tenant": args.tenant.unwrap_or_default(),
            "source_of_truth": "Aster KV CF rows read at the requested MVCC snapshot",
            "version": version,
            "entry_count": entries.len(),
            "entries": entries,
        }))
    }

    fn requires_authn(&self) -> bool {
        false
    }
}

impl Tool for DiffTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.history.diff",
            "diff project KV state between two versions",
            "compare two MVCC snapshots and report added, removed, and modified authoring keys",
            diff_schema(),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: DiffArgs = decode("calyx.history.diff", params)?;
        let (resolved, vault) = open_requested_vault(&args.vault)?;
        let collection = kv_collection(&args.collection, args.tenant.unwrap_or_default())?;
        let base = VersionSpec::new(args.base_snapshot_seq, args.base_as_of_millis, "base")?;
        let target =
            VersionSpec::new(args.target_snapshot_seq, args.target_as_of_millis, "target")?;
        let limit = checked_limit(args.limit)?;
        let (base_version, _, base_map) = read_version_state(
            &vault,
            &collection,
            args.namespace.unwrap_or_default(),
            base,
            args.keys.as_ref(),
            limit,
        )?;
        let (target_version, _, target_map) = read_version_state(
            &vault,
            &collection,
            args.namespace.unwrap_or_default(),
            target,
            args.keys.as_ref(),
            limit,
        )?;
        let diff = diff_maps(&base_map, &target_map);
        Ok(json!({
            "vault_id": resolved.vault_id.to_string(),
            "vault": resolved.name,
            "collection": collection.name,
            "namespace": args.namespace.unwrap_or_default(),
            "tenant": args.tenant.unwrap_or_default(),
            "source_of_truth": "Aster KV CF rows read independently at both MVCC snapshots",
            "base_version": base_version,
            "target_version": target_version,
            "added": diff.added,
            "removed": diff.removed,
            "modified": diff.modified,
            "unchanged_count": diff.unchanged_count,
            "changed_count": diff.changed_count(),
        }))
    }

    fn requires_authn(&self) -> bool {
        false
    }
}

impl Tool for RestoreTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.history.restore",
            "restore project KV state from one version",
            "perform deep undo/redo by making latest state match a prior MVCC snapshot after an expected-seq check",
            restore_schema(),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: RestoreArgs = decode("calyx.history.restore", params)?;
        let (resolved, vault) = open_requested_vault(&args.vault)?;
        let latest_seq = vault.latest_seq();
        if args.expected_seq != latest_seq {
            return Err(history_error(
                CALYX_HISTORY_CONFLICT,
                format!(
                    "expected_seq {} does not match latest_seq {latest_seq}",
                    args.expected_seq
                ),
                "read calyx.history.timeline/state again and retry from the current latest seq",
            )
            .into());
        }
        let collection = kv_collection(&args.collection, args.tenant.unwrap_or_default())?;
        let source =
            VersionSpec::new(args.source_snapshot_seq, args.source_as_of_millis, "source")?;
        let limit = checked_limit(args.limit)?;
        let (source_version, source_entries, source_map) = read_version_state(
            &vault,
            &collection,
            args.namespace.unwrap_or_default(),
            source,
            None,
            limit,
        )?;
        let current_spec = VersionSpec::snapshot(args.expected_seq);
        let (current_version, current_entries, current_map) = read_version_state(
            &vault,
            &collection,
            args.namespace.unwrap_or_default(),
            current_spec,
            None,
            limit,
        )?;
        let restore_ops = restore_ops(&current_map, &source_map)?;
        if restore_ops.is_empty() {
            return Ok(json!({
                "status": "unchanged",
                "vault_id": resolved.vault_id.to_string(),
                "vault": resolved.name,
                "collection": collection.name,
                "namespace": args.namespace.unwrap_or_default(),
                "tenant": args.tenant.unwrap_or_default(),
                "expected_seq": args.expected_seq,
                "source_version": source_version,
                "current_version": current_version,
                "operation_count": 0,
                "source": source_entries,
                "before": current_entries,
            }));
        }
        let handle = self.handle(&resolved)?;
        let mut txn = handle.begin_on(
            &vault,
            IsolationLevel::Serializable,
            Some(HISTORY_COST_CAP_MS),
            Duration::from_millis(HISTORY_TIMEOUT_MS),
        )?;
        for op in &restore_ops {
            match op {
                RestoreOp::Put { key, value } => txn.kv_set(
                    &vault,
                    &collection,
                    args.namespace.unwrap_or_default(),
                    key.as_bytes(),
                    value,
                    None,
                )?,
                RestoreOp::Delete { key } => txn.kv_delete(
                    &vault,
                    &collection,
                    args.namespace.unwrap_or_default(),
                    key.as_bytes(),
                )?,
            }
        }
        if vault.latest_seq() != latest_seq {
            txn.rollback()?;
            return Err(history_error(
                CALYX_HISTORY_CONFLICT,
                format!(
                    "latest_seq changed from {latest_seq} to {}",
                    vault.latest_seq()
                ),
                "retry restore after reading the new latest project state",
            )
            .into());
        }
        let commit_seq = txn.commit(&vault)?;
        vault.flush()?;
        let (_, after_entries, after_map) = read_version_state(
            &vault,
            &collection,
            args.namespace.unwrap_or_default(),
            VersionSpec::snapshot(commit_seq),
            None,
            limit,
        )?;
        if after_map != source_map {
            return Err(history_error(
                CALYX_HISTORY_READBACK_MISMATCH,
                "restore committed but readback did not match source snapshot",
                "inspect Aster KV CF rows and WAL for restore commit drift",
            )
            .into());
        }
        Ok(json!({
            "status": "restored",
            "vault_id": resolved.vault_id.to_string(),
            "vault": resolved.name,
            "collection": collection.name,
            "namespace": args.namespace.unwrap_or_default(),
            "tenant": args.tenant.unwrap_or_default(),
            "expected_seq": args.expected_seq,
            "commit_seq": commit_seq,
            "operation_count": restore_ops.len(),
            "source_version": source_version,
            "current_version": current_version,
            "source": source_entries,
            "before": current_entries,
            "after": after_entries,
            "source_of_truth": "Aster KV CF rows re-read after restore commit",
        }))
    }

    fn requires_authn(&self) -> bool {
        true
    }
}

impl RestoreTool {
    fn handle(&self, resolved: &ResolvedVault) -> ToolResult<TxnHandle> {
        let mut hub = self
            .0
            .lock()
            .map_err(|_| CalyxError::backpressure("history hub lock poisoned"))?;
        Ok(hub.handle(resolved))
    }
}

#[derive(Default)]
struct HistoryHub {
    handles: HashMap<String, TxnHandle>,
}

impl HistoryHub {
    fn handle(&mut self, resolved: &ResolvedVault) -> TxnHandle {
        self.handles
            .entry(resolved.vault_id.to_string())
            .or_insert_with(|| TxnHandle::new(resolved.vault_id))
            .clone()
    }
}
