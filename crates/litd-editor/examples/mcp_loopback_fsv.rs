use std::{env, fs, path::PathBuf};

use litd_editor::mcp_loopback::{
    TOOLS_CALL_METHOD, TOOLS_LIST_METHOD, handle_mcp_loopback_json, read_mcp_loopback_ledger,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Issue917Fsv {
    issue: u32,
    source_of_truth: Value,
    states: Value,
    happy_path: Value,
    edges: Vec<Value>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let root = env::var_os("LITD_MCP_LOOPBACK_FSV_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/fsv/issue917_mcp_loopback/manual"));
    if root.exists() {
        fs::remove_dir_all(&root)?;
    }
    fs::create_dir_all(&root)?;

    let ledger_path = root.join("loopback-ledger.json");
    let report_path = root.join("mcp-loopback-fsv-readback.json");
    let before = state(&ledger_path);

    let list = handle_mcp_loopback_json(json!({
        "jsonrpc": "2.0",
        "id": "issue917-list",
        "method": TOOLS_LIST_METHOD,
        "params": {}
    }));
    ensure_success("tools/list", &list)?;

    let story_call = handle_mcp_loopback_json(call_request(
        &ledger_path,
        "issue917-story-call",
        "litd.editor.story.upsert_story_beat",
        json!({
            "story_beat_id": "beat_opening_signal",
            "expected_readback": "litd.editor.story.readback"
        }),
    ));
    ensure_success("story tools/call", &story_call)?;

    let world_call = handle_mcp_loopback_json(call_request(
        &ledger_path,
        "issue917-world-call",
        "litd.editor.world.apply_terrain_stamp",
        json!({
            "terrain_stamp_id": "stamp_river_crossing",
            "expected_readback": "litd.editor.world.readback"
        }),
    ));
    ensure_success("world tools/call", &world_call)?;

    let after = state(&ledger_path);
    let edges = vec![
        edge_bad_version(&ledger_path)?,
        edge_unknown_method(&ledger_path)?,
        edge_unknown_tool(&ledger_path)?,
        edge_empty_payload(&ledger_path)?,
        edge_duplicate_request(&ledger_path)?,
    ];
    let fsv = Issue917Fsv {
        issue: 917,
        source_of_truth: json!({
            "loopback_ledger": ledger_path,
            "report": report_path
        }),
        states: json!({ "before": before, "after": after }),
        happy_path: json!({
            "tools_list": list,
            "story_call": story_call,
            "world_call": world_call
        }),
        edges,
    };
    let fsv = canonical_json_roundtrip(&fsv)?;
    write_json(&report_path, &fsv)?;
    if read_json::<Issue917Fsv>(&report_path)? != fsv {
        return Err(format!("report readback mismatch at {}", report_path.display()).into());
    }
    println!(
        "issue917 mcp_loopback_fsv report={} report_sha256={} ledger_sha256={}",
        report_path.display(),
        sha256_file(&report_path)?,
        sha256_file(&ledger_path)?,
    );
    Ok(())
}

fn edge_bad_version(ledger_path: &std::path::Path) -> Result<Value, Box<dyn std::error::Error>> {
    let before = state(ledger_path);
    let response = handle_mcp_loopback_json(json!({
        "jsonrpc": "1.0",
        "id": "issue917-bad-version",
        "method": TOOLS_LIST_METHOD,
        "params": {}
    }));
    edge_report("bad_jsonrpc_version", before, state(ledger_path), response)
}

fn edge_unknown_method(ledger_path: &std::path::Path) -> Result<Value, Box<dyn std::error::Error>> {
    let before = state(ledger_path);
    let response = handle_mcp_loopback_json(json!({
        "jsonrpc": "2.0",
        "id": "issue917-unknown-method",
        "method": "resources/list",
        "params": {}
    }));
    edge_report("unknown_method", before, state(ledger_path), response)
}

