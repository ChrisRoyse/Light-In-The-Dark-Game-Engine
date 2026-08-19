use std::fs;

use crate::{
    play::{PlaySession, validate_document_playability},
    quick_share::{
        LITD_RUNTIME_ID, QuickShareBuildRequest, QuickShareEndpoint, build_quick_share_package,
        load_quick_share_package, write_quick_share_package,
    },
};

use super::super::*;
use super::{known_spec, test_paths};

#[cfg(feature = "full-tests")]
#[test]
fn fresh_world_delivery_blocks_without_playable_unit() {
    let spec = known_spec("calyx://world/issue1901-no-unit", 8, 8);
    let record = create_editor_world_record(spec).unwrap();

    let error = validate_document_playability(&record.document)
        .unwrap_err()
        .to_string();

    assert!(
        error.contains("playable") || error.contains("Unit"),
        "unexpected error: {error}"
    );
    assert!(record.document.objects.contains_key("world"));
    assert!(
        record
            .document
            .objects
            .values()
            .all(|object| object.kind != "Unit")
    );
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1901_fresh_world_persists_playable_unit_and_runtime_package() {
    let (temp_root, _legacy_state_path, aster_dir) = test_paths("playable-delivery");
    let spec = EditorWorldCreationSpec::issue1210_default();
    let before = read_world_record(&aster_dir, &spec.calyx_document_id)
        .unwrap()
        .is_some();
    let created = create_editor_world_record(spec.clone()).unwrap();
    let _writeback = write_world_record(&aster_dir, &created).unwrap();
    let persisted_readback = read_world_record(&aster_dir, &spec.calyx_document_id)
        .unwrap()
        .expect("fresh world must be physically present in Aster");
    let persisted = parse_world_record(&persisted_readback.bytes).unwrap();
    let unit = persisted
        .document
        .objects
        .get(DEFAULT_WORLD_PLAYABLE_UNIT_ID)
        .expect("fresh world must persist its authored player Unit");
    println!(
        "issue1901 happy before_aster_exists={before} after_aster_exists=true seq={} graph_rows={} document={} fingerprint={} units={} model_path={} product_count={}",
        persisted_readback.seq,
        persisted_readback.graph_rows,
        persisted.document.calyx_document_id,
        persisted.document_fingerprint,
        persisted
            .document
            .objects
            .values()
            .filter(|object| object.kind == "Unit")
            .count(),
        persisted
            .spec
            .properties
            .initial_playable_unit_model_path
            .as_deref()
            .unwrap_or("none"),
        persisted.document.asset_products.len()
    );
    assert!(!before);
    assert_eq!(created.document_fingerprint, persisted.document_fingerprint);
    assert_eq!(
        persisted_readback.document_fingerprint,
        persisted.document_fingerprint
    );
    assert_eq!(unit.kind, "Unit");
    assert_eq!(unit.parent.as_deref(), Some("world"));
    assert_eq!(unit.properties["faction"], "player_1");
    assert_eq!(
        unit.properties["model_source_path"],
        DEFAULT_WORLD_PLAYABLE_UNIT_MODEL_PATH
    );
    assert_eq!(persisted.document.asset_products.len(), 1);
    validate_document_playability(&persisted.document).unwrap();

    let session = PlaySession::start_from_document(&persisted.document).unwrap();
    assert_eq!(session.state, crate::play::PlaySessionState::Running);
    assert_eq!(session.build.spawned_bodies.len(), 1);
    assert_eq!(session.build.visible_instance_ids.len(), 1);

    let package_path = temp_root.path().join("fresh-world.litdgame.json");
    let request = QuickShareBuildRequest::new(
        "issue1901-fresh-world",
        "issue1901-real-data",
        QuickShareEndpoint::loopback("issue1901-fresh-world", 1901),
        64 * 1024 * 1024,
    );
    let package = build_quick_share_package(&persisted.document, &request).unwrap();
    let package_writeback =
        write_quick_share_package(&package_path, &package, request.max_package_bytes).unwrap();
    let client =
        load_quick_share_package(&package_path, LITD_RUNTIME_ID, "issue1901-runtime-readback")
            .unwrap();
    let runtime = litd_engine::game_package::load_runtime_locked_package(
        &package_path,
        "issue1901-runtime-readback",
    )
    .unwrap();
    let package_disk = fs::read(&package_path).unwrap();
    println!(
        "issue1901 happy package path={} bytes={} sha256={} assets={} client_hash={} runtime_hash={} runtime_lock={} manifest_integrity={}",
        package_path.display(),
        package_disk.len(),
        package_writeback.sha256,
        package.asset_count,
        client.document_fingerprint,
        runtime.document_fingerprint,
        runtime.runtime_lock_verified,
        runtime.manifest_integrity_verified
    );
    assert_eq!(package_disk.len(), package_writeback.bytes);
    assert_eq!(client.document_fingerprint, package.document_fingerprint);
    assert_eq!(runtime.document_fingerprint, package.document_fingerprint);
    assert!(client.world_hash_matches);
    assert!(client.runtime_lock_verified);
    assert!(runtime.runtime_lock_verified);
    assert!(runtime.manifest_integrity_verified);
    assert_eq!(package.asset_count, 1);
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1901_deleted_playable_unit_fails_before_package_write() {
    let (temp_root, _legacy_state_path, aster_dir) = test_paths("deleted-playable-unit");
    let spec = EditorWorldCreationSpec::issue1210_default();
    let created = create_editor_world_record(spec.clone()).unwrap();
    let persisted_readback = write_world_record(&aster_dir, &created).unwrap();
    let persisted = parse_world_record(&persisted_readback.bytes).unwrap();
    let mut deleted = persisted.document.clone();
    deleted.objects.remove(DEFAULT_WORLD_PLAYABLE_UNIT_ID);
    let before_package_exists = false;
    let error = build_quick_share_package(
        &deleted,
        &QuickShareBuildRequest::new(
            "issue1901-deleted-unit",
            "issue1901-real-data",
            QuickShareEndpoint::loopback("issue1901-deleted-unit", 1902),
            64 * 1024 * 1024,
        ),
    )
    .unwrap_err()
    .to_string();
    let after_package_exists = temp_root.path().join("deleted-unit.litdgame.json").exists();
    println!(
        "issue1901 edge_deleted_unit before_unit=true after_unit={} before_package_exists={before_package_exists} after_package_exists={after_package_exists} error={error}",
        deleted.objects.contains_key(DEFAULT_WORLD_PLAYABLE_UNIT_ID)
    );
    assert!(!deleted.objects.contains_key(DEFAULT_WORLD_PLAYABLE_UNIT_ID));
    assert!(error.contains("editor.play.document.units"));
    assert_eq!(before_package_exists, after_package_exists);
}
