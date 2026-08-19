use std::{fs, path::Path};

use litd_engine::EngineError;
use litd_hash::sha256_hex;

use super::{
    LitdGamePackageRecord, McpProjectToolCallReadback, PublishLitdGameArgs, invalid_mcp_project,
    mcp_project_tools_store::{McpProjectState, write_mcp_project_state},
};
use crate::quick_share::{LITD_RUNTIME_ID, load_quick_share_package};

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
    let phase = operation.phase.clone();
    tracing::error!(
        target: "litd_editor::mcp_project_tools::publish",
        publish_id,
        phase = %phase,
        status = "failed",
        error = %reason,
        code = "LITD-PUBLISH-OPERATION-FAILED",
        "package-bound publish operation failed and was retained for recovery"
    );
    match write_mcp_project_state(&args.state_path, state) {
        Ok(_) => error,
        Err(persist_error) => invalid_mcp_project(
            "publish.failure_persist",
            format!("{reason}; failed to persist failed operation: {persist_error}"),
        ),
    }
}

pub(super) fn persist_materialized_package(
    args: &PublishLitdGameArgs,
    state: &mut McpProjectState,
    publish_id: &str,
    package: &LitdGamePackageRecord,
) -> Result<(), EngineError> {
    let operation = state
        .publish_operations
        .iter_mut()
        .find(|operation| operation.publish_id == publish_id)
        .ok_or_else(|| {
            invalid_mcp_project(
                "publish.operation",
                "materialized package has no durable lifecycle operation",
            )
        })?;
    if let (Some(package_id), Some(package_sha256), Some(package_path), Some(package_bytes)) = (
        operation.package_id.as_deref(),
        operation.package_sha256.as_deref(),
        operation.package_path.as_deref(),
        operation.package_bytes,
    ) && (package_id != package.package_id
        || package_sha256 != package.package_sha256
        || package_path != package.package_path
        || package_bytes != package.package_bytes)
    {
        return Err(invalid_mcp_project(
            "publish.package",
            "recovered package differs from the durable package identity",
        ));
    }
    operation.package_id = Some(package.package_id.clone());
    operation.package_sha256 = Some(package.package_sha256.clone());
    operation.package_path = Some(package.package_path.clone());
    operation.package_bytes = Some(package.package_bytes);
    operation.phase = "package_materialized".to_string();
    state.update_count = state.update_count.saturating_add(1);
    write_mcp_project_state(&args.state_path, state)?;
    tracing::info!(
        target: "litd_editor::mcp_project_tools::publish",
        publish_id,
        package_id = %package.package_id,
        package_sha256 = %package.package_sha256,
        package_bytes = package.package_bytes,
        phase = "package_materialized",
        status = "pending",
        code = "LITD-PUBLISH-PACKAGE-MATERIALIZED",
        "immutable verified package identity persisted in the lifecycle journal"
    );
    Ok(())
}

pub(super) fn reconcile_replayed_publish_state(
    args: &PublishLitdGameArgs,
    replay: &mut McpProjectToolCallReadback,
) -> Result<(), EngineError> {
    let publish_id = args.publish_id.clone();
    let published = replay
        .state_readback
        .state
        .published_games
        .iter()
        .find(|record| record.publish_id == publish_id)
        .cloned()
        .ok_or_else(|| {
            invalid_mcp_project(
                "publish.replay",
                "replayed publication is absent from durable state",
            )
        })?;
    let package = replay
        .state_readback
        .state
        .packages
        .iter()
        .find(|package| package.package_id == published.package_id)
        .cloned()
        .ok_or_else(|| {
            invalid_mcp_project(
                "publish.replay",
                "replayed package is absent from durable state",
            )
        })?;
    let mut state = replay.state_readback.state.clone();
    let operation = state
        .publish_operations
        .iter_mut()
        .find(|operation| operation.publish_id == publish_id)
        .ok_or_else(|| {
            invalid_mcp_project(
                "publish.replay",
                "replayed lifecycle operation is absent from durable state",
            )
        })?;
    if operation.status == "succeeded" && operation.phase == "completed" {
        return Ok(());
    }
    operation.status = "succeeded".to_string();
    operation.phase = "completed".to_string();
    operation.package_id = Some(package.package_id.clone());
    operation.package_sha256 = Some(package.package_sha256.clone());
    operation.package_path = Some(package.package_path.clone());
    operation.package_bytes = Some(package.package_bytes);
    operation.result = Some(published.clone());
    operation.error = None;
    state.update_count = state.update_count.saturating_add(1);
    replay.state_readback = write_mcp_project_state(&args.state_path, &state)?;
    tracing::info!(
        target: "litd_editor::mcp_project_tools::publish",
        publish_id = %published.publish_id,
        package_id = %published.package_id,
        phase = "completed",
        status = "succeeded",
        code = "LITD-PUBLISH-REPLAY-RECONCILED",
        "replayed publish journal reconciled the durable lifecycle state"
    );
    Ok(())
}

pub(super) fn verify_published_artifact(
    package: &LitdGamePackageRecord,
) -> Result<(), EngineError> {
    let path = Path::new(&package.package_path);
    let bytes = fs::read(path).map_err(|error| {
        invalid_mcp_project(
            "publish.replay.package",
            format!("read {}: {error}", path.display()),
        )
    })?;
    if sha256_hex(&bytes) != package.package_sha256 || bytes.len() != package.package_bytes {
        return Err(invalid_mcp_project(
            "publish.replay.package",
            "package bytes or SHA-256 differ from the durable artifact record",
        ));
    }
    load_quick_share_package(path, LITD_RUNTIME_ID, "mcp.project.publish.replay")?;
    Ok(())
}
