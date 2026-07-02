use super::*;

#[test]
fn default_toolset_covers_mcp_child_domains() {
    let manifest = default_mcp_domain_toolset_manifest().unwrap();
    let report = build_mcp_domain_toolset_report(&manifest).unwrap();

    assert_eq!(report.parent_issue, 1145);
    assert_eq!(report.root_mcp_epic, 1143);
    assert_eq!(report.source_mcp_epic, 916);
    assert_eq!(report.capability_layer_issue, 1144);
    assert_eq!(report.domain_count, 11);
    assert_eq!(report.tool_count, 89);
    assert_eq!(report.mutating_tool_count, 62);
    assert_eq!(report.readback_tool_count, 27);
    assert_eq!(report.fsv_tool_count, 5);
    assert_eq!(
        report.child_issues,
        vec![918, 919, 920, 921, 922, 923, 924, 925, 926, 927, 1178]
    );
    assert_eq!(report.shared_capability_coverage_count, 9);
    assert_eq!(report.local_only_count, 89);
    assert_eq!(report.structured_result_count, 89);
    assert_eq!(report.lowering_guarded_mutation_count, 62);
    assert_eq!(report.ward_guarded_mutation_count, 62);
    assert_eq!(report.ledger_audited_count, 89);
}

#[test]
fn mutations_have_matching_readback_tools() {
    let manifest = default_mcp_domain_toolset_manifest().unwrap();
    let tools = manifest
        .domains
        .iter()
        .flat_map(|domain| domain.tools.iter().map(|tool| tool.tool_name.as_str()))
        .collect::<BTreeSet<_>>();

    for tool in manifest
        .domains
        .iter()
        .flat_map(|domain| domain.tools.iter())
        .filter(|tool| tool.mutates_state)
    {
        assert!(tools.contains(tool.fsv_readback_tool_name.as_str()));
        assert!(tool.requires_lowering);
        assert!(tool.requires_ward);
    }
}

#[test]
fn duplicate_tool_name_fails_loud() {
    let capability_layer = default_capability_layer_manifest().unwrap();
    let mut manifest = default_mcp_domain_toolset_manifest().unwrap();
    manifest.domains[1].tools[0].tool_name = manifest.domains[0].tools[0].tool_name.clone();

    match validate_mcp_domain_toolset_manifest(&manifest, &capability_layer) {
        Err(EngineError::UiRenderInvalidConfig { field, reason }) => {
            assert_eq!(field, "editor.mcp_tools.tool.name");
            assert!(reason.contains("duplicate"));
        }
        other => panic!("expected UiRenderInvalidConfig, got {other:?}"),
    }
}

#[test]
fn mutation_without_readback_fails_loud() {
    let capability_layer = default_capability_layer_manifest().unwrap();
    let mut manifest = default_mcp_domain_toolset_manifest().unwrap();
    manifest.domains[0].tools[0].fsv_readback_tool_name = "litd.editor.world.missing".to_string();

    match validate_mcp_domain_toolset_manifest(&manifest, &capability_layer) {
        Err(EngineError::UiRenderInvalidConfig { field, reason }) => {
            assert_eq!(field, "editor.mcp_tools.tool.readback");
            assert!(reason.contains("readback"));
        }
        other => panic!("expected UiRenderInvalidConfig, got {other:?}"),
    }
}

#[test]
fn non_local_tool_fails_loud() {
    let capability_layer = default_capability_layer_manifest().unwrap();
    let mut manifest = default_mcp_domain_toolset_manifest().unwrap();
    manifest.domains[0].tools[0].local_only = false;

    match validate_mcp_domain_toolset_manifest(&manifest, &capability_layer) {
        Err(EngineError::UiRenderInvalidConfig { field, reason }) => {
            assert_eq!(field, "editor.mcp_tools.tool.safety");
            assert!(reason.contains("local-only"));
        }
        other => panic!("expected UiRenderInvalidConfig, got {other:?}"),
    }
}

#[test]
fn legacy_render_reference_fails_loud() {
    let capability_layer = default_capability_layer_manifest().unwrap();
    let mut manifest = default_mcp_domain_toolset_manifest().unwrap();
    manifest.domains[5].title = "g3n render controls".to_string();

    match validate_mcp_domain_toolset_manifest(&manifest, &capability_layer) {
        Err(EngineError::UiRenderInvalidConfig { field, reason }) => {
            assert_eq!(field, "editor.mcp_tools.domain.legacy");
            assert!(reason.contains("legacy engine"));
        }
        other => panic!("expected UiRenderInvalidConfig, got {other:?}"),
    }
}
