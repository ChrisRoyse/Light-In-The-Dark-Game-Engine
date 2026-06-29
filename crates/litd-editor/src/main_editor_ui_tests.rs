use super::main_editor_world_layers::WorldLayerToggle;
use super::*;
use std::collections::BTreeSet;

#[test]
fn runtime_evidence_reports_operational_egui_shell() {
    let catalog = AssetVaultCatalog::load_default().unwrap();
    println!(
        "issue1282 happy before: catalog_records={} usable_records={} shell_status=uninitialized selected_asset=none",
        catalog.record_count(),
        catalog.usable_record_count()
    );
    let runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let evidence = runtime.evidence();
    println!(
        "issue1282 happy after: selected_index={} selected_path={} selected_sha={} thumbnail={} status_health={} status_errors={} status_message={}",
        evidence.selected_asset_index,
        evidence.selected_asset_relative_path,
        evidence.selected_asset_sha256,
        evidence.selected_asset_thumbnail,
        evidence.status_health,
        evidence.status_error_count,
        evidence.status_message
    );

    assert_eq!(evidence.frontend_kind, "egui_wgpu_operational_editor");
    assert_eq!(evidence.active_mode, EditorMode::Terrain);
    assert_eq!(evidence.active_inspector_title, "Doodad Brush");
    assert!(evidence.reference_images.contains("ED11-world-view.png"));
    assert_eq!(evidence.viewport_capture_region, "410,74,1138x746");
    assert!(evidence.operational_control_count >= 12);
    assert!(evidence.world_scene_primitives >= 40);
    let foliage = evidence
        .foliage
        .as_ref()
        .expect("default runtime should carry foliage config evidence");
    assert_eq!(foliage.patch_count, 18);
    assert_eq!(foliage.target_clump_count, 214);
    assert_eq!(foliage.placed_clump_count, 214);
    assert!(foliage.gpu_instancing_required);
    assert_eq!(
        evidence.world_layer_state,
        WorldLayerVisibility::default().summary()
    );
    assert!(evidence.world_terrain_visible);
    assert!(evidence.world_foliage_visible);
    assert!(evidence.world_doodads_visible);
    assert!(evidence.world_fog_effects_visible);
    assert!(evidence.world_grid_visible);
    assert!(!evidence.world_letterbox_mode);
    assert_eq!(evidence.map_build_status, "idle");
    assert_eq!(evidence.map_build_operation_count, 0);
    assert_eq!(
        evidence.minimap_source_id,
        "litd.asset.composition.stylized_nature_ed11_v1"
    );
    assert_eq!(
        evidence.minimap_source_kind,
        "composition.stylized_nature_ed11_v1"
    );
    assert!(evidence.minimap_source_path.contains("Stylized_Nature"));
    assert_eq!(evidence.minimap_feature_count, 330);
    assert_eq!(evidence.minimap_area_count, 32);
    assert_eq!(evidence.minimap_marker_count, 232);
    assert_eq!(evidence.minimap_ed11_rift_beacon_marker_count, 6);
    assert_eq!(evidence.minimap_ed11_depth_fog_card_marker_count, 12);
    assert_eq!(evidence.minimap_ed11_selection_halo_marker_count, 2);
    assert_eq!(evidence.minimap_ed11_foliage_patch_marker_count, 18);
    assert_eq!(evidence.minimap_ed11_branch_fissure_area_count, 12);
    assert_eq!(evidence.minimap_ring_count, 2);
    assert_eq!(
        evidence.minimap_layer_state,
        "areas=true;markers=true;rings=true"
    );
    assert_eq!(
        evidence.minimap_visible_area_count,
        evidence.minimap_area_count
    );
    assert_eq!(
        evidence.minimap_visible_marker_count,
        evidence.minimap_marker_count
    );
    assert_eq!(
        evidence.minimap_visible_ring_count,
        evidence.minimap_ring_count
    );
    assert_eq!(evidence.minimap_navigation_count, 0);
    assert_eq!(evidence.last_minimap_navigation, "none");
    assert_eq!(
        evidence.minimap_viewport_world_rect,
        "-41.0,-46.9->41.0,6.9"
    );
    assert_eq!(evidence.asset_vault_record_count, catalog.record_count());
    assert_eq!(
        evidence.asset_vault_usable_record_count,
        catalog.usable_record_count()
    );
    assert_eq!(
        evidence.asset_vault_sources,
        catalog.download_source_summary_line()
    );
    let coverage = catalog.coverage_summary().unwrap();
    assert_eq!(evidence.asset_vault_record_types, coverage.record_types);
    assert_eq!(evidence.asset_vault_asset_types, coverage.asset_types);
    assert_eq!(evidence.asset_vault_licenses, coverage.licenses);
    assert!(evidence.asset_vault_asset_types.contains("audio=216"));
    assert_eq!(
        evidence.asset_vault_download_bytes_on_disk,
        coverage.download_bytes_on_disk
    );
    assert_eq!(
        evidence.asset_vault_extraction_bytes_on_disk,
        coverage.extraction_bytes_on_disk
    );
    assert_eq!(
        evidence.asset_vault_issue1242_p0_status,
        "issue1242_p0_asset_foundation_hash_verified"
    );
    assert!(evidence.asset_vault_asset_types.contains("model=228"));
    assert!(evidence.asset_vault_asset_types.contains("surface=450"));
    assert!(evidence.asset_vault_sources.contains(&format!(
        "kaykit={}",
        catalog.download_source_count("kaykit")
    )));
    assert!(evidence.asset_vault_sources.contains(&format!(
        "quaternius={}",
        catalog.download_source_count("quaternius")
    )));
    assert_ne!(evidence.selected_asset_label, "Unit_Knight");
    assert!(
        evidence.selected_asset_relative_path.ends_with(".glb")
            || evidence.selected_asset_relative_path.ends_with(".gltf")
    );
    assert!(!evidence.selected_asset_label.trim().is_empty());
    assert!(!evidence.selected_asset_source.trim().is_empty());
    assert!(!evidence.selected_asset_id.trim().is_empty());
    assert!(!evidence.selected_asset_license.trim().is_empty());
    assert_eq!(evidence.selected_asset_sha256.len(), 64);
    assert!(evidence.selected_asset_bytes_on_disk > 0);
    assert_eq!(evidence.asset_thumbnail_count, 96);
    let unique_thumbnails = runtime
        .asset_entries
        .iter()
        .map(|entry| entry.thumbnail.path().to_path_buf())
        .collect::<BTreeSet<_>>();
    assert_eq!(unique_thumbnails.len(), evidence.asset_thumbnail_count);
    assert_eq!(evidence.asset_thumbnail_warm_target_count, 24);
    assert_eq!(evidence.asset_thumbnail_error_count, 0);
    assert!(!evidence.selected_asset_thumbnail.trim().is_empty());
    assert_eq!(evidence.status_health, "ok");
    assert_eq!(evidence.status_error_count, 0);
    assert_eq!(evidence.status_message, "No Errors");
}

