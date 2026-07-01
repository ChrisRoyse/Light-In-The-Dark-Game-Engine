//! Project lifecycle, headless playtest, and package MCP dispatch.

use std::path::Path;

use litd_engine::EngineError;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    history::stable_fingerprint,
    mcp_tools::{McpDomainTool, default_mcp_domain_toolset_manifest},
    play::PlaySession,
    quick_share::{
        LITD_LOCK_IN_POLICY, LITD_RUNTIME_ID, QuickShareBuildRequest, QuickShareEndpoint,
        build_quick_share_package, load_quick_share_package, write_quick_share_package,
    },
};

use self::mcp_project_tools_store::{
    McpProjectStateReadback, McpProjectToolLedgerReadback, McpProjectToolRecord,
    load_or_create_mcp_project_state, read_litdworld_project, write_litdworld_project,
    write_mcp_project_state, write_mcp_project_tool_ledger,
};

#[path = "mcp_project_tools_store.rs"]
pub(crate) mod mcp_project_tools_store;
#[path = "mcp_project_tools_types.rs"]
mod mcp_project_tools_types;
#[path = "mcp_project_tools_validation.rs"]
mod mcp_project_tools_validation;

pub use mcp_project_tools_store::{
    MCP_PROJECT_LEDGER_SCHEMA, MCP_PROJECT_STATE_SCHEMA, McpProjectToolLedger,
    read_mcp_project_state, read_mcp_project_tool_ledger, validate_mcp_project_state,
    validate_mcp_project_tool_ledger,
};
pub use mcp_project_tools_types::{
    HeadlessPlaytestRecord, LitdGamePackageRecord, LitdWorldProject, NewOpenSaveProjectArgs,
    PackageLitdGameArgs, ProjectLifecycleAction, ProjectLifecycleRecord, ReadProjectArgs,
    RunHeadlessPlaytestArgs,
};
use mcp_project_tools_validation::{
    validate_package_record, validate_playtest_ticks, validate_project_metadata,
    validate_request_identity,
};

pub const MCP_LITDWORLD_SCHEMA: &str = "litd.project.litdworld.v1";
pub const NEW_OPEN_SAVE_TOOL: &str = "litd.editor.project.new_open_save";
pub const RUN_HEADLESS_PLAYTEST_TOOL: &str = "litd.editor.play.run_headless_playtest";
pub const PACKAGE_LITDGAME_TOOL: &str = "litd.editor.project.package_litdgame";
pub const READ_PROJECT_TOOL: &str = "litd.editor.project.read_project";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpProjectToolCallReadback {
    pub tool_name: String,
    pub operation_id: String,
    pub source_of_truth: String,
    pub result: Value,
    pub state_readback: McpProjectStateReadback,
    pub ledger_readback: Option<McpProjectToolLedgerReadback>,
}

pub fn call_mcp_project_tool(
    tool_name: &str,
    arguments: Value,
) -> Result<McpProjectToolCallReadback, EngineError> {
    let route = project_route(tool_name)?;
    match tool_name {
        NEW_OPEN_SAVE_TOOL => new_open_save_project(route, arguments),
        RUN_HEADLESS_PLAYTEST_TOOL => run_headless_playtest(route, arguments),
        PACKAGE_LITDGAME_TOOL => package_litdgame(route, arguments),
        READ_PROJECT_TOOL => read_project(route, arguments),
        other => Err(invalid_mcp_project(
            "tool_name",
            format!("{other} is not implemented by #926 core project tools"),
        )),
    }
}

