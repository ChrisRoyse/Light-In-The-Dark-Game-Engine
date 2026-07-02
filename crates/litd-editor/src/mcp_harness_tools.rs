//! Agent harness MCP tools over deterministic playtest state.

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::mcp_tools::McpDomainTool;

use self::{
    mcp_harness_tools_assertions::build_assertion_verdict,
    mcp_harness_tools_build::{
        build_bot_record, build_oracle_record, build_run_record, build_screenshot_diff_record,
        build_snapshot_branch_record,
    },
    mcp_harness_tools_calyx_signals::{build_calyx_signals_record, validate_calyx_signals_record},
    mcp_harness_tools_helpers::{
        harness_route, output, parse_args, upsert_by, validate_mutating_route,
    },
    mcp_harness_tools_pev_loop::build_pev_loop_transcript,
    mcp_harness_tools_sandbox::run_sandboxes,
    mcp_harness_tools_store::{
        McpHarnessLedgerReadback, McpHarnessState, McpHarnessStateReadback,
        load_or_create_mcp_harness_state, write_mcp_harness_ledger, write_mcp_harness_state,
    },
    mcp_harness_tools_validation::{
        invalid_harness, validate_assert_args, validate_bot_args, validate_calyx_args,
        validate_context, validate_oracle_args, validate_pev_args, validate_read_events_args,
        validate_run_args, validate_screenshot_args, validate_snapshot_args,
    },
};

#[path = "mcp_harness_tools_assertions.rs"]
mod mcp_harness_tools_assertions;
#[path = "mcp_harness_tools_build.rs"]
mod mcp_harness_tools_build;
#[path = "mcp_harness_tools_calyx_signals.rs"]
mod mcp_harness_tools_calyx_signals;
#[path = "mcp_harness_tools_helpers.rs"]
mod mcp_harness_tools_helpers;
#[path = "mcp_harness_tools_pev_loop.rs"]
mod mcp_harness_tools_pev_loop;
#[path = "mcp_harness_tools_run_support.rs"]
mod mcp_harness_tools_run_support;
#[path = "mcp_harness_tools_sandbox.rs"]
mod mcp_harness_tools_sandbox;
#[path = "mcp_harness_tools_store.rs"]
pub(crate) mod mcp_harness_tools_store;
#[path = "mcp_harness_tools_types.rs"]
mod mcp_harness_tools_types;
#[path = "mcp_harness_tools_validation.rs"]
mod mcp_harness_tools_validation;

pub use mcp_harness_tools_pev_loop::validate_harness_pev_transcript;
pub use mcp_harness_tools_sandbox::{
    HarnessSandboxBatchRecord, HarnessSandboxInput, HarnessSandboxResult, HarnessSandboxStatus,
    RunSandboxesHarnessArgs,
};
pub use mcp_harness_tools_store::{
    MCP_HARNESS_LEDGER_SCHEMA, MCP_HARNESS_STATE_SCHEMA, McpHarnessLedger,
    read_mcp_harness_aster_ledger, read_mcp_harness_ledger, read_mcp_harness_state,
    validate_mcp_harness_ledger, validate_mcp_harness_state,
};
pub use mcp_harness_tools_types::*;

pub const RUN_HEADLESS_TOOL: &str = "litd.editor.harness.run_headless";
pub const RUN_SANDBOXES_TOOL: &str = "litd.editor.harness.run_sandboxes";
pub const SNAPSHOT_BRANCH_TOOL: &str = "litd.editor.harness.snapshot_restore_branch";
pub const ASSERT_STATE_TOOL: &str = "litd.editor.harness.assert_state";
pub const READ_EVENTS_TOOL: &str = "litd.editor.harness.read_events";
pub const RUN_ORACLES_TOOL: &str = "litd.editor.harness.run_oracles";
pub const DRIVE_BOT_TOOL: &str = "litd.editor.harness.drive_bot";
pub const SCREENSHOT_DIFF_TOOL: &str = "litd.editor.harness.screenshot_diff";
pub const CALYX_SIGNALS_TOOL: &str = "litd.editor.harness.calyx_signals";
pub const RUN_PEV_TOOL: &str = "litd.editor.harness.run_pev";
pub const READ_HARNESS_TOOL: &str = "litd.editor.harness.read_harness";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpHarnessToolCallReadback {
    pub tool_name: String,
    pub operation_id: String,
    pub source_of_truth: String,
    pub result: Value,
    pub state_readback: Option<McpHarnessStateReadback>,
    pub ledger_readback: Option<McpHarnessLedgerReadback>,
}

