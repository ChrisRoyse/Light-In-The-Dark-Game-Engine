use std::{fs, path::Path};

use serde_json::{Value, json};

use super::*;

#[test]
fn issue917_loopback_lists_tools_and_records_real_capability_call() {
    let (_fsv_run, root) =
        crate::fsv_support::artifact_dir("issue917_mcp_loopback", "unit").unwrap();
    reset_root(&root);
    let ledger_path = root.join("loopback-ledger.json");
    let before = state(&ledger_path);
    println!("issue917 before {before}");

    let list = handle_mcp_loopback_json(json!({
        "jsonrpc": "2.0",
        "id": "issue917-list",
        "method": TOOLS_LIST_METHOD,
        "params": {}
    }));
    assert!(list.error.is_none());
    assert_eq!(list.result.as_ref().unwrap()["tool_count"], 9);

    let call = handle_mcp_loopback_json(json!({
        "jsonrpc": "2.0",
        "id": "issue917-call",
        "method": TOOLS_CALL_METHOD,
        "params": {
            "name": "litd.editor.story.upsert_story_beat",
            "arguments": {
                "ledger_path": ledger_path,
                "ledger_id": "issue917-loopback-ledger",
                "request_id": "issue917-story-beat",
                "requested_by": "litd-editor-issue917-test",
                "payload": {
                    "story_beat_id": "beat_opening_signal",
                    "expected_readback": "litd.editor.story.readback"
                }
            }
        }
    }));
    assert!(call.error.is_none(), "{call:?}");
    assert_eq!(
        call.result.as_ref().unwrap()["structuredContent"]["mutated_domain_state"],
        false
    );

    let after = state(&ledger_path);
    println!("issue917 after {after}");
    assert_eq!(after["record_count"], 1);
    let readback = read_mcp_loopback_ledger(&ledger_path).unwrap();
    assert_eq!(
        readback.ledger.records[0].tool_name,
        "litd.editor.story.upsert_story_beat"
    );
    assert_eq!(
        readback.ledger.records[0].operation_id,
        "editor.story.upsert_story_beat"
    );
    assert_eq!(
        readback.ledger.records[0].payload["story_beat_id"],
        "beat_opening_signal"
    );
}

#[test]
fn issue917_loopback_edges_fail_closed_without_writing() {
    let (_fsv_run, root) =
        crate::fsv_support::artifact_dir("issue917_mcp_loopback", "edges").unwrap();
    reset_root(&root);
    let ledger_path = root.join("edge-ledger.json");

    let before_bad_version = state(&ledger_path);
    let bad_version = handle_mcp_loopback_json(json!({
        "jsonrpc": "1.0",
        "id": "issue917-bad-version",
        "method": TOOLS_LIST_METHOD,
        "params": {}
    }));
    let after_bad_version = state(&ledger_path);
    println!(
        "issue917 bad_version before={before_bad_version} after={after_bad_version} response={bad_version:?}"
    );
    assert_eq!(before_bad_version, after_bad_version);
    assert_eq!(bad_version.error.unwrap().code, -32600);

    let before_unknown_tool = state(&ledger_path);
    let unknown_tool = handle_mcp_loopback_json(call_request(
        &ledger_path,
        "issue917-unknown-tool",
        "litd.editor.story.not_registered",
        json!({ "story_beat_id": "beat_unknown" }),
    ));
    let after_unknown_tool = state(&ledger_path);
    println!(
        "issue917 unknown_tool before={before_unknown_tool} after={after_unknown_tool} response={unknown_tool:?}"
    );
    assert_eq!(before_unknown_tool, after_unknown_tool);
    assert_eq!(unknown_tool.error.unwrap().code, -32602);

    let before_empty_payload = state(&ledger_path);
    let empty_payload = handle_mcp_loopback_json(call_request(
        &ledger_path,
        "issue917-empty-payload",
        "litd.editor.story.upsert_story_beat",
        json!({}),
    ));
    let after_empty_payload = state(&ledger_path);
    println!(
        "issue917 empty_payload before={before_empty_payload} after={after_empty_payload} response={empty_payload:?}"
    );
    assert_eq!(before_empty_payload, after_empty_payload);
    assert_eq!(empty_payload.error.unwrap().code, -32602);

    seed_loopback_ledger(&ledger_path);
    let before_duplicate = state(&ledger_path);
    let duplicate = handle_mcp_loopback_json(call_request(
        &ledger_path,
        "issue917-seed",
        "litd.editor.story.upsert_story_beat",
        json!({ "story_beat_id": "beat_duplicate" }),
    ));
    let after_duplicate = state(&ledger_path);
    println!(
        "issue917 duplicate before={before_duplicate} after={after_duplicate} response={duplicate:?}"
    );
    assert_eq!(before_duplicate, after_duplicate);
    assert_eq!(duplicate.error.unwrap().code, -32000);
}

fn seed_loopback_ledger(ledger_path: &Path) {
    let response = handle_mcp_loopback_json(call_request(
        ledger_path,
        "issue917-seed",
        "litd.editor.story.upsert_story_beat",
        json!({ "story_beat_id": "beat_seed" }),
    ));
    assert!(response.error.is_none(), "{response:?}");
}

fn call_request(ledger_path: &Path, request_id: &str, tool_name: &str, payload: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": request_id,
        "method": TOOLS_CALL_METHOD,
        "params": {
            "name": tool_name,
            "arguments": {
                "ledger_path": ledger_path,
                "ledger_id": "issue917-loopback-ledger",
                "request_id": request_id,
                "requested_by": "litd-editor-issue917-test",
                "payload": payload
            }
        }
    })
}

fn state(ledger_path: &Path) -> Value {
    let readback = if ledger_path.exists() {
        Some(read_mcp_loopback_ledger(ledger_path).unwrap())
    } else {
        None
    };
    json!({
        "ledger_exists": ledger_path.exists(),
        "ledger_bytes": fs::metadata(ledger_path).map(|metadata| metadata.len()).unwrap_or(0),
        "record_count": readback.as_ref().map(|readback| readback.record_count).unwrap_or(0),
        "sha256": readback.as_ref().map(|readback| readback.sha256.clone()).unwrap_or_default()
    })
}

fn reset_root(root: &Path) {
    if root.exists() {
        fs::remove_dir_all(root).unwrap();
    }
    fs::create_dir_all(root).unwrap();
}
