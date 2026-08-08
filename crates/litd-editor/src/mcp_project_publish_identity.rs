use litd_engine::EngineError;

use crate::quick_share::{LITD_LOCK_IN_POLICY, LITD_RUNTIME_ID};

use super::super::mcp_project_tools_validation::validate_published_record;
use super::super::{
    LitdGamePackageRecord, LitdWorldProject, McpProjectStateReadback, PublishLitdGameArgs,
    PublishOperationParameters, PublishedGameRecord, invalid_mcp_project,
};
use super::publish_materialize::PublishThumbnailReadback;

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
    // request_id/requested_by identify the transport attempt. The caller-owned
    // publish_id is the durable idempotency key; semantic publisher identity is
    // retained in created_by and published_by.
    normalized.request_id.clear();
    normalized.requested_by.clear();
    normalized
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
    Ok(())
}

pub(super) fn publish_parameters(
    args: &PublishLitdGameArgs,
    project: &LitdWorldProject,
    thumbnail: &PublishThumbnailReadback,
) -> PublishOperationParameters {
    PublishOperationParameters {
        publish_id: args.publish_id.clone(),
        project_id: project.project_id.clone(),
        revision_id: project.document.revision_id.clone(),
        document_fingerprint: project.document_fingerprint.clone(),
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

pub(super) fn publish_record(
    args: &PublishLitdGameArgs,
    project: &LitdWorldProject,
    thumbnail: &PublishThumbnailReadback,
    package: &LitdGamePackageRecord,
    publish_id: &str,
) -> Result<PublishedGameRecord, EngineError> {
    let record = PublishedGameRecord {
        project_id: project.project_id.clone(),
        package_id: package.package_id.clone(),
        publish_id: publish_id.to_string(),
        revision_id: package.revision_id.clone(),
        document_fingerprint: package.document_fingerprint.clone(),
        content_address: content_address_for_package(&package.package_sha256),
        title: args.title.clone(),
        version: args.version.clone(),
        summary: args.summary.clone(),
        tags: args.tags.clone(),
        min_spec_tags: args.min_spec_tags.clone(),
        package_path: package.package_path.clone(),
        package_sha256: package.package_sha256.clone(),
        package_bytes: package.package_bytes,
        thumbnail_path: thumbnail.path.clone(),
        thumbnail_sha256: thumbnail.sha256.clone(),
        thumbnail_bytes: thumbnail.bytes,
        thumbnail_media_type: thumbnail.media_type.clone(),
        runtime_id: LITD_RUNTIME_ID.to_string(),
        lock_in_policy: LITD_LOCK_IN_POLICY.to_string(),
        asset_count: package.asset_count,
        published_by: args.created_by.clone(),
    };
    validate_published_record(&record)?;
    Ok(record)
}

pub(super) fn content_address_for_package(package_sha256: &str) -> String {
    format!("litdgame.sha256.{package_sha256}")
}
