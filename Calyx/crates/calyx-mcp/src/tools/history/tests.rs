use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::MutexGuard;
use std::time::Duration;

use calyx_core::AuthN;
use serde_json::{Value, json};

use crate::jsonrpc::decode_jsonrpc_request;
use crate::protocol::JsonRpcError;
use crate::server::McpServer;
use crate::tools::test_support::ENV_LOCK;

use super::{CALYX_HISTORY_CONFLICT, CALYX_HISTORY_LIMIT_EXCEEDED};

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
        let home =
            std::env::temp_dir().join(format!("calyx-mcp-history-{name}-{}", std::process::id()));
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
        host_app_id: "calyx-mcp-history-test".into(),
    }
}

fn call_ok(server: &McpServer, id: u64, name: &str, arguments: Value) -> Value {
    let request = request(id, name, arguments);
    let authn = authn();
    let response = server.dispatch_with_authn(request, Some(&authn));
    assert!(response.error.is_none(), "{:?}", response.error);
    let result = response.result.unwrap();
    let text = result["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap()
}

fn call_err(server: &McpServer, id: u64, name: &str, arguments: Value) -> JsonRpcError {
    let request = request(id, name, arguments);
    let authn = authn();
    server
        .dispatch_with_authn(request, Some(&authn))
        .error
        .unwrap()
}

fn request(id: u64, name: &str, arguments: Value) -> crate::jsonrpc::JsonRpcRequest {
    decode_jsonrpc_request(
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap()
}

#[test]
fn history_state_diff_restore_and_edges_read_real_mvcc_state() {
    let _env = TestEnv::new("fsv");
    let server = server();
    call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));

    let v1 = apply(
        &server,
        2,
        0,
        vec![json!({"op": "put", "key": "hero", "value": {"hp": 10}})],
    );
    std::thread::sleep(Duration::from_millis(4));
    let v2 = apply(
        &server,
        3,
        v1["commit_seq"].as_u64().unwrap(),
        vec![
            json!({"op": "put", "key": "hero", "value": {"hp": 8}}),
            json!({"op": "put", "key": "sword", "value": {"damage": 3}}),
        ],
    );
    std::thread::sleep(Duration::from_millis(4));
    let v3 = apply(
        &server,
        4,
        v2["commit_seq"].as_u64().unwrap(),
        vec![
            json!({"op": "delete", "key": "sword"}),
            json!({"op": "put", "key": "shield", "value": {"block": 2}}),
        ],
    );

    let timeline = call_ok(&server, 5, "calyx.history.timeline", json!({"vault": "v"}));
    let first_millis = timeline["entries"][0]["millis"].as_u64().unwrap();
    let state_v1 = call_ok(
        &server,
        6,
        "calyx.history.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "as_of_millis": first_millis,
            "limit": 10
        }),
    );
    let diff_v1_v2 = call_ok(
        &server,
        7,
        "calyx.history.diff",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "base_snapshot_seq": v1["commit_seq"],
            "target_snapshot_seq": v2["commit_seq"],
            "limit": 10
        }),
    );
    let past_origin = call_err(
        &server,
        8,
        "calyx.history.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "as_of_millis": first_millis - 1,
            "limit": 10
        }),
    );
    let bounded = call_err(
        &server,
        9,
        "calyx.history.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "snapshot_seq": v2["commit_seq"],
            "limit": 1
        }),
    );
    let restore_v1 = call_ok(
        &server,
        10,
        "calyx.history.restore",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "expected_seq": v3["commit_seq"],
            "source_snapshot_seq": v1["commit_seq"],
            "limit": 10
        }),
    );
    let branched = apply(
        &server,
        11,
        restore_v1["commit_seq"].as_u64().unwrap(),
        vec![json!({"op": "put", "key": "hero", "value": {"hp": 11}})],
    );
    let stale_redo = call_err(
        &server,
        12,
        "calyx.history.restore",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "expected_seq": restore_v1["commit_seq"],
            "source_snapshot_seq": v2["commit_seq"],
            "limit": 10
        }),
    );
    let after_branch = call_ok(
        &server,
        13,
        "calyx.history.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "snapshot_seq": branched["commit_seq"],
            "limit": 10
        }),
    );

    assert_eq!(timeline["entry_count"], 3);
    assert_eq!(state_v1["entries"][0]["key"], "hero");
    assert_eq!(state_v1["entries"][0]["value"], json!({"hp": 10}));
    assert_eq!(diff_v1_v2["added"][0]["key"], "sword");
    assert_eq!(diff_v1_v2["modified"][0]["key"], "hero");
    assert_eq!(
        past_origin.data.unwrap()["calyx_code"],
        "CALYX_TIMETRAVEL_NO_DATA"
    );
    assert_eq!(
        bounded.data.unwrap()["calyx_code"],
        CALYX_HISTORY_LIMIT_EXCEEDED
    );
    assert_eq!(restore_v1["status"], "restored");
    assert_eq!(restore_v1["after"].as_array().unwrap().len(), 1);
    assert_eq!(restore_v1["after"][0]["value"], json!({"hp": 10}));
    assert_eq!(
        stale_redo.data.unwrap()["calyx_code"],
        CALYX_HISTORY_CONFLICT
    );
    assert_eq!(after_branch["entries"][0]["value"], json!({"hp": 11}));
    assert_eq!(after_branch["entries"].as_array().unwrap().len(), 1);

    write_fsv(
        "history-state-diff-restore-readback.json",
        &json!({
            "source_of_truth": "Aster TimeIndex and KV CF rows read through calyx.history.* after real MCP transactions",
            "versions": {"v1": v1, "v2": v2, "v3": v3, "restore_v1": restore_v1, "branch": branched},
            "timeline": timeline,
            "state_v1": state_v1,
            "diff_v1_v2": diff_v1_v2,
            "edges": {
                "past_origin_error": "CALYX_TIMETRAVEL_NO_DATA",
                "bounded_error": CALYX_HISTORY_LIMIT_EXCEEDED,
                "stale_redo_error": CALYX_HISTORY_CONFLICT,
                "after_branch": after_branch,
            },
        }),
    );
}

fn apply(server: &McpServer, id: u64, expected_seq: u64, operations: Vec<Value>) -> Value {
    call_ok(
        server,
        id,
        "calyx.transaction.apply",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "expected_seq": expected_seq,
            "operations": operations
        }),
    )
}

fn write_fsv(name: &str, payload: &Value) {
    let Some(root) = std::env::var_os("CALYX_FSV_ROOT").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join(name), serde_json::to_vec_pretty(payload).unwrap()).unwrap();
}
