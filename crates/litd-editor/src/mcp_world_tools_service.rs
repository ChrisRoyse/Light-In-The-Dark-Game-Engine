//! Shared world ProjectService routes used by GUI and MCP.

use super::*;
use crate::project_service::{
    PROJECT_SERVICE_SOURCE_OF_TRUTH, ProjectService, ProjectServiceCreateRequest,
    ProjectServiceTerrainStampRequest,
};

pub(super) fn create_world(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpWorldToolCallOutput, EngineError> {
    validate_mutating_route(&route)?;
    let args: CreateWorldArgs = parse_args(CREATE_WORLD_TOOL, arguments)?;
    let readback =
        ProjectService::new(args.aster_dir).create_world(ProjectServiceCreateRequest {
            request_id: args.request_id,
            requested_by: args.requested_by,
            idempotency_key: args.idempotency_key,
            spec: args.spec,
        })?;
    Ok(output(
        route,
        PROJECT_SERVICE_SOURCE_OF_TRUTH,
        project_service_result(&readback),
        None,
        None,
    ))
}

pub(super) fn apply_terrain_stamp(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpWorldToolCallOutput, EngineError> {
    validate_mutating_route(&route)?;
    let args: ApplyTerrainStampArgs = parse_args(APPLY_TERRAIN_STAMP_TOOL, arguments)?;
    let readback = ProjectService::new(args.aster_dir).apply_terrain_stamp(
        ProjectServiceTerrainStampRequest {
            request_id: args.request_id,
            requested_by: args.requested_by,
            idempotency_key: args.idempotency_key,
            document_id: args.document_id,
            stamp: args.stamp,
        },
    )?;
    Ok(output(
        route,
        PROJECT_SERVICE_SOURCE_OF_TRUTH,
        project_service_result(&readback),
        None,
        None,
    ))
}

fn project_service_result(readback: &crate::project_service::ProjectServiceReadback) -> Value {
    json!({
        "idempotent_replay": readback.idempotent_replay,
        "world": readback.record,
        "aster": {
            "seq": readback.aster.seq,
            "graph_rows": readback.aster.graph_rows,
            "sha256": readback.aster.sha256,
            "bytes": readback.aster.bytes.len()
        }
    })
}
