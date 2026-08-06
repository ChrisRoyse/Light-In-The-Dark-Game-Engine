use std::path::PathBuf;

use litd_editor::{
    history::EditorTerrainStamp,
    mcp_world_tools::{APPLY_TERRAIN_STAMP_TOOL, call_mcp_world_tool},
    world_creation::{parse_world_record, read_world_record},
};

use super::*;

#[cfg(feature = "full-tests")]
#[test]
fn create_world_command_records_evidence_and_persists_aster() {
    let (_temp_root, state_path, aster_dir) = test_paths("runtime-happy");
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    runtime.world_creation = WorldCreationRuntime::new(aster_dir.clone()).unwrap();
    runtime.world_creation.draft.display_name = "Issue 1210 Runtime World".to_string();
    runtime.world_creation.draft.width_tiles = 7;
    runtime.world_creation.draft.height_tiles = 5;
    runtime.world_creation.draft.random_height_seed = 777;

    let before = runtime.evidence();
    println!(
        "issue1210 runtime before status={} creates={} store={}",
        before.world_creation_status,
        before.world_creation_create_count,
        before.world_creation_store
    );

    runtime.create_world_from_draft_command().unwrap();

    let after = runtime.evidence();
    let readback = read_world_record(&aster_dir, "calyx://world/issue1210-new-world")
        .unwrap()
        .unwrap();
    let parsed = parse_world_record(&readback.bytes).unwrap();
    println!(
        "issue1210 runtime after status={} creates={} cells={} default_tiles={} seq={} graph_rows={} summary={}",
        after.world_creation_status,
        after.world_creation_create_count,
        parsed.terrain_cell_count,
        parsed.default_tile_count,
        readback.seq,
        readback.graph_rows,
        parsed.summary
    );

    assert_eq!(
        parsed.spec.properties.display_name,
        "Issue 1210 Runtime World"
    );
    assert_eq!(parsed.terrain_cell_count, 35);
    assert_eq!(parsed.default_tile_count, 35);
    assert_eq!(
        after.world_creation_create_count,
        before.world_creation_create_count + 1
    );
    assert_eq!(after.world_creation_terrain_cell_count, 35);
    assert_eq!(after.world_creation_default_tile_count, 35);
    assert!(!state_path.exists());
    assert_eq!(readback.bytes, serde_json::to_vec_pretty(&parsed).unwrap());
}

#[cfg(feature = "full-tests")]
#[test]
fn invalid_runtime_world_settings_do_not_write_state() {
    let (_temp_root, state_path, aster_dir) = test_paths("runtime-invalid");
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    runtime.world_creation = WorldCreationRuntime::new(aster_dir.clone()).unwrap();
    runtime.world_creation.draft.width_tiles = 3;

    let before = runtime.evidence();
    let error = runtime
        .create_world_from_draft_command()
        .unwrap_err()
        .to_string();
    let after = runtime.evidence();
    println!(
        "issue1210 runtime_invalid before status={} creates={} after status={} creates={} state_exists={} aster_exists={} error={}",
        before.world_creation_status,
        before.world_creation_create_count,
        after.world_creation_status,
        after.world_creation_create_count,
        state_path.exists(),
        aster_dir.exists(),
        error
    );

    assert!(error.contains("editor.world_creation.properties.width_tiles"));
    assert_eq!(
        after.world_creation_create_count,
        before.world_creation_create_count
    );
    assert!(after.world_creation_status.starts_with("error:"));
    assert!(!state_path.exists());
    assert!(!aster_dir.exists());
}

#[cfg(feature = "full-tests")]
#[test]
fn gui_created_world_is_mutated_by_the_same_mcp_project_service() {
    let (_temp_root, _state_path, aster_dir) = test_paths("gui-mcp-parity");
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    runtime.world_creation = WorldCreationRuntime::new(aster_dir.clone()).unwrap();
    runtime.create_world_from_draft_command().unwrap();
    let document_id = runtime.world_creation.draft.calyx_document_id.clone();
    let stamp = EditorTerrainStamp::new(
        "gui-mcp-parity-stamp",
        "raise",
        litd_engine::math::Transform::from_translation(litd_engine::math::Vec3::new(1.0, 0.0, 1.0)),
        2,
        2,
        1.0,
    );

    let mcp_result = call_mcp_world_tool(
        APPLY_TERRAIN_STAMP_TOOL,
        serde_json::json!({
            "aster_dir": aster_dir,
            "request_id": "issue1905-gui-mcp-parity",
            "requested_by": "litd-editor-issue1905-test",
            "idempotency_key": "issue1905-gui-mcp-parity-key",
            "document_id": document_id
                .clone(),
            "stamp": stamp
        }),
    )
    .unwrap();
    let readback = read_world_record(&aster_dir, &document_id)
        .unwrap()
        .unwrap();
    let parsed = parse_world_record(&readback.bytes).unwrap();

    assert_eq!(mcp_result.result["idempotent_replay"], false);
    assert_eq!(parsed.spec.calyx_document_id, document_id);
    assert!(
        parsed
            .document
            .terrain_stamps
            .contains_key("gui-mcp-parity-stamp")
    );
    assert_eq!(mcp_result.document_readback, None);
    assert_eq!(mcp_result.ledger_readback, None);
    assert_eq!(
        mcp_result.source_of_truth,
        "Calyx Aster world record readback"
    );
}

// #1535: TestTempDir auto-cleans on Drop (was a leaking raw env::temp_dir()).
fn test_paths(label: &str) -> (litd_engine::test_temp::TestTempDir, PathBuf, PathBuf) {
    let root = litd_engine::test_temp::TestTempDir::new(&format!("editor-world-runtime-{label}"));
    let state_path = root.path().join("world.json");
    let aster_dir = root.path().join("aster");
    (root, state_path, aster_dir)
}
