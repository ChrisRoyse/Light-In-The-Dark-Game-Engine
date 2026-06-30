//! Loom reactive subscription MCP tools.

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use calyx_aster::cf::{ColumnFamily, ledger_key};
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{CalyxError, CxId, LedgerRef, SystemClock, VaultStore};
use calyx_ledger::decode as decode_ledger;
use calyx_loom::{
    CALYX_REACTIVE_CYCLE_GUARDED, ReactiveEngine, ReactiveRowKind, ReactiveSignalSet,
    SubscriptionId, TriggerCondition, decode_audit_entry, decode_trigger_fired, loom_error,
    reactive_row_key,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::protocol::ToolDef;
use crate::schema::{integer_schema, number_schema, object_schema, string_schema};
use crate::server::{McpServer, Tool, ToolError, ToolResult};
use crate::tools::vault::store::{ResolvedVault, home_dir, resolve_vault_info, vault_salt};

type SharedHub = Arc<Mutex<ReactiveHub>>;

pub fn register(server: &mut McpServer) -> Result<(), CalyxError> {
    let hub = Arc::new(Mutex::new(ReactiveHub::default()));
    server.register(Box::new(SubscribeTool(Arc::clone(&hub))))?;
    server.register(Box::new(EvaluateTool(Arc::clone(&hub))))?;
    server.register(Box::new(DrainTool(Arc::clone(&hub))))?;
    server.register(Box::new(UnsubscribeTool(Arc::clone(&hub))))?;
    server.register(Box::new(StateTool(hub)))?;
    Ok(())
}

struct SubscribeTool(SharedHub);
struct EvaluateTool(SharedHub);
struct DrainTool(SharedHub);
struct UnsubscribeTool(SharedHub);
struct StateTool(SharedHub);

impl Tool for SubscribeTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.reactive.subscribe",
            "subscribe to a Loom reactive trigger",
            "create a live push subscription backed by a durable subscription ledger row",
            condition_schema(&[("owner", string_schema(), false)]),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: SubscribeArgs = decode("calyx.reactive.subscribe", params)?;
        let condition = args.condition()?;
        let (resolved, vault) = open_requested_vault(&args.vault)?;
        let mut hub = lock_hub(&self.0)?;
        let engine = hub.engine_mut(&resolved);
        let subscription_id = engine.subscribe_durable(&vault, condition.clone(), args.owner)?;
        vault.flush()?;
        Ok(json!({
            "status": "subscribed",
            "vault_id": resolved.vault_id.to_string(),
            "subscription_id": subscription_id.to_string(),
            "condition": condition,
            "runtime": hub.runtime_state(&resolved),
        }))
    }

    fn requires_authn(&self) -> bool {
        true
    }
}

impl Tool for EvaluateTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.reactive.evaluate",
            "evaluate reactive subscriptions after a source mutation",
            "after an ingest or recurrence mutation, push matching events to subscribers and persist Reactive CF rows",
            object_schema(&[
                ("vault", string_schema(), true),
                ("cx_id", string_schema(), true),
                ("ledger_seq", integer_schema(), true),
                ("causation_id", string_schema(), false),
                ("remaining_hops", integer_schema(), false),
            ]),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: EvaluateArgs = decode("calyx.reactive.evaluate", params)?;
        let cx_id = parse_cx_id(&args.cx_id, "cx_id")?;
        let (resolved, vault) = open_requested_vault(&args.vault)?;
        let ledger_ref = ledger_ref_for_seq(&vault, args.ledger_seq)?;
        let mut hub = lock_hub(&self.0)?;
        let token = hub.enter_causation(args.causation_id.as_deref(), args.remaining_hops)?;
        let result = {
            let engine = hub.engine_mut(&resolved);
            let signals = ReactiveSignalSet::new(&vault);
            engine.evaluate_post_ingest_durable(&vault, cx_id, ledger_ref, &signals)
        };
        hub.exit_causation(token);
        let fired = result?;
        vault.flush()?;
        Ok(json!({
            "status": "evaluated",
            "vault_id": resolved.vault_id.to_string(),
            "fired": fired,
            "runtime": hub.runtime_state(&resolved),
        }))
    }

    fn requires_authn(&self) -> bool {
        true
    }
}

