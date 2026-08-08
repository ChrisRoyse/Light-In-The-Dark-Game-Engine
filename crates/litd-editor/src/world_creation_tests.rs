use std::{fs, path::PathBuf};

use crate::scenario::{DayNightCycle, MapOptions, MapRuleset, StartLocationPolicy};
use crate::{
    play::{PlayCameraRig, PlaySession, validate_document_playability},
    quick_share::{
        LITD_RUNTIME_ID, QuickShareBuildRequest, QuickShareEndpoint, build_quick_share_package,
        load_quick_share_package, write_quick_share_package,
    },
};

use super::*;

#[cfg(feature = "full-tests")]
#[test]
fn project_id_is_stable_when_world_revision_changes() {
    let mut first_spec = known_spec("calyx://world/project-identity", 6, 4);
    first_spec.revision_id = "project-identity-rev-a".to_string();
    let mut second_spec = first_spec.clone();
    second_spec.revision_id = "project-identity-rev-b".to_string();
    second_spec.properties.description = "A changed authored revision".to_string();

    let first = create_editor_world_record(first_spec).unwrap();
    let second = create_editor_world_record(second_spec).unwrap();

    assert_eq!(first.project_id, second.project_id);
    assert!(first.project_id.starts_with(WORLD_PROJECT_ID_PREFIX));
    assert_ne!(first.document_fingerprint, second.document_fingerprint);
}

#[cfg(feature = "full-tests")]
#[test]
fn project_id_persists_across_revisions_in_aster() {
    let (_temp_root, _legacy_state_path, aster_dir) = test_paths("project-identity-revisions");
    let mut revision_a = known_spec("calyx://world/project-identity-persisted", 6, 4);
    revision_a.revision_id = "project-identity-revision-a".to_string();
    let mut revision_b = revision_a.clone();
    revision_b.revision_id = "project-identity-revision-b".to_string();
    revision_b.properties.description = "Persisted revision B".to_string();

    let record_a = create_editor_world_record(revision_a.clone()).unwrap();
    write_world_record(&aster_dir, &record_a).unwrap();
    let read_a = parse_world_record(
        &read_world_record(&aster_dir, &revision_a.calyx_document_id)
            .unwrap()
            .unwrap()
            .bytes,
    )
    .unwrap();

    let record_b = create_editor_world_record(revision_b.clone()).unwrap();
    write_world_record(&aster_dir, &record_b).unwrap();
    let read_b = parse_world_record(
        &read_world_record(&aster_dir, &revision_b.calyx_document_id)
            .unwrap()
            .unwrap()
            .bytes,
    )
    .unwrap();

    assert_eq!(read_a.project_id, read_b.project_id);
    assert_eq!(read_a.spec.revision_id, revision_a.revision_id);
    assert_eq!(read_b.spec.revision_id, revision_b.revision_id);
    assert_ne!(read_a.document_fingerprint, read_b.document_fingerprint);
}

#[cfg(feature = "full-tests")]
#[test]
fn scenario_options_persist_independently_per_world() {
    let (_temp_root, _legacy_state_path, aster_dir) = test_paths("scenario-per-world");
    let mut first_spec = known_spec("calyx://world/scenario-first", 6, 4);
    first_spec.properties.scenario_options = Some(MapOptions::default());
    let mut second_spec = known_spec("calyx://world/scenario-second", 6, 4);
    second_spec.properties.scenario_options = Some(MapOptions {
        ruleset: MapRuleset::Melee,
        start_locations: StartLocationPolicy::Random,
        allow_observers: false,
        hide_minimap_preview: true,
        mask_partial_vision: false,
        fixed_player_settings: false,
        fixed_forces: false,
        water_waves_cliff_shores: false,
        water_waves_rolling_shores: true,
        terrain_fog_enabled: false,
        day_night_cycle: DayNightCycle::Disabled,
    });

    let first = create_editor_world_record(first_spec.clone()).unwrap();
    let second = create_editor_world_record(second_spec.clone()).unwrap();
    write_world_record(&aster_dir, &first).unwrap();
    write_world_record(&aster_dir, &second).unwrap();

    let first_readback = parse_world_record(
        &read_world_record(&aster_dir, &first_spec.calyx_document_id)
            .unwrap()
            .unwrap()
            .bytes,
    )
    .unwrap();
    let second_readback = parse_world_record(
        &read_world_record(&aster_dir, &second_spec.calyx_document_id)
            .unwrap()
            .unwrap()
            .bytes,
    )
    .unwrap();

    assert_eq!(
        first_readback.spec.properties.scenario_options,
        first_spec.properties.scenario_options
    );
    assert_eq!(
        second_readback.spec.properties.scenario_options,
        second_spec.properties.scenario_options
    );
    assert_ne!(
        first_readback.document_fingerprint,
        second_readback.document_fingerprint
    );
}