#[test]
fn status_strip_starts_clean_and_fbx_selection_still_fails_loud() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let before = runtime.evidence();
    println!(
        "issue1282 fbx_edge before: selected_index={} selected_path={} status_health={} status_errors={} status_message={}",
        before.selected_asset_index,
        before.selected_asset_relative_path,
        before.status_health,
        before.status_error_count,
        before.status_message
    );

    assert!(
        before.selected_asset_relative_path.ends_with(".glb")
            || before.selected_asset_relative_path.ends_with(".gltf")
    );
    assert_eq!(before.status_health, "ok");
    assert_eq!(before.status_error_count, 0);
    assert_eq!(before.status_message, "No Errors");

    let fbx_index = runtime
        .asset_entries
        .iter()
        .position(|entry| entry.relative_path.to_ascii_lowercase().ends_with(".fbx"))
        .expect("real editor palette should include at least one FBX edge asset");
    runtime.select_asset(fbx_index);
    let after = runtime.evidence();
    println!(
        "issue1282 fbx_edge after: selected_index={} selected_path={} status_health={} status_errors={} status_message={}",
        after.selected_asset_index,
        after.selected_asset_relative_path,
        after.status_health,
        after.status_error_count,
        after.status_message
    );

    assert!(after.selected_asset_relative_path.ends_with(".fbx"));
    assert_eq!(after.status_health, "error");
    assert_eq!(after.status_error_count, 1);
    assert!(after.status_message.contains("Previewer"));
    assert!(
        after
            .status_message
            .contains("editor.asset_previewer.source.extension")
    );
}

