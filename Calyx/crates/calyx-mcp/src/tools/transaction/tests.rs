use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::MutexGuard;

use calyx_core::AuthN;
use serde_json::{Value, json};

use super::{
    CALYX_TRANSACTION_CONFLICT, CALYX_TRANSACTION_EMPTY, MAX_TXN_OPS, kv_collection,
    open_requested_vault, read_kv_entries,
};
use crate::jsonrpc::decode_jsonrpc_request;
use crate::protocol::JsonRpcError;
use crate::server::McpServer;
use crate::tools::test_support::ENV_LOCK;

struct TestEnv {
    home: PathBuf,
    old_home: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TestEnv {
    fn new(name: &str) -> Self {
        let guard = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let home = std::env::temp_dir().join(format!(
            "calyx-mcp-transaction-{name}-{}",
            std::process::id()
        ));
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
        host_app_id: "calyx-mcp-transaction-test".into(),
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
fn transaction_apply_puts_and_deletes_with_state_readback() {
    let _env = TestEnv::new("happy");
    let server = server();
    call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));
    let before = call_ok(
        &server,
        2,
        "calyx.transaction.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "namespace": 42,
            "keys": ["actor", "temp"]
        }),
    );
    let expected_seq = before["latest_seq"].as_u64().unwrap();
    let apply = call_ok(
        &server,
        3,
        "calyx.transaction.apply",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "namespace": 42,
            "expected_seq": expected_seq,
            "operations": [
                {"op": "put", "key": "actor", "value": {"name": "Ari", "hp": 10}},
                {"op": "put", "key": "temp", "value": {"state": "draft"}}
            ]
        }),
    );
    let commit_seq = apply["commit_seq"].as_u64().unwrap();
    let after_put = call_ok(
        &server,
        4,
        "calyx.transaction.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "namespace": 42,
            "snapshot_seq": commit_seq,
            "keys": ["actor", "temp"]
        }),
    );
    let delete = call_ok(
        &server,
        5,
        "calyx.transaction.apply",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "namespace": 42,
            "expected_seq": after_put["latest_seq"],
            "operations": [
                {"op": "delete", "key": "temp"}
            ]
        }),
    );

    assert_eq!(before["entries"][0]["present"], false);
    assert_eq!(apply["operation_count"], 2);
    assert_eq!(apply["after"][0]["value"], json!({"hp": 10, "name": "Ari"}));
    assert_eq!(after_put["entries"][0]["row_seq"], commit_seq);
    assert_eq!(after_put["entries"][1]["value"], json!({"state": "draft"}));
    assert_eq!(delete["after"][0]["present"], false);
    assert_eq!(delete["after"][0]["row_seq"], delete["commit_seq"]);

    let (_, vault) = open_requested_vault("v").unwrap();
    let collection = kv_collection("authoring_objects", 0).unwrap();
    let raw = read_kv_entries(
        &vault,
        &collection,
        42,
        &["actor".to_string(), "temp".to_string()],
        delete["commit_seq"].as_u64().unwrap(),
    )
    .unwrap();
    assert_eq!(raw[0]["present"], true);
    assert_eq!(raw[1]["present"], false);
    write_fsv(
        "transaction-happy-readback.json",
        &json!({
            "source_of_truth": "Aster KV CF rows reopened from CALYX_HOME after MCP transaction commits",
            "before": before,
            "apply_put": apply,
            "after_put": after_put,
            "delete": delete,
            "raw_reopened_readback": raw,
        }),
    );
}

