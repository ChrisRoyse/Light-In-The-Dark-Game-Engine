//! Minimal editor-library smoke test for the fast edit loop.
//!
//! The exhaustive editor unit/FSV suites remain in their dedicated gates. This
//! target verifies the public MCP surface manifest through the production API
//! without compiling the editor's complete cfg(test) module graph.

use litd_editor::mcp_tools::{
    build_engine_calyx_mcp_surface_report, default_engine_calyx_mcp_surface_manifest,
    validate_engine_calyx_mcp_surface_manifest,
};

#[test]
fn editor_mcp_surface_manifest_is_a_valid_golden_path() {
    let manifest =
        default_engine_calyx_mcp_surface_manifest().expect("default editor MCP manifest");
    assert!(
        !manifest.tools.is_empty(),
        "editor MCP manifest has no tools"
    );
    validate_engine_calyx_mcp_surface_manifest(&manifest).expect("valid editor MCP manifest");
    build_engine_calyx_mcp_surface_report(&manifest).expect("editor MCP manifest report");
}
