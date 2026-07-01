use litd_engine::EngineError;

use super::{
    AssertHarnessArgs, CalyxSignalsHarnessArgs, DriveBotHarnessArgs, HarnessAssertion,
    HarnessMutationContext, HarnessOracleKind, ReadHarnessEventsArgs, RunHeadlessHarnessArgs,
    RunOraclesHarnessArgs, RunPevHarnessArgs, ScreenshotDiffHarnessArgs, SnapshotBranchHarnessArgs,
};

pub fn validate_context(context: &HarnessMutationContext) -> Result<(), EngineError> {
    validate_token("request_id", &context.request_id)?;
    validate_token("requested_by", &context.requested_by)?;
    validate_token("state_id", &context.state_id)?;
    validate_token("ledger_id", &context.ledger_id)?;
    validate_path_string("state_path", &context.state_path)?;
    validate_path_string("ledger_path", &context.ledger_path)?;
    validate_path_string("aster_dir", &context.aster_dir)
}

pub fn validate_run_args(args: &RunHeadlessHarnessArgs) -> Result<(), EngineError> {
    validate_context(&args.context)?;
    validate_token("run_id", &args.run_id)?;
    validate_path_string("project_path", &args.project_path)?;
    validate_ticks(args.ticks, "ticks")
}

pub fn validate_snapshot_args(args: &SnapshotBranchHarnessArgs) -> Result<(), EngineError> {
    validate_context(&args.context)?;
    validate_token("run_id", &args.run_id)?;
    validate_token("snapshot_id", &args.snapshot_id)?;
    validate_token("branch_id", &args.branch_id)?;
    validate_ticks(args.branch_ticks, "branch_ticks")
}

pub fn validate_assert_args(args: &AssertHarnessArgs) -> Result<(), EngineError> {
    validate_context(&args.context)?;
    validate_token("verdict_id", &args.verdict_id)?;
    validate_token("run_id", &args.run_id)?;
    if args.assertions.is_empty() {
        return invalid_harness("assertions", "at least one assertion is required");
    }
    for assertion in &args.assertions {
        validate_assertion(assertion)?;
    }
    Ok(())
}

pub fn validate_oracle_args(args: &RunOraclesHarnessArgs) -> Result<(), EngineError> {
    validate_context(&args.context)?;
    validate_token("oracle_run_id", &args.oracle_run_id)?;
    validate_token("run_id", &args.run_id)?;
    if args.oracles.is_empty() {
        return invalid_harness("oracles", "at least one oracle is required");
    }
    for oracle in &args.oracles {
        validate_oracle(*oracle)?;
    }
    Ok(())
}

pub fn validate_bot_args(args: &DriveBotHarnessArgs) -> Result<(), EngineError> {
    validate_context(&args.context)?;
    validate_token("bot_run_id", &args.bot_run_id)?;
    validate_token("run_id", &args.run_id)?;
    validate_token("bot_id", &args.bot_id)?;
    validate_ticks(args.ticks, "ticks")?;
    if args.velocity_x_milli == 0 && args.velocity_z_milli == 0 {
        return invalid_harness("bot.velocity", "bot velocity cannot be zero on both axes");
    }
    Ok(())
}

pub fn validate_screenshot_args(args: &ScreenshotDiffHarnessArgs) -> Result<(), EngineError> {
    validate_context(&args.context)?;
    validate_token("diff_id", &args.diff_id)?;
    validate_path_string("baseline_path", &args.baseline_path)?;
    validate_path_string("candidate_path", &args.candidate_path)
}

pub fn validate_calyx_args(args: &CalyxSignalsHarnessArgs) -> Result<(), EngineError> {
    validate_context(&args.context)?;
    validate_token("signal_batch_id", &args.signal_batch_id)?;
    validate_token("run_id", &args.run_id)
}

pub fn validate_pev_args(args: &RunPevHarnessArgs) -> Result<(), EngineError> {
    validate_context(&args.context)?;
    validate_token("pev_id", &args.pev_id)?;
    validate_token("run_id", &args.run_id)?;
    validate_path_string("project_path", &args.project_path)?;
    validate_ticks(args.ticks, "ticks")?;
    if args.assertions.is_empty() || args.oracles.is_empty() {
        return invalid_harness("pev.criteria", "PEV requires assertions and oracles");
    }
    for assertion in &args.assertions {
        validate_assertion(assertion)?;
    }
    for oracle in &args.oracles {
        validate_oracle(*oracle)?;
    }
    Ok(())
}

pub fn validate_read_events_args(args: &ReadHarnessEventsArgs) -> Result<(), EngineError> {
    validate_path_string("state_path", &args.state_path)?;
    if matches!(args.limit, Some(0)) {
        return invalid_harness("events.limit", "limit must be greater than zero");
    }
    Ok(())
}

pub fn validate_token(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return invalid_harness(field, "value must be non-empty and single-line");
    }
    Ok(())
}

pub fn validate_path_string(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\0']) {
        return invalid_harness(field, "path must be non-empty and single-line");
    }
    Ok(())
}

fn validate_ticks(ticks: u64, field: &str) -> Result<(), EngineError> {
    if ticks > 1_000_000 {
        return invalid_harness(field, "tick count exceeds the harness safety limit");
    }
    Ok(())
}

fn validate_assertion(assertion: &HarnessAssertion) -> Result<(), EngineError> {
    validate_token("assertion.assertion_id", &assertion.assertion_id)?;
    match assertion.kind {
        super::HarnessAssertionKind::FinalTickEquals
        | super::HarnessAssertionKind::FinalHashEquals
        | super::HarnessAssertionKind::SpawnedBodiesEquals => {
            if assertion.expected_u64.is_none() {
                return invalid_harness("assertion.expected_u64", "expected_u64 is required");
            }
        }
        super::HarnessAssertionKind::BodiesUpdatedAtLeast => {
            if assertion.min_u64.is_none() {
                return invalid_harness("assertion.min_u64", "min_u64 is required");
            }
        }
        super::HarnessAssertionKind::VerdictEquals => {
            if assertion
                .expected_string
                .as_deref()
                .unwrap_or("")
                .trim()
                .is_empty()
            {
                return invalid_harness("assertion.expected_string", "expected_string is required");
            }
        }
    }
    Ok(())
}

fn validate_oracle(oracle: HarnessOracleKind) -> Result<(), EngineError> {
    match oracle {
        HarnessOracleKind::DeterministicReplay
        | HarnessOracleKind::PresentationNonEmpty
        | HarnessOracleKind::NoErrorVerdict => Ok(()),
    }
}

pub fn invalid_harness<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    let field = format!("editor.mcp_harness_tools.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        target: "litd_editor::mcp_harness_tools",
        field = %field,
        reason = %reason,
        "invalid agent harness MCP tool call"
    );
    Err(EngineError::UiRenderInvalidConfig { field, reason })
}