fn edge_unknown_tool(ledger_path: &std::path::Path) -> Result<Value, Box<dyn std::error::Error>> {
    let before = state(ledger_path);
    let response = handle_mcp_loopback_json(call_request(
        ledger_path,
        "issue917-unknown-tool",
        "litd.editor.story.not_registered",
        json!({ "story_beat_id": "beat_unknown" }),
    ));
    edge_report("unknown_tool", before, state(ledger_path), response)
}

fn edge_empty_payload(ledger_path: &std::path::Path) -> Result<Value, Box<dyn std::error::Error>> {
    let before = state(ledger_path);
    let response = handle_mcp_loopback_json(call_request(
        ledger_path,
        "issue917-empty-payload",
        "litd.editor.story.upsert_story_beat",
        json!({}),
    ));
    edge_report("empty_payload", before, state(ledger_path), response)
}

fn edge_duplicate_request(
    ledger_path: &std::path::Path,
) -> Result<Value, Box<dyn std::error::Error>> {
    let before = state(ledger_path);
    let response = handle_mcp_loopback_json(call_request(
        ledger_path,
        "issue917-story-call",
        "litd.editor.story.upsert_story_beat",
        json!({ "story_beat_id": "beat_duplicate" }),
    ));
    edge_report("duplicate_request_id", before, state(ledger_path), response)
}

fn edge_report(
    name: &str,
    before: Value,
    after: Value,
    response: litd_editor::mcp_loopback::McpLoopbackJsonRpcResponse,
) -> Result<Value, Box<dyn std::error::Error>> {
    if response.error.is_none() {
        return Err(format!("edge {name} unexpectedly succeeded").into());
    }
    if before != after {
        return Err(format!("edge {name} changed loopback ledger").into());
    }
    Ok(json!({
        "name": name,
        "state_unchanged": true,
        "before": before,
        "after": after,
        "error": response.error
    }))
}

fn call_request(
    ledger_path: &std::path::Path,
    request_id: &str,
    tool_name: &str,
    payload: Value,
) -> Value {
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
                "requested_by": "litd-editor-issue917-fsv",
                "payload": payload
            }
        }
    })
}

fn state(ledger_path: &std::path::Path) -> Value {
    let readback = if ledger_path.exists() {
        Some(read_mcp_loopback_ledger(ledger_path).unwrap())
    } else {
        None
    };
    json!({
        "ledger_exists": ledger_path.exists(),
        "ledger_bytes": fs::metadata(ledger_path).map(|metadata| metadata.len()).unwrap_or(0),
        "record_count": readback.as_ref().map(|readback| readback.record_count).unwrap_or(0),
        "tool_names": readback
            .as_ref()
            .map(|readback| readback.ledger.records.iter().map(|record| record.tool_name.clone()).collect::<Vec<_>>())
            .unwrap_or_default(),
        "request_ids": readback
            .as_ref()
            .map(|readback| readback.ledger.records.iter().map(|record| record.request_id.clone()).collect::<Vec<_>>())
            .unwrap_or_default(),
        "sha256": readback.as_ref().map(|readback| readback.sha256.clone()).unwrap_or_default()
    })
}

fn ensure_success(
    name: &str,
    response: &litd_editor::mcp_loopback::McpLoopbackJsonRpcResponse,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(error) = &response.error {
        return Err(format!("{name} failed: {error:?}").into());
    }
    Ok(())
}

fn canonical_json_roundtrip<T>(value: &T) -> Result<T, Box<dyn std::error::Error>>
where
    T: Serialize + DeserializeOwned,
{
    let bytes = serde_json::to_vec_pretty(value)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn write_json<T: Serialize>(
    path: &std::path::Path,
    value: &T,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, serde_json::to_vec_pretty(value)?)?;
    Ok(())
}

fn read_json<T: DeserializeOwned>(path: &std::path::Path) -> Result<T, Box<dyn std::error::Error>> {
    let bytes = fs::read(path)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn sha256_file(path: &std::path::Path) -> Result<String, Box<dyn std::error::Error>> {
    let bytes = fs::read(path)?;
    let digest = Sha256::digest(&bytes);
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}