fn new_open_save_project(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpProjectToolCallReadback, EngineError> {
    validate_mutating_route(&route, READ_PROJECT_TOOL)?;
    let args: NewOpenSaveProjectArgs = parse_args(&route.tool_name, arguments)?;
    validate_request_identity(&args.request_id, &args.requested_by)?;
    validate_project_metadata(
        &args.project_id,
        &args.title,
        &args.version,
        &args.tags,
        &args.snapshot_label,
    )?;
    let project_path = Path::new(&args.project_path);
    let project = match args.action {
        ProjectLifecycleAction::Open => read_litdworld_project(project_path)?,
        ProjectLifecycleAction::New | ProjectLifecycleAction::SaveSnapshot => {
            let document = args.document.ok_or_else(|| {
                invalid_mcp_project("project.document", "document is required for new/save")
            })?;
            document.validate()?;
            let project = LitdWorldProject {
                schema: MCP_LITDWORLD_SCHEMA.to_string(),
                issue: 926,
                project_id: args.project_id.clone(),
                title: args.title.clone(),
                version: args.version.clone(),
                tags: args.tags.clone(),
                source_of_truth: "LitD project .litdworld JSON".to_string(),
                snapshot_label: args.snapshot_label.clone(),
                document_fingerprint: stable_fingerprint(&document)?,
                document,
            };
            write_litdworld_project(project_path, &project)?
        }
    };
    let mut state = load_or_create_mcp_project_state(&args.state_path, &args.state_id)?;
    let record = project_record(&project, project_path);
    upsert_by(
        &mut state.projects,
        |existing| existing.project_id == record.project_id,
        record.clone(),
    );
    state.update_count = state.update_count.saturating_add(1);
    write_with_ledger(
        &route,
        &args.state_path,
        &args.ledger_path,
        &args.ledger_id,
        &args.request_id,
        &args.requested_by,
        "saved/opened LitD world project with source-of-truth readback",
        vec![record.project_id.clone()],
        state,
        json!({ "project": record }),
    )
}

fn run_headless_playtest(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpProjectToolCallReadback, EngineError> {
    validate_mutating_route(&route, READ_PROJECT_TOOL)?;
    let args: RunHeadlessPlaytestArgs = parse_args(&route.tool_name, arguments)?;
    validate_request_identity(&args.request_id, &args.requested_by)?;
    validate_playtest_ticks(args.ticks)?;
    let project = read_litdworld_project(&args.project_path)?;
    let session = PlaySession::start(&project.document, args.camera_rig)?;
    let mut sim = session.build.snapshot.restore::<16>()?;
    let report = sim.run_ticks(args.ticks)?;
    let record = HeadlessPlaytestRecord {
        project_id: project.project_id.clone(),
        project_path: args.project_path.clone(),
        camera_rig: args.camera_rig,
        player_id: session.build.camera_pose.player_id.clone(),
        start_tick: report.start_tick,
        final_tick: report.final_tick,
        steps: report.steps,
        bodies_updated: report.bodies_updated,
        initial_state_hash: session.build.snapshot.state_hash,
        final_state_hash: report.state_hash,
        spawned_bodies: session.build.spawned_bodies.len(),
        visible_instance_count: session.build.visible_instance_ids.len(),
        draw_batches: session.build.draw_batches,
        verdict: "passed".to_string(),
    };
    let mut state = load_or_create_mcp_project_state(&args.state_path, &args.state_id)?;
    upsert_by(
        &mut state.playtests,
        |existing| existing.project_id == record.project_id,
        record.clone(),
    );
    state.update_count = state.update_count.saturating_add(1);
    write_with_ledger(
        &route,
        &args.state_path,
        &args.ledger_path,
        &args.ledger_id,
        &args.request_id,
        &args.requested_by,
        "ran deterministic headless playtest and persisted verdict",
        vec![record.project_id.clone()],
        state,
        json!({ "playtest": record }),
    )
}

fn package_litdgame(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpProjectToolCallReadback, EngineError> {
    validate_mutating_route(&route, READ_PROJECT_TOOL)?;
    let args: PackageLitdGameArgs = parse_args(&route.tool_name, arguments)?;
    validate_request_identity(&args.request_id, &args.requested_by)?;
    let project = read_litdworld_project(&args.project_path)?;
    let request = QuickShareBuildRequest::new(
        args.share_id.clone(),
        args.created_by.clone(),
        QuickShareEndpoint::loopback(&args.share_id, args.host_port),
        args.max_package_bytes,
    );
    let package = build_quick_share_package(&project.document, &request)?;
    let writeback = write_quick_share_package(
        Path::new(&args.package_path),
        &package,
        args.max_package_bytes,
    )?;
    let client = load_quick_share_package(
        Path::new(&args.package_path),
        LITD_RUNTIME_ID,
        "mcp.project.package.readback",
    )?;
    let record = LitdGamePackageRecord {
        project_id: project.project_id.clone(),
        package_id: package.package_id.clone(),
        package_path: writeback.package_path.clone(),
        package_sha256: writeback.sha256.clone(),
        package_bytes: writeback.bytes,
        runtime_id: LITD_RUNTIME_ID.to_string(),
        lock_in_policy: LITD_LOCK_IN_POLICY.to_string(),
        host_uri: writeback.host_uri.clone(),
        document_fingerprint: package.document_fingerprint.clone(),
        play_build_fingerprint: package.play_build_fingerprint.clone(),
        world_hash_matches: client.world_hash_matches,
        runtime_lock_verified: client.runtime_lock_verified,
        asset_count: package.asset_count,
    };
    validate_package_record(&record)?;
    let mut state = load_or_create_mcp_project_state(&args.state_path, &args.state_id)?;
    upsert_by(
        &mut state.packages,
        |existing| existing.package_id == record.package_id,
        record.clone(),
    );
    state.update_count = state.update_count.saturating_add(1);
    write_with_ledger(
        &route,
        &args.state_path,
        &args.ledger_path,
        &args.ledger_id,
        &args.request_id,
        &args.requested_by,
        "packaged runtime-locked .litdgame artifact and verified readback",
        vec![record.project_id.clone(), record.package_id.clone()],
        state,
        json!({ "package": record }),
    )
}

fn read_project(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpProjectToolCallReadback, EngineError> {
    if route.mutates_state {
        return Err(invalid_mcp_project(
            "route",
            "read_project cannot mutate state",
        ));
    }
    let args: ReadProjectArgs = parse_args(&route.tool_name, arguments)?;
    let state_readback = read_mcp_project_state(&args.state_path)?;
    Ok(McpProjectToolCallReadback {
        tool_name: route.tool_name,
        operation_id: route.operation_id,
        source_of_truth: "MCP project/playtest/package state JSON".to_string(),
        result: json!({ "state_readback": state_readback }),
        state_readback,
        ledger_readback: None,
    })
}

fn write_with_ledger(
    route: &McpDomainTool,
    state_path: &str,
    ledger_path: &str,
    ledger_id: &str,
    request_id: &str,
    requested_by: &str,
    action_summary: &str,
    affected_ids: Vec<String>,
    state: mcp_project_tools_store::McpProjectState,
    result: Value,
) -> Result<McpProjectToolCallReadback, EngineError> {
    let state_readback = write_mcp_project_state(state_path, &state)?;
    let ledger_record = McpProjectToolRecord {
        request_id: request_id.to_string(),
        requested_by: requested_by.to_string(),
        tool_name: route.tool_name.clone(),
        operation_id: route.operation_id.clone(),
        state_path: state_readback.path.clone(),
        state_sha256: state_readback.sha256.clone(),
        state_bytes: state_readback.bytes,
        action_summary: action_summary.to_string(),
        affected_ids,
        project_count: state_readback.project_count,
        playtest_count: state_readback.playtest_count,
        package_count: state_readback.package_count,
    };
    let ledger_readback = write_mcp_project_tool_ledger(ledger_path, ledger_id, ledger_record)?;
    Ok(call_readback(
        route,
        "MCP project state JSON + tool ledger JSON",
        result,
        state_readback,
        Some(ledger_readback),
    ))
}

fn project_record(project: &LitdWorldProject, path: &Path) -> ProjectLifecycleRecord {
    ProjectLifecycleRecord {
        project_id: project.project_id.clone(),
        title: project.title.clone(),
        version: project.version.clone(),
        tags: project.tags.clone(),
        project_path: path.display().to_string(),
        document_fingerprint: project.document_fingerprint.clone(),
        revision_id: project.document.revision_id.clone(),
        object_count: project.document.objects.len(),
        unit_count: project
            .document
            .objects
            .values()
            .filter(|object| object.kind == "Unit")
            .count(),
        snapshot_label: project.snapshot_label.clone(),
    }
}

fn call_readback(
    route: &McpDomainTool,
    source_of_truth: &str,
    result: Value,
    state_readback: McpProjectStateReadback,
    ledger_readback: Option<McpProjectToolLedgerReadback>,
) -> McpProjectToolCallReadback {
    McpProjectToolCallReadback {
        tool_name: route.tool_name.clone(),
        operation_id: route.operation_id.clone(),
        source_of_truth: source_of_truth.to_string(),
        result,
        state_readback,
        ledger_readback,
    }
}

fn project_route(tool_name: &str) -> Result<McpDomainTool, EngineError> {
    let manifest = default_mcp_domain_toolset_manifest()?;
    let domain = manifest
        .domains
        .into_iter()
        .find(|domain| domain.domain_id == "project_playtest")
        .ok_or_else(|| invalid_mcp_project("domain", "missing project_playtest domain"))?;
    domain
        .tools
        .into_iter()
        .find(|tool| tool.tool_name == tool_name)
        .ok_or_else(|| {
            invalid_mcp_project(
                "tool_name",
                format!("{tool_name} is not registered in project_playtest"),
            )
        })
}

fn validate_mutating_route(
    route: &McpDomainTool,
    readback_tool_name: &str,
) -> Result<(), EngineError> {
    if !route.mutates_state
        || !route.requires_lowering
        || !route.requires_ward
        || !route.records_ledger
        || route.fsv_readback_tool_name != readback_tool_name
    {
        return Err(invalid_mcp_project(
            "route",
            format!("{} is not a guarded project route", route.tool_name),
        ));
    }
    Ok(())
}

fn parse_args<T: DeserializeOwned>(tool_name: &str, arguments: Value) -> Result<T, EngineError> {
    serde_json::from_value(arguments).map_err(|error| invalid_mcp_project(tool_name, error))
}

fn upsert_by<T, F>(values: &mut Vec<T>, mut predicate: F, value: T)
where
    F: FnMut(&T) -> bool,
{
    if let Some(existing) = values.iter_mut().find(|existing| predicate(existing)) {
        *existing = value;
    } else {
        values.push(value);
    }
}

pub(super) fn invalid_mcp_project(
    field: impl Into<String>,
    reason: impl std::fmt::Display,
) -> EngineError {
    let field = format!("editor.mcp_project_tools.{}", field.into());
    tracing::error!(
        target: "litd_editor::mcp_project_tools",
        field,
        reason = %reason,
        "invalid project/playtest MCP tool call"
    );
    EngineError::UiRenderInvalidConfig {
        field,
        reason: reason.to_string(),
    }
}

#[cfg(test)]
#[path = "mcp_project_tools_tests.rs"]
mod tests;
