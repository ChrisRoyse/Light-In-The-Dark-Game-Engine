use super::*;
use std::path::PathBuf;

#[cfg(feature = "full-tests")]
#[test]
fn happy_path_generates_applies_reads_back_from_aster_and_supports_edit_undo() {
    let (_temp_root, state_path, aster_dir) = test_paths("happy");
    let mut runtime = AiCoAuthorRuntime::new(state_path.clone(), aster_dir.clone()).unwrap();
    println!("before happy: {}", runtime.evidence().state_summary);

    runtime.generate_proposal().unwrap();
    runtime.apply_to_world().unwrap();

    let readback = read_aster_state(&aster_dir).unwrap().unwrap();
    let state = parse_state(&readback.bytes).unwrap();
    println!(
        "after apply: objects={} seq={} graph_rows={}",
        state.document.objects.len(),
        readback.seq,
        readback.graph_rows
    );
    assert_eq!(state.document.objects.len(), 1);
    let object = state
        .document
        .objects
        .get("ai_coauthor.ability_dawnward_cinder_bloom")
        .unwrap();
    assert_eq!(
        object.properties.get("display_name").unwrap(),
        "Cinder Bloom Ward"
    );
    assert_eq!(
        object.properties.get("capability_operation_id").unwrap(),
        AI_CAPABILITY_OPERATION_ID
    );
    assert!(
        object
            .properties
            .get("source_refs")
            .unwrap()
            .contains("Aster://")
    );

    runtime
        .hand_edit_last_object("Cinder Bloom Ward FSV Edit")
        .unwrap();
    let edited = parse_state(&read_aster_state(&aster_dir).unwrap().unwrap().bytes).unwrap();
    let edited_object = edited
        .document
        .objects
        .get("ai_coauthor.ability_dawnward_cinder_bloom")
        .unwrap();
    println!(
        "after hand edit: display_name={} revision={}",
        edited_object.properties.get("display_name").unwrap(),
        edited_object.properties.get("hand_edit_revision").unwrap()
    );
    assert_eq!(
        edited_object.properties.get("display_name").unwrap(),
        "Cinder Bloom Ward FSV Edit"
    );

    runtime.undo_last_apply().unwrap();
    let undone = parse_state(&read_aster_state(&aster_dir).unwrap().unwrap().bytes).unwrap();
    println!(
        "after undo: objects={} transactions={}",
        undone.document.objects.len(),
        undone.transactions.len()
    );
    assert!(undone.document.objects.is_empty());
    // ai co-author state persists to the Aster vault only (save_state writes just the
    // vault); the legacy JSON mirror is never written, so it must be absent -- proving
    // the Aster source of truth with no side-store leak (#1489).
    assert!(
        !state_path.exists(),
        "legacy JSON mirror must not be written; ai co-author state lives in the Aster vault"
    );
}

// #1535: own a `TestTempDir` guard so the temp root is `remove_dir_all`'d on Drop instead of
// leaking under `%TEMP%/litd-ai-coauthor-*` forever (the raw `env::temp_dir().join(...)` this
// replaced had no cleanup). Callers MUST bind the returned guard for the whole test.
fn test_paths(label: &str) -> (litd_engine::test_temp::TestTempDir, PathBuf, PathBuf) {
    let root = litd_engine::test_temp::TestTempDir::new(&format!("ai-coauthor-{label}"));
    let state_path = root.path().join("state.json");
    let aster_dir = root.path().join("aster");
    (root, state_path, aster_dir)
}
