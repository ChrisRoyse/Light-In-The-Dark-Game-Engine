use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::MutexGuard;

use calyx_aster::dedup::EpochSecs;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{
    AuthN, Constellation, CxFlags, CxId, InputRef, LedgerRef, Modality, SystemClock, VaultStore,
};
use calyx_ledger::{ActorId, EntryKind, SubjectId};
use calyx_loom::recurrence::{OccurrenceContext, SeriesStore};
use serde_json::{Value, json};

use crate::jsonrpc::decode_jsonrpc_request;
use crate::protocol::JsonRpcError;
use crate::server::McpServer;
use crate::tools::test_support::ENV_LOCK;
use crate::tools::vault::store::{home_dir, resolve_vault_info, vault_salt};

struct TestEnv {
    home: PathBuf,
    old_home: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TestEnv {
    fn new(name: &str) -> Self {
        let guard = ENV_LOCK.lock().unwrap();
        let home =
            std::env::temp_dir().join(format!("calyx-mcp-reactive-{name}-{}", std::process::id()));
        if home.exists() {
            fs::remove_dir_all(&home).expect("remove stale test home");
        }
        fs::create_dir_all(&home).expect("create test home");
        let old_home = std::env::var_os("CALYX_HOME");
        unsafe {
            std::env::set_var("CALYX_HOME", &home);
        }
        Self {
            home,
            old_home,
            _guard: guard,
        }
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        match &self.old_home {
            Some(value) => unsafe {
                std::env::set_var("CALYX_HOME", value);
            },
            None => unsafe {
                std::env::remove_var("CALYX_HOME");
            },
        }
        if self.home.starts_with(std::env::temp_dir()) {
            let _ = fs::remove_dir_all(&self.home);
        }
    }
}

fn server() -> McpServer {
    let mut server = McpServer::new();
    crate::tools::register_all(&mut server).unwrap();
    server
}

fn authn() -> AuthN {
    AuthN::InProcess {
        host_app_id: "calyx-mcp-reactive-test".into(),
    }
}

fn call_ok(server: &McpServer, id: u64, name: &str, arguments: Value) -> Value {
    let request = decode_jsonrpc_request(
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let authn = authn();
    let response = server.dispatch_with_authn(request, Some(&authn));
    assert!(response.error.is_none(), "{:?}", response.error);
    let result = response.result.unwrap();
    let text = result["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap()
}

fn call_err(server: &McpServer, id: u64, name: &str, arguments: Value) -> JsonRpcError {
    let request = decode_jsonrpc_request(
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let authn = authn();
    server
        .dispatch_with_authn(request, Some(&authn))
        .error
        .unwrap()
}

#[test]
fn reactive_tools_push_update_and_unsubscribe_stops_delivery() {
    let _env = TestEnv::new("push-unsubscribe");
    let server = server();
    call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));
    let (vault, series) = prepared_series("v", b"issue1195-push");
    let before = call_ok(&server, 2, "calyx.reactive.state", json!({"vault": "v"}));
    let sub = call_ok(
        &server,
        3,
        "calyx.reactive.subscribe",
        json!({
            "vault": "v",
            "kind": "event_recurs",
            "series": series.to_string(),
            "min_occurrences": 1,
            "owner": "issue1195-fsv",
        }),
    );
    let sub_id = sub["subscription_id"].as_str().unwrap();
    let first_ref = append_occurrence_and_ledger(&vault, series, 1);
    let eval = call_ok(
        &server,
        4,
        "calyx.reactive.evaluate",
        json!({
            "vault": "v",
            "cx_id": series.to_string(),
            "ledger_seq": first_ref.seq,
            "causation_id": "issue1195-happy",
            "remaining_hops": 4,
        }),
    );
    let drain = call_ok(
        &server,
        5,
        "calyx.reactive.drain",
        json!({"vault": "v", "subscription_id": sub_id}),
    );
    call_ok(
        &server,
        6,
        "calyx.reactive.unsubscribe",
        json!({"vault": "v", "subscription_id": sub_id}),
    );
    let second_ref = append_occurrence_and_ledger(&vault, series, 2);
    let after_unsub_eval = call_ok(
        &server,
        7,
        "calyx.reactive.evaluate",
        json!({"vault": "v", "cx_id": series.to_string(), "ledger_seq": second_ref.seq}),
    );
    let missing = call_err(
        &server,
        8,
        "calyx.reactive.drain",
        json!({"vault": "v", "subscription_id": sub_id}),
    );
    let after = call_ok(&server, 9, "calyx.reactive.state", json!({"vault": "v"}));

    assert_eq!(before["durable"]["reactive_cf"]["fired_rows"], 0);
    assert_eq!(eval["fired"], 1);
    assert_eq!(drain["events"].as_array().unwrap().len(), 1);
    assert_eq!(drain["events"][0]["ledger_ref"]["seq"], first_ref.seq);
    assert_eq!(after_unsub_eval["fired"], 0);
    assert_eq!(
        missing.data.unwrap()["calyx_code"],
        "CALYX_REACTIVE_SUBSCRIPTION_NOT_FOUND"
    );
    assert_eq!(
        after["durable"]["subscription_ledger_actions"],
        json!(["SUBSCRIPTION_CREATED", "SUBSCRIPTION_REMOVED"])
    );
    assert_eq!(after["runtime"]["subscriptions"], 0);
    assert_eq!(after["durable"]["reactive_cf"]["fired_rows"], 1);
    write_fsv(
        "mcp-reactive-subscription-readback.json",
        &json!({
            "source_of_truth": "Aster Reactive CF and subscription Ledger rows read through calyx.reactive.state",
            "before": before,
            "after_subscribe": sub,
            "after_evaluate": eval,
            "drain": drain,
            "after_unsubscribe_evaluate": after_unsub_eval,
            "after": after,
        }),
    );
}

#[test]
fn reactive_tools_fan_out_to_many_subscribers() {
    let _env = TestEnv::new("fanout");
    let server = server();
    call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));
    let (vault, series) = prepared_series("v", b"issue1195-fanout");
    let subs = (0..3)
        .map(|idx| {
            call_ok(
                &server,
                2 + idx,
                "calyx.reactive.subscribe",
                json!({
                    "vault": "v",
                    "kind": "event_recurs",
                    "series": series.to_string(),
                    "min_occurrences": 1,
                    "owner": format!("fanout-{idx}"),
                }),
            )["subscription_id"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect::<Vec<_>>();
    let ledger_ref = append_occurrence_and_ledger(&vault, series, 1);
    let eval = call_ok(
        &server,
        10,
        "calyx.reactive.evaluate",
        json!({"vault": "v", "cx_id": series.to_string(), "ledger_seq": ledger_ref.seq}),
    );
    let drains = subs
        .iter()
        .enumerate()
        .map(|(idx, sub)| {
            call_ok(
                &server,
                20 + idx as u64,
                "calyx.reactive.drain",
                json!({"vault": "v", "subscription_id": sub}),
            )
        })
        .collect::<Vec<_>>();
    let state = call_ok(&server, 30, "calyx.reactive.state", json!({"vault": "v"}));

    assert_eq!(eval["fired"], 3);
    assert!(
        drains
            .iter()
            .all(|drain| drain["events"].as_array().unwrap().len() == 1)
    );
    assert_eq!(state["durable"]["reactive_cf"]["fired_rows"], 3);
    write_fsv(
        "mcp-reactive-fanout-readback.json",
        &json!({
            "source_of_truth": "Aster Reactive CF fired rows plus per-subscription drain payloads",
            "eval": eval,
            "drains": drains,
            "state": state,
        }),
    );
}

#[test]
fn reactive_tools_cycle_guard_fails_before_writing_rows() {
    let _env = TestEnv::new("cycle");
    let server = server();
    call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));
    let (vault, series) = prepared_series("v", b"issue1195-cycle");
    call_ok(
        &server,
        2,
        "calyx.reactive.subscribe",
        json!({
            "vault": "v",
            "kind": "event_recurs",
            "series": series.to_string(),
            "min_occurrences": 1,
        }),
    );
    let ledger_ref = append_occurrence_and_ledger(&vault, series, 1);
    let before = call_ok(&server, 3, "calyx.reactive.state", json!({"vault": "v"}));
    let err = call_err(
        &server,
        4,
        "calyx.reactive.evaluate",
        json!({
            "vault": "v",
            "cx_id": series.to_string(),
            "ledger_seq": ledger_ref.seq,
            "causation_id": "cycle",
            "remaining_hops": 0,
        }),
    );
    let after = call_ok(&server, 5, "calyx.reactive.state", json!({"vault": "v"}));

    assert_eq!(
        err.data.as_ref().unwrap()["calyx_code"],
        "CALYX_REACTIVE_CYCLE_GUARDED"
    );
    assert_eq!(
        before["durable"]["reactive_cf"], after["durable"]["reactive_cf"],
        "cycle guard fires before durable reactive writes"
    );
    write_fsv(
        "mcp-reactive-cycle-guard-readback.json",
        &json!({
            "source_of_truth": "Aster Reactive CF state before/after rejected causation",
            "before": before,
            "error": err.data.unwrap(),
            "after": after,
        }),
    );
}

fn prepared_series(vault_name: &str, raw: &[u8]) -> (AsterVault<SystemClock>, CxId) {
    let resolved = resolve_vault_info(&home_dir().unwrap(), vault_name).unwrap();
    let vault = AsterVault::open(
        &resolved.path,
        resolved.vault_id,
        vault_salt(resolved.vault_id, &resolved.name),
        VaultOptions::default(),
    )
    .unwrap();
    let cx_id = vault.cx_id_for_input(raw, 41);
    vault.put(constellation(&vault, raw, cx_id)).unwrap();
    vault.flush().unwrap();
    (vault, cx_id)
}

fn append_occurrence_and_ledger(
    vault: &AsterVault<SystemClock>,
    series: CxId,
    occurrence: u64,
) -> LedgerRef {
    SeriesStore::new(vault)
        .append_occurrence(
            series,
            EpochSecs(occurrence as i64),
            OccurrenceContext::new(format!("ctx-{occurrence}").into_bytes()).unwrap(),
        )
        .unwrap();
    let ledger_ref = vault
        .append_ledger_entry(
            EntryKind::Ingest,
            SubjectId::Cx(series),
            serde_json::to_vec(&json!({
                "tag": "issue1195-source-mutation",
                "occurrence": occurrence,
            }))
            .unwrap(),
            ActorId::Service("issue1195-fsv".to_string()),
        )
        .unwrap();
    vault.flush().unwrap();
    ledger_ref
}

fn constellation(vault: &AsterVault<SystemClock>, raw: &[u8], cx_id: CxId) -> Constellation {
    Constellation {
        cx_id,
        vault_id: vault.vault_id(),
        panel_version: 41,
        created_at: 1,
        input_ref: InputRef {
            hash: *blake3::hash(raw).as_bytes(),
            pointer: None,
            redacted: true,
        },
        modality: Modality::Text,
        slots: BTreeMap::new(),
        scalars: BTreeMap::new(),
        metadata: BTreeMap::new(),
        anchors: Vec::new(),
        provenance: LedgerRef {
            seq: vault.latest_seq().saturating_add(1),
            hash: [0; 32],
        },
        flags: CxFlags {
            ungrounded: true,
            redacted_input: true,
            ..CxFlags::default()
        },
    }
}

fn write_fsv(name: &str, value: &Value) {
    let Ok(root) = std::env::var("CALYX_FSV_ROOT") else {
        return;
    };
    let root = PathBuf::from(root);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join(name), serde_json::to_vec_pretty(value).unwrap()).unwrap();
}