#[test]
fn default_preview_asset_selection_rejects_real_palette_without_previewable_models() {
    let runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let fbx_entries = runtime
        .asset_entries
        .iter()
        .filter(|entry| entry.relative_path.to_ascii_lowercase().ends_with(".fbx"))
        .cloned()
        .collect::<Vec<_>>();
    println!(
        "issue1282 no_previewable_edge before: real_fbx_entries={} first_fbx={} previewable_count=0",
        fbx_entries.len(),
        fbx_entries
            .first()
            .map(|entry| entry.relative_path.as_str())
            .unwrap_or("none")
    );
    assert!(!fbx_entries.is_empty());

    let result = main_editor_asset_entries::default_model_preview_asset_index(&fbx_entries);
    println!(
        "issue1282 no_previewable_edge after: result={}",
        match &result {
            Ok(index) => format!("unexpected_ok index={index}"),
            Err(error) => error.to_string(),
        }
    );

    let error = result.expect_err("real FBX-only palette must not pick a default preview asset");
    let message = error.to_string();
    assert!(message.contains("editor.shell.runtime.asset_catalog.model_preview_default"));
    assert!(message.contains("glTF/GLB"));
}

#[test]
fn status_strip_reports_real_missing_previewer_asset_error() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let catalog = AssetVaultCatalog::load_default().unwrap();
    let mut missing_record = catalog
        .records()
        .iter()
        .find(|record| record.relative_path.ends_with(".glb"))
        .expect("real vault should contain at least one GLB record")
        .clone();
    missing_record.absolute_path = std::path::PathBuf::from("tmp/issue1281-status/missing.glb");
    let error = litd_editor::asset_previewer::load_model_previewer_from_record(
        &missing_record,
        litd_editor::asset_previewer::ModelPreviewRequest::default(),
    )
    .expect_err("missing GLB source must fail loud")
    .to_string();

    runtime.model_previewer = None;
    runtime.model_previewer_error = error;
    let evidence = runtime.evidence();

    assert_eq!(evidence.status_health, "error");
    assert_eq!(evidence.status_error_count, 1);
    assert!(evidence.status_message.contains("Previewer"));
    assert!(
        evidence
            .status_message
            .contains("editor.asset_previewer.source.read")
    );
    assert!(evidence.status_message.contains("missing.glb"));
}

#[test]
fn empty_minimap_scene_keeps_world_outline_and_zero_visible_counts() {
    let report = empty_minimap_scene_report_for_tests().unwrap();
    let runtime = EditorShellRuntime::new_with_world_scene_report(1920.0, 1080.0, &report).unwrap();
    let evidence = runtime.evidence();

    assert_eq!(
        evidence.minimap_feature_count,
        report.world_map.outline.len()
    );
    assert_eq!(evidence.minimap_area_count, 0);
    assert_eq!(evidence.minimap_marker_count, 0);
    assert_eq!(evidence.minimap_ring_count, 0);
    assert_eq!(evidence.minimap_visible_area_count, 0);
    assert_eq!(evidence.minimap_visible_marker_count, 0);
    assert_eq!(evidence.minimap_visible_ring_count, 0);
    assert_eq!(
        evidence.minimap_layer_state,
        "areas=true;markers=true;rings=true"
    );
    assert_eq!(
        evidence.minimap_viewport_world_rect,
        "-41.0,-46.9->41.0,6.9"
    );
}

