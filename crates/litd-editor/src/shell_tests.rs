use super::*;

fn settings(width: u32, height: u32) -> UiRenderSettings {
    UiRenderSettings {
        viewport_width: width,
        viewport_height: height,
    }
}

#[test]
fn world_view_shell_matches_readme_docked_regions() {
    let plan = build_editor_shell_plan(settings(1920, 1080)).unwrap();

    assert_eq!(
        plan.mode_tab_summary(),
        "Terrain|Objects|Triggers|Cinematics|VFX|AI Co-Author"
    );
    assert_eq!(plan.dock_panels.len(), 6);
    assert!(plan.reference_image_list().contains("ED11-world-view.png"));
    assert_eq!(
        rect_summary(plan.viewport.rect_px),
        "410.0,74.0->1588.0,820.0"
    );
    assert!(plan.viewport.live_engine_view);
    assert_eq!(plan.gizmo.mode, TransformGizmoMode::Translate);
    assert_eq!(plan.gizmo.anchor_px, Vec2::new(999.0, 447.0));
}

#[test]
fn shell_resizes_proportionally_from_reference_layout() {
    let plan = build_editor_shell_plan(settings(1280, 720)).unwrap();

    assert_eq!(
        rect_summary(plan.viewport.rect_px),
        "273.3,49.3->1058.7,546.7"
    );
    assert_eq!(
        rect_summary(plan.panel(DockPanelKind::ContentBrowser).unwrap().rect_px),
        "273.3,546.7->1058.7,694.7"
    );
}

#[test]
fn dock_panels_expose_egui_rects() {
    let plan = build_editor_shell_plan(settings(1920, 1080)).unwrap();
    let hierarchy = plan
        .panel(DockPanelKind::LeftHierarchy)
        .unwrap()
        .egui_rect();
    let viewport = plan.viewport.egui_rect();

    assert_eq!(hierarchy.min, egui::pos2(0.0, 74.0));
    assert_eq!(hierarchy.max, egui::pos2(410.0, 1080.0));
    assert_eq!(viewport.min, egui::pos2(410.0, 74.0));
    assert_eq!(viewport.max, egui::pos2(1588.0, 820.0));
}

#[test]
fn snapping_rounds_gizmo_deltas() {
    let plan = build_editor_shell_plan(settings(1920, 1080)).unwrap();
    let snapped = plan
        .gizmo
        .snap
        .snap_translation_delta(Vec3::new(1.24, 0.0, -2.76));

    assert_eq!(snapped, Vec3::new(1.0, 0.0, -3.0));
    assert_eq!(plan.gizmo.snap.snap_rotation_degrees(22.0), 15.0);
    assert!((plan.gizmo.snap.snap_scale_factor(1.16) - 1.2).abs() < 0.001);
}

#[test]
fn invalid_viewport_fails_loud() {
    match build_editor_shell_plan(settings(0, 720)) {
        Err(EngineError::UiRenderInvalidConfig { field, .. }) => assert_eq!(field, "viewport"),
        other => panic!("expected UiRenderInvalidConfig, got {other:?}"),
    }
}
