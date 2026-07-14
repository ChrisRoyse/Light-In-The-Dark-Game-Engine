//! #829 lowering-valve MCP handlers: lower a persisted unit to a fingerprinted litd/data
//! TOML artifact and re-read that artifact from disk with fingerprint verification. Split
//! out of `mcp_object_tools` to keep each dispatch file under the 500-line ratchet.

use litd_engine::EngineError;
use serde_json::{Value, json};

use super::{
    LOWER_UNIT_TOOL, LowerUnitArgs, McpDomainTool, McpObjectToolCallOutput, READ_LOWERED_UNIT_TOOL,
    ReadLoweredUnitArgs, output, parse_args, validate_path, validate_single_line,
};

pub(super) fn lower_unit(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpObjectToolCallOutput, EngineError> {
    let args: LowerUnitArgs = parse_args(LOWER_UNIT_TOOL, arguments)?;
    validate_path("document_path", &args.document_path)?;
    validate_path("artifact_path", &args.artifact_path)?;
    validate_single_line("object_id", &args.object_id)?;
    // Confine the lowered-artifact sink to the project root before any fs effect (#1518).
    crate::mcp_project_tools::mcp_project_tools_validation::confine_tool_paths(&[(
        "artifact_path",
        &args.artifact_path,
    )])?;
    // Lower straight from the persisted (Aster) source of truth, never from caller memory.
    let lowered =
        crate::object_editor::lower_unit_from_document_path(&args.document_path, &args.object_id)?;
    let toml_readback =
        crate::object_editor::write_lowered_unit_toml(&args.artifact_path, &lowered)?;
    Ok(output(
        route,
        "Calyx Aster object document -> #829 lowering valve -> fingerprinted litd/data unit TOML re-read from disk",
        json!({
            "lowered_artifact": {
                "object_id": args.object_id,
                "artifact_path": toml_readback.path,
                "fingerprint": toml_readback.fingerprint,
                "sha256": toml_readback.sha256,
                "bytes": toml_readback.bytes,
                "unit": toml_readback.document.unit,
                "provenance": toml_readback.document.provenance,
            }
        }),
        None,
        None,
    ))
}

pub(super) fn read_lowered_unit(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpObjectToolCallOutput, EngineError> {
    let args: ReadLoweredUnitArgs = parse_args(READ_LOWERED_UNIT_TOOL, arguments)?;
    validate_path("artifact_path", &args.artifact_path)?;
    validate_single_line("expected_fingerprint", &args.expected_fingerprint)?;
    let toml_readback = crate::object_editor::read_lowered_unit_toml(
        &args.artifact_path,
        &args.expected_fingerprint,
    )?;
    Ok(output(
        route,
        "fingerprinted litd/data unit TOML artifact re-read from disk + fingerprint verified",
        json!({
            "lowered_artifact": {
                "artifact_path": toml_readback.path,
                "fingerprint": toml_readback.fingerprint,
                "sha256": toml_readback.sha256,
                "bytes": toml_readback.bytes,
                "unit": toml_readback.document.unit,
                "provenance": toml_readback.document.provenance,
            }
        }),
        None,
        None,
    ))
}