#[test]
fn blank_world_scene_builds_shell_with_zero_authored_primitives() {
    let loaded = litd_editor::asset_scene::load_blank_editor_world_asset_scene().unwrap();
    let runtime =
        EditorShellRuntime::new_with_world_scene_report(1920.0, 1080.0, &loaded.report).unwrap();
    let evidence = runtime.evidence();

    assert_eq!(evidence.world_scene_primitives, 0);
    assert!(evidence.foliage.is_none());
    assert_eq!(
        evidence.minimap_source_id,
        "litd.editor.blank_world.authoring_v1"
    );
    assert_eq!(evidence.minimap_source_kind, "blank_authoring_bounds");
    assert_eq!(
        evidence.minimap_source_path,
        "generated://editor/blank-world/authoring-v1"
    );
    assert_eq!(evidence.minimap_feature_count, 4);
    assert_eq!(evidence.minimap_area_count, 0);
    assert_eq!(evidence.minimap_marker_count, 0);
    assert_eq!(evidence.minimap_ring_count, 0);
}

#[test]
fn minimap_viewport_world_rect_tracks_camera_distance() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let before = runtime.evidence().minimap_viewport_world_rect;

    runtime.plan.viewport.camera.distance = 96.0;
    let after = runtime.evidence().minimap_viewport_world_rect;

    assert_eq!(before, "-41.0,-46.9->41.0,6.9");
    assert_eq!(after, "-24.4,-36.0->24.4,-4.0");
}

#[test]
fn playtest_snaps_to_game_camera_and_stop_restores_edit_view() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let edit_camera = runtime.plan.viewport.camera;
    runtime.selected_asset = 3;

    runtime.toggle_playtest().unwrap();
    let running = runtime.evidence();

    assert_eq!(running.play_state, "Running");
    assert_eq!(running.play_camera_rig, "Top-down");
    assert_eq!(runtime.plan.viewport.camera.distance, 104.0);
    assert_eq!(runtime.plan.viewport.camera.pitch_degrees, -82.0);
    assert_ne!(runtime.plan.viewport.camera, edit_camera);
    assert!(running.saved_edit_snapshot.contains("distance=168.0"));
    assert!(running.play_session.contains("bodies=1"));
    assert!(running.play_session.contains("visible_instances=1"));
    assert!(running.play_session.contains("rig=TopDown"));
    assert!(running.play_session.contains("player=player_1"));
    assert!(running.play_session.contains("fov=42.0"));
    assert_eq!(running.selected_asset_index, 3);

    runtime.toggle_playtest().unwrap();
    let stopped = runtime.evidence();

    assert_eq!(stopped.play_state, "Stopped");
    assert_eq!(stopped.saved_edit_snapshot, "none");
    assert_eq!(runtime.plan.viewport.camera, edit_camera);
    assert_eq!(runtime.selected_asset, 3);
    assert_eq!(stopped.play_transition_count, 2);
}

#[test]
fn playtest_supports_all_rigs_and_mid_play_perspective_swap() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let edit_camera = runtime.plan.viewport.camera;

    runtime
        .set_play_camera_rig(PlayCameraRig::FirstPerson)
        .unwrap();
    runtime.toggle_playtest().unwrap();
    assert_eq!(runtime.evidence().play_camera_rig, "First-person");
    assert_eq!(runtime.plan.viewport.camera.distance, 1.0);
    assert_eq!(runtime.plan.viewport.camera.yaw_degrees, 0.0);
    assert_eq!(runtime.plan.viewport.camera.pitch_degrees, -2.0);
    assert!(runtime.evidence().play_session.contains("fov=74.0"));

    runtime
        .set_play_camera_rig(PlayCameraRig::Isometric)
        .unwrap();
    assert_eq!(runtime.evidence().play_camera_rig, "Isometric");
    assert_eq!(runtime.plan.viewport.camera.yaw_degrees, 45.0);
    assert_eq!(runtime.plan.viewport.camera.pitch_degrees, -55.0);

    runtime
        .set_play_camera_rig(PlayCameraRig::OverShoulder)
        .unwrap();
    assert_eq!(runtime.evidence().play_camera_rig, "Over-shoulder");
    assert_eq!(runtime.plan.viewport.camera.distance, 28.0);
    assert_eq!(runtime.plan.viewport.camera.yaw_degrees, 0.0);
    assert_eq!(runtime.plan.viewport.camera.pitch_degrees, -15.0);

    runtime.set_play_camera_rig(PlayCameraRig::TopDown).unwrap();
    let top_down = runtime.evidence();
    assert_eq!(top_down.play_camera_rig, "Top-down");
    assert_eq!(top_down.play_rig_switch_count, 3);
    assert!(top_down.play_session.contains("generation=3"));
    assert!(top_down.play_session.contains("fov=42.0"));

    runtime.toggle_playtest().unwrap();
    assert_eq!(runtime.evidence().play_state, "Stopped");
    assert_eq!(runtime.plan.viewport.camera, edit_camera);
}

