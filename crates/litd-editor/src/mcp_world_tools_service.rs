//! Shared world ProjectService routes used by GUI and MCP.

use super::*;

pub(super) fn create_world(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpWorldToolCallOutput, EngineError> {
    validate_mutating_route(&route)?;
    let args: CreateWorldArgs = parse_args(CREATE_WORLD_TOOL, arguments)?;
    validate_service_identity(&args.request_id, &args.requested_by, &args.idempotency_key)?;
    if let Some(existing) = read_world_record(&args.aster_dir, &args.spec.calyx_document_id)? {
        let existing = crate::world_creation::parse_world_record(&existing.bytes)?;
        if existing.spec.revision_id == args.spec.revision_id {
            return Ok(output(
                route,
                "Calyx Aster world record readback",
                json!({ "idempotent_replay": true, "world": existing }),
                None,
                None,
            ));
        }
    }
    let (record, readback) = persist_editor_world(&args.aster_dir, args.spec)?;
    Ok(output(
        route,
        "Calyx Aster world record readback",
        json!({ "idempotent_replay": false, "world": record, "aster": {
            "seq": readback.seq, "graph_rows": readback.graph_rows,
            "sha256": readback.sha256, "bytes": readback.bytes.len()
        } }),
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
    validate_service_identity(&args.request_id, &args.requested_by, &args.idempotency_key)?;
    let existing_readback =
        read_world_record(&args.aster_dir, &args.document_id)?.ok_or_else(|| {
            invalid_mcp_world(
                "document_id",
                "no persisted world record exists for document id",
            )
        })?;
    let existing = crate::world_creation::parse_world_record(&existing_readback.bytes)?;
    if let Some(previous) = existing.document.terrain_stamps.get(&args.stamp.id) {
        if previous == &args.stamp {
            return Ok(output(
                route,
                "Calyx Aster world record readback",
                json!({ "idempotent_replay": true, "world": existing }),
                None,
                None,
            ));
        }
        return Err(invalid_mcp_world(
            "idempotency_key",
            "terrain stamp id already exists with different content",
        ));
    }
    let (record, readback) = persist_terrain_stamp(&args.aster_dir, existing, args.stamp)?;
    Ok(output(
        route,
        "Calyx Aster world record readback",
        json!({ "idempotent_replay": false, "world": record, "aster": {
            "seq": readback.seq, "graph_rows": readback.graph_rows,
            "sha256": readback.sha256, "bytes": readback.bytes.len()
        } }),
        None,
        None,
    ))
}

fn validate_service_identity(
    request_id: &str,
    requested_by: &str,
    idempotency_key: &str,
) -> Result<(), EngineError> {
    for (field, value) in [
        ("request_id", request_id),
        ("requested_by", requested_by),
        ("idempotency_key", idempotency_key),
    ] {
        if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
            return Err(invalid_mcp_world(
                field,
                "must be non-empty single-line text",
            ));
        }
    }
    Ok(())
}