pub fn call_mcp_harness_tool(
    tool_name: &str,
    arguments: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    let route = harness_route(tool_name)?;
    match tool_name {
        RUN_HEADLESS_TOOL => run_headless(route, arguments),
        RUN_SANDBOXES_TOOL => run_sandboxes(route, arguments),
        SNAPSHOT_BRANCH_TOOL => snapshot_restore_branch(route, arguments),
        ASSERT_STATE_TOOL => assert_state(route, arguments),
        READ_EVENTS_TOOL => read_events(route, arguments),
        RUN_ORACLES_TOOL => run_oracles(route, arguments),
        DRIVE_BOT_TOOL => drive_bot(route, arguments),
        SCREENSHOT_DIFF_TOOL => screenshot_diff(route, arguments),
        CALYX_SIGNALS_TOOL => calyx_signals(route, arguments),
        RUN_PEV_TOOL => run_pev(route, arguments),
        READ_HARNESS_TOOL => read_harness(route, arguments),
        other => invalid_harness(
            "tool_name",
            format!("{other} is not implemented by #1178 agent harness tools"),
        ),
    }
}

fn run_headless(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    validate_mutating_route(&route)?;
    let args: RunHeadlessHarnessArgs = parse_args(&route.tool_name, arguments)?;
    validate_run_args(&args)?;
    let mut state = load_state(&args.context)?;
    let record = build_run_record(
        &args.run_id,
        &args.project_path,
        args.camera_rig,
        args.ticks,
        args.until_condition.as_ref(),
    )?;
    upsert_by(
        &mut state.runs,
        |run| run.run_id == record.run_id,
        record.clone(),
    );
    finish_mutation(
        route,
        args.context,
        state,
        "ran deterministic headless harness simulation",
        vec![record.run_id.clone()],
        json!({ "run": record }),
    )
}

fn snapshot_restore_branch(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    validate_mutating_route(&route)?;
    let args: SnapshotBranchHarnessArgs = parse_args(&route.tool_name, arguments)?;
    validate_snapshot_args(&args)?;
    let mut state = load_state(&args.context)?;
    let run = find_run(&state, &args.run_id)?.clone();
    let record =
        build_snapshot_branch_record(&run, &args.snapshot_id, &args.branch_id, args.branch_ticks)?;
    upsert_by(
        &mut state.snapshots,
        |item| item.snapshot_id == record.snapshot_id && item.branch_id == record.branch_id,
        record.clone(),
    );
    finish_mutation(
        route,
        args.context,
        state,
        "restored a verified snapshot and ran an isolated branch",
        vec![record.snapshot_id.clone(), record.branch_id.clone()],
        json!({ "snapshot_branch": record }),
    )
}

fn assert_state(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    validate_mutating_route(&route)?;
    let args: AssertHarnessArgs = parse_args(&route.tool_name, arguments)?;
    validate_assert_args(&args)?;
    let mut state = load_state(&args.context)?;
    let run = find_run(&state, &args.run_id)?;
    let verdict = build_assertion_verdict(&args.verdict_id, run, &args.assertions)?;
    upsert_by(
        &mut state.assertions,
        |item| item.verdict_id == verdict.verdict_id,
        verdict.clone(),
    );
    finish_mutation(
        route,
        args.context,
        state,
        "evaluated declarative harness assertions against stored run state",
        vec![verdict.verdict_id.clone()],
        json!({ "assertion_verdict": verdict }),
    )
}

fn read_events(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    let args: ReadHarnessEventsArgs = parse_args(&route.tool_name, arguments)?;
    validate_read_events_args(&args)?;
    let readback = read_mcp_harness_state(&args.state_path)?;
    let after = args.after_event_index.unwrap_or_default() as u64;
    let limit = args.limit.unwrap_or(100);
    let events = readback
        .state
        .events
        .iter()
        .filter(|event| event.event_index > after)
        .take(limit)
        .cloned()
        .collect::<Vec<_>>();
    Ok(output(
        route,
        "MCP agent harness state JSON",
        json!({ "events": events }),
        Some(readback),
        None,
    ))
}