#[cfg(feature = "full-tests")]
#[test]
fn omitted_scenario_options_are_canonicalized_at_aster_write() {
    let (_temp_root, _legacy_state_path, aster_dir) =
        test_paths("scenario-default-canonicalization");
    let mut record = create_editor_world_record(known_spec(
        "calyx://world/scenario-default-canonicalization",
        4,
        4,
    ))
    .unwrap();
    record.spec.properties.scenario_options = None;
    record.document.world_properties.scenario_options = None;
    record.document_fingerprint = stable_fingerprint(&record.document).unwrap();
    println!(
        "scenario canonicalization before spec_options={} document_options={} fingerprint={}",
        record.spec.properties.scenario_options.is_some(),
        record.document.world_properties.scenario_options.is_some(),
        record.document_fingerprint
    );

    let writeback = write_world_record(&aster_dir, &record).unwrap();
    let persisted = read_world_record(&aster_dir, &record.spec.calyx_document_id)
        .unwrap()
        .unwrap();
    let parsed = parse_world_record(&persisted.bytes).unwrap();
    println!(
        "scenario canonicalization after spec_options={} document_options={} fingerprint={} sha256={}",
        parsed.spec.properties.scenario_options.is_some(),
        parsed.document.world_properties.scenario_options.is_some(),
        parsed.document_fingerprint,
        persisted.sha256
    );

    assert_eq!(
        parsed.spec.properties.scenario_options,
        Some(MapOptions::default())
    );
    assert_eq!(
        parsed.document.world_properties.scenario_options,
        Some(MapOptions::default())
    );
    assert_eq!(writeback.bytes, persisted.bytes);
    assert_eq!(writeback.document_fingerprint, parsed.document_fingerprint);
}

#[cfg(feature = "full-tests")]
#[test]
fn conflicting_scenario_projections_fail_loud_before_aster_write() {
    let (_temp_root, _legacy_state_path, aster_dir) = test_paths("scenario-conflict");
    let mut record =
        create_editor_world_record(known_spec("calyx://world/scenario-conflict", 4, 4)).unwrap();
    let mut document_options = MapOptions::default();
    document_options.terrain_fog_enabled = false;
    record.document.world_properties.scenario_options = Some(document_options);
    record.document_fingerprint = stable_fingerprint(&record.document).unwrap();

    let error = write_world_record(&aster_dir, &record).unwrap_err();
    println!("scenario conflict after error={error}");
    assert!(error.to_string().contains("record.scenario_options"));
    assert!(
        read_world_record(&aster_dir, &record.spec.calyx_document_id)
            .unwrap()
            .is_none()
    );
}

