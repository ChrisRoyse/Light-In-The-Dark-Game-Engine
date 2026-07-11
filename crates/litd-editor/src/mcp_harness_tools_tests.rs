use std::{fs, path::Path, path::PathBuf};

use serde_json::{Value, json};

use crate::{
    asset_products::assign_vault_model_to_unit,
    asset_vault::AssetVaultCatalog,
    history::{EditorDocument, EditorObject},
    mcp_harness_tools::{
        ASSERT_STATE_TOOL, CALYX_SIGNALS_TOOL, DRIVE_BOT_TOOL, READ_EVENTS_TOOL, READ_HARNESS_TOOL,
        RUN_HEADLESS_TOOL, RUN_ORACLES_TOOL, RUN_PEV_TOOL, SCREENSHOT_DIFF_TOOL,
        SNAPSHOT_BRANCH_TOOL, call_mcp_harness_tool, read_mcp_harness_aster_ledger,
        read_mcp_harness_state,
    },
    mcp_project_tools::{NEW_OPEN_SAVE_TOOL, ProjectLifecycleAction, call_mcp_project_tool},
};
use litd_engine::math::{Transform, Vec3};

#[test]
fn issue1178_agent_harness_tools_full_cycle_and_read_real_state() {
    let root = test_root("unit");
    clean_dir(&root);
    let project_path = root.join("harness-world.litdworld.json");
    create_project(&root, &project_path);
    let state_path = root.join("harness-state.json");
    let aster_dir = root.join("aster");

    let before = state_summary(&state_path, &aster_dir);
    println!(
        "issue1178 before {}",
        serde_json::to_string(&before).unwrap()
    );

    let run = call_mcp_harness_tool(
        RUN_HEADLESS_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "run-ledger",
            json!({
                "run_id": "issue1178-run",
                "project_path": project_path,
                "camera_rig": "TopDown",
                "ticks": 64
            }),
        ),
    )
    .unwrap();
    assert_eq!(run.state_readback.as_ref().unwrap().run_count, 1);
    assert_eq!(
        run.state_readback.as_ref().unwrap().state.runs[0].final_tick,
        64
    );
    assert!(run.ledger_readback.as_ref().unwrap().aster.seq > 0);

    call_mcp_harness_tool(
        SNAPSHOT_BRANCH_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "branch-ledger",
            json!({
                "run_id": "issue1178-run",
                "snapshot_id": "issue1178-snapshot",
                "branch_id": "issue1178-branch",
                "branch_ticks": 8
            }),
        ),
    )
    .unwrap();

    let assertion = call_mcp_harness_tool(
        ASSERT_STATE_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "assert-ledger",
            json!({
                "verdict_id": "issue1178-assert",
                "run_id": "issue1178-run",
                "assertions": [
                    {"assertion_id": "final-tick", "kind": "final_tick_equals", "expected_u64": 64},
                    {"assertion_id": "spawned", "kind": "spawned_bodies_equals", "expected_u64": 1},
                    {"assertion_id": "verdict", "kind": "verdict_equals", "expected_string": "passed"}
                ]
            }),
        ),
    )
    .unwrap();
    assert_eq!(
        assertion.result["assertion_verdict"]["verdict"].as_str(),
        Some("passed")
    );

    call_mcp_harness_tool(
        RUN_ORACLES_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "oracle-ledger",
            json!({
                "oracle_run_id": "issue1178-oracles",
                "run_id": "issue1178-run",
                "oracles": ["deterministic_replay", "presentation_non_empty", "no_error_verdict"]
            }),
        ),
    )
    .unwrap();

    call_mcp_harness_tool(
        DRIVE_BOT_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "bot-ledger",
            json!({
                "bot_run_id": "issue1178-bot",
                "run_id": "issue1178-run",
                "bot_id": "lowered-agent-1",
                "driver_kind": "heuristic",
                "objective": {"kind": "reach_position_x_at_least", "min_x_milli": 1050},
                "expected_outcome": "completed",
                "ticks": 4,
                "sample_interval_ticks": 1,
                "velocity_x_milli": 1250,
                "velocity_z_milli": 0
            }),
        ),
    )
    .unwrap();

    call_mcp_harness_tool(
        SCREENSHOT_DIFF_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "screenshot-ledger",
            json!({
                "diff_id": "issue1178-same-png",
                "baseline_path": real_png(),
                "candidate_path": real_png(),
                "max_changed_bytes": 0
            }),
        ),
    )
    .unwrap();

    call_mcp_harness_tool(
        CALYX_SIGNALS_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "signals-ledger",
            json!({
                "signal_batch_id": "issue1178-signals",
                "run_id": "issue1178-run"
            }),
        ),
    )
    .unwrap();

    let pev = call_mcp_harness_tool(
        RUN_PEV_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "pev-ledger",
            json!({
                "pev_id": "issue1178-pev",
                "run_id": "issue1178-pev-run",
                "project_path": project_path,
                "camera_rig": "TopDown",
                "ticks": 16,
                "assertions": [
                    {"assertion_id": "pev-final-tick", "kind": "final_tick_equals", "expected_u64": 16},
                    {"assertion_id": "pev-spawned", "kind": "spawned_bodies_equals", "expected_u64": 1}
                ],
                "oracles": ["deterministic_replay", "presentation_non_empty"]
            }),
        ),
    )
    .unwrap();
    assert_eq!(pev.result["pev"]["verdict"].as_str(), Some("passed"));

    let read_events = call_mcp_harness_tool(
        READ_EVENTS_TOOL,
        json!({
            "state_path": state_path,
            "after_event_index": 0,
            "limit": 20
        }),
    )
    .unwrap();
    assert_eq!(read_events.result["events"].as_array().unwrap().len(), 8);

    let read_state =
        call_mcp_harness_tool(READ_HARNESS_TOOL, json!({ "state_path": state_path })).unwrap();
    let state = &read_state.state_readback.as_ref().unwrap().state;
    assert_eq!(state.runs.len(), 2);
    assert_eq!(state.snapshots.len(), 1);
    assert_eq!(state.assertions.len(), 2);
    assert_eq!(state.oracle_runs.len(), 2);
    assert_eq!(state.bot_runs.len(), 1);
    assert_eq!(state.screenshot_diffs.len(), 1);
    assert_eq!(state.calyx_signals.len(), 2);
    assert_eq!(state.pev_runs.len(), 1);
    assert_eq!(state.events.len(), 8);

    let aster = read_mcp_harness_aster_ledger(&aster_dir, "issue1178-pev-ledger")
        .unwrap()
        .expect("PEV ledger should exist in Aster");
    assert_eq!(aster.sha256, pev.ledger_readback.as_ref().unwrap().sha256);
    assert!(aster.graph_rows >= 2);

    let after = state_summary(&state_path, &aster_dir);
    println!("issue1178 after {}", serde_json::to_string(&after).unwrap());
}