#[test]
fn play_camera_rig_selection_persists_to_shell_state_file() {
    let state_path = std::env::temp_dir().join(format!(
        "litd-editor-play-rig-persistence-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&state_path);
    println!("edge=rig_persistence before_exists={}", state_path.exists());

    let settings = UiRenderSettings {
        viewport_width: 1920.0,
        viewport_height: 1080.0,
    };
    let base = build_editor_shell_plan(settings).unwrap();
    let mut writer = ShellStateStore::new(state_path.clone());
    writer
        .save_plan_with_runtime_state(
            &base,
            WorldLayerVisibility::default(),
            PlayCameraRig::FirstPerson,
        )
        .unwrap();
    let saved = std::fs::read_to_string(&state_path).unwrap();
    assert!(saved.contains("\"schema_version\": 10"));
    assert!(saved.contains("\"play_camera_rig\": \"FirstPerson\""));

    let mut reader = ShellStateStore::new(state_path.clone());
    let _ = reader.load_or_initialize(settings, base).unwrap();

    assert_eq!(reader.play_camera_rig(), PlayCameraRig::FirstPerson);
    assert!(reader.loaded_from_disk());
    println!(
        "edge=rig_persistence after_exists={} state_path={} rig={:?}",
        state_path.exists(),
        state_path.display(),
        reader.play_camera_rig()
    );
    let _ = std::fs::remove_file(&state_path);
}

#[test]
fn mode_switch_updates_inspector_source_of_truth() {
    let mut runtime = EditorShellRuntime::new(1280, 720).unwrap();

    runtime.switch_mode(EditorMode::AiCoAuthor).unwrap();
    let evidence = runtime.evidence();

    assert_eq!(evidence.active_mode, EditorMode::AiCoAuthor);
    assert_eq!(evidence.active_inspector_title, "AI Co-Author");
    assert_eq!(evidence.mode_switch_count, 1);
    assert!(evidence.camera.contains("distance=168.0"));
    assert!(evidence.camera.contains("yaw=45.0"));
    assert!(evidence.camera.contains("pitch=-60.0"));
}

#[test]
fn minimap_center_click_recenters_camera_and_records_evidence() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let map_rect = egui::Rect::from_min_size(egui::pos2(24.0, 32.0), egui::vec2(240.0, 180.0));
    let expected = runtime.minimap.world_center_xz();

    let navigated = runtime
        .navigate_minimap_from_screen(map_rect, map_rect.center())
        .unwrap();
    let evidence = runtime.evidence();

    assert!(navigated);
    assert!((runtime.plan.viewport.camera.target_world.x - expected[0]).abs() < 0.01);
    assert!((runtime.plan.viewport.camera.target_world.z - expected[1]).abs() < 0.01);
    assert_eq!(runtime.plan.viewport.camera.distance, 168.0);
    assert_eq!(evidence.minimap_navigation_count, 1);
    assert_eq!(
        evidence.last_minimap_navigation,
        format!("{:.1},{:.1}", expected[0], expected[1])
    );
    assert!(
        evidence
            .camera
            .contains(&format!("target={:.1},0.0,{:.1}", expected[0], expected[1]))
    );
    let state_text = std::fs::read_to_string(&evidence.state_path).unwrap();
    let state_json: serde_json::Value = serde_json::from_str(&state_text).unwrap();
    println!(
        "minimap_click source_of_truth path={} camera={}",
        evidence.state_path, state_json["persistence"]["camera"]
    );
    assert_eq!(
        state_json["persistence"]["camera"]["distance"],
        serde_json::json!(168.0)
    );
}

#[test]
fn world_view_camera_controls_clamp_and_persist_source_of_truth() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let before = runtime.evidence();
    let before_text = std::fs::read_to_string(&before.state_path).unwrap();
    let before_json: serde_json::Value = serde_json::from_str(&before_text).unwrap();
    println!(
        "camera_control before path={} camera={}",
        before.state_path, before_json["persistence"]["camera"]
    );

    let changed = runtime
        .apply_world_view_camera_control(WorldViewCameraControlInput {
            pan_delta_px: EngineVec2::new(20_000.0, -20_000.0),
            orbit_delta_px: EngineVec2::new(120.0, 1_000.0),
            zoom_delta_px: 4_000.0,
        })
        .unwrap();
    let after = runtime.evidence();
    let after_text = std::fs::read_to_string(&after.state_path).unwrap();
    let after_json: serde_json::Value = serde_json::from_str(&after_text).unwrap();
    println!(
        "camera_control after path={} camera={}",
        after.state_path, after_json["persistence"]["camera"]
    );

    assert!(changed);
    assert_eq!(runtime.plan.viewport.camera.distance, 28.0);
    assert_eq!(runtime.plan.viewport.camera.pitch_degrees, -72.0);
    assert!(runtime.plan.viewport.camera.target_world.x >= -128.0);
    assert!(runtime.plan.viewport.camera.target_world.x <= 128.0);
    assert!(runtime.plan.viewport.camera.target_world.z >= -128.0);
    assert!(runtime.plan.viewport.camera.target_world.z <= 128.0);
    assert_eq!(
        after_json["persistence"]["camera"]["distance"],
        serde_json::json!(28.0)
    );
    assert_eq!(
        after_json["persistence"]["camera"]["pitch_degrees"],
        serde_json::json!(-72.0)
    );
    assert_ne!(
        before_json["persistence"]["camera"],
        after_json["persistence"]["camera"]
    );
    assert!(after.state_save_count > before.state_save_count);
}

