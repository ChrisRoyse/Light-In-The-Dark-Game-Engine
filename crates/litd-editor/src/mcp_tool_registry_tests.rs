use super::*;

#[test]
fn callable_registry_matches_domain_catalog() {
    let registry = default_mcp_tool_registry().unwrap();
    assert_eq!(registry.entries.len(), 89);
    assert!(registry.entry(PAINT_TILES_TOOL).is_ok());
    assert!(registry.entry(UNDO_TOOL).is_ok());
    assert!(registry.entry(READ_HARNESS_TOOL).is_ok());
    assert_eq!(
        registry.domain_counts().get("terrain_world").copied(),
        Some(5)
    );
    assert_eq!(
        registry.domain_counts().get("editor_session").copied(),
        Some(8)
    );
    assert_eq!(
        registry.domain_counts().get("project_playtest").copied(),
        Some(15)
    );
}

#[test]
fn renamed_dispatcher_constant_fails_registry_validation() {
    let manifest = default_mcp_domain_toolset_manifest().unwrap();
    let mut implemented = implemented_mcp_tool_names();
    let paint_index = implemented
        .iter()
        .position(|name| name == PAINT_TILES_TOOL)
        .expect("paint tool should be in implemented set");
    implemented[paint_index] = "litd.editor.world.paint_tiles_renamed".to_string();

    let error = validate_mcp_tool_dispatch_surface(&manifest, &implemented).unwrap_err();
    match error {
        EngineError::UiRenderInvalidConfig { field, reason } => {
            assert_eq!(field, "editor.mcp_tool_registry.dispatch_surface");
            assert!(reason.contains(PAINT_TILES_TOOL));
            assert!(reason.contains("paint_tiles_renamed"));
        }
        other => panic!("expected registry drift error, got {other:?}"),
    }
}

#[test]
fn duplicate_dispatcher_name_fails_registry_validation() {
    let manifest = default_mcp_domain_toolset_manifest().unwrap();
    let mut implemented = implemented_mcp_tool_names();
    implemented.push(PAINT_TILES_TOOL.to_string());

    let error = validate_mcp_tool_dispatch_surface(&manifest, &implemented).unwrap_err();
    match error {
        EngineError::UiRenderInvalidConfig { field, reason } => {
            assert_eq!(field, "editor.mcp_tool_registry.implemented_names");
            assert!(reason.contains(PAINT_TILES_TOOL));
        }
        other => panic!("expected duplicate registry error, got {other:?}"),
    }
}
