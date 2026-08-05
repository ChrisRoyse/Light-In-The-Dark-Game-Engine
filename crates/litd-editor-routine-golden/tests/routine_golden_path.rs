//! Minimal editor capability-surface smoke test for the fast edit loop.
//!
//! This package deliberately depends on the production MCP crate as a normal
//! dependency, so its historical dev-dependencies are not compiled into the
//! routine target.

use litd_editor_mcp::capabilities::{
    build_capability_layer_report, default_capability_layer_manifest,
    validate_capability_layer_manifest,
};

#[test]
fn editor_capability_surface_manifest_is_a_valid_golden_path() {
    let manifest = default_capability_layer_manifest().expect("default editor capability manifest");
    assert!(
        !manifest.loopback_server.tools.is_empty(),
        "editor capability manifest has no tools"
    );
    let modules = litd_editor_mcp::modules::default_module_rebase_manifest()
        .expect("default editor module manifest");
    validate_capability_layer_manifest(&manifest, &modules)
        .expect("valid editor capability manifest");
    build_capability_layer_report(&manifest).expect("editor capability manifest report");

    let trigger_operation = manifest
        .registry
        .operations
        .iter()
        .find(|operation| operation.source_module_id == "wc3.trigger_eca")
        .expect("#803 trigger ECA capability operation");
    assert_eq!(
        trigger_operation.operation_id,
        "editor.triggers.upsert_trigger_graph"
    );
    assert_eq!(
        trigger_operation.gui_route,
        "egui://editor.triggers/upsert_trigger_graph"
    );
    assert_eq!(
        trigger_operation.mcp_tool_name,
        "litd.editor.triggers.upsert_trigger_graph"
    );
    assert_eq!(
        trigger_operation.readback_tool_name,
        "litd.editor.triggers.readback"
    );
    assert!(trigger_operation.lowering_boundary);
    assert!(trigger_operation.fsv_readback_required);

    let trigger_tool = manifest
        .loopback_server
        .tools
        .iter()
        .find(|tool| tool.operation_id == trigger_operation.operation_id)
        .expect("#803 trigger ECA loopback tool");
    assert_eq!(trigger_tool.tool_name, trigger_operation.mcp_tool_name);
    assert_eq!(
        trigger_tool.readback_tool_name,
        trigger_operation.readback_tool_name
    );

    let world_creation_operation = manifest
        .registry
        .operations
        .iter()
        .find(|operation| operation.source_module_id == "wc3.world_creation")
        .expect("#1043 world creation capability operation");
    assert_eq!(world_creation_operation.operation_id, "editor.world.create");
    assert_eq!(
        world_creation_operation.gui_route,
        "egui://editor.world/create"
    );
    assert_eq!(
        world_creation_operation.mcp_tool_name,
        "litd.editor.world.create"
    );
    assert_eq!(
        world_creation_operation.readback_tool_name,
        "litd.editor.world.readback"
    );
    assert!(world_creation_operation.lowering_boundary);
    assert!(world_creation_operation.fsv_readback_required);

    let world_creation_tool = manifest
        .loopback_server
        .tools
        .iter()
        .find(|tool| tool.operation_id == world_creation_operation.operation_id)
        .expect("#1043 world creation loopback tool");
    assert_eq!(
        world_creation_tool.tool_name,
        world_creation_operation.mcp_tool_name
    );
    assert_eq!(
        world_creation_tool.readback_tool_name,
        world_creation_operation.readback_tool_name
    );

    let object_operation = manifest
        .registry
        .operations
        .iter()
        .find(|operation| operation.source_module_id == "wc3.object_data")
        .expect("#802 object data capability operation");
    assert_eq!(
        object_operation.operation_id,
        "editor.objects.upsert_object_data"
    );
    assert_eq!(
        object_operation.gui_route,
        "egui://editor.objects/upsert_object_data"
    );
    assert_eq!(
        object_operation.mcp_tool_name,
        "litd.editor.objects.upsert_object_data"
    );
    assert_eq!(
        object_operation.readback_tool_name,
        "litd.editor.objects.readback"
    );
    assert!(object_operation.lowering_boundary);
    assert!(object_operation.fsv_readback_required);

    let object_tool = manifest
        .loopback_server
        .tools
        .iter()
        .find(|tool| tool.operation_id == object_operation.operation_id)
        .expect("#802 object data loopback tool");
    assert_eq!(object_tool.tool_name, object_operation.mcp_tool_name);
    assert_eq!(
        object_tool.readback_tool_name,
        object_operation.readback_tool_name
    );

    let terrain_operation = manifest
        .registry
        .operations
        .iter()
        .find(|operation| operation.source_module_id == "wc3.terrain_world")
        .expect("#801 terrain/world capability operation");
    assert_eq!(
        terrain_operation.operation_id,
        "editor.world.apply_terrain_stamp"
    );
    assert_eq!(
        terrain_operation.gui_route,
        "egui://editor.world/apply_terrain_stamp"
    );
    assert_eq!(
        terrain_operation.mcp_tool_name,
        "litd.editor.world.apply_terrain_stamp"
    );
    assert_eq!(
        terrain_operation.readback_tool_name,
        "litd.editor.world.readback"
    );
    assert!(terrain_operation.lowering_boundary);
    assert!(terrain_operation.fsv_readback_required);

    let terrain_tool = manifest
        .loopback_server
        .tools
        .iter()
        .find(|tool| tool.operation_id == terrain_operation.operation_id)
        .expect("#801 terrain/world loopback tool");
    assert_eq!(terrain_tool.tool_name, terrain_operation.mcp_tool_name);
    assert_eq!(
        terrain_tool.readback_tool_name,
        terrain_operation.readback_tool_name
    );
}