#[test]
fn minimap_click_outside_plot_is_noop_with_state_preserved() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let before = runtime.plan.viewport.camera;
    let map_rect = egui::Rect::from_min_size(egui::pos2(24.0, 32.0), egui::vec2(240.0, 180.0));

    let navigated = runtime
        .navigate_minimap_from_screen(
            map_rect,
            egui::pos2(map_rect.left() + 2.0, map_rect.center().y),
        )
        .unwrap();
    let evidence = runtime.evidence();

    assert!(!navigated);
    assert_eq!(runtime.plan.viewport.camera, before);
    assert_eq!(evidence.minimap_navigation_count, 0);
    assert_eq!(evidence.last_minimap_navigation, "none");
}

#[test]
fn minimap_navigation_rejects_degenerate_plot() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let map_rect = egui::Rect::from_min_size(egui::pos2(24.0, 32.0), egui::vec2(8.0, 8.0));

    match runtime.navigate_minimap_from_screen(map_rect, map_rect.center()) {
        Err(EngineError::UiRenderInvalidConfig { field, reason }) => {
            assert_eq!(field, "editor.shell.runtime.minimap.plot");
            assert!(reason.contains("larger than 1 point"));
        }
        other => panic!("expected minimap plot failure, got {other:?}"),
    }
}

