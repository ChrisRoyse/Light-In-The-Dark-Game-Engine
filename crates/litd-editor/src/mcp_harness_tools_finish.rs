//! Shared mutation finalization for harness tools.

use litd_engine::EngineError;
use serde_json::Value;

use crate::mcp_tools::McpDomainTool;

use super::{
    HarnessEventRecord, HarnessFeedbackRecord, HarnessMutationContext, HarnessPevTranscriptTurn,
    McpHarnessState, McpHarnessToolCallReadback,
    mcp_harness_tools_helpers::output,
    mcp_harness_tools_store::{write_mcp_harness_ledger, write_mcp_harness_state},
    mcp_harness_tools_validation::validate_context,
};

pub(super) fn finish_mutation(
    route: McpDomainTool,
    context: HarnessMutationContext,
    state: McpHarnessState,
    summary: &str,
    affected_ids: Vec<String>,
    result: Value,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    finish_mutation_with_transcript_and_feedback(
        route,
        context,
        state,
        summary,
        affected_ids,
        result,
        Vec::new(),
        Vec::new(),
    )
}

pub(super) fn finish_mutation_with_feedback(
    route: McpDomainTool,
    context: HarnessMutationContext,
    state: McpHarnessState,
    summary: &str,
    affected_ids: Vec<String>,
    result: Value,
    feedback: Vec<HarnessFeedbackRecord>,
) -> Result<McpHarnessToolCallReadback, EngineError> {
    finish_mutation_with_transcript_and_feedback(
        route,
        context,
        state,
        summary,
        affected_ids,
        result,
        Vec::new(),
        feedback,
    )
}

pub(super) fn finish_mutation_with_transcript_and_feedback(
    route: McpDomainTool,
    context: HarnessMutationContext,
    mut state: McpHarnessState,
    summary: &str,
    affected_ids: Vec<String>,
    result: Value,
    transcript_turns: Vec<HarnessPevTranscriptTurn>,
    feedback: Vec<HarnessFeedbackRecord>,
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
        feedback,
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