#[test]
fn issue1178_agent_harness_edges_fail_closed_without_partial_writes() {
    let root = test_root("edges");
    clean_dir(&root);
    let project_path = root.join("harness-world.litdworld.json");
    create_project(&root, &project_path);
    let state_path = root.join("harness-state.json");
    let aster_dir = root.join("aster");

    let empty_before = state_summary(&state_path, &aster_dir);
    let empty_assertions = call_mcp_harness_tool(
        ASSERT_STATE_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "empty-assert-ledger",
            json!({
                "verdict_id": "empty",
                "run_id": "missing",
                "assertions": []
            }),
        ),
    )
    .unwrap_err()
    .to_string();
    let empty_after = state_summary(&state_path, &aster_dir);
    assert_eq!(empty_before, empty_after);
    println!(
        "issue1178 empty_assertions before={} after={} error={}",
        empty_before, empty_after, empty_assertions
    );

    call_mcp_harness_tool(
        RUN_HEADLESS_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "run-ledger",
            json!({
                "run_id": "issue1178-edge-run",
                "project_path": project_path,
                "camera_rig": "TopDown",
                "ticks": 4
            }),
        ),
    )
    .unwrap();

    let pev_before = state_summary(&state_path, &aster_dir);
    let failed_pev = call_mcp_harness_tool(
        RUN_PEV_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "failed-pev-ledger",
            json!({
                "pev_id": "issue1178-failed-pev",
                "run_id": "issue1178-failed-pev-run",
                "project_path": project_path,
                "camera_rig": "TopDown",
                "ticks": 5,
                "assertions": [
                    {"assertion_id": "wrong-final-tick", "kind": "final_tick_equals", "expected_u64": 999}
                ],
                "oracles": ["deterministic_replay"]
            }),
        ),
    )
    .unwrap_err()
    .to_string();
    let pev_after = state_summary(&state_path, &aster_dir);
    assert_eq!(pev_before, pev_after);
    println!(
        "issue1178 failed_pev before={} after={} error={}",
        pev_before, pev_after, failed_pev
    );

    let screenshot_before = state_summary(&state_path, &aster_dir);
    let missing_screenshot = call_mcp_harness_tool(
        SCREENSHOT_DIFF_TOOL,
        json_with_context(
            &root,
            &state_path,
            &aster_dir,
            "missing-screenshot-ledger",
            json!({
                "diff_id": "missing-png",
                "baseline_path": real_png(),
                "candidate_path": root.join("missing.png"),
                "max_changed_bytes": 0
            }),
        ),
    )
    .unwrap_err()
    .to_string();
    let screenshot_after = state_summary(&state_path, &aster_dir);
    assert_eq!(screenshot_before, screenshot_after);
    println!(
        "issue1178 missing_screenshot before={} after={} error={}",
        screenshot_before, screenshot_after, missing_screenshot
    );

    let read_limit = call_mcp_harness_tool(
        READ_EVENTS_TOOL,
        json!({
            "state_path": state_path,
            "after_event_index": 0,
            "limit": 0
        }),
    )
    .unwrap_err()
    .to_string();
    let read_after = state_summary(&state_path, &aster_dir);
    assert_eq!(screenshot_after, read_after);
    println!("issue1178 read_limit_error={read_limit}");
}