impl Tool for DrainTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.reactive.drain",
            "drain pushed reactive events for one subscription",
            "read and clear live subscription deltas; fails closed if the drain buffer overflowed",
            object_schema(&[
                ("vault", string_schema(), true),
                ("subscription_id", string_schema(), true),
            ]),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: SubscriptionArgs = decode("calyx.reactive.drain", params)?;
        let resolved = resolve_requested_vault(&args.vault)?;
        let id = parse_subscription_id(&args.subscription_id)?;
        let mut hub = lock_hub(&self.0)?;
        let events = hub.engine_mut(&resolved).observe_delta(id)?;
        Ok(json!({
            "subscription_id": id.to_string(),
            "events": events,
            "drained": true,
            "runtime": hub.runtime_state(&resolved),
        }))
    }

    fn requires_authn(&self) -> bool {
        true
    }
}

impl Tool for UnsubscribeTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.reactive.unsubscribe",
            "remove a Loom reactive subscription",
            "unsubscribe and append a durable subscription removal ledger row",
            object_schema(&[
                ("vault", string_schema(), true),
                ("subscription_id", string_schema(), true),
            ]),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: SubscriptionArgs = decode("calyx.reactive.unsubscribe", params)?;
        let (resolved, vault) = open_requested_vault(&args.vault)?;
        let id = parse_subscription_id(&args.subscription_id)?;
        let mut hub = lock_hub(&self.0)?;
        hub.engine_mut(&resolved).unsubscribe_durable(&vault, id)?;
        vault.flush()?;
        Ok(json!({
            "status": "unsubscribed",
            "subscription_id": id.to_string(),
            "runtime": hub.runtime_state(&resolved),
        }))
    }

    fn requires_authn(&self) -> bool {
        true
    }
}

impl Tool for StateTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.reactive.state",
            "read Loom reactive runtime and durable state",
            "inspect live subscription counts plus Aster Reactive CF and subscription ledger rows",
            object_schema(&[("vault", string_schema(), true)]),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: VaultArgs = decode("calyx.reactive.state", params)?;
        let (resolved, vault) = open_requested_vault(&args.vault)?;
        let runtime = lock_hub(&self.0)?.runtime_state(&resolved);
        let durable = durable_state(&vault)?;
        Ok(json!({
            "vault_id": resolved.vault_id.to_string(),
            "runtime": runtime,
            "durable": durable,
        }))
    }

    fn requires_authn(&self) -> bool {
        false
    }
}

#[derive(Default)]
struct ReactiveHub {
    engines: HashMap<String, ReactiveEngine>,
    active_causations: HashSet<String>,
}

impl ReactiveHub {
    fn engine_mut(&mut self, resolved: &ResolvedVault) -> &mut ReactiveEngine {
        let key = vault_key(resolved);
        self.engines
            .entry(key)
            .or_insert_with(|| ReactiveEngine::new(Arc::new(SystemClock)))
    }

    fn runtime_state(&self, resolved: &ResolvedVault) -> Value {
        self.engines.get(&vault_key(resolved)).map_or_else(
            || {
                json!({
                    "registered_triggers": 0,
                    "subscriptions": 0,
                    "queued_events": 0,
                    "audit_rows": 0,
                })
            },
            |engine| {
                json!({
                    "registered_triggers": engine.registry().len(),
                    "subscriptions": engine.subscriptions().len(),
                    "queued_events": engine.queue().len(),
                    "audit_rows": engine.audit_log().len(),
                })
            },
        )
    }