fn run_oracles(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    validate_mutating_route(&route)?;
    let args: RunOraclesHarnessArgs = parse_args(&route.tool_name, arguments)?;
    validate_oracle_args(&args)?;
    let mut state = load_state(&args.context)?;
    let run = find_run(&state, &args.run_id)?;
    let record = build_oracle_record(&args.oracle_run_id, run, &args.oracles)?;
    upsert_by(
        &mut state.oracle_runs,
        |item| item.oracle_run_id == record.oracle_run_id,
        record.clone(),
    );
    finish_mutation(
        route,
        args.context,
        state,
        "ran deterministic harness oracles against stored run state",
        vec![record.oracle_run_id.clone()],
        json!({ "oracle_run": record }),
    )
}

fn drive_bot(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    validate_mutating_route(&route)?;
    let args: DriveBotHarnessArgs = parse_args(&route.tool_name, arguments)?;
    validate_bot_args(&args)?;
    let mut state = load_state(&args.context)?;
    let run = find_run(&state, &args.run_id)?;
    let record = build_bot_record(&args, run)?;
    upsert_by(
        &mut state.bot_runs,
        |item| item.bot_run_id == record.bot_run_id,
        record.clone(),
    );
    finish_mutation(
        route,
        args.context,
        state,
        "drove a restored simulation with a deterministic lowered-agent order",
        vec![record.bot_run_id.clone()],
        json!({ "bot_run": record }),
    )
}

fn screenshot_diff(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    validate_mutating_route(&route)?;
    let args: ScreenshotDiffHarnessArgs = parse_args(&route.tool_name, arguments)?;
    validate_screenshot_args(&args)?;
    let mut state = load_state(&args.context)?;
    let record = build_screenshot_diff_record(&args)?;
    upsert_by(
        &mut state.screenshot_diffs,
        |item| item.diff_id == record.diff_id,
        record.clone(),
    );
    finish_mutation(
        route,
        args.context,
        state,
        "read PNG screenshot bytes and recorded a deterministic byte-diff verdict",
        vec![record.diff_id.clone()],
        json!({ "screenshot_diff": record }),
    )
}

fn calyx_signals(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    validate_mutating_route(&route)?;
    let args: CalyxSignalsHarnessArgs = parse_args(&route.tool_name, arguments)?;
    validate_calyx_args(&args)?;
    let mut state = load_state(&args.context)?;
    let run = args
        .run_id
        .as_deref()
        .map(|run_id| find_run(&state, run_id))
        .transpose()?;
    let record = build_calyx_signals_record(&args.signal_batch_id, run, &args.authored_content)?;
    validate_calyx_signals_record(&record)?;
    upsert_by(
        &mut state.calyx_signals,
        |item| item.signal_batch_id == record.signal_batch_id,
        record.clone(),
    );
    finish_mutation(
        route,
        args.context,
        state,
        "derived Calyx-facing harness signals from persisted run state",
        vec![record.signal_batch_id.clone()],
        json!({ "calyx_signals": record }),
    )
}