#[test]
fn issue1518_harness_tool_rejects_out_of_root_paths_without_writing() {
    // #1518 confinement close gate for the harness family: poisoned paths outside the
    // project root are rejected at the read-handler confinement AND at load_state (the
    // shared choke point for every mutation handler's context paths), before any fs effect.
    let root = test_root("issue1518-confine");
    let project_path = root.join("harness-project.litdworld.json");
    create_project(&root, &project_path);
    let aster_dir = root.join("aster");
    let good_state = root.join("harness-state.json");

    // --- EDGE 1: READ_HARNESS_TOOL with an absolute state_path OUTSIDE the workspace root ---
    let _temp_root = litd_engine::test_temp::TestTempDir::new("issue1518-harness");
    let escape_dir = _temp_root.path().to_path_buf();
    if escape_dir.exists() {
        fs::remove_dir_all(&escape_dir).ok();
    }
    let escape_state = escape_dir.join("harness-state.json");
    let e1 = call_mcp_harness_tool(READ_HARNESS_TOOL, json!({ "state_path": escape_state }))
        .unwrap_err()
        .to_string();
    println!("issue1518 harness read absolute-escape rejected: {e1}");
    assert!(
        e1.contains("outside the project root"),
        "expected outside-root rejection, got: {e1}"
    );
    assert!(!escape_dir.exists());

    // --- EDGE 2: READ_HARNESS_TOOL with a ..-traversal state_path ---
    let e2 = call_mcp_harness_tool(
        READ_HARNESS_TOOL,
        json!({ "state_path": "hs/../../litd-issue1518-harness-traversal" }),
    )
    .unwrap_err()
    .to_string();
    println!("issue1518 harness read traversal rejected: {e2}");
    assert!(
        e2.contains("parent-directory"),
        "expected traversal rejection, got: {e2}"
    );

    // --- EDGE 3: a mutation (RUN_HEADLESS) whose context state_path escapes the root is
    // rejected at load_state before any state is written ---
    let run_args = json_with_context(
        &root,
        &escape_state,
        &aster_dir,
        "run-ledger",
        json!({
            "run_id": "issue1518-run",
            "project_path": project_path,
            "camera_rig": "TopDown",
            "ticks": 4
        }),
    );
    let e3 = call_mcp_harness_tool(RUN_HEADLESS_TOOL, run_args)
        .unwrap_err()
        .to_string();
    println!("issue1518 harness run write-sink escape rejected: {e3}");
    assert!(
        e3.contains("outside the project root"),
        "expected outside-root rejection at load_state, got: {e3}"
    );
    assert!(
        !escape_dir.exists(),
        "confinement breach: harness wrote state outside the project root"
    );
    assert!(
        !good_state.exists(),
        "no in-root state should be written by a rejected mutation"
    );
}

