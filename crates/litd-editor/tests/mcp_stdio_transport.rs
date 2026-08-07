#![cfg(feature = "full-tests")]

use std::{
    io::{BufRead, BufReader, Write},
    process::{ChildStdin, ChildStdout, Command, Stdio},
};

use litd_editor::{
    fsv_support::artifact_dir,
    history::EditorTerrainStamp,
    world_creation::{EditorWorldCreationSpec, parse_world_record, read_world_record},
};
use serde_json::{Value, json};

#[test]
fn issue1905_stdio_transport_executes_world_service_and_preserves_edges() {
    let (_fsv_run, root) = artifact_dir("issue1905_mcp_stdio", "golden").unwrap();
    let aster_dir = root.join("aster");
    let spec = EditorWorldCreationSpec::issue1210_default();
    let document_id = spec.calyx_document_id.clone();
    let binary = env!("CARGO_BIN_EXE_litd-editor-mcp-stdio");
    let mut child = Command::new(binary)
        .current_dir(&root)
        .env("LITD_EDITOR_PROJECT_ROOT", &root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("production MCP stdio binary must start");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    let initialize = request(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": "issue1905-init",
            "method": "initialize",
            "params": {}
        }),
    );
    assert_eq!(
        initialize["result"]["serverInfo"]["name"],
        "litd-editor-mcp"
    );

    let listed = request(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": "issue1905-list",
            "method": "tools/list",
            "params": {}
        }),
    );
    assert!(
        listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| { tool["name"] == "litd.editor.world.create" })
    );

    let create = request(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": "issue1905-create",
            "method": "tools/call",
            "params": {
                "name": "litd.editor.world.create",
                "arguments": {
                    "aster_dir": aster_dir,
                    "request_id": "issue1905-create-1",
                    "requested_by": "issue1905-stdio-test",
                    "idempotency_key": "issue1905-stdio-create-key",
                    "spec": spec
                }
            }
        }),
    );
    assert_eq!(
        create["result"]["structuredContent"]["result"]["idempotent_replay"],
        false
    );

    let persisted = read_world_record(&aster_dir, &document_id)
        .unwrap()
        .expect("stdio create must persist an Aster world row");
    let record = parse_world_record(&persisted.bytes).unwrap();
    assert_eq!(record.spec.calyx_document_id, document_id);
    assert_eq!(record.document.terrain_cells.len(), 16 * 12);

    let replay = request(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": "issue1905-create-replay",
            "method": "tools/call",
            "params": {
                "name": "litd.editor.world.create",
                "arguments": {
                    "aster_dir": aster_dir,
                    "request_id": "issue1905-create-replay",
                    "requested_by": "issue1905-stdio-test",
                    "idempotency_key": "issue1905-stdio-create-key",
                    "spec": record.spec
                }
            }
        }),
    );
    assert_eq!(
        replay["result"]["structuredContent"]["result"]["idempotent_replay"],
        true
    );

    let stamp = EditorTerrainStamp::new(
        "issue1905-valid-terrain-stamp",
        "raise",
        litd_engine::math::Transform::IDENTITY,
        2,
        2,
        1.0,
    );
    let stamp_response = request(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": "issue1905-stamp",
            "method": "tools/call",
            "params": {
                "name": "litd.editor.world.apply_terrain_stamp",
                "arguments": {
                    "aster_dir": aster_dir,
                    "request_id": "issue1905-stamp",
                    "requested_by": "issue1905-stdio-test",
                    "idempotency_key": "issue1905-stamp-key",
                    "document_id": document_id,
                    "stamp": stamp
                }
            }
        }),
    );
    assert_eq!(
        stamp_response["result"]["structuredContent"]["result"]["idempotent_replay"],
        false
    );
    let stamped = read_world_record(&aster_dir, &document_id)
        .unwrap()
        .expect("stdio terrain stamp must persist the updated Aster world row");
    let stamped_record = parse_world_record(&stamped.bytes).unwrap();
    assert_eq!(
        stamped_record
            .document
            .terrain_stamps
            .get("issue1905-valid-terrain-stamp"),
        Some(&stamp)
    );

    let before_invalid = persisted.bytes;
    let invalid_stamp = EditorTerrainStamp::new(
        "issue1905-invalid-document-stamp",
        "raise",
        litd_engine::math::Transform::IDENTITY,
        1,
        1,
        1.0,
    );
    let invalid = request(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": "issue1905-invalid-document",
            "method": "tools/call",
            "params": {
                "name": "litd.editor.world.apply_terrain_stamp",
                "arguments": {
                    "aster_dir": aster_dir,
                    "request_id": "issue1905-invalid-document",
                    "requested_by": "issue1905-stdio-test",
                    "idempotency_key": "issue1905-invalid-document-key",
                    "document_id": "calyx://world/does-not-exist",
                    "stamp": invalid_stamp
                }
            }
        }),
    );
    assert_eq!(invalid["error"]["code"], -32000);
    let after_invalid = read_world_record(&aster_dir, &document_id)
        .unwrap()
        .unwrap();
    assert_eq!(before_invalid, after_invalid.bytes);

    let unknown = request(
        &mut stdin,
        &mut stdout,
        json!({
            "jsonrpc": "2.0",
            "id": "issue1905-unknown-method",
            "method": "editor/unknown",
            "params": {}
        }),
    );
    assert_eq!(unknown["error"]["code"], -32601);

    let mut malformed = String::from("not-json\n");
    stdin.write_all(malformed.as_bytes()).unwrap();
    stdin.flush().unwrap();
    malformed.clear();
    stdout.read_line(&mut malformed).unwrap();
    let malformed: Value = serde_json::from_str(&malformed).unwrap();
    assert_eq!(malformed["error"]["code"], -32600);

    drop(stdin);
    child.wait().unwrap();
}

fn request(stdin: &mut ChildStdin, stdout: &mut BufReader<ChildStdout>, value: Value) -> Value {
    let mut line = serde_json::to_string(&value).unwrap();
    line.push('\n');
    stdin.write_all(line.as_bytes()).unwrap();
    stdin.flush().unwrap();
    let mut response = String::new();
    stdout.read_line(&mut response).unwrap();
    assert!(!response.is_empty(), "MCP process closed before responding");
    serde_json::from_str(&response).unwrap()
}
