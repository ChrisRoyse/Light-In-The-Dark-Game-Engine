use std::fs;

use litd_engine::EngineError;
use litd_hash::sha256_hex;
use serde_json::json;

use crate::mcp_tools::McpDomainTool;

use super::{
    McpProjectToolCallReadback, PublishLitdGameArgs, PublishedGameRecord, invalid_mcp_project,
    mcp_project_tools_store::{
        EcosystemPublishCatalogReadback, McpProjectState, load_or_create_publish_catalog,
        read_mcp_project_state, write_mcp_project_state, write_publish_catalog,
    },
};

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
