use litd_editor::shell::EditorMode;

use super::EditorShellRuntime;

#[test]
fn runtime_overlay_exposes_fixed_world_view_regions() {
    let runtime = EditorShellRuntime::new(1280, 720).unwrap();
    let evidence = runtime.evidence();
    assert!(evidence.overlay_rect_count >= 40);
    assert_eq!(evidence.active_mode, EditorMode::Terrain);
    assert!(evidence.mode_tabs.contains("AI Co-Author"));
    assert!(evidence.dock_panels.contains("RightInspector"));
    assert!(evidence.reference_images.contains("ED11-world-view.png"));
}

#[test]
fn clicking_mode_tab_switches_inspector() {
    let mut runtime = EditorShellRuntime::new(1280, 720).unwrap();
    let ai_tab = runtime
        .frame
        .mode_tab_rects
        .iter()
        .find(|tab| tab.mode == EditorMode::AiCoAuthor)
        .unwrap()
        .rect;
    let center = ai_tab.min + ai_tab.size() * 0.5;
    let switched = runtime
        .handle_click((center.x as f64, center.y as f64))
        .unwrap();
    assert_eq!(switched, Some(EditorMode::AiCoAuthor));
    let evidence = runtime.evidence();
    assert_eq!(evidence.active_mode, EditorMode::AiCoAuthor);
    assert_eq!(evidence.active_inspector_title, "AI Co-Author");
    assert_eq!(evidence.mode_switch_count, 1);
}