fn run_pev(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    validate_mutating_route(&route)?;
    let args: RunPevHarnessArgs = parse_args(&route.tool_name, arguments)?;
    validate_pev_args(&args)?;
    let mut state = load_state(&args.context)?;
    if args.turns.is_some() {
        let outcome = build_pev_loop_transcript(&args, state)?;
        return finish_mutation_with_transcript(
            route,
            args.context,
            outcome.state,
            "orchestrated a multi-turn plan-execute-verify loop transcript",
            vec![outcome.transcript.transcript_id.clone()],
            json!({ "pev_transcript": outcome.transcript }),
            outcome.transcript_turns,
        );
    }
    let run = build_run_record(
        &args.run_id,
        &args.project_path,
        args.camera_rig,
        args.ticks,
        None,
    )?;
    let assertions =
        build_assertion_verdict(&format!("{}-assert", args.pev_id), &run, &args.assertions)?;
    let oracles = build_oracle_record(&format!("{}-oracle", args.pev_id), &run, &args.oracles)?;
    let signals = build_calyx_signals_record(&format!("{}-signals", args.pev_id), Some(&run), &[])?;
    if assertions.failed_count != 0 || oracles.failed_count != 0 || !signals.admitted {
        return invalid_harness(
            "pev.verdict",
            format!(
                "PEV failed before commit: assertions_failed={} oracles_failed={} admitted={}",
                assertions.failed_count, oracles.failed_count, signals.admitted
            ),
        );
    }
    let pev = HarnessPevRunRecord {
        pev_id: args.pev_id.clone(),
        run_id: run.run_id.clone(),
        run_record: run.clone(),
        assertion_verdict: assertions.clone(),
        oracle_verdict: oracles.clone(),
        calyx_signals: signals.clone(),
        verdict: "passed".to_string(),
    };
    let run_key = run.run_id.clone();
    let assertion_key = assertions.verdict_id.clone();
    let oracle_key = oracles.oracle_run_id.clone();
    let signal_key = signals.signal_batch_id.clone();
    upsert_by(&mut state.runs, |item| item.run_id == run_key, run);
    upsert_by(
        &mut state.assertions,
        |item| item.verdict_id == assertion_key,
        assertions,
    );
    upsert_by(
        &mut state.oracle_runs,
        |item| item.oracle_run_id == oracle_key,
        oracles,
    );
    upsert_by(
        &mut state.calyx_signals,
        |item| item.signal_batch_id == signal_key,
        signals,
    );
    upsert_by(
        &mut state.pev_runs,
        |item| item.pev_id == pev.pev_id,
        pev.clone(),
    );
    finish_mutation(
        route,
        args.context,
        state,
        "executed a transactional plan-execute-verify harness loop",
        vec![pev.pev_id.clone(), pev.run_id.clone()],
        json!({ "pev": pev }),
    )
}

fn read_harness(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    let args: ReadHarnessArgs = parse_args(&route.tool_name, arguments)?;
    let readback = read_mcp_harness_state(&args.state_path)?;
    Ok(output(
        route,
        "MCP agent harness state JSON",
        json!({ "state_readback": readback }),
        Some(readback),
        None,
    ))
}

pub(super) fn finish_mutation(
    route: McpDomainTool,
    context: HarnessMutationContext,
    state: McpHarnessState,
    summary: &str,
    affected_ids: Vec<String>,
    result: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    finish_mutation_with_transcript(
        route,
        context,
        state,
        summary,
        affected_ids,
        result,
        Vec::new(),
    )
}

fn finish_mutation_with_transcript(
    route: McpDomainTool,
    context: HarnessMutationContext,
    mut state: McpHarnessState,
    summary: &str,
    affected_ids: Vec<String>,
    result: Value,
    transcript_turns: Vec<HarnessPevTranscriptTurn>,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    validate_context(&context)?;
    state.update_count = state.update_count.saturating_add(1);
    let event = HarnessEventRecord {
        event_index: state.update_count,
        request_id: context.request_id.clone(),
        requested_by: context.requested_by.clone(),
        tool_name: route.tool_name.clone(),
        operation_id: route.operation_id.clone(),
        summary: summary.to_string(),
        affected_ids,
        state_update_count: state.update_count,
    };
    state.events.push(event.clone());
    let state_readback = write_mcp_harness_state(&context.state_path, &state)?;
    let ledger_readback = write_mcp_harness_ledger(
        &context.ledger_path,
        &context.aster_dir,
        context.ledger_id,
        event,
        &state_readback,
        transcript_turns,
    )?;
    Ok(output(
        route,
        "MCP agent harness state JSON + ledger JSON + Aster ledger row",
        result,
        Some(state_readback),
        Some(ledger_readback),
    ))
}

pub(super) fn load_state(context: &HarnessMutationContext) -> Result<McpHarnessState, EngineError> {
    load_or_create_mcp_harness_state(&context.state_path, &context.state_id)
}

pub(super) fn find_run<'a>(
    state: &'a McpHarnessState,
    run_id: &str,
) -> Result<&'a HarnessRunRecord, EngineError> {
    state
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .ok_or_else(|| {
            invalid_harness::<()>("run_id", format!("missing run {run_id}")).unwrap_err()
        })
}

#[cfg(test)]
#[path = "mcp_harness_tools_test_modules.rs"]
mod test_modules;