#[test]
fn minimap_layer_toggles_change_visible_counts_without_mutating_source() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    runtime.minimap_layers.markers = false;
    runtime.minimap_layers.rings = false;
    let evidence = runtime.evidence();

    assert_eq!(
        evidence.minimap_layer_state,
        "areas=true;markers=false;rings=false"
    );
    assert_eq!(evidence.minimap_area_count, 32);
    assert!(evidence.minimap_marker_count > 0);
    assert_eq!(evidence.minimap_ring_count, 2);
    assert_eq!(evidence.minimap_visible_area_count, 32);
    assert_eq!(evidence.minimap_visible_marker_count, 0);
    assert_eq!(evidence.minimap_visible_ring_count, 0);
}

#[test]
fn world_foliage_toggle_changes_visible_layer_state_without_mutating_sources() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let before = runtime.evidence();

    runtime.set_world_foliage_visible(false).unwrap();
    let after = runtime.evidence();

    assert_eq!(
        before.world_layer_state,
        WorldLayerVisibility::default().summary()
    );
    assert!(before.world_foliage_visible);
    assert!(after.world_layer_state.contains("foliage=false"));
    assert!(after.world_layer_state.contains("terrain=true"));
    assert!(!after.world_foliage_visible);
    assert_eq!(after.minimap_ed11_foliage_patch_marker_count, 18);
    assert_eq!(after.minimap_marker_count, before.minimap_marker_count);
}

#[test]
fn world_view_toggles_cover_geometry_and_display_state_without_mutating_sources() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let before = runtime.evidence();

    runtime
        .set_world_layer_visible(WorldLayerToggle::Terrain, false)
        .unwrap();
    runtime
        .set_world_layer_visible(WorldLayerToggle::FogEffects, false)
        .unwrap();
    runtime
        .set_world_layer_visible(WorldLayerToggle::LetterboxMode, true)
        .unwrap();
    let after = runtime.evidence();

    assert!(before.world_terrain_visible);
    assert!(before.world_fog_effects_visible);
    assert!(!before.world_letterbox_mode);
    assert!(!after.world_terrain_visible);
    assert!(!after.world_fog_effects_visible);
    assert!(after.world_letterbox_mode);
    assert!(after.world_layer_state.contains("terrain=false"));
    assert!(after.world_layer_state.contains("fog_effects=false"));
    assert!(after.world_layer_state.contains("letterbox_mode=true"));
    assert_eq!(after.minimap_feature_count, before.minimap_feature_count);
    assert_eq!(after.minimap_area_count, before.minimap_area_count);
    assert_eq!(after.minimap_marker_count, before.minimap_marker_count);
}

#[test]
fn lock_to_game_camera_snaps_real_play_camera_and_persists_layer_state() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let before = runtime.evidence();

    runtime
        .set_world_layer_visible(WorldLayerToggle::LockToGameCamera, true)
        .unwrap();
    let after = runtime.evidence();

    assert!(!before.world_lock_to_game_camera);
    assert!(after.world_lock_to_game_camera);
    assert_ne!(after.camera, before.camera);
    assert_eq!(
        after.camera,
        "target=3.0,0.0,-6.0;distance=104.0;yaw=0.0;pitch=-82.0"
    );
    assert!(after.world_layer_state.contains("lock_to_game_camera=true"));
    assert_eq!(after.play_session, "none");
    assert_eq!(after.state_save_count, before.state_save_count + 2);
}

#[test]
fn inspector_popout_and_reattach_are_persisted_in_plan() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();

    runtime.pop_out_inspector().unwrap();
    let popped = runtime.evidence();
    assert!(!popped.inspector_docked);
    assert_eq!(popped.inspector_popout_count, 1);

    runtime.reattach_inspector().unwrap();
    let docked = runtime.evidence();
    assert!(docked.inspector_docked);
    assert_eq!(docked.inspector_reattach_count, 1);
}

#[test]
fn resize_preserves_mode_and_popout_state() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    runtime.switch_mode(EditorMode::Vfx).unwrap();
    runtime.pop_out_inspector().unwrap();

    runtime.rebuild_for_size(960.0, 540.0).unwrap();
    let evidence = runtime.evidence();

    assert_eq!(evidence.active_mode, EditorMode::Vfx);
    assert_eq!(evidence.active_inspector_title, "VFX Graph");
    assert!(!evidence.inspector_docked);
    assert_eq!(evidence.viewport_rect, "205.0,37.0->774.0,410.0");
}

