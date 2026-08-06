use super::*;

#[cfg(feature = "full-tests")]
#[test]
fn issue1903_publish_revision_a_and_b_preserves_project_identity_and_artifacts() {
    let root = test_root("revisions");
    clean_dir(&root);
    let state_path = root.join("project-state.json");
    let project_path = root.join("ashen-reach.litdworld.json");
    let package_a_path = root.join("ashen-reach-revision-a.litdgame.json");
    let package_b_path = root.join("ashen-reach-revision-b.litdgame.json");
    let catalog_path = root.join("publish-catalog.json");
    let thumbnail_path = root.join("thumbnail.png");
    fs::write(&thumbnail_path, PNG_1X1_RGBA).unwrap();

    let document_a = fixture_document();
    call_mcp_project_tool(
        NEW_OPEN_SAVE_TOOL,
        save_args_with_identity(
            &state_path,
            &root,
            &project_path,
            document_a.clone(),
            "issue1903-save-a",
            "issue1903-project-ledger",
        ),
    )
    .unwrap();
    call_mcp_project_tool(
        PUBLISH_LITDGAME_TOOL,
        publish_args(PublishArgsArgs {
            state_path: &state_path,
            root: &root,
            project_path: &project_path,
            package_path: &package_a_path,
            catalog_path: &catalog_path,
            thumbnail_path: &thumbnail_path,
            version: "1.2.3",
            max_package_bytes: 262_144,
        }),
    )
    .unwrap();
    let package_a_sha256 = sha256_hex(&fs::read(&package_a_path).unwrap());

    let mut document_b = document_a.clone();
    document_b.revision_id = "issue1156-rev-2".to_string();
    document_b
        .objects
        .get_mut("unit_publish_hero")
        .unwrap()
        .properties
        .insert("faction".to_string(), "Duskward".to_string());
    call_mcp_project_tool(
        NEW_OPEN_SAVE_TOOL,
        save_args_with_identity(
            &state_path,
            &root,
            &project_path,
            document_b.clone(),
            "issue1903-save-b",
            "issue1903-project-ledger",
        ),
    )
    .unwrap();
    call_mcp_project_tool(
        PUBLISH_LITDGAME_TOOL,
        publish_args(PublishArgsArgs {
            state_path: &state_path,
            root: &root,
            project_path: &project_path,
            package_path: &package_b_path,
            catalog_path: &catalog_path,
            thumbnail_path: &thumbnail_path,
            version: "1.2.4",
            max_package_bytes: 262_144,
        }),
    )
    .unwrap();
    let package_b_sha256 = sha256_hex(&fs::read(&package_b_path).unwrap());

    let state_readback = read_mcp_project_state(&state_path).unwrap();
    let catalog_readback = read_publish_catalog(&catalog_path).unwrap();
    let project = state_readback.state.projects.first().unwrap();
    assert_eq!(state_readback.project_count, 1);
    assert_eq!(state_readback.package_count, 2);
    assert_eq!(state_readback.published_count, 2);
    assert_eq!(catalog_readback.catalog.entry_count, 2);
    assert_eq!(project.project_id, "project.ashen_reach_issue1156");
    assert_eq!(project.revision_id, document_b.revision_id);
    assert_ne!(
        project.document_fingerprint,
        stable_fingerprint(&document_a).unwrap()
    );

    let package_a = state_readback
        .state
        .packages
        .iter()
        .find(|package| package.package_sha256 == package_a_sha256)
        .unwrap();
    let package_b = state_readback
        .state
        .packages
        .iter()
        .find(|package| package.package_sha256 == package_b_sha256)
        .unwrap();
    assert_ne!(package_a.package_id, package_b.package_id);
    assert_ne!(
        package_a.document_fingerprint,
        package_b.document_fingerprint
    );
    assert_eq!(package_a.project_id, project.project_id);
    assert_eq!(package_b.project_id, project.project_id);
    assert!(package_a_path.exists());
    assert!(package_b_path.exists());
    assert!(
        catalog_readback
            .catalog
            .entries
            .iter()
            .any(|entry| entry.package_sha256 == package_a_sha256)
    );
    assert!(
        catalog_readback
            .catalog
            .entries
            .iter()
            .any(|entry| entry.package_sha256 == package_b_sha256)
    );
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1903_publish_retry_replays_and_mismatch_preserves_state() {
    let root = test_root("retry");
    clean_dir(&root);
    let state_path = root.join("project-state.json");
    let project_path = root.join("ashen-reach.litdworld.json");
    let package_path = root.join("ashen-reach.litdgame.json");
    let catalog_path = root.join("publish-catalog.json");
    let thumbnail_path = root.join("thumbnail.png");
    fs::write(&thumbnail_path, PNG_1X1_RGBA).unwrap();
    call_mcp_project_tool(
        NEW_OPEN_SAVE_TOOL,
        save_args_with_identity(
            &state_path,
            &root,
            &project_path,
            fixture_document(),
            "issue1903-retry-save",
            "issue1903-retry-ledger",
        ),
    )
    .unwrap();

    let args = publish_args(PublishArgsArgs {
        state_path: &state_path,
        root: &root,
        project_path: &project_path,
        package_path: &package_path,
        catalog_path: &catalog_path,
        thumbnail_path: &thumbnail_path,
        version: "1.2.3",
        max_package_bytes: 262_144,
    });
    call_mcp_project_tool(PUBLISH_LITDGAME_TOOL, args.clone()).unwrap();
    let replay = call_mcp_project_tool(PUBLISH_LITDGAME_TOOL, args.clone()).unwrap();
    assert_eq!(replay.result["idempotent_replay"], true);
    let state_before_mismatch = read_mcp_project_state(&state_path).unwrap();
    let catalog_before_mismatch = read_publish_catalog(&catalog_path).unwrap();

    let mut mismatch_args = args;
    mismatch_args["title"] = json!("Mismatched retry metadata");
    let mismatch_error = call_mcp_project_tool(PUBLISH_LITDGAME_TOOL, mismatch_args)
        .unwrap_err()
        .to_string();
    let state_after_mismatch = read_mcp_project_state(&state_path).unwrap();
    let catalog_after_mismatch = read_publish_catalog(&catalog_path).unwrap();
    assert!(mismatch_error.contains("publish.retry"));
    assert_eq!(state_after_mismatch.sha256, state_before_mismatch.sha256);
    assert_eq!(
        catalog_after_mismatch.sha256,
        catalog_before_mismatch.sha256
    );
    assert_eq!(state_after_mismatch.published_count, 1);
    assert_eq!(catalog_after_mismatch.catalog.entry_count, 1);
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1903_missing_project_record_fails_without_publication_state() {
    let root = test_root("missing-project");
    clean_dir(&root);
    let state_path = root.join("project-state.json");
    let project_path = root.join("missing-project.litdworld.json");
    let package_path = root.join("missing-project.litdgame.json");
    let catalog_path = root.join("publish-catalog.json");
    let thumbnail_path = root.join("thumbnail.png");
    fs::write(&thumbnail_path, PNG_1X1_RGBA).unwrap();
    let before = (
        state_path.exists(),
        project_path.exists(),
        package_path.exists(),
        catalog_path.exists(),
    );

    let error = call_mcp_project_tool(
        PUBLISH_LITDGAME_TOOL,
        publish_args(PublishArgsArgs {
            state_path: &state_path,
            root: &root,
            project_path: &project_path,
            package_path: &package_path,
            catalog_path: &catalog_path,
            thumbnail_path: &thumbnail_path,
            version: "1.2.3",
            max_package_bytes: 262_144,
        }),
    )
    .unwrap_err()
    .to_string();

    let after = (
        state_path.exists(),
        project_path.exists(),
        package_path.exists(),
        catalog_path.exists(),
    );
    assert!(error.contains("project"), "unexpected error: {error}");
    assert_eq!(before, after);
}
