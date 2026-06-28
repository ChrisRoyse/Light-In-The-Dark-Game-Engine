use super::*;

#[test]
fn runtime_evidence_reports_operational_egui_shell() {
    let catalog = AssetVaultCatalog::load_default().unwrap();
    let runtime = EditorShellRuntime::new(1920, 1080).unwrap();
    let evidence = runtime.evidence();

    assert_eq!(evidence.frontend_kind, "egui_wgpu_operational_editor");
    assert_eq!(evidence.active_mode, EditorMode::Terrain);
    assert_eq!(evidence.active_inspector_title, "Doodad Brush");
    assert!(evidence.reference_images.contains("ED11-world-view.png"));
    assert_eq!(evidence.viewport_capture_region, "410,74,1138x746");
    assert!(evidence.operational_control_count >= 12);
    assert!(evidence.world_scene_primitives >= 40);
    assert_eq!(
        evidence.minimap_source_id,
        "litd.asset.composition.stylized_nature_ed11_v1"
    );
    assert_eq!(
        evidence.minimap_source_kind,
        "composition.stylized_nature_ed11_v1"
    );
    assert!(evidence.minimap_source_path.contains("Stylized_Nature"));
    assert!(evidence.minimap_feature_count >= 90);
    assert_eq!(evidence.minimap_area_count, 6);
    assert_eq!(evidence.minimap_ring_count, 2);
    assert_eq!(evidence.asset_vault_record_count, catalog.record_count());
    assert_eq!(
        evidence.asset_vault_usable_record_count,
        catalog.usable_record_count()
    );
    assert_eq!(
        evidence.asset_vault_sources,
        catalog.download_source_summary_line()
    );
    assert!(evidence.asset_vault_sources.contains(&format!(
        "kaykit={}",
        catalog.download_source_count("kaykit")
    )));
    assert!(evidence.asset_vault_sources.contains(&format!(
        "quaternius={}",
        catalog.download_source_count("quaternius")
    )));
    assert_ne!(evidence.selected_asset_label, "Unit_Knight");
}

#[test]
fn mode_switch_updates_inspector_source_of_truth() {
    let mut runtime = EditorShellRuntime::new(1280, 720).unwrap();

    runtime.switch_mode(EditorMode::AiCoAuthor).unwrap();
    let evidence = runtime.evidence();

    assert_eq!(evidence.active_mode, EditorMode::AiCoAuthor);
    assert_eq!(evidence.active_inspector_title, "AI Co-Author");
    assert_eq!(evidence.mode_switch_count, 1);
    assert!(evidence.camera.contains("distance=150.0"));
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
    assert_eq!(evidence.viewport_rect, "437.3,56.3->1651.2,623.8");
    assert_eq!(
        evidence.viewport_rect_physical,
        "1093.3,140.7->4128.0,1559.5"
    );
    assert_eq!(evidence.viewport_capture_region, "1094,141,3034x1418");
    assert_eq!(viewport.x, 1094);
    assert_eq!(viewport.y, 141);
    assert_eq!(viewport.x + viewport.width, 4128);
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