#[cfg(feature = "full-tests")]
#[test]
fn known_world_persists_to_aster_without_json_mirror() {
    let (_temp_root, legacy_state_path, aster_dir) = test_paths("known");
    let spec = known_spec("calyx://world/issue1210-known", 6, 4);
    println!(
        "issue1210 known before legacy_exists={} aster_exists={} dims={}x{}",
        legacy_state_path.exists(),
        aster_dir.exists(),
        spec.properties.width_tiles,
        spec.properties.height_tiles
    );

    let record = create_editor_world_record(spec.clone()).unwrap();
    let writeback = write_world_record(&aster_dir, &record).unwrap();
    let readback = read_world_record(&aster_dir, &spec.calyx_document_id)
        .unwrap()
        .unwrap();
    let parsed = parse_world_record(&readback.bytes).unwrap();
    println!(
        "issue1210 known after seq={} graph_rows={} cells={} default_tiles={} bounds={:?} summary={}",
        readback.seq,
        readback.graph_rows,
        parsed.terrain_cell_count,
        parsed.default_tile_count,
        parsed.spec.properties.playable_bounds,
        parsed.summary
    );

    assert_eq!(writeback.bytes, readback.bytes);
    assert_eq!(writeback.storage_schema, WORLD_ASTER_CHUNK_SCHEMA);
    assert_eq!(readback.storage_schema, WORLD_ASTER_CHUNK_SCHEMA);
    assert_eq!(writeback.chunk_count, 1);
    assert!(!legacy_state_path.exists());
    assert_eq!(
        parsed.spec.properties.display_name,
        "Issue 1210 Known World"
    );
    assert_eq!(parsed.spec.properties.width_tiles, 6);
    assert_eq!(parsed.spec.properties.height_tiles, 4);
    assert_eq!(parsed.terrain_cell_count, 24);
    assert_eq!(parsed.default_tile_count, 24);
    assert_eq!(
        parsed.document.regions["playable_bounds"].name,
        "Playable Bounds"
    );
    assert!(parsed.document.objects.contains_key("world"));
}

#[cfg(feature = "full-tests")]
#[test]
fn max_world_persists_as_chunked_aster_manifest() {
    let (_temp_root, legacy_state_path, aster_dir) = test_paths("chunked-large");
    let spec = known_spec(
        "calyx://world/issue1286-large-chunked",
        MAX_WORLD_DIMENSION_TILES,
        MAX_WORLD_DIMENSION_TILES,
    );
    let record = create_editor_world_record(spec.clone()).unwrap();
    let serialized = serde_json::to_vec_pretty(&record).unwrap();
    println!(
        "issue1286 chunked before legacy_exists={} aster_exists={} serialized_bytes={} chunk_size={}",
        legacy_state_path.exists(),
        aster_dir.exists(),
        serialized.len(),
        WORLD_ASTER_CHUNK_SIZE
    );
    assert!(serialized.len() > 1_048_576);

    let writeback = write_world_record(&aster_dir, &record).unwrap();
    let readback = read_world_record(&aster_dir, &spec.calyx_document_id)
        .unwrap()
        .unwrap();
    let parsed = parse_world_record(&readback.bytes).unwrap();
    println!(
        "issue1286 chunked after seq={} graph_rows={} chunks={} bytes={} sha256={} cells={} fingerprint={}",
        readback.seq,
        readback.graph_rows,
        readback.chunk_count,
        readback.bytes.len(),
        readback.sha256,
        parsed.terrain_cell_count,
        readback.document_fingerprint
    );

    assert_eq!(writeback.storage_schema, WORLD_ASTER_CHUNK_SCHEMA);
    assert_eq!(readback.storage_schema, WORLD_ASTER_CHUNK_SCHEMA);
    assert!(readback.chunk_count > 1);
    assert_eq!(readback.bytes, serialized);
    assert!(!legacy_state_path.exists());
    assert_eq!(parsed.terrain_cell_count, (128 * 128) as usize);
    assert_eq!(parsed.default_tile_count, parsed.terrain_cell_count);
    assert_eq!(parsed.spec.calyx_document_id, spec.calyx_document_id);
}

#[cfg(feature = "full-tests")]
#[test]
fn min_and_max_dimensions_create_expected_field_sizes() {
    for (label, width, height) in [
        ("min", MIN_WORLD_DIMENSION_TILES, MIN_WORLD_DIMENSION_TILES),
        ("max", MAX_WORLD_DIMENSION_TILES, MAX_WORLD_DIMENSION_TILES),
    ] {
        let spec = known_spec(&format!("calyx://world/issue1210-{label}"), width, height);
        let before = "not-created";
        let record = create_editor_world_record(spec).unwrap();
        println!(
            "issue1210 {label} before={before} after cells={} default_tiles={} summary={}",
            record.terrain_cell_count, record.default_tile_count, record.summary
        );
        assert_eq!(record.terrain_cell_count, (width * height) as usize);
        assert_eq!(record.default_tile_count, record.terrain_cell_count);
    }
}

