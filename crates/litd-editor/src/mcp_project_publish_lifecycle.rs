use litd_engine::EngineError;
use litd_hash::sha256_hex;

use super::{
    LitdWorldProject, McpProjectStateReadback, PublishLitdGameArgs, PublishOperationParameters,
    PublishedGameRecord, invalid_mcp_project,
    mcp_project_tools_store::{McpProjectState, read_mcp_project_state, write_mcp_project_state},
    publish_materialize::PublishThumbnailReadback,
};
use crate::world_creation::{WORLD_PROJECT_ID_PREFIX, project_id_for_document_id};

pub(super) fn mark_publish_lifecycle_failed(
    args: &PublishLitdGameArgs,
    state: &mut McpProjectState,
    publish_id: &str,
    error: EngineError,
) -> EngineError {
    let reason = error.to_string();
    let Some(operation) = state
        .publish_operations
        .iter_mut()
        .find(|operation| operation.publish_id == publish_id)
    else {
        return error;
    };
    operation.status = "failed".to_string();
    operation.error = Some(reason.clone());
    state.update_count = state.update_count.saturating_add(1);
    match write_mcp_project_state(&args.state_path, state) {
        Ok(_) => error,
        Err(persist_error) => invalid_mcp_project(
            "publish.failure_persist",
            format!("{reason}; failed to persist failed operation: {persist_error}"),
        ),
    }
}

pub(super) fn require_durable_project(
    state: &McpProjectStateReadback,
    args: &PublishLitdGameArgs,
    project: &LitdWorldProject,
) -> Result<(), EngineError> {
    let record = state
        .state
        .projects
        .iter()
        .find(|record| record.project_id == project.project_id)
        .ok_or_else(|| {
            invalid_mcp_project(
                "publish.project",
                "project archive exists but its durable Aster project row is missing",
            )
        })?;
    if record.project_path != args.project_path
        || record.revision_id != project.document.revision_id
        || record.document_fingerprint != project.document_fingerprint
    {
        return Err(invalid_mcp_project(
            "publish.project",
            "project archive and durable project row disagree",
        ));
    }
    if project.project_id.starts_with(WORLD_PROJECT_ID_PREFIX)
        && project.project_id != project_id_for_document_id(&project.document.calyx_document_id)?
    {
        return Err(invalid_mcp_project(
            "publish.project_id",
            "world project identity does not match its immutable document id",
        ));
    }
    Ok(())
}

pub(super) fn reconcile_replayed_publish_state(
    args: &PublishLitdGameArgs,
    published: &PublishedGameRecord,
) -> Result<McpProjectStateReadback, EngineError> {
    let mut readback = read_mcp_project_state(&args.state_path)?;
    let operation = readback
        .state
        .publish_operations
        .iter_mut()
        .find(|operation| operation.publish_id == published.publish_id)
        .ok_or_else(|| {
            invalid_mcp_project(
                "publish.replay.operation",
                "journaled publish has no durable lifecycle operation",
            )
        })?;
    if operation.status == "succeeded"
        && operation.phase == "completed"
        && operation.result.as_ref() == Some(published)
    {
        return Ok(readback);
    }
    operation.status = "succeeded".to_string();
    operation.phase = "completed".to_string();
    operation.package_id = Some(published.package_id.clone());
    operation.package_sha256 = Some(published.package_sha256.clone());
    operation.package_path = Some(published.package_path.clone());
    operation.package_bytes = Some(published.package_bytes);
    operation.result = Some(published.clone());
    operation.error = None;
    readback.state.update_count = readback.state.update_count.saturating_add(1);
    write_mcp_project_state(&args.state_path, &readback.state)
}

pub(super) fn publish_parameters(
    args: &PublishLitdGameArgs,
    project: &LitdWorldProject,
    thumbnail: &PublishThumbnailReadback,
) -> PublishOperationParameters {
    PublishOperationParameters {
        project_id: project.project_id.clone(),
        revision_id: project.document.revision_id.clone(),
        document_fingerprint: project.document_fingerprint.clone(),
        publish_id: args.publish_id.clone(),
        request_id: args.request_id.clone(),
        requested_by: args.requested_by.clone(),
        state_path: args.state_path.clone(),
        state_id: args.state_id.clone(),
        ledger_path: args.ledger_path.clone(),
        ledger_id: args.ledger_id.clone(),
        project_path: args.project_path.clone(),
        package_path: args.package_path.clone(),
        catalog_path: args.catalog_path.clone(),
        share_id: args.share_id.clone(),
        created_by: args.created_by.clone(),
        host_port: args.host_port,
        max_package_bytes: args.max_package_bytes,
        title: args.title.clone(),
        version: args.version.clone(),
        summary: args.summary.clone(),
        tags: args.tags.clone(),
        thumbnail_path: thumbnail.path.clone(),
        thumbnail_sha256: thumbnail.sha256.clone(),
        min_spec_tags: args.min_spec_tags.clone(),
    }
}

pub(super) fn publish_parameters_match(
    persisted: &PublishOperationParameters,
    requested: &PublishOperationParameters,
) -> bool {
    idempotency_parameters(persisted) == idempotency_parameters(requested)
}

pub(super) fn idempotency_parameters(
    parameters: &PublishOperationParameters,
) -> PublishOperationParameters {
    let mut normalized = parameters.clone();
    normalized.request_id.clear();
    normalized.requested_by.clear();
    normalized
}

pub(super) fn operation_id_for_publish_id(publish_id: &str) -> String {
    format!("operation.world.v1.{}", sha256_hex(publish_id.as_bytes()))
}