    fn enter_causation(
        &mut self,
        id: Option<&str>,
        remaining_hops: Option<u8>,
    ) -> ToolResult<Option<String>> {
        if remaining_hops == Some(0) {
            return Err(loom_error(
                CALYX_REACTIVE_CYCLE_GUARDED,
                "reactive causation remaining_hops is 0",
            )
            .into());
        }
        let Some(raw) = id else {
            return Ok(None);
        };
        if raw.trim().is_empty() {
            return Err(ToolError::invalid_params("causation_id must not be empty"));
        }
        if !self.active_causations.insert(raw.to_string()) {
            return Err(loom_error(
                CALYX_REACTIVE_CYCLE_GUARDED,
                format!("reactive causation {raw} is already active"),
            )
            .into());
        }
        Ok(Some(raw.to_string()))
    }

    fn exit_causation(&mut self, token: Option<String>) {
        if let Some(id) = token {
            self.active_causations.remove(&id);
        }
    }
}

#[derive(Deserialize)]
struct SubscribeArgs {
    vault: String,
    kind: String,
    series: Option<String>,
    min_occurrences: Option<u32>,
    tau_override: Option<f32>,
    slot: Option<u16>,
    drift_threshold: Option<f32>,
    owner: Option<String>,
}

impl SubscribeArgs {
    fn condition(&self) -> ToolResult<TriggerCondition> {
        condition_from_parts(
            &self.kind,
            self.series.as_deref(),
            self.min_occurrences,
            self.tau_override,
            self.slot,
            self.drift_threshold,
        )
    }
}

#[derive(Deserialize)]
struct EvaluateArgs {
    vault: String,
    cx_id: String,
    ledger_seq: u64,
    causation_id: Option<String>,
    remaining_hops: Option<u8>,
}

#[derive(Deserialize)]
struct SubscriptionArgs {
    vault: String,
    subscription_id: String,
}

#[derive(Deserialize)]
struct VaultArgs {
    vault: String,
}

fn condition_from_parts(
    kind: &str,
    series: Option<&str>,
    min_occurrences: Option<u32>,
    tau_override: Option<f32>,
    slot: Option<u16>,
    drift_threshold: Option<f32>,
) -> ToolResult<TriggerCondition> {
    match kind {
        "event_recurs" => Ok(TriggerCondition::EventRecurs {
            series: parse_cx_id(
                series.ok_or_else(|| ToolError::invalid_params("series is required"))?,
                "series",
            )?,
            min_occurrences: min_occurrences
                .filter(|value| *value > 0)
                .ok_or_else(|| ToolError::invalid_params("min_occurrences must be > 0"))?,
        }),
        "new_region" => {
            if tau_override.is_some_and(|value| !value.is_finite() || value < 0.0) {
                return Err(ToolError::invalid_params(
                    "tau_override must be finite and non-negative",
                ));
            }
            Ok(TriggerCondition::NewRegion { tau_override })
        }
        "drift_detected" => {
            let threshold = drift_threshold
                .filter(|value| value.is_finite() && *value >= 0.0)
                .ok_or_else(|| {
                    ToolError::invalid_params("drift_threshold must be finite and non-negative")
                })?;
            Ok(TriggerCondition::DriftDetected {
                slot: calyx_core::SlotId::new(
                    slot.ok_or_else(|| ToolError::invalid_params("slot is required"))?,
                ),
                drift_threshold: threshold,
            })
        }
        other => Err(ToolError::invalid_params(format!(
            "unknown reactive condition kind {other}"
        ))),
    }
}

fn open_requested_vault(vault: &str) -> ToolResult<(ResolvedVault, AsterVault<SystemClock>)> {
    let resolved = resolve_requested_vault(vault)?;
    let vault = AsterVault::open(
        &resolved.path,
        resolved.vault_id,
        vault_salt(resolved.vault_id, &resolved.name),
        VaultOptions::default(),
    )?;
    Ok((resolved, vault))
}

fn resolve_requested_vault(vault: &str) -> ToolResult<ResolvedVault> {
    resolve_vault_info(&home_dir()?, vault)
}

