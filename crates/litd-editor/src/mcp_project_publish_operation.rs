use std::{fs, path::Path};

use litd_engine::EngineError;
use litd_hash::sha256_hex;
use serde_json::json;

use crate::mcp_tools::McpDomainTool;

use super::{
    LitdGamePackageRecord, McpProjectToolCallReadback, PublishLitdGameArgs, PublishedGameRecord,
    invalid_mcp_project,
    mcp_project_tools_store::{
        EcosystemPublishCatalogReadback, McpProjectState, load_or_create_publish_catalog,
        read_mcp_project_state, write_mcp_project_state, write_publish_catalog,
    },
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
    ) {
        if package_id != package.package_id
            || package_sha256 != package.package_sha256
            || package_path != package.package_path
            || package_bytes != package.package_bytes
        {
            return Err(invalid_mcp_project(
                "publish.package",
                "recovered package differs from the durable package identity",
            ));
        }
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
    let publish_id = publish_id_from_request_id(&args.request_id);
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

pub(super) fn publish_id_from_request_id(request_id: &str) -> String {
    format!("litd.publish.{request_id}")
}

pub(super) fn publish_operation_fingerprint(
    args: &PublishLitdGameArgs,
    record: &PublishedGameRecord,
) -> Result<String, EngineError> {
    let parameters = json!({
        "publish": record,
        "state_id": args.state_id,
        "state_path": args.state_path,
        "catalog_path": args.catalog_path,
        "ledger_id": args.ledger_id,
        "ledger_path": args.ledger_path,
    });
    let bytes = serde_json::to_vec(&parameters).map_err(|error| {
        invalid_mcp_project(
            "publish.operation.parameters",
            format!("serialize publish operation parameters: {error}"),
        )
    })?;
    Ok(sha256_hex(&bytes))
}

pub(super) fn replay_published_game(
    args: &PublishLitdGameArgs,
    route: &McpDomainTool,
    record: &PublishedGameRecord,
) -> Result<McpProjectToolCallReadback, EngineError> {
    let bytes = fs::read(&record.package_path).map_err(|error| {
        invalid_mcp_project(
            "publish.replay.package",
            format!("read sealed package {}: {error}", record.package_path),
        )
    })?;
    if sha256_hex(&bytes) != record.package_sha256 || bytes.len() != record.package_bytes {
        return Err(invalid_mcp_project(
            "publish.replay.package",
            "sealed package readback differs from the succeeded publish operation",
        ));
    }
    let state_readback = read_mcp_project_state(&args.state_path)?;
    let package = state_readback
        .state
        .packages
        .iter()
        .find(|package| package.package_id == record.package_id)
        .cloned()
        .ok_or_else(|| {
            invalid_mcp_project(
                "publish.replay.package_state",
                "succeeded publish operation has no package state record",
            )
        })?;
    let catalog_readback = ensure_publish_catalog(&args.catalog_path, record)?;
    Ok(super::call_readback(
        route,
        "Calyx Aster MCP project state + publish operation journal + ecosystem publish catalog",
        json!({
            "package": package,
            "published_game": record,
            "idempotent_replay": true,
            "publish_catalog_readback": catalog_readback
        }),
        state_readback,
        None,
    ))
}

pub(super) fn ensure_publish_catalog(
    catalog_path: &str,
    record: &PublishedGameRecord,
) -> Result<EcosystemPublishCatalogReadback, EngineError> {
    let mut catalog = load_or_create_publish_catalog(catalog_path, "local-litd-ecosystem")?;
    if let Some(existing) = catalog
        .entries
        .iter()
        .find(|existing| existing.publish_id == record.publish_id)
    {
        if existing != record {
            return Err(invalid_mcp_project(
                "publish.catalog",
                "catalog entry differs from the immutable publish operation result",
            ));
        }
        return super::mcp_project_tools_store::read_publish_catalog(catalog_path);
    }
    super::upsert_by(
        &mut catalog.entries,
        |existing| existing.publish_id == record.publish_id,
        record.clone(),
    );
    catalog.entry_count = catalog.entries.len();
    write_publish_catalog(catalog_path, &catalog)
}

pub(super) fn fail_publish_operation(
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
    operation.result = None;
    operation.error = Some(reason.clone());
    state.update_count = state.update_count.saturating_add(1);
    match write_mcp_project_state(&args.state_path, state) {
        Ok(_) => error,
        Err(journal_error) => invalid_mcp_project(
            "publish.failure_persist",
            format!("{reason}; failed to persist failed operation: {journal_error}"),
        ),
    }
}
