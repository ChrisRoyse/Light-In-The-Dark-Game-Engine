use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::MutexGuard;

use calyx_aster::ledger_view::AsterLedgerCfStore;
use calyx_aster::structured_lowering::{StructuredLoweringDraft, StructuredLoweringKind};
use calyx_core::{AuthN, CxId, FixedClock};
use calyx_ledger::{
    ActorId, CheckpointConfig, DefaultLedgerHook, EntryKind, LedgerAppender, LedgerCfStore,
    MemoryLedgerStore, SubjectId, VerifyResult, decode, verify_chain,
};
use serde_json::{Value, json};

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
            "calyx-mcp-provenance-artifact-{name}-{}",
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

#[test]
fn authored_artifact_reproduces_from_ledger_and_edges_fail_closed() {
    let env = TestEnv::new("issue1192");
    let server = server();
    call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));
    let before = call_ok(
        &server,
        2,
        "calyx.transaction.state",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "keys": ["hero"]
        }),
    );
    let apply = call_ok(
        &server,
        3,
        "calyx.transaction.apply",
        json!({
            "vault": "v",
            "collection": "authoring_objects",
            "expected_seq": before["latest_seq"],
            "operations": [
                {"op": "put", "key": "hero", "value": {"hp": 12, "role": "tank"}}
            ]
        }),
    );
    let artifact_id = apply["artifact_provenance"]["artifacts"][0]["artifact_id"]
        .as_str()
        .expect("artifact id")
        .to_string();
    let chain = call_ok(&server, 4, "calyx.verify_chain", json!({"vault": "v"}));
    let reproduced = call_ok(
        &server,
        5,
        "calyx.reproduce",
        json!({"vault": "v", "answer_id": artifact_id}),
    );
    let missing = call_err(
        &server,
        6,
        "calyx.reproduce",
        json!({"vault": "v", "answer_id": "ff"}),
    );
    let vault_dir = only_vault_dir(&env.home);
    let ledger_rows = ledger_rows(&vault_dir);
    let tamper = tamper_readback(&ledger_rows);
    let checkpoint = checkpoint_boundary_readback();

    assert_eq!(chain["status"], "ok");
    assert_eq!(reproduced["bit_parity"], true);
    assert_eq!(reproduced["source_commit_seq"], apply["commit_seq"]);
    assert_eq!(
        reproduced["original_hash"],
        apply["artifact_provenance"]["artifacts"][0]["payload_hash"]
    );
    assert_eq!(
        missing.data.as_ref().unwrap()["calyx_code"],
        "CALYX_VAULT_ACCESS_DENIED"
    );
    assert_eq!(tamper["status"], "broken");
    assert_eq!(checkpoint["status"], "ok");
    assert_eq!(checkpoint["checkpoint_rows"], 1);
    write_fsv(
        "issue1192-artifact-reproduce-readback.json",
        &json!({
            "source_of_truth": "Aster Ledger CF rows, Aster KV CF row at ledger commit seq, and physical ledger rows decoded after MCP calls",
            "before": before,
            "apply": apply,
            "verify_chain": chain,
            "reproduce": reproduced,
            "missing_id": {
                "jsonrpc_code": missing.code,
                "message": missing.message,
                "calyx_code": missing.data.as_ref().unwrap()["calyx_code"],
            },
            "ledger_rows": ledger_rows,
            "tampered_edge": tamper,
            "checkpoint_boundary_edge": checkpoint,
        }),
    );
}

#[test]
fn structured_lowered_artifact_reproduces_through_mcp_tool() {
    let env = TestEnv::new("issue1417");
    let server = server();
    call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));
    let resolved = super::core::resolve_requested_vault("v").unwrap();
    let vault = super::core::open_vault(&resolved).unwrap();
    let source = CxId::from_bytes([0x17; 16]);
    let commit = vault
        .materialize_structured_lowered_artifact(StructuredLoweringDraft {
            kind: StructuredLoweringKind::Prediction,
            domain: "gameplay".to_string(),
            producer: "issue1417_mcp".to_string(),
            source_cx_ids: vec![source],
            source_fingerprints: vec!["mcp-source-1417".to_string()],
            payload: json!({"event":"oracle.tick","t_hat":42}),
        })
        .unwrap();
    let artifact_id = commit.record.artifact_id.clone();
    let ledger_ref = commit.record.ledger_ref.clone();
    drop(vault);

    let reproduced = call_ok(
        &server,
        2,
        "calyx.reproduce",
        json!({"vault": "v", "answer_id": artifact_id}),
    );
    let missing = call_err(
        &server,
        3,
        "calyx.reproduce",
        json!({"vault": "v", "answer_id": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}),
    );
    let vault_dir = only_vault_dir(&env.home);
    let ledger_rows = ledger_rows(&vault_dir);

    assert_eq!(reproduced["bit_parity"], true);
    assert_eq!(
        reproduced["payload_type"],
        "calyx.structured_lowered_artifact.reproduce.v1"
    );
    assert_eq!(reproduced["ledger_seq"], ledger_ref.seq);
    assert_eq!(
        missing.data.as_ref().unwrap()["calyx_code"],
        "CALYX_VAULT_ACCESS_DENIED"
    );
    write_fsv(
        "issue1417-mcp-structured-reproduce-readback.json",
        &json!({
            "source_of_truth": "calyx.reproduce MCP output plus Aster Ledger CF rows for a structured lowered artifact",
            "artifact_id": commit.record.artifact_id,
            "ledger_ref": {
                "seq": ledger_ref.seq,
                "hash": hex(&ledger_ref.hash),
            },
            "reproduce": reproduced,
            "missing_id": {
                "jsonrpc_code": missing.code,
                "message": missing.message,
                "calyx_code": missing.data.as_ref().unwrap()["calyx_code"],
            },
            "ledger_rows": ledger_rows,
        }),
    );
}