#[test]
fn transaction_failure_after_staging_discards_all_writes() {
    let _env = TestEnv::new("midway-failure");
    let server = server();
    call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));
    let before = call_ok(
        &server,
        2,
        "calyx.transaction.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "keys": ["safe", "too_large"]
        }),
    );
    let expected_seq = before["latest_seq"].as_u64().unwrap();
    let too_large = "x".repeat((1 << 20) + 1);
    let error = call_err(
        &server,
        3,
        "calyx.transaction.apply",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "expected_seq": expected_seq,
            "operations": [
                {"op": "put", "key": "safe", "value": {"ok": true}},
                {"op": "put", "key": "too_large", "value": too_large}
            ]
        }),
    );
    let after = call_ok(
        &server,
        4,
        "calyx.transaction.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "keys": ["safe", "too_large"]
        }),
    );

    assert_eq!(error.code, -32000);
    assert_eq!(error.data.unwrap()["calyx_code"], "CALYX_INVALID_ARGUMENT");
    assert!(error.message.contains("transaction operation 1 failed"));
    assert_eq!(after["latest_seq"], before["latest_seq"]);
    assert_eq!(after["entries"][0]["present"], false);
    assert_eq!(after["entries"][1]["present"], false);
    write_fsv(
        "transaction-midway-failure-readback.json",
        &json!({
            "source_of_truth": "Aster KV CF rows read after failed transaction",
            "trigger": "first op staged in memory; second op rejected by KV payload limit before commit",
            "before": before,
            "error": {"code": error.code, "message": error.message},
            "after": after,
        }),
    );
}

#[test]
fn transaction_edges_empty_max_size_and_stale_seq() {
    let _env = TestEnv::new("edges");
    let server = server();
    call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));
    let before = call_ok(
        &server,
        2,
        "calyx.transaction.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "keys": ["empty_probe"]
        }),
    );
    let empty_error = call_err(
        &server,
        3,
        "calyx.transaction.apply",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "expected_seq": before["latest_seq"],
            "operations": []
        }),
    );
    let after_empty = call_ok(
        &server,
        4,
        "calyx.transaction.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "keys": ["empty_probe"]
        }),
    );
    let ops = (0..MAX_TXN_OPS)
        .map(|idx| json!({"op": "put", "key": format!("max-{idx:03}"), "value": {"idx": idx}}))
        .collect::<Vec<_>>();
    let max_keys = (0..MAX_TXN_OPS)
        .map(|idx| format!("max-{idx:03}"))
        .collect::<Vec<_>>();
    let max_apply = call_ok(
        &server,
        5,
        "calyx.transaction.apply",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "expected_seq": after_empty["latest_seq"],
            "operations": ops
        }),
    );
    let max_state = call_ok(
        &server,
        6,
        "calyx.transaction.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "snapshot_seq": max_apply["commit_seq"],
            "keys": max_keys
        }),
    );
    let stale_error = call_err(
        &server,
        7,
        "calyx.transaction.apply",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "expected_seq": before["latest_seq"],
            "operations": [
                {"op": "put", "key": "stale", "value": {"bad": true}}
            ]
        }),
    );
    let stale_after = call_ok(
        &server,
        8,
        "calyx.transaction.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "keys": ["stale"]
        }),
    );

    assert_eq!(
        empty_error.data.unwrap()["calyx_code"],
        CALYX_TRANSACTION_EMPTY
    );
    assert_eq!(after_empty["latest_seq"], before["latest_seq"]);
    assert_eq!(max_apply["operation_count"], MAX_TXN_OPS);
    assert_eq!(
        max_state["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["present"] == true)
            .count(),
        MAX_TXN_OPS
    );
    assert_eq!(
        stale_error.data.unwrap()["calyx_code"],
        CALYX_TRANSACTION_CONFLICT
    );
    assert_eq!(stale_after["entries"][0]["present"], false);
    write_fsv(
        "transaction-edge-readback.json",
        &json!({
            "source_of_truth": "Aster KV CF state from calyx.transaction.state",
            "empty": {"before": before, "after": after_empty},
            "max_size": {"apply": max_apply, "state": max_state},
            "stale_expected_seq": {
                "error": {"code": stale_error.code, "message": stale_error.message},
                "after": stale_after
            },
        }),
    );
}

fn write_fsv(name: &str, payload: &Value) {
    let Some(root) = std::env::var_os("CALYX_FSV_ROOT").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join(name), serde_json::to_vec_pretty(payload).unwrap()).unwrap();
}
