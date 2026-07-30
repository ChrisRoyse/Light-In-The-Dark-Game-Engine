use std::{collections::BTreeMap, fs};

use litd_engine::math::Transform;
use serde_json::Value;

use crate::{
    history::{EditorDocument, EditorObject, stable_fingerprint},
    mcp_project_tools::{
        LitdWorldProject, MCP_LITDWORLD_LEGACY_SCHEMA, MCP_LITDWORLD_SCHEMA,
        MCP_LITDWORLD_SOURCE_OF_TRUTH, mcp_project_tools_publish::package_project,
        mcp_project_tools_store::write_litdworld_project,
        mcp_project_tools_trigger_association::deserialize_litdworld_project,
        mcp_project_tools_validation::validate_project_file, read_litdworld_project,
        replace_project_trigger_association,
    },
    trigger_editor::issue733_sample_project,
};

#[test]
fn issue728_owned_trigger_association_roundtrips_with_binding_fingerprint() {
    crate::mcp_project_tools::ensure_project_root_env_for_tests();
    let root = crate::test_scratch::issue_scratch_dir("issue728_trigger_association", "roundtrip");
    if root.exists() {
        fs::remove_dir_all(&root).unwrap();
    }
    fs::create_dir_all(&root).unwrap();
    let path = root.join("owned-trigger.litdworld");
    let mut project = fixture_world_project();
    let trigger_project = issue733_sample_project().unwrap();
    let bindings = BTreeMap::from([("player_one".to_string(), 0)]);
    replace_project_trigger_association(
        &mut project,
        Some(trigger_project.clone()),
        bindings.clone(),
    )
    .unwrap();

    let written = write_litdworld_project(&path, &project).unwrap();
    let readback = read_litdworld_project(&path).unwrap();

    assert_eq!(written, project);
    assert_eq!(readback, project);
    assert_eq!(
        readback.trigger_editor_project.as_ref(),
        Some(&trigger_project)
    );
    assert_eq!(readback.trigger_player_bindings, bindings);
    assert!(
        readback
            .trigger_association_fingerprint
            .as_deref()
            .is_some_and(|value| !value.is_empty())
    );

    let mut tampered = readback;
    tampered
        .trigger_player_bindings
        .insert("player_one".to_string(), 1);
    let error = validate_project_file(&tampered).unwrap_err().to_string();
    assert!(error.contains("trigger_association_fingerprint"), "{error}");
}

#[test]
fn issue728_owned_trigger_packaging_fails_before_write_when_bindings_are_incomplete() {
    crate::mcp_project_tools::ensure_project_root_env_for_tests();
    let root =
        crate::test_scratch::issue_scratch_dir("issue728_trigger_association", "missing-binding");
    fs::create_dir_all(&root).unwrap();
    let package_path = root.join("must-not-exist.litdgame");
    if package_path.exists() {
        fs::remove_file(&package_path).unwrap();
    }
    let mut project = fixture_world_project();
    replace_project_trigger_association(
        &mut project,
        Some(issue733_sample_project().unwrap()),
        BTreeMap::new(),
    )
    .unwrap();

    let error = package_project(
        &project,
        package_path.to_str().unwrap(),
        "issue728-missing-binding",
        "issue728-tests",
        8728,
        4 * 1024 * 1024,
    )
    .unwrap_err()
    .to_string();

    assert!(error.contains("trigger_player_bindings"), "{error}");
    assert!(error.contains("player_one"), "{error}");
    assert!(!package_path.exists());
}

#[test]
fn issue728_only_literal_v1_projects_receive_trigger_association_defaults() {
    let current = fixture_world_project();
    let mut legacy = serde_json::to_value(&current).unwrap();
    let object = legacy.as_object_mut().unwrap();
    object.insert(
        "schema".to_string(),
        Value::String(MCP_LITDWORLD_LEGACY_SCHEMA.to_string()),
    );
    object.remove("trigger_editor_project");
    object.remove("trigger_player_bindings");
    object.remove("trigger_association_fingerprint");

    let migrated = deserialize_litdworld_project(&serde_json::to_vec(&legacy).unwrap()).unwrap();
    assert_eq!(migrated.schema, MCP_LITDWORLD_SCHEMA);
    assert!(migrated.trigger_editor_project.is_none());
    assert!(migrated.trigger_player_bindings.is_empty());
    assert!(migrated.trigger_association_fingerprint.is_none());
    validate_project_file(&migrated).unwrap();

    object.insert(
        "schema".to_string(),
        Value::String(MCP_LITDWORLD_SCHEMA.to_string()),
    );
    let v2_error = deserialize_litdworld_project(&serde_json::to_vec(&legacy).unwrap())
        .unwrap_err()
        .to_string();
    assert!(v2_error.contains("trigger_editor_project"), "{v2_error}");

    object.insert(
        "schema".to_string(),
        Value::String(MCP_LITDWORLD_LEGACY_SCHEMA.to_string()),
    );
    object.insert("trigger_editor_project".to_string(), Value::Null);
    let poisoned_legacy_error =
        deserialize_litdworld_project(&serde_json::to_vec(&legacy).unwrap())
            .unwrap_err()
            .to_string();
    assert!(
        poisoned_legacy_error.contains("must not contain v2 field"),
        "{poisoned_legacy_error}"
    );
}

fn fixture_world_project() -> LitdWorldProject {
    let mut document =
        EditorDocument::new("calyx://world/issue728-associated", "issue728-rev-1").unwrap();
    document
        .upsert_object(EditorObject::new(
            "world",
            "World",
            None,
            Transform::IDENTITY,
        ))
        .unwrap();
    let document_fingerprint = stable_fingerprint(&document).unwrap();
    LitdWorldProject {
        schema: MCP_LITDWORLD_SCHEMA.to_string(),
        issue: 926,
        project_id: "issue728-associated".to_string(),
        title: "Issue 728 Associated Trigger".to_string(),
        version: "1.0.0".to_string(),
        tags: vec!["trigger".to_string()],
        source_of_truth: MCP_LITDWORLD_SOURCE_OF_TRUTH.to_string(),
        snapshot_label: "association-roundtrip".to_string(),
        document_fingerprint,
        document,
        trigger_editor_project: None,
        trigger_player_bindings: BTreeMap::new(),
        trigger_association_fingerprint: None,
    }
}
