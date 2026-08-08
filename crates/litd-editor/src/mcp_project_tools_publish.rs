use std::path::Path;

use litd_engine::EngineError;
use litd_hash::sha256_hex;
use serde_json::Value;

#[path = "mcp_project_publish_replay.rs"]
mod publish_replay;
use publish_replay::{journal_record, publish_readback, read_publish_journal, replay_publish};
#[path = "mcp_project_publish_materialize.rs"]
mod publish_materialize;
pub(super) use publish_materialize::package_project;
use publish_materialize::{PublishThumbnailReadback, read_publish_thumbnail};
#[path = "mcp_project_publish_identity.rs"]
mod publish_identity;
use publish_identity::{
    idempotency_parameters, publish_parameters, publish_parameters_match, publish_record,
    require_durable_project,
};

use crate::mcp_tools::McpDomainTool;

use super::mcp_project_publish_operation::{
    mark_publish_lifecycle_failed, persist_materialized_package, reconcile_replayed_publish_state,
    verify_published_artifact,
};
use super::mcp_project_tools_store;
use super::{
    LitdGamePackageRecord, LitdWorldProject, McpProjectStateReadback, McpProjectToolCallReadback,
    PublishLifecycleOperationRecord, PublishLitdGameArgs, PublishOperationParameters,
    PublishOperationRecord, PublishedGameRecord, READ_PROJECT_TOOL, call_readback,
    invalid_mcp_project,
    mcp_project_tools_store::{
        append_publish_operation, load_or_create_publish_catalog, read_mcp_project_state,
        read_mcp_project_tool_ledger, read_publish_catalog, write_mcp_project_state,
        write_publish_catalog,
    },
    mcp_project_tools_validation::{
        validate_publish_id, validate_publish_metadata, validate_request_identity,
    },
    parse_args, upsert_by, validate_mutating_route,
};

