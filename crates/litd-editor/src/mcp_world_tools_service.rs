//! Shared world ProjectService routes used by GUI and MCP.

use crate::history::stable_fingerprint;
use serde::Serialize;

use super::*;

pub(super) fn create_world(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpWorldToolCallOutput, EngineError> {
    validate_mutating_route(&route)?;
    let args: CreateWorldArgs = parse_args(CREATE_WORLD_TOOL, arguments)?;
    validate_service_identity(&args.request_id, &args.requested_by, &args.idempotency_key)?;
    let request_fingerprint = create_request_fingerprint(&args.spec)?;
    if let Some(existing) =
        crate::world_creation::read_world_record(&args.aster_dir, &args.spec.calyx_document_id)?
    {
        let existing = crate::world_creation::parse_world_record(&existing.bytes)?;
        validate_persisted_project_identity(&existing)?;
        if existing
            .idempotency_records
            .get(&args.idempotency_key)
            .is_some_and(|fingerprint| fingerprint == &request_fingerprint)
        {
            return Ok(output(
                route,
                "Calyx Aster world record readback",
                json!({ "idempotent_replay": true, "world": existing }),
                None,
                None,
            ));
        }
        if existing
            .idempotency_records
            .contains_key(&args.idempotency_key)
        {
            return Err(invalid_mcp_world(
                "idempotency_key",
                "key was already used for a different world-create request",
            ));
        }
        return Err(invalid_mcp_world(
            "idempotency_key",
            "world already exists without a matching persisted idempotency receipt",
        ));
    }
    let mut record = crate::world_creation::create_editor_world_record(args.spec)?;
    record
        .idempotency_records
        .insert(args.idempotency_key, request_fingerprint);
    let readback = crate::world_creation::write_world_record(&args.aster_dir, &record)?;
    let record = crate::world_creation::parse_world_record(&readback.bytes)?;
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
    let request_fingerprint = terrain_stamp_request_fingerprint(&args.document_id, &args.stamp)?;
    let existing_readback =
        crate::world_creation::read_world_record(&args.aster_dir, &args.document_id)?.ok_or_else(
            || {
                invalid_mcp_world(
                    "document_id",
                    "no persisted world record exists for document id",
                )
            },
        )?;
    let existing = crate::world_creation::parse_world_record(&existing_readback.bytes)?;
    validate_persisted_project_identity(&existing)?;
    if let Some(previous_fingerprint) = existing.idempotency_records.get(&args.idempotency_key) {
        if previous_fingerprint == &request_fingerprint {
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
            "key was already used for a different terrain-stamp request",
        ));
    }
    if existing
        .document
        .terrain_stamps
        .contains_key(&args.stamp.id)
    {
        return Err(invalid_mcp_world(
            "idempotency_key",
            "terrain stamp id already exists without a matching persisted idempotency receipt",
        ));
    }
    let mut existing = existing;
    existing
        .idempotency_records
        .insert(args.idempotency_key, request_fingerprint);
    let (record, readback) =
        crate::world_creation::persist_terrain_stamp(&args.aster_dir, existing, args.stamp)?;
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

#[derive(Serialize)]
struct IdempotencyRequest<'a, T: Serialize> {
    operation: &'a str,
    payload: &'a T,
}

fn create_request_fingerprint(
    spec: &crate::world_creation::EditorWorldCreationSpec,
) -> Result<String, EngineError> {
    stable_fingerprint(&IdempotencyRequest {
        operation: CREATE_WORLD_TOOL,
        payload: spec,
    })
}

fn terrain_stamp_request_fingerprint(
    document_id: &str,
    stamp: &crate::history::EditorTerrainStamp,
) -> Result<String, EngineError> {
    stable_fingerprint(&IdempotencyRequest {
        operation: APPLY_TERRAIN_STAMP_TOOL,
        payload: &(document_id, stamp),
    })
}

fn validate_persisted_project_identity(
    record: &crate::world_creation::EditorWorldRecord,
) -> Result<(), EngineError> {
    let expected =
        crate::world_creation::project_id_for_document_id(&record.spec.calyx_document_id)?;
    if record.project_id != expected {
        return Err(invalid_mcp_world(
            "project_id",
            format!(
                "persisted project id {} does not match derived {}",
                record.project_id, expected
            ),
        ));
    }
    Ok(())
}
