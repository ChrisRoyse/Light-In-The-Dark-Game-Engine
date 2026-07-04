use std::collections::BTreeSet;

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};

use crate::{
    history::{EditorDocument, stable_fingerprint},
    play::{PlayCameraRig, PlaySession, PlaySessionState},
};

#[path = "human_loop_store.rs"]
mod human_loop_store;

pub use human_loop_store::{
    HumanLoopAsterReadback, parse_human_loop_ledger, read_human_loop_ledger,
    write_human_loop_ledger,
};

pub const HUMAN_LOOP_SCHEMA: &str = "litd.human_loop.playtest_ledger.v1";
pub const HUMAN_LOOP_GUI_ROUTE: &str = "egui://editor.project/human_playtest";
pub const HUMAN_LOOP_LAUNCH_TOOL: &str = "litd.editor.play.launch_human_playtest";
pub const HUMAN_LOOP_FEEDBACK_TOOL: &str = "litd.editor.play.capture_human_feedback";
pub const HUMAN_LOOP_READBACK_TOOL: &str = "litd.editor.play.read_human_loop";
const HUMAN_LOOP_ACCESS_DENIED: &str = "LITD-HUMAN-LOOP-ACCESS-DENIED";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanLoopEntryPoint {
    Gui,
    McpTool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanLoopActorKind {
    Human,
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanLoopAction {
    Configured,
    Launched,
    FeedbackCaptured,
    AgentVerdictRecorded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanLoopSessionState {
    Configured,
    Running,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanLoopPermission {
    pub actor_id: String,
    pub actor_kind: HumanLoopActorKind,
    pub can_launch: bool,
    pub can_submit_feedback: bool,
    pub can_record_agent_verdict: bool,
    pub can_inspect: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanLoopSessionConfig {
    pub session_id: String,
    pub project_id: String,
    pub owner_actor_id: String,
    pub correlation_id: String,
    pub traceparent: String,
    pub max_human_feedback: usize,
    pub allow_concurrent_agent_verdicts: bool,
    pub gui_route: String,
    pub mcp_launch_tool_name: String,
    pub mcp_feedback_tool_name: String,
    pub readback_tool_name: String,
    pub permissions: Vec<HumanLoopPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanLoopLaunchRequest {
    pub ledger_id: String,
    pub entry_point: HumanLoopEntryPoint,
    pub actor_id: String,
    pub config: HumanLoopSessionConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanLoopPlaySnapshot {
    pub play_session_state: PlaySessionState,
    pub play_session_fingerprint: String,
    pub play_build_fingerprint: String,
    pub calyx_document_id: String,
    pub source_revision_id: String,
    pub source_fingerprint: String,
    pub generation: u64,
    pub camera_rig: PlayCameraRig,
    pub camera_player_id: String,
    pub spawned_bodies: usize,
    pub visible_instances: usize,
    pub draw_batches: usize,
    pub sim_seed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanLoopFeedback {
    pub feedback_id: String,
    pub session_id: String,
    pub actor_id: String,
    pub summary: String,
    pub severity: String,
    pub referenced_object_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanLoopAgentVerdict {
    pub verdict_id: String,
    pub session_id: String,
    pub actor_id: String,
    pub verdict: String,
    pub confidence_basis: String,
    pub artifact_refs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanLoopEvent {
    pub event_id: String,
    pub sequence: usize,
    pub action: HumanLoopAction,
    pub entry_point: HumanLoopEntryPoint,
    pub actor_id: String,
    pub code: String,
    pub details: String,
    pub play_snapshot: Option<HumanLoopPlaySnapshot>,
    pub feedback: Option<HumanLoopFeedback>,
    pub agent_verdict: Option<HumanLoopAgentVerdict>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanLoopReadback {
    pub schema: String,
    pub session_id: String,
    pub project_id: String,
    pub owner_actor_id: String,
    pub state: HumanLoopSessionState,
    pub correlation_id: String,
    pub traceparent: String,
    pub document_id: String,
    pub source_revision_id: String,
    pub source_fingerprint: String,
    pub play_session_fingerprint: String,
    pub play_build_fingerprint: String,
    pub camera_rig: PlayCameraRig,
    pub spawned_bodies: usize,
    pub visible_instances: usize,
    pub draw_batches: usize,
    pub human_feedback_count: usize,
    pub agent_verdict_count: usize,
    pub participant_count: usize,
    pub permission_fingerprint: String,
    pub last_entry_point: HumanLoopEntryPoint,
    pub readback_tool_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanLoopLedger {
    pub schema: String,
    pub ledger_id: String,
    pub config: HumanLoopSessionConfig,
    pub event_count: usize,
    pub events: Vec<HumanLoopEvent>,
    pub readback: HumanLoopReadback,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanLoopParityReport {
    pub schema: String,
    pub gui_session_id: String,
    pub tool_session_id: String,
    pub parity: bool,
    pub matching_fields: Vec<String>,
    pub mismatched_fields: Vec<String>,
}

impl HumanLoopSessionConfig {
    pub fn new(
        session_id: impl Into<String>,
        project_id: impl Into<String>,
        owner_actor_id: impl Into<String>,
        correlation_id: impl Into<String>,
        traceparent: impl Into<String>,
        permissions: Vec<HumanLoopPermission>,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            project_id: project_id.into(),
            owner_actor_id: owner_actor_id.into(),
            correlation_id: correlation_id.into(),
            traceparent: traceparent.into(),
            max_human_feedback: 32,
            allow_concurrent_agent_verdicts: true,
            gui_route: HUMAN_LOOP_GUI_ROUTE.to_string(),
            mcp_launch_tool_name: HUMAN_LOOP_LAUNCH_TOOL.to_string(),
            mcp_feedback_tool_name: HUMAN_LOOP_FEEDBACK_TOOL.to_string(),
            readback_tool_name: HUMAN_LOOP_READBACK_TOOL.to_string(),
            permissions,
        }
    }
}

pub fn launch_human_loop_playtest(
    document: &EditorDocument,
    camera_rig: PlayCameraRig,
    request: HumanLoopLaunchRequest,
) -> Result<HumanLoopLedger, EngineError> {
    validate_launch_request(&request)?;
    require_permission(
        &request.config,
        &request.actor_id,
        HumanLoopAction::Launched,
    )?;
    let session = PlaySession::start(document, camera_rig)?;
    let snapshot = play_snapshot(&session)?;
    let config_event = HumanLoopEvent {
        event_id: event_id(&request.config.session_id, 1, HumanLoopAction::Configured),
        sequence: 1,
        action: HumanLoopAction::Configured,
        entry_point: request.entry_point,
        actor_id: request.actor_id.clone(),
        code: code_for_action(HumanLoopAction::Configured).to_string(),
        details: "human playtest session configured through shared GUI/MCP capability".to_string(),
        play_snapshot: None,
        feedback: None,
        agent_verdict: None,
    };
    let launch_event = HumanLoopEvent {
        event_id: event_id(&request.config.session_id, 2, HumanLoopAction::Launched),
        sequence: 2,
        action: HumanLoopAction::Launched,
        entry_point: request.entry_point,
        actor_id: request.actor_id.clone(),
        code: code_for_action(HumanLoopAction::Launched).to_string(),
        details: format!(
            "play session launched from {:?} with {} spawned bodies",
            request.entry_point, snapshot.spawned_bodies
        ),
        play_snapshot: Some(snapshot),
        feedback: None,
        agent_verdict: None,
    };
    let ledger = build_ledger(
        request.ledger_id,
        request.config,
        vec![config_event, launch_event],
    )?;
    tracing::info!(
        session_id = %ledger.config.session_id,
        ledger_id = %ledger.ledger_id,
        actor_id = %request.actor_id,
        entry_point = ?request.entry_point,
        code = code_for_action(HumanLoopAction::Launched),
        "human-loop playtest launched"
    );
    Ok(ledger)
}

pub fn capture_human_feedback(
    ledger: &HumanLoopLedger,
    feedback: HumanLoopFeedback,
    entry_point: HumanLoopEntryPoint,
) -> Result<HumanLoopLedger, EngineError> {
    validate_human_loop_ledger(ledger)?;
    validate_feedback(&feedback)?;
    if feedback.session_id != ledger.config.session_id {
        return invalid_human_loop(
            "feedback.session_id",
            "feedback session id must match the active human-loop session",
        );
    }
    require_permission(
        &ledger.config,
        &feedback.actor_id,
        HumanLoopAction::FeedbackCaptured,
    )?;
    if ledger.readback.human_feedback_count >= ledger.config.max_human_feedback {
        tracing::error!(
            session_id = %ledger.config.session_id,
            actor_id = %feedback.actor_id,
            limit = ledger.config.max_human_feedback,
            code = "LITD-HUMAN-LOOP-FEEDBACK-LIMIT",
            "human-loop feedback rejected by configured limit"
        );
        return invalid_human_loop(
            "feedback.limit",
            format!(
                "human feedback count {} reached configured limit {}",
                ledger.readback.human_feedback_count, ledger.config.max_human_feedback
            ),
        );
    }
    let next_sequence = ledger.events.len() + 1;
    let event = HumanLoopEvent {
        event_id: event_id(
            &ledger.config.session_id,
            next_sequence,
            HumanLoopAction::FeedbackCaptured,
        ),
        sequence: next_sequence,
        action: HumanLoopAction::FeedbackCaptured,
        entry_point,
        actor_id: feedback.actor_id.clone(),
        code: code_for_action(HumanLoopAction::FeedbackCaptured).to_string(),
        details: format!("captured human feedback {}", feedback.feedback_id),
        play_snapshot: None,
        feedback: Some(feedback),
        agent_verdict: None,
    };
    let mut events = ledger.events.clone();
    events.push(event);
    let next = build_ledger(ledger.ledger_id.clone(), ledger.config.clone(), events)?;
    tracing::info!(
        session_id = %next.config.session_id,
        ledger_id = %next.ledger_id,
        feedback_count = next.readback.human_feedback_count,
        code = code_for_action(HumanLoopAction::FeedbackCaptured),
        "human-loop feedback captured"
    );
    Ok(next)
}

pub fn record_agent_verdict(
    ledger: &HumanLoopLedger,
    verdict: HumanLoopAgentVerdict,
    entry_point: HumanLoopEntryPoint,
) -> Result<HumanLoopLedger, EngineError> {
    validate_human_loop_ledger(ledger)?;
    validate_agent_verdict(&verdict)?;
    if verdict.session_id != ledger.config.session_id {
        return invalid_human_loop(
            "verdict.session_id",
            "agent verdict session id must match the active human-loop session",
        );
    }
    require_permission(
        &ledger.config,
        &verdict.actor_id,
        HumanLoopAction::AgentVerdictRecorded,
    )?;
    if !ledger.config.allow_concurrent_agent_verdicts && ledger.readback.human_feedback_count > 0 {
        tracing::error!(
            session_id = %ledger.config.session_id,
            actor_id = %verdict.actor_id,
            code = "LITD-HUMAN-LOOP-CONCURRENCY-DENIED",
            "human-loop agent verdict rejected by concurrency policy"
        );
        return invalid_human_loop(
            "verdict.concurrency",
            "agent verdicts are disabled after human feedback by this session policy",
        );
    }
    let next_sequence = ledger.events.len() + 1;
    let event = HumanLoopEvent {
        event_id: event_id(
            &ledger.config.session_id,
            next_sequence,
            HumanLoopAction::AgentVerdictRecorded,
        ),
        sequence: next_sequence,
        action: HumanLoopAction::AgentVerdictRecorded,
        entry_point,
        actor_id: verdict.actor_id.clone(),
        code: code_for_action(HumanLoopAction::AgentVerdictRecorded).to_string(),
        details: format!("recorded agent verdict {}", verdict.verdict_id),
        play_snapshot: None,
        feedback: None,
        agent_verdict: Some(verdict),
    };
    let mut events = ledger.events.clone();
    events.push(event);
    let next = build_ledger(ledger.ledger_id.clone(), ledger.config.clone(), events)?;
    tracing::info!(
        session_id = %next.config.session_id,
        ledger_id = %next.ledger_id,
        agent_verdict_count = next.readback.agent_verdict_count,
        code = code_for_action(HumanLoopAction::AgentVerdictRecorded),
        "human-loop agent verdict recorded"
    );
    Ok(next)
}

pub fn readback_human_loop_session(
    ledger: &HumanLoopLedger,
) -> Result<HumanLoopReadback, EngineError> {
    validate_human_loop_ledger(ledger)?;
    Ok(ledger.readback.clone())
}

pub fn compare_human_loop_gui_tool_parity(
    gui: &HumanLoopReadback,
    tool: &HumanLoopReadback,
) -> Result<HumanLoopParityReport, EngineError> {
    validate_readback(gui)?;
    validate_readback(tool)?;
    let checks = [
        ("schema", gui.schema == tool.schema),
        ("project_id", gui.project_id == tool.project_id),
        ("document_id", gui.document_id == tool.document_id),
        (
            "source_revision_id",
            gui.source_revision_id == tool.source_revision_id,
        ),
        (
            "source_fingerprint",
            gui.source_fingerprint == tool.source_fingerprint,
        ),
        (
            "play_build_fingerprint",
            gui.play_build_fingerprint == tool.play_build_fingerprint,
        ),
        ("camera_rig", gui.camera_rig == tool.camera_rig),
        ("spawned_bodies", gui.spawned_bodies == tool.spawned_bodies),
        (
            "visible_instances",
            gui.visible_instances == tool.visible_instances,
        ),
        ("draw_batches", gui.draw_batches == tool.draw_batches),
        (
            "permission_fingerprint",
            gui.permission_fingerprint == tool.permission_fingerprint,
        ),
        (
            "readback_tool_name",
            gui.readback_tool_name == tool.readback_tool_name,
        ),
    ];
    let mut matching_fields = Vec::new();
    let mut mismatched_fields = Vec::new();
    for (field, ok) in checks {
        if ok {
            matching_fields.push(field.to_string());
        } else {
            mismatched_fields.push(field.to_string());
        }
    }
    let report = HumanLoopParityReport {
        schema: HUMAN_LOOP_SCHEMA.to_string(),
        gui_session_id: gui.session_id.clone(),
        tool_session_id: tool.session_id.clone(),
        parity: mismatched_fields.is_empty(),
        matching_fields,
        mismatched_fields,
    };
    if !report.parity {
        tracing::error!(
            gui_session_id = %report.gui_session_id,
            tool_session_id = %report.tool_session_id,
            mismatched_fields = %report.mismatched_fields.join("|"),
            code = "LITD-HUMAN-LOOP-PARITY-MISMATCH",
            "human-loop GUI/MCP parity mismatch"
        );
        return invalid_human_loop(
            "parity",
            format!(
                "GUI and MCP human-loop readbacks diverged: {}",
                report.mismatched_fields.join(",")
            ),
        );
    }
    Ok(report)
}

pub fn validate_human_loop_ledger(ledger: &HumanLoopLedger) -> Result<(), EngineError> {
    validate_config(&ledger.config)?;
    if ledger.schema != HUMAN_LOOP_SCHEMA
        || !crate::row_safe_ledger_id::is_row_safe_ledger_id(&ledger.ledger_id)
        || ledger.event_count != ledger.events.len()
        || ledger.events.len() < 2
    {
        return invalid_human_loop("ledger", "schema, id, and event count must be valid");
    }
    validate_single_line("ledger.ledger_id", &ledger.ledger_id)?;
    let mut seen = BTreeSet::new();
    for (index, event) in ledger.events.iter().enumerate() {
        validate_event(event, &ledger.config)?;
        if !seen.insert(event.event_id.clone()) {
            return invalid_human_loop("ledger.events", "duplicate event id");
        }
        if event.sequence != index + 1 {
            return invalid_human_loop(
                "ledger.events.sequence",
                "event sequence must be contiguous",
            );
        }
    }
    let replayed = replay_readback(&ledger.config, &ledger.events)?;
    if replayed != ledger.readback {
        return invalid_human_loop(
            "ledger.readback",
            "stored readback must exactly match replayed event state",
        );
    }
    Ok(())
}

fn build_ledger(
    ledger_id: impl Into<String>,
    config: HumanLoopSessionConfig,
    events: Vec<HumanLoopEvent>,
) -> Result<HumanLoopLedger, EngineError> {
    let readback = replay_readback(&config, &events)?;
    let ledger = HumanLoopLedger {
        schema: HUMAN_LOOP_SCHEMA.to_string(),
        ledger_id: ledger_id.into(),
        event_count: events.len(),
        config,
        events,
        readback,
    };
    validate_human_loop_ledger(&ledger)?;
    Ok(ledger)
}

fn replay_readback(
    config: &HumanLoopSessionConfig,
    events: &[HumanLoopEvent],
) -> Result<HumanLoopReadback, EngineError> {
    validate_config(config)?;
    let mut launch = None::<&HumanLoopPlaySnapshot>;
    let mut feedback_count = 0usize;
    let mut verdict_count = 0usize;
    let mut last_entry_point = HumanLoopEntryPoint::Gui;
    for event in events {
        validate_event(event, config)?;
        last_entry_point = event.entry_point;
        match event.action {
            HumanLoopAction::Configured => {}
            HumanLoopAction::Launched => {
                if launch
                    .replace(event.play_snapshot.as_ref().ok_or_else(|| {
                        human_loop_error("event.launch", "launch snapshot missing")
                    })?)
                    .is_some()
                {
                    return invalid_human_loop(
                        "event.launch",
                        "ledger cannot contain multiple launches",
                    );
                }
            }
            HumanLoopAction::FeedbackCaptured => {
                feedback_count = feedback_count.saturating_add(1);
            }
            HumanLoopAction::AgentVerdictRecorded => {
                verdict_count = verdict_count.saturating_add(1);
            }
        }
    }
    if feedback_count > config.max_human_feedback {
        return invalid_human_loop(
            "readback.feedback_count",
            "human feedback count exceeds configured limit",
        );
    }
    let launch =
        launch.ok_or_else(|| human_loop_error("readback.launch", "missing launch event"))?;
    Ok(HumanLoopReadback {
        schema: HUMAN_LOOP_SCHEMA.to_string(),
        session_id: config.session_id.clone(),
        project_id: config.project_id.clone(),
        owner_actor_id: config.owner_actor_id.clone(),
        state: HumanLoopSessionState::Running,
        correlation_id: config.correlation_id.clone(),
        traceparent: config.traceparent.clone(),
        document_id: launch.calyx_document_id.clone(),
        source_revision_id: launch.source_revision_id.clone(),
        source_fingerprint: launch.source_fingerprint.clone(),
        play_session_fingerprint: launch.play_session_fingerprint.clone(),
        play_build_fingerprint: launch.play_build_fingerprint.clone(),
        camera_rig: launch.camera_rig,
        spawned_bodies: launch.spawned_bodies,
        visible_instances: launch.visible_instances,
        draw_batches: launch.draw_batches,
        human_feedback_count: feedback_count,
        agent_verdict_count: verdict_count,
        participant_count: config.permissions.len(),
        permission_fingerprint: permission_fingerprint(config)?,
        last_entry_point,
        readback_tool_name: config.readback_tool_name.clone(),
    })
}

fn play_snapshot(session: &PlaySession) -> Result<HumanLoopPlaySnapshot, EngineError> {
    Ok(HumanLoopPlaySnapshot {
        play_session_state: session.state,
        play_session_fingerprint: stable_fingerprint(session)?,
        play_build_fingerprint: stable_fingerprint(&session.build)?,
        calyx_document_id: session.build.calyx_document_id.clone(),
        source_revision_id: session.build.source_revision_id.clone(),
        source_fingerprint: session.build.source_fingerprint.clone(),
        generation: session.generation,
        camera_rig: session.build.camera_rig,
        camera_player_id: session.build.camera_pose.player_id.clone(),
        spawned_bodies: session.build.spawned_bodies.len(),
        visible_instances: session.build.visible_instance_ids.len(),
        draw_batches: session.build.draw_batches,
        sim_seed: session.build.sim_seed,
    })
}

fn validate_launch_request(request: &HumanLoopLaunchRequest) -> Result<(), EngineError> {
    validate_single_line("request.ledger_id", &request.ledger_id)?;
    validate_single_line("request.actor_id", &request.actor_id)?;
    validate_config(&request.config)
}

fn validate_config(config: &HumanLoopSessionConfig) -> Result<(), EngineError> {
    validate_single_line("config.session_id", &config.session_id)?;
    validate_single_line("config.project_id", &config.project_id)?;
    validate_single_line("config.owner_actor_id", &config.owner_actor_id)?;
    validate_single_line("config.correlation_id", &config.correlation_id)?;
    validate_traceparent(&config.traceparent)?;
    if config.max_human_feedback == 0 {
        return invalid_human_loop("config.max_human_feedback", "limit must be non-zero");
    }
    if config.gui_route != HUMAN_LOOP_GUI_ROUTE
        || config.mcp_launch_tool_name != HUMAN_LOOP_LAUNCH_TOOL
        || config.mcp_feedback_tool_name != HUMAN_LOOP_FEEDBACK_TOOL
        || config.readback_tool_name != HUMAN_LOOP_READBACK_TOOL
    {
        return invalid_human_loop(
            "config.routes",
            "human-loop GUI route and MCP tool names must match the shared capability surface",
        );
    }
    if config.permissions.is_empty() {
        return invalid_human_loop("config.permissions", "at least one permission is required");
    }
    let mut seen = BTreeSet::new();
    let mut owner_seen = false;
    let mut inspect_seen = false;
    for permission in &config.permissions {
        validate_permission(permission)?;
        if !seen.insert(permission.actor_id.clone()) {
            return invalid_human_loop("config.permissions", "duplicate actor permission");
        }
        owner_seen |= permission.actor_id == config.owner_actor_id;
        inspect_seen |= permission.can_inspect;
    }
    if !owner_seen {
        return invalid_human_loop(
            "config.owner_actor_id",
            "owner actor must have an explicit permission row",
        );
    }
    if !inspect_seen {
        return invalid_human_loop(
            "config.permissions.inspect",
            "at least one actor must be allowed to inspect readback",
        );
    }
    Ok(())
}

fn validate_permission(permission: &HumanLoopPermission) -> Result<(), EngineError> {
    validate_single_line("permission.actor_id", &permission.actor_id)?;
    if permission.actor_kind == HumanLoopActorKind::Human && permission.can_record_agent_verdict {
        return invalid_human_loop(
            "permission.actor_kind",
            "human actors cannot record agent verdicts",
        );
    }
    if permission.actor_kind == HumanLoopActorKind::Agent && permission.can_submit_feedback {
        return invalid_human_loop(
            "permission.actor_kind",
            "agent actors cannot submit human feedback",
        );
    }
    Ok(())
}

fn validate_event(
    event: &HumanLoopEvent,
    config: &HumanLoopSessionConfig,
) -> Result<(), EngineError> {
    validate_single_line("event.event_id", &event.event_id)?;
    validate_single_line("event.actor_id", &event.actor_id)?;
    validate_single_line("event.code", &event.code)?;
    validate_single_line("event.details", &event.details)?;
    if event.sequence == 0 {
        return invalid_human_loop("event.sequence", "sequence must be non-zero");
    }
    if event.code != code_for_action(event.action) {
        return invalid_human_loop("event.code", "event code must match action");
    }
    require_known_actor(config, &event.actor_id)?;
    match event.action {
        HumanLoopAction::Configured => {
            if event.play_snapshot.is_some()
                || event.feedback.is_some()
                || event.agent_verdict.is_some()
            {
                return invalid_human_loop(
                    "event.configured",
                    "configured events cannot carry payloads",
                );
            }
        }
        HumanLoopAction::Launched => {
            let snapshot = event.play_snapshot.as_ref().ok_or_else(|| {
                human_loop_error("event.launched", "launch event requires snapshot")
            })?;
            validate_play_snapshot(snapshot)?;
            if event.feedback.is_some() || event.agent_verdict.is_some() {
                return invalid_human_loop("event.launched", "launch event payload is invalid");
            }
        }
        HumanLoopAction::FeedbackCaptured => {
            let feedback = event.feedback.as_ref().ok_or_else(|| {
                human_loop_error("event.feedback", "feedback event requires feedback payload")
            })?;
            validate_feedback(feedback)?;
            if feedback.actor_id != event.actor_id || feedback.session_id != config.session_id {
                return invalid_human_loop("event.feedback", "feedback actor/session mismatch");
            }
            if event.play_snapshot.is_some() || event.agent_verdict.is_some() {
                return invalid_human_loop("event.feedback", "feedback event payload is invalid");
            }
        }
        HumanLoopAction::AgentVerdictRecorded => {
            let verdict = event.agent_verdict.as_ref().ok_or_else(|| {
                human_loop_error(
                    "event.agent_verdict",
                    "verdict event requires verdict payload",
                )
            })?;
            validate_agent_verdict(verdict)?;
            if verdict.actor_id != event.actor_id || verdict.session_id != config.session_id {
                return invalid_human_loop("event.agent_verdict", "verdict actor/session mismatch");
            }
            if event.play_snapshot.is_some() || event.feedback.is_some() {
                return invalid_human_loop(
                    "event.agent_verdict",
                    "verdict event payload is invalid",
                );
            }
        }
    }
    Ok(())
}

fn validate_play_snapshot(snapshot: &HumanLoopPlaySnapshot) -> Result<(), EngineError> {
    validate_single_line("play.calyx_document_id", &snapshot.calyx_document_id)?;
    validate_single_line("play.source_revision_id", &snapshot.source_revision_id)?;
    validate_single_line("play.source_fingerprint", &snapshot.source_fingerprint)?;
    validate_single_line(
        "play.session_fingerprint",
        &snapshot.play_session_fingerprint,
    )?;
    validate_single_line("play.build_fingerprint", &snapshot.play_build_fingerprint)?;
    validate_single_line("play.camera_player_id", &snapshot.camera_player_id)?;
    if snapshot.play_session_state != PlaySessionState::Running
        || snapshot.spawned_bodies == 0
        || snapshot.visible_instances == 0
        || snapshot.draw_batches == 0
    {
        return invalid_human_loop(
            "play.snapshot",
            "launched human-loop play snapshot must be running and renderable",
        );
    }
    Ok(())
}

fn validate_feedback(feedback: &HumanLoopFeedback) -> Result<(), EngineError> {
    validate_single_line("feedback.feedback_id", &feedback.feedback_id)?;
    validate_single_line("feedback.session_id", &feedback.session_id)?;
    validate_single_line("feedback.actor_id", &feedback.actor_id)?;
    validate_single_line("feedback.summary", &feedback.summary)?;
    validate_single_line("feedback.severity", &feedback.severity)?;
    validate_string_list(
        "feedback.referenced_object_ids",
        &feedback.referenced_object_ids,
    )?;
    Ok(())
}

fn validate_agent_verdict(verdict: &HumanLoopAgentVerdict) -> Result<(), EngineError> {
    validate_single_line("verdict.verdict_id", &verdict.verdict_id)?;
    validate_single_line("verdict.session_id", &verdict.session_id)?;
    validate_single_line("verdict.actor_id", &verdict.actor_id)?;
    validate_single_line("verdict.verdict", &verdict.verdict)?;
    validate_single_line("verdict.confidence_basis", &verdict.confidence_basis)?;
    validate_string_list("verdict.artifact_refs", &verdict.artifact_refs)?;
    if verdict.artifact_refs.is_empty() {
        return invalid_human_loop(
            "verdict.artifact_refs",
            "agent verdict requires evidence refs",
        );
    }
    Ok(())
}

fn validate_readback(readback: &HumanLoopReadback) -> Result<(), EngineError> {
    if readback.schema != HUMAN_LOOP_SCHEMA
        || readback.session_id.trim().is_empty()
        || readback.project_id.trim().is_empty()
        || readback.owner_actor_id.trim().is_empty()
        || readback.readback_tool_name != HUMAN_LOOP_READBACK_TOOL
    {
        return invalid_human_loop("readback", "readback identity fields are invalid");
    }
    validate_traceparent(&readback.traceparent)?;
    Ok(())
}

fn require_permission(
    config: &HumanLoopSessionConfig,
    actor_id: &str,
    action: HumanLoopAction,
) -> Result<(), EngineError> {
    let permission = require_known_actor(config, actor_id)?;
    let allowed = match action {
        HumanLoopAction::Configured => permission.can_launch,
        HumanLoopAction::Launched => permission.can_launch,
        HumanLoopAction::FeedbackCaptured => {
            permission.actor_kind == HumanLoopActorKind::Human && permission.can_submit_feedback
        }
        HumanLoopAction::AgentVerdictRecorded => {
            permission.actor_kind == HumanLoopActorKind::Agent
                && permission.can_record_agent_verdict
        }
    };
    if !allowed {
        tracing::error!(
            session_id = %config.session_id,
            actor_id,
            action = ?action,
            code = HUMAN_LOOP_ACCESS_DENIED,
            "human-loop action denied by permission policy"
        );
        return invalid_human_loop(
            "permission.denied",
            format!("{actor_id} is not authorized for {action:?}"),
        );
    }
    Ok(())
}

fn require_known_actor<'a>(
    config: &'a HumanLoopSessionConfig,
    actor_id: &str,
) -> Result<&'a HumanLoopPermission, EngineError> {
    config
        .permissions
        .iter()
        .find(|permission| permission.actor_id == actor_id)
        .ok_or_else(|| {
            tracing::error!(
                session_id = %config.session_id,
                actor_id,
                code = HUMAN_LOOP_ACCESS_DENIED,
                "human-loop action denied for unknown actor"
            );
            human_loop_error("permission.actor", format!("unknown actor {actor_id}"))
        })
}

fn permission_fingerprint(config: &HumanLoopSessionConfig) -> Result<String, EngineError> {
    stable_fingerprint(&config.permissions)
}

fn code_for_action(action: HumanLoopAction) -> &'static str {
    match action {
        HumanLoopAction::Configured => "LITD-HUMAN-LOOP-CONFIGURED",
        HumanLoopAction::Launched => "LITD-HUMAN-LOOP-LAUNCHED",
        HumanLoopAction::FeedbackCaptured => "LITD-HUMAN-LOOP-FEEDBACK-CAPTURED",
        HumanLoopAction::AgentVerdictRecorded => "LITD-HUMAN-LOOP-AGENT-VERDICT-RECORDED",
    }
}

fn event_id(session_id: &str, sequence: usize, action: HumanLoopAction) -> String {
    format!(
        "{session_id}.event.{sequence:04}.{}",
        code_for_action(action).to_ascii_lowercase()
    )
}

fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return invalid_human_loop(field, "value must be non-empty and single-line");
    }
    Ok(())
}

fn validate_string_list(field: &str, values: &[String]) -> Result<(), EngineError> {
    let mut seen = BTreeSet::new();
    for value in values {
        validate_single_line(field, value)?;
        if !seen.insert(value.clone()) {
            return invalid_human_loop(field, "list values must be unique");
        }
    }
    Ok(())
}

fn validate_traceparent(value: &str) -> Result<(), EngineError> {
    let parts = value.split('-').collect::<Vec<_>>();
    if parts.len() != 4
        || parts[0] != "00"
        || !is_lower_hex(parts[1], 32)
        || !is_lower_hex(parts[2], 16)
        || !is_lower_hex(parts[3], 2)
        || parts[1].chars().all(|ch| ch == '0')
        || parts[2].chars().all(|ch| ch == '0')
    {
        return invalid_human_loop(
            "traceparent",
            "traceparent must be W3C version 00 with non-zero trace and span ids",
        );
    }
    Ok(())
}

fn is_lower_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn invalid_human_loop<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(human_loop_error(field, reason))
}

fn human_loop_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.human_loop.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "human_loop_tests.rs"]
mod tests;