fn ledger_ref_for_seq(vault: &AsterVault<SystemClock>, seq: u64) -> ToolResult<LedgerRef> {
    let bytes = vault
        .read_cf_at(vault.snapshot(), ColumnFamily::Ledger, &ledger_key(seq))?
        .ok_or_else(|| {
            CalyxError::ledger_chain_broken(format!("ledger row seq={seq} does not exist"))
        })?;
    let entry = decode_ledger(&bytes)?;
    if entry.seq != seq {
        return Err(CalyxError::ledger_corrupt(format!(
            "ledger key seq={seq} decoded as seq={}",
            entry.seq
        ))
        .into());
    }
    Ok(LedgerRef {
        seq,
        hash: entry.entry_hash,
    })
}

fn durable_state(vault: &AsterVault<SystemClock>) -> ToolResult<Value> {
    let mut audit_rows = 0usize;
    let mut fired_rows = 0usize;
    let mut warning_rows = 0usize;
    for (key, value) in vault.scan_cf_at(vault.snapshot(), ColumnFamily::Reactive)? {
        match reactive_row_key(&key)?.kind {
            ReactiveRowKind::Audit => {
                audit_rows += 1;
                if decode_audit_entry(&value)?.code.is_some() {
                    warning_rows += 1;
                }
            }
            ReactiveRowKind::Fired => {
                fired_rows += 1;
                decode_trigger_fired(&value)?;
            }
        }
    }
    let subscription_actions = vault
        .scan_cf_at(vault.snapshot(), ColumnFamily::Ledger)?
        .into_iter()
        .filter_map(|(_, bytes)| decode_ledger(&bytes).ok())
        .filter_map(|entry| serde_json::from_slice::<Value>(&entry.payload).ok())
        .filter(|payload| payload["tag"] == "reactive_subscription_v1")
        .map(|payload| payload["action"].as_str().unwrap_or("UNKNOWN").to_string())
        .collect::<Vec<_>>();
    Ok(json!({
        "reactive_cf": {
            "audit_rows": audit_rows,
            "fired_rows": fired_rows,
            "warning_rows": warning_rows,
        },
        "subscription_ledger_actions": subscription_actions,
    }))
}

fn parse_cx_id(value: &str, field: &str) -> ToolResult<CxId> {
    CxId::from_str(value)
        .map_err(|error| ToolError::invalid_params(format!("parse {field} {value}: {error}")))
}

fn parse_subscription_id(value: &str) -> ToolResult<SubscriptionId> {
    SubscriptionId::from_str(value).map_err(|error| {
        ToolError::invalid_params(format!("parse subscription_id {value}: {error}"))
    })
}

fn lock_hub(hub: &SharedHub) -> ToolResult<std::sync::MutexGuard<'_, ReactiveHub>> {
    hub.lock()
        .map_err(|_| CalyxError::backpressure("reactive hub lock poisoned").into())
}

fn vault_key(resolved: &ResolvedVault) -> String {
    resolved.vault_id.to_string()
}

fn condition_schema(extra: &[(&str, Value, bool)]) -> Value {
    let mut props = vec![
        ("vault", string_schema(), true),
        (
            "kind",
            enum_string(&["event_recurs", "new_region", "drift_detected"]),
            true,
        ),
        ("series", string_schema(), false),
        ("min_occurrences", integer_schema(), false),
        ("tau_override", number_schema(), false),
        ("slot", integer_schema(), false),
        ("drift_threshold", number_schema(), false),
    ];
    props.extend_from_slice(extra);
    object_schema(&props)
}

fn enum_string(values: &[&str]) -> Value {
    json!({ "type": "string", "enum": values })
}

fn decode<T: DeserializeOwned>(tool: &str, params: Value) -> ToolResult<T> {
    serde_json::from_value(params)
        .map_err(|err| ToolError::invalid_params(format!("{tool} invalid arguments: {err}")))
}

fn def(name: &str, description: &str, use_when: &str, input_schema: Value) -> ToolDef {
    ToolDef {
        name: name.to_string(),
        description: description.to_string(),
        use_when: use_when.to_string(),
        input_schema,
    }
}
