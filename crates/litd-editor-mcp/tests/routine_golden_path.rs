//! Minimal MCP-surface smoke test for the fast edit loop.
//!
//! The editor crate re-exports this production surface through a compatibility
//! wrapper. Testing the owning lightweight crate keeps the routine gate from
//! compiling the complete editor UI graph; the editor wrapper remains covered
//! by the dedicated editor unit/FSV gates.

use litd_editor_mcp::mcp_tools::{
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