#[cfg(feature = "full-tests")]
#[test]
fn invalid_world_settings_fail_loud_before_persistence() {
    let (_temp_root, legacy_state_path, aster_dir) = test_paths("invalid");
    let mut spec = known_spec("calyx://world/issue1210-invalid", 8, 8);
    spec.properties.playable_bounds.max_tile_x_exclusive = 99;
    let before = (legacy_state_path.exists(), aster_dir.exists());

    let error = create_editor_world_record(spec).unwrap_err().to_string();
    println!(
        "issue1210 invalid before state_exists={} aster_exists={} after state_exists={} aster_exists={} error={}",
        before.0,
        before.1,
        legacy_state_path.exists(),
        aster_dir.exists(),
        error
    );

    assert!(error.contains("editor.world_creation.properties.playable_bounds.world"));
    assert!(!legacy_state_path.exists());
    assert!(!aster_dir.exists());
}

#[cfg(feature = "full-tests")]
#[test]
fn empty_display_name_fails_loud_before_persistence() {
    let (_temp_root, legacy_state_path, aster_dir) = test_paths("empty-name");
    let mut spec = known_spec("calyx://world/issue1901-empty-name", 8, 8);
    spec.properties.display_name.clear();
    let before = (legacy_state_path.exists(), aster_dir.exists());

    let error = create_editor_world_record(spec).unwrap_err().to_string();

    let after = (legacy_state_path.exists(), aster_dir.exists());
    assert!(error.contains("editor.world_creation.properties.required"));
    assert_eq!(before, after);
}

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
    let (created, writeback) = persist_editor_world(&aster_dir, spec.clone()).unwrap();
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
    let (_, persisted_readback) = persist_editor_world(&aster_dir, spec.clone()).unwrap();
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

#[cfg(feature = "full-tests")]
#[test]
fn default_tile_is_applied_to_every_cell_without_height_seed() {
    let mut spec = known_spec("calyx://world/issue1210-default-tile", 5, 5);
    spec.properties.random_height_seed = None;
    spec.properties.initial_cliff_level = 3;
    let before = "terrain empty";
    let record = create_editor_world_record(spec).unwrap();
    let all_default = record
        .document
        .terrain_cells
        .values()
        .all(|cell| cell.tile_id == DEFAULT_WORLD_TILE_ID && cell.height == 3.0);
    println!(
        "issue1210 default_tile before={before} after cells={} default_tiles={} all_default={}",
        record.terrain_cell_count, record.default_tile_count, all_default
    );
    assert!(all_default);
    assert_eq!(record.default_tile_count, 25);
}

fn known_spec(document_id: &str, width: u32, height: u32) -> EditorWorldCreationSpec {
    EditorWorldCreationSpec {
        calyx_document_id: document_id.to_string(),
        revision_id: "issue1210-known-rev-1".to_string(),
        properties: EditorWorldProperties {
            display_name: "Issue 1210 Known World".to_string(),
            description: "Synthetic known settings with expected Aster readback".to_string(),
            width_tiles: width,
            height_tiles: height,
            random_height_seed: Some(4242),
            playable_bounds: EditorPlayableBounds {
                min_tile_x: 0,
                min_tile_z: 0,
                max_tile_x_exclusive: width as i32,
                max_tile_z_exclusive: height as i32,
            },
            ..EditorWorldProperties::default()
        },
    }
}

// #1535: TestTempDir auto-cleans on Drop (was a leaking raw env::temp_dir()).
fn test_paths(label: &str) -> (litd_engine::test_temp::TestTempDir, PathBuf, PathBuf) {
    let root = litd_engine::test_temp::TestTempDir::new(&format!("world-creation-{label}"));
    let world = root.path().join("world.json");
    let aster = root.path().join("aster");
    (root, world, aster)
}
