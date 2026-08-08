use std::path::Path;

use litd_engine::EngineError;
use serde_json::json;

use super::{
    LitdGamePackageRecord, LitdWorldProject, McpDomainTool, McpProjectStateReadback,
    McpProjectToolCallReadback, PublishLitdGameArgs, PublishOperationParameters,
    PublishOperationRecord, PublishThumbnailReadback, PublishedGameRecord,
    append_publish_operation, invalid_mcp_project, load_or_create_publish_catalog,
    read_mcp_project_tool_ledger, read_publish_catalog, upsert_by, verify_published_artifact,
    write_publish_catalog,
};

pub(super) fn read_publish_journal(
    path: &str,
    ledger_id: &str,
) -> Result<Vec<PublishOperationRecord>, EngineError> {
    let path_ref = Path::new(path);
    if !path_ref.exists() {
        return Ok(Vec::new());
    }
    let readback = read_mcp_project_tool_ledger(path_ref)?;
    if readback.ledger.ledger_id != ledger_id {
        return Err(invalid_mcp_project(
            "publish.ledger",
            "publish journal ledger_id does not match the request",
        ));
    }
    Ok(readback.ledger.publish_operations)
}

pub(super) fn replay_publish(
    route: &McpDomainTool,
    args: &PublishLitdGameArgs,
    project: &LitdWorldProject,
    thumbnail: PublishThumbnailReadback,
    state_readback: McpProjectStateReadback,
    operation: &PublishOperationRecord,
) -> Result<McpProjectToolCallReadback, EngineError> {
    let published = state_readback
        .state
        .published_games
        .iter()
        .find(|record| record.publish_id == operation.publish_id)
        .cloned()
        .ok_or_else(|| {
            invalid_mcp_project("publish.replay", "journaled publish is absent from state")
        })?;
    let package = state_readback
        .state
        .packages
        .iter()
        .find(|record| record.package_id == published.package_id)
        .cloned()
        .ok_or_else(|| {
            invalid_mcp_project("publish.replay", "journaled package is absent from state")
        })?;
    verify_published_artifact(&package)?;
    let expected =
        super::publish_record(args, project, &thumbnail, &package, &operation.publish_id)?;
    if published != expected
        || operation.package_id != package.package_id
        || operation.package_sha256 != package.package_sha256
    {
        return Err(invalid_mcp_project(
            "publish.replay",
            "journaled package or published record drifted from durable state",
        ));
    }
    let mut catalog = if operation.phase == "state_committed" {
        load_or_create_publish_catalog(&args.catalog_path, "local-litd-ecosystem")?
    } else {
        read_publish_catalog(&args.catalog_path)?.catalog
    };
    let catalog_entry = catalog
        .entries
        .iter()
        .find(|entry| entry.publish_id == published.publish_id)
        .cloned();
    if let Some(entry) = &catalog_entry {
        if entry != &published {
            return Err(invalid_mcp_project(
                "publish.replay",
                "catalog entry disagrees with durable published state",
            ));
        }
    } else if operation.phase == "state_committed" {
        upsert_by(
            &mut catalog.entries,
            |entry| entry.publish_id == published.publish_id,
            published.clone(),
        );
        catalog.entry_count = catalog.entries.len();
        write_publish_catalog(&args.catalog_path, &catalog)?;
    } else {
        return Err(invalid_mcp_project(
            "publish.replay",
            "completed publish journal has no catalog entry",
        ));
    }
    let catalog_readback = read_publish_catalog(&args.catalog_path)?;
    if operation.phase == "state_committed" {
        let ledger_readback = append_publish_operation(
            &args.ledger_path,
            &args.ledger_id,
            journal_record(
                &operation.parameters,
                &published,
                &state_readback,
                Some(catalog_readback.sha256.clone()),
                "completed",
                false,
            ),
        )?;
        let lifecycle_state =
            super::publish_lifecycle::reconcile_replayed_publish_state(args, &published)?;
        return Ok(publish_readback(
            route,
            package,
            published,
            false,
            catalog_readback,
            lifecycle_state,
            ledger_readback,
        ));
    }
    let ledger_readback = append_publish_operation(
        &args.ledger_path,
        &args.ledger_id,
        journal_record(
            &operation.parameters,
            &published,
            &state_readback,
            Some(catalog_readback.sha256.clone()),
            "replay",
            true,
        ),
    )?;
    let lifecycle_state =
        super::publish_lifecycle::reconcile_replayed_publish_state(args, &published)?;
    Ok(publish_readback(
        route,
        package,
        published,
        true,
        catalog_readback,
        lifecycle_state,
        ledger_readback,
    ))
}

pub(super) fn journal_record(
    parameters: &PublishOperationParameters,
    published: &PublishedGameRecord,
    state: &McpProjectStateReadback,
    catalog_sha256: Option<String>,
    phase: &str,
    idempotent_replay: bool,
) -> PublishOperationRecord {
    PublishOperationRecord {
        publish_id: published.publish_id.clone(),
        package_id: published.package_id.clone(),
        package_sha256: published.package_sha256.clone(),
        state_sha256: state.sha256.clone(),
        catalog_sha256,
        phase: phase.to_string(),
        idempotent_replay,
        parameters: parameters.clone(),
    }
}

pub(super) fn publish_readback(
    route: &McpDomainTool,
    package: LitdGamePackageRecord,
    published: PublishedGameRecord,
    idempotent_replay: bool,
    catalog_readback: super::mcp_project_tools_store::EcosystemPublishCatalogReadback,
    state_readback: McpProjectStateReadback,
    ledger_readback: super::mcp_project_tools_store::McpProjectToolLedgerReadback,
) -> McpProjectToolCallReadback {
    super::call_readback(
        route,
        "Calyx Aster MCP project state + tool ledger + ecosystem publish catalog",
        json!({
            "package": package,
            "published_game": published,
            "idempotent_replay": idempotent_replay,
            "publish_catalog_readback": catalog_readback
        }),
        state_readback,
        Some(ledger_readback),
    )
}