fn server() -> McpServer {
    let mut server = McpServer::new();
    crate::tools::register_all(&mut server).unwrap();
    server
}

fn authn() -> AuthN {
    AuthN::InProcess {
        host_app_id: "calyx-mcp-provenance-artifact-test".into(),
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

fn only_vault_dir(home: &std::path::Path) -> PathBuf {
    let vaults = home.join("vaults");
    fs::read_dir(vaults)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.is_dir())
        .expect("one vault dir")
}

fn ledger_rows(vault_dir: &std::path::Path) -> Vec<Value> {
    AsterLedgerCfStore::open(vault_dir)
        .unwrap()
        .scan()
        .unwrap()
        .into_iter()
        .map(|row| {
            let entry = decode(&row.bytes).unwrap();
            let payload: Value =
                serde_json::from_slice(&entry.payload).unwrap_or_else(|_| json!({}));
            json!({
                "seq": row.seq,
                "kind": entry.kind.as_str(),
                "entry_hash": hex(&entry.entry_hash),
                "payload_type": payload.get("type").cloned().unwrap_or(Value::Null),
                "payload_hash": blake3::hash(&entry.payload).to_hex().to_string(),
            })
        })
        .collect()
}

fn tamper_readback(rows: &[Value]) -> Value {
    let mut store = MemoryLedgerStore::default();
    for row in rows {
        let seq = row["seq"].as_u64().unwrap();
        let mut entry = calyx_ledger::LedgerEntry::new(
            seq,
            if seq == 0 { [0; 32] } else { [1; 32] },
            EntryKind::Admin,
            SubjectId::Query(vec![seq as u8]),
            b"tamper-edge".to_vec(),
            ActorId::Service("issue1192-test".to_string()),
            seq + 1,
        );
        if seq == 0 {
            entry.prev_hash[0] ^= 1;
        }
        store.insert_raw(seq, calyx_ledger::encode(&entry));
    }
    match verify_chain(&store, 0..rows.len() as u64).unwrap() {
        VerifyResult::Intact { count } => json!({"status": "ok", "checked": count}),
        VerifyResult::Broken { at_seq, .. } => json!({"status": "broken", "break_at": at_seq}),
        VerifyResult::Corrupt { at_seq, reason } => {
            json!({"status": "corrupt", "break_at": at_seq, "reason": reason})
        }
    }
}

fn checkpoint_boundary_readback() -> Value {
    let appender =
        LedgerAppender::open(MemoryLedgerStore::default(), FixedClock::new(1_192)).unwrap();
    let mut hook =
        DefaultLedgerHook::with_checkpoint_config(appender, CheckpointConfig::new(2)).unwrap();
    let mut staged_counts = Vec::new();
    for seq in 0..2 {
        let staged = hook
            .stage_with_checkpoints(
                EntryKind::Admin,
                SubjectId::Query(vec![seq]),
                serde_json::to_vec(&json!({"type": "checkpoint-edge", "seq": seq})).unwrap(),
                ActorId::Service("issue1192-test".to_string()),
            )
            .unwrap();
        staged_counts.push(staged.len());
        for row in &staged {
            hook.commit_staged(row).unwrap();
        }
    }
    let rows = hook.appender().store().scan().unwrap();
    let checkpoint_rows = rows
        .iter()
        .filter(|row| {
            let entry = decode(&row.bytes).unwrap();
            let payload: Value =
                serde_json::from_slice(&entry.payload).unwrap_or_else(|_| json!({}));
            payload.get("tag").and_then(Value::as_str) == Some(calyx_ledger::CHECKPOINT_TAG)
        })
        .count();
    let status = match verify_chain(hook.appender().store(), 0..rows.len() as u64).unwrap() {
        VerifyResult::Intact { .. } => "ok",
        VerifyResult::Broken { .. } => "broken",
        VerifyResult::Corrupt { .. } => "corrupt",
    };
    json!({
        "status": status,
        "rows": rows.len(),
        "staged_counts": staged_counts,
        "checkpoint_rows": checkpoint_rows,
    })
}

fn write_fsv(name: &str, payload: &Value) {
    let Some(root) = std::env::var_os("CALYX_FSV_ROOT").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join(name), serde_json::to_vec_pretty(payload).unwrap()).unwrap();
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