#[test]
fn rebuild_for_wide_window_moves_docked_chrome_to_real_bounds() {
    let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();

    runtime.rebuild_for_size(4096.0, 1669.0).unwrap();
    let right = runtime
        .plan
        .panel(DockPanelKind::RightInspector)
        .unwrap()
        .rect_px;
    let status = runtime
        .plan
        .panel(DockPanelKind::StatusStrip)
        .unwrap()
        .rect_px;
    let viewport = runtime.plan.viewport.rect_px;

    assert!((right.max.x - 4096.0).abs() < 0.01);
    assert!((status.max.x - 4096.0).abs() < 0.01);
    assert!((status.max.y - 1669.0).abs() < 0.01);
    assert!(right.min.x > 3000.0);
    assert_eq!(viewport.max.x, right.min.x);
}

#[test]
fn high_dpi_shell_reports_points_and_physical_viewport_separately() {
    let (logical_width, logical_height) =
        logical_surface_size_from_physical(5120, 2054, 2.5).unwrap();
    let report = default_scene_report_for_tests().unwrap();
    let runtime =
        EditorShellRuntime::new_with_world_scene_report(logical_width, logical_height, &report)
            .unwrap();
    let evidence = runtime.evidence_for_render_target(5120, 2054, 2.5).unwrap();
    let viewport = runtime.viewport_rect_for_surface(5120, 2054, 2.5).unwrap();

    assert_eq!(evidence.layout_units, "egui_points");
    assert_eq!(evidence.logical_surface_size, "2048.0x821.6");
    assert_eq!(evidence.physical_surface_size, "5120x2054");
    assert!((evidence.pixels_per_point - 2.5).abs() < f32::EPSILON);
    assert!(evidence.dock_panels.contains("LeftHierarchy:0.0,56.3"));
    assert!(
        evidence
            .dock_panels_physical
            .contains("LeftHierarchy:0.0,140.7")
    );
    assert_eq!(evidence.viewport_rect, "311.9,56.3->1765.0,623.8");
    assert_eq!(
        evidence.viewport_rect_physical,
        "779.8,140.7->4412.5,1559.5"
    );
    assert_eq!(evidence.viewport_capture_region, "780,141,3632x1418");
    assert_eq!(viewport.x, 780);
    assert_eq!(viewport.y, 141);
    assert_eq!(viewport.x + viewport.width, 4412);
    assert_eq!(viewport.y + viewport.height, 1559);
}

#[test]
fn content_browser_tiles_fit_inside_minimum_height() {
    let tile = main_editor_content_browser::content_browser_tile_metrics(96.0);
    let total_height = content_browser_tile_total_height(tile);

    assert!(tile.label_height <= 16.0);
    assert!(total_height <= 96.0);
    assert!(tile.item_width <= 78.0);
}

#[test]
fn content_browser_tiles_keep_two_line_labels_when_roomy() {
    let tile = main_editor_content_browser::content_browser_tile_metrics(160.0);
    let total_height = content_browser_tile_total_height(tile);

    assert_eq!(tile.label_height, 32.0);
    assert!(total_height <= 160.0);
    assert_eq!(tile.item_width, 86.0);
}

#[test]
fn content_browser_tiles_do_not_overflow_zero_height() {
    let tile = main_editor_content_browser::content_browser_tile_metrics(0.0);

    assert_eq!(content_browser_tile_total_height(tile), 0.0);
    assert_eq!(tile.icon_size, 0.0);
    assert_eq!(tile.label_height, 0.0);
}
fn content_browser_tile_total_height(
    tile: main_editor_content_browser::ContentBrowserTileMetrics,
) -> f32 {
    tile.icon_size + tile.label_height + if tile.label_height > 0.0 { 4.0 } else { 0.0 }
}