fn json_with_context(
    root: &Path,
    state_path: &Path,
    aster_dir: &Path,
    ledger_id: &str,
    mut value: Value,
) -> Value {
    let object = value.as_object_mut().unwrap();
    object.insert("request_id".to_string(), json!(ledger_id));
    object.insert(
        "requested_by".to_string(),
        json!("litd-editor-issue1178-test"),
    );
    object.insert("state_path".to_string(), json!(state_path));
    object.insert("state_id".to_string(), json!("issue1178-harness-state"));
    object.insert(
        "ledger_path".to_string(),
        json!(root.join(format!("{ledger_id}.json"))),
    );
    object.insert(
        "ledger_id".to_string(),
        json!(format!("issue1178-{ledger_id}")),
    );
    object.insert("aster_dir".to_string(), json!(aster_dir));
    value
}

fn create_project(root: &Path, project_path: &Path) {
    let document = fixture_document();
    call_mcp_project_tool(
        NEW_OPEN_SAVE_TOOL,
        json!({
            "request_id": "issue1178-project-save",
            "requested_by": "litd-editor-issue1178-test",
            "state_path": root.join("project-state.json"),
            "state_id": "issue1178-project-state",
            "ledger_path": root.join("project-ledger.json"),
            "ledger_id": "issue1178-project-ledger",
            "action": ProjectLifecycleAction::SaveSnapshot,
            "project_id": "project.harness_issue1178",
            "title": "Harness Issue 1178",
            "version": "1.0.0",
            "tags": ["agent_harness", "fsv"],
            "project_path": project_path,
            "snapshot_label": "harness-source",
            "document": document
        }),
    )
    .unwrap();
}

fn fixture_document() -> EditorDocument {
    let mut document =
        EditorDocument::new("calyx://world/issue1178-harness", "issue1178-rev-1").unwrap();
    document
        .upsert_object(EditorObject::new(
            "world",
            "World",
            None,
            Transform::IDENTITY,
        ))
        .unwrap();
    document
        .upsert_object(
            EditorObject::new(
                "unit_playtest_hero",
                "Unit",
                Some("world".to_string()),
                Transform::from_translation(Vec3::new(1.0, 0.0, -2.0)),
            )
            .with_property("faction", "Dawnward"),
        )
        .unwrap();
    let record = AssetVaultCatalog::load_default_cached()
        .unwrap()
        .records()
        .iter()
        .find(|record| {
            record.relative_path == "sources/quaternius/game-kit/medievaldungeon/FBX/Rock1.fbx"
        })
        .cloned()
        .expect("real vault must contain Quaternius Rock1");
    assign_vault_model_to_unit(&mut document, "unit_playtest_hero", &record).unwrap();
    document
}

fn state_summary(state_path: &Path, aster_dir: &Path) -> String {
    let state = read_mcp_harness_state(state_path).ok();
    let aster_exists = aster_dir.exists();
    json!({
        "state_exists": state_path.exists(),
        "state_sha": state.as_ref().map(|read| read.sha256.clone()),
        "state_fingerprint": state.as_ref().map(|read| read.state_fingerprint.clone()),
        "run_count": state.as_ref().map(|read| read.run_count).unwrap_or_default(),
        "event_count": state.as_ref().map(|read| read.event_count).unwrap_or_default(),
        "aster_exists": aster_exists
    })
    .to_string()
}

fn test_root(name: &str) -> PathBuf {
    crate::mcp_project_tools::ensure_project_root_env_for_tests();
    crate::test_scratch::issue_scratch_dir("issue1178_mcp_harness_tools", name)
}

fn real_png() -> PathBuf {
    // Build from the workspace-root ancestor WITHOUT `..` components: the #1518 path
    // confinement rejects any parent-directory component (traversal defense), and a real MCP
    // caller passes a clean in-root path. CARGO_MANIFEST_DIR is <workspace>/crates/litd-editor,
    // so nth(2) is the workspace root.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("litd-editor lives under <workspace>/crates/litd-editor")
        .join("local-asset-vault")
        .join("extracted")
        .join("ambientcg")
        .join("material")
        .join("PavingStones051")
        .join("4K-JPG")
        .join("PavingStones051.png")
}

fn clean_dir(path: &Path) {
    if path.exists() {
        fs::remove_dir_all(path).unwrap();
    }
    fs::create_dir_all(path).unwrap();
}