pub(super) fn publish_litdgame(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpProjectToolCallReadback, EngineError> {
    validate_mutating_route(&route, READ_PROJECT_TOOL)?;
    let args: PublishLitdGameArgs = parse_args(&route.tool_name, arguments)?;
    // #1518: confine every tool-supplied path to the project root before any fs effect.
    crate::mcp_project_tools::mcp_project_tools_validation::confine_tool_paths(&[
        ("state_path", std::path::Path::new(&args.state_path)),
        ("ledger_path", std::path::Path::new(&args.ledger_path)),
        ("project_path", std::path::Path::new(&args.project_path)),
        ("package_path", std::path::Path::new(&args.package_path)),
        ("catalog_path", std::path::Path::new(&args.catalog_path)),
        ("thumbnail_path", std::path::Path::new(&args.thumbnail_path)),
    ])?;
    validate_request_identity(&args.request_id, &args.requested_by)?;
    validate_publish_id(&args.publish_id)?;
    validate_publish_metadata(
        &args.title,
        &args.version,
        &args.summary,
        &args.tags,
        &args.min_spec_tags,
    )?;
    let project = super::read_litdworld_project(&args.project_path)?;
    let thumbnail = read_publish_thumbnail(&args.thumbnail_path)?;
    let state_readback = read_mcp_project_state(&args.state_path)?;
    require_durable_project(&state_readback, &args, &project)?;
    let parameters = publish_parameters(&args, &project, &thumbnail);
    let publish_id = args.publish_id.clone();
    let journal = read_publish_journal(&args.ledger_path, &args.ledger_id)?;
    if let Some(operation) = journal
        .iter()
        .rev()
        .find(|operation| operation.publish_id == publish_id)
    {
        if !publish_parameters_match(&operation.parameters, &parameters) {
            return Err(invalid_mcp_project(
                "publish.retry",
                "publish operation parameters differ from the persisted journal",
            ));
        }
        let mut replay = replay_publish(
            &route,
            &args,
            &project,
            thumbnail,
            state_readback,
            operation,
        )?;
        reconcile_replayed_publish_state(&args, &mut replay)?;
        return Ok(replay);
    }
    let mut state = state_readback.state;
    let parameter_bytes =
        serde_json::to_vec(&idempotency_parameters(&parameters)).map_err(|error| {
            invalid_mcp_project(
                "publish.operation.parameters",
                format!("serialize publish operation parameters: {error}"),
            )
        })?;
    let parameter_fingerprint = sha256_hex(&parameter_bytes);
    let mut resuming_operation = false;
    if let Some(operation) = state
        .publish_operations
        .iter_mut()
        .find(|operation| operation.publish_id == publish_id)
    {
        if operation.parameter_fingerprint != parameter_fingerprint {
            return Err(invalid_mcp_project(
                "publish.retry",
                "publish operation parameters differ from the persisted pre-effect journal",
            ));
        }
        match operation.status.as_str() {
            "pending" => {
                resuming_operation = true;
                tracing::info!(
                    target: "litd_editor::mcp_project_tools::publish",
                    publish_id = %publish_id,
                    operation_id = %args.request_id,
                    phase = %operation.phase,
                    status = "pending",
                    code = "LITD-PUBLISH-OPERATION-RESUME",
                    "resuming durable publish operation"
                );
            }
            "failed" => {
                operation.status = "pending".to_string();
                operation.error = None;
                let phase = operation.phase.clone();
                state.update_count = state.update_count.saturating_add(1);
                write_mcp_project_state(&args.state_path, &state)?;
                tracing::info!(
                    target: "litd_editor::mcp_project_tools::publish",
                    publish_id = %publish_id,
                    operation_id = %args.request_id,
                    phase = %phase,
                    status = "pending",
                    code = "LITD-PUBLISH-OPERATION-RETRY",
                    "retrying failed durable publish operation with the same idempotency key"
                );
                resuming_operation = true;
            }
            "succeeded" => {
                return Err(invalid_mcp_project(
                    "publish.operation",
                    "state says publish succeeded but the completed replay journal was not found",
                ));
            }
            status => {
                return Err(invalid_mcp_project(
                    "publish.operation.status",
                    format!("unknown persisted status {status}"),
                ));
            }
        }
    } else {
        state
            .publish_operations
            .push(PublishLifecycleOperationRecord {
                operation_id: args.request_id.clone(),
                publish_id: publish_id.clone(),
                parameter_fingerprint: parameter_fingerprint.clone(),
                phase: "prepared".to_string(),
                status: "pending".to_string(),
                package_id: None,
                package_sha256: None,
                package_path: None,
                package_bytes: None,
                result: None,
                error: None,
            });
        state.update_count = state.update_count.saturating_add(1);
        write_mcp_project_state(&args.state_path, &state)?;
        tracing::info!(
            target: "litd_editor::mcp_project_tools::publish",
            publish_id = %publish_id,
            operation_id = %args.request_id,
            parameter_fingerprint = %parameter_fingerprint,
            phase = "prepared",
            status = "pending",
            code = "LITD-PUBLISH-OPERATION-PREPARED",
            "durable publish operation prepared before package materialization"
        );
    }
    if Path::new(&args.package_path).exists() && !resuming_operation {
        return Err(mark_publish_lifecycle_failed(
            &args,
            &mut state,
            &publish_id,
            invalid_mcp_project(
                "publish.package_path",
                "immutable package path already exists without a matching publish journal",
            ),
        ));
    }
    let package_record = match package_project(
        &project,
        &args.package_path,
        &args.share_id,
        &args.created_by,
        args.host_port,
        args.max_package_bytes,
    ) {
        Ok(record) => record,
        Err(error) => {
            return Err(mark_publish_lifecycle_failed(
                &args,
                &mut state,
                &publish_id,
                error,
            ));
        }
    };
    if let Err(error) =
        persist_materialized_package(&args, &mut state, &publish_id, &package_record)
    {
        return Err(mark_publish_lifecycle_failed(
            &args,
            &mut state,
            &publish_id,
            error,
        ));
    }
    let publish_record =
        match publish_record(&args, &project, &thumbnail, &package_record, &publish_id) {
            Ok(record) => record,
            Err(error) => {
                return Err(mark_publish_lifecycle_failed(
                    &args,
                    &mut state,
                    &publish_id,
                    error,
                ));
            }
        };
    upsert_by(
        &mut state.packages,
        |existing| existing.package_id == package_record.package_id,
        package_record.clone(),
    );
    upsert_by(
        &mut state.published_games,
        |existing| existing.publish_id == publish_record.publish_id,
        publish_record.clone(),
    );
    if let Some(operation) = state
        .publish_operations
        .iter_mut()
        .find(|operation| operation.publish_id == publish_record.publish_id)
    {
        operation.phase = "state_committed".to_string();
    }
    state.update_count = state.update_count.saturating_add(1);
    let (mut state_readback, _) = match super::write_state_and_ledger(
        &route,
        &args.state_path,
        &args.ledger_path,
        &args.ledger_id,
        &args.request_id,
        &args.requested_by,
        "packaged and published runtime-locked .litdgame to local ecosystem catalog",
        vec![
            publish_record.project_id.clone(),
            publish_record.package_id.clone(),
            publish_record.publish_id.clone(),
        ],
        state.clone(),
    ) {
        Ok(readbacks) => readbacks,
        Err(error) => {
            return Err(mark_publish_lifecycle_failed(
                &args,
                &mut state,
                &publish_record.publish_id,
                error,
            ));
        }
    };
    if let Err(error) = append_publish_operation(
        &args.ledger_path,
        &args.ledger_id,
        journal_record(
            &parameters,
            &publish_record,
            &state_readback,
            None,
            "state_committed",
            false,
        ),
    ) {
        return Err(mark_publish_lifecycle_failed(
            &args,
            &mut state,
            &publish_record.publish_id,
            error,
        ));
    }
    let mut catalog =
        match load_or_create_publish_catalog(&args.catalog_path, "local-litd-ecosystem") {
            Ok(catalog) => catalog,
            Err(error) => {
                return Err(mark_publish_lifecycle_failed(
                    &args,
                    &mut state,
                    &publish_record.publish_id,
                    error,
                ));
            }
        };
    upsert_by(
        &mut catalog.entries,
        |existing| existing.publish_id == publish_record.publish_id,
        publish_record.clone(),
    );
    catalog.entry_count = catalog.entries.len();
    let catalog_readback = match write_publish_catalog(&args.catalog_path, &catalog) {
        Ok(readback) => readback,
        Err(error) => {
            return Err(mark_publish_lifecycle_failed(
                &args,
                &mut state,
                &publish_record.publish_id,
                error,
            ));
        }
    };
    if let Some(operation) = state
        .publish_operations
        .iter_mut()
        .find(|operation| operation.publish_id == publish_record.publish_id)
    {
        operation.phase = "catalog_committed".to_string();
    }
    state.update_count = state.update_count.saturating_add(1);
    state_readback = match write_mcp_project_state(&args.state_path, &state) {
        Ok(readback) => readback,
        Err(error) => {
            return Err(mark_publish_lifecycle_failed(
                &args,
                &mut state,
                &publish_record.publish_id,
                error,
            ));
        }
    };
    let ledger_readback = match append_publish_operation(
        &args.ledger_path,
        &args.ledger_id,
        journal_record(
            &parameters,
            &publish_record,
            &state_readback,
            Some(catalog_readback.sha256.clone()),
            "completed",
            false,
        ),
    ) {
        Ok(readback) => readback,
        Err(error) => {
            return Err(mark_publish_lifecycle_failed(
                &args,
                &mut state,
                &publish_record.publish_id,
                error,
            ));
        }
    };
    let operation = state
        .publish_operations
        .iter_mut()
        .find(|operation| operation.publish_id == publish_record.publish_id)
        .ok_or_else(|| invalid_mcp_project("publish.operation", "pending operation disappeared"))?;
    operation.status = "succeeded".to_string();
    operation.phase = "completed".to_string();
    operation.result = Some(publish_record.clone());
    operation.error = None;
    state.update_count = state.update_count.saturating_add(1);
    let final_state_readback = write_mcp_project_state(&args.state_path, &state)?;
    tracing::info!(
        target: "litd_editor::mcp_project_tools::publish",
        publish_id = %publish_record.publish_id,
        package_id = %publish_record.package_id,
        package_sha256 = %publish_record.package_sha256,
        phase = "completed",
        status = "succeeded",
        code = "LITD-PUBLISH-OPERATION-COMPLETED",
        "durable package-bound publish operation completed"
    );
    Ok(publish_readback(
        &route,
        package_record,
        publish_record,
        false,
        catalog_readback,
        final_state_readback,
        ledger_readback,
    ))
}
