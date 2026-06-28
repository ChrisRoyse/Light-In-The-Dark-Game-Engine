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
    assert!(evidence.operational_control_count >= 12);
    assert!(evidence.world_scene_primitives >= 40);
    assert_eq!(evidence.asset_vault_record_count, catalog.record_count());
    assert_eq!(
        evidence.asset_vault_usable_record_count,
        catalog.usable_record_count()
    );
    assert_eq!(
        evidence.asset_vault_sources,
        catalog.download_source_summary_line()
    );
    assert!(evidence.asset_vault_sources.contains("kaykit=5295"));
    assert!(evidence.asset_vault_sources.contains("quaternius=8490"));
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
    assert!(evidence.camera.contains("distance=192.0"));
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

    runtime.rebuild_for_size(960, 540).unwrap();
    let evidence = runtime.evidence();

    assert_eq!(evidence.active_mode, EditorMode::Vfx);
    assert_eq!(evidence.active_inspector_title, "VFX Graph");
    assert!(!evidence.inspector_docked);
    assert_eq!(evidence.viewport_rect, "205.0,37.0->794.0,410.0");
}
