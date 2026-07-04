use std::collections::BTreeSet;

use litd_engine::{
    EngineError,
    sim_order::SimOrder,
    sim_replay::{SIM_REPLAY_SCHEMA_VERSION, SimReplayOutcome, SimReplayRecord},
};
use serde::{Deserialize, Serialize};

use crate::{
    history::{EditorDocument, stable_fingerprint},
    play::{PlayCameraRig, PlaySession},
};

#[path = "play_session_capture_store.rs"]
mod play_session_capture_store;

pub use play_session_capture_store::{
    PlaySessionCaptureAsterReadback, parse_play_session_capture_ledger,
    read_play_session_capture_ledger, write_play_session_capture_ledger,
};

pub const PLAY_SESSION_CAPTURE_SCHEMA: &str = "litd.play_session.capture.v1";
pub const PLAY_SESSION_CAPTURE_LEDGER_SCHEMA: &str = "litd.play_session.capture_ledger.v1";
pub const PLAY_SESSION_CAPTURE_GUI_ROUTE: &str = "egui://editor.project/session_capture";
pub const PLAY_SESSION_CAPTURE_TOOL: &str = "litd.editor.play.capture_session";
pub const PLAY_SESSION_RESTART_TOOL: &str = "litd.editor.play.restart_again";
pub const PLAY_SESSION_VARIANT_TOOL: &str = "litd.editor.play.toggle_ab_variant";
pub const PLAY_SESSION_CAPTURE_READBACK_TOOL: &str = "litd.editor.play.read_session_capture";
pub const PLAY_SESSION_LOWERING_BOUNDARY: &str = "litd.sim_order.lowering_v1";
pub const PLAY_SESSION_RESTART_COMMAND: &str = "again";
pub const MAX_CAPTURE_BODIES: usize = 16;
pub const MAX_CAPTURE_ORDERS: usize = 32;
pub const MAX_CAPTURE_TICKS: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaySessionCaptureAction {
    Captured,
    RestartedAgain,
    VariantToggled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaySessionVariantInput {
    pub variant_id: String,
    pub label: String,
    pub document: EditorDocument,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaySessionCaptureRequest {
    pub ledger_id: String,
    pub session_id: String,
    pub actor_id: String,
    pub active_variant_id: String,
    pub camera_rig: PlayCameraRig,
    pub restart_command: String,
    pub run_ticks: u64,
    pub checkpoint_tick: u64,
    pub orders: Vec<SimOrder>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaySessionVariantSnapshot {
    pub variant_id: String,
    pub label: String,
    pub document_fingerprint: String,
    pub play_build_fingerprint: String,
    pub initial_state_hash: u64,
    pub source_revision_id: String,
    pub spawned_bodies: usize,
    pub visible_instances: usize,
    pub draw_batches: usize,
    pub document: EditorDocument,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaySessionReplayProof {
    pub replay_schema_version: u32,
    pub lowering_boundary: String,
    pub record_fingerprint: String,
    pub initial_hash: u64,
    pub expected_final_hash: u64,
    pub replayed_final_hash: u64,
    pub final_tick: u64,
    pub steps: u64,
    pub orders_applied: u64,
    pub deterministic_match: bool,
    pub record: SimReplayRecord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaySessionCheckpoint {
    pub checkpoint_id: String,
    pub checkpoint_tick: u64,
    pub checkpoint_hash: u64,
    pub remaining_ticks: u64,
    pub remaining_order_count: usize,
    pub restart_record_fingerprint: String,
    pub restart_record: SimReplayRecord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaySessionRestartReadback {
    pub command: String,
    pub checkpoint_id: String,
    pub checkpoint_tick: u64,
    pub restart_final_hash: u64,
    pub full_replay_final_hash: u64,
    pub final_tick: u64,
    pub orders_applied: u64,
    pub matches_full_replay: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaySessionCaptureEvent {
    pub event_id: String,
    pub sequence: usize,
    pub action: PlaySessionCaptureAction,
    pub actor_id: String,
    pub variant_id: String,
    pub code: String,
    pub details: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaySessionCaptureReadback {
    pub schema: String,
    pub session_id: String,
    pub active_variant_id: String,
    pub active_document_fingerprint: String,
    pub variant_count: usize,
    pub variant_catalog_fingerprint: String,
    pub a_b_isolated: bool,
    pub run_ticks: u64,
    pub checkpoint_tick: u64,
    pub full_replay_final_hash: u64,
    pub replay_final_hash_matches: bool,
    pub restart_final_hash: u64,
    pub restart_matches_full_replay: bool,
    pub lowering_boundary: String,
    pub lowered_order_count: usize,
    pub human_order_count: usize,
    pub readback_tool_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaySessionCaptureLedger {
    pub schema: String,
    pub ledger_id: String,
    pub session_id: String,
    pub actor_id: String,
    pub gui_route: String,
    pub capture_tool_name: String,
    pub restart_tool_name: String,
    pub variant_tool_name: String,
    pub readback_tool_name: String,
    pub active_variant_id: String,
    pub variants: Vec<PlaySessionVariantSnapshot>,
    pub replay: PlaySessionReplayProof,
    pub checkpoint: PlaySessionCheckpoint,
    pub restart: PlaySessionRestartReadback,
    pub event_count: usize,
    pub events: Vec<PlaySessionCaptureEvent>,
    pub readback: PlaySessionCaptureReadback,
}

impl PlaySessionCaptureRequest {
    pub fn new(
        ledger_id: impl Into<String>,
        session_id: impl Into<String>,
        actor_id: impl Into<String>,
        active_variant_id: impl Into<String>,
        camera_rig: PlayCameraRig,
        run_ticks: u64,
        checkpoint_tick: u64,
        orders: Vec<SimOrder>,
    ) -> Self {
        Self {
            ledger_id: ledger_id.into(),
            session_id: session_id.into(),
            actor_id: actor_id.into(),
            active_variant_id: active_variant_id.into(),
            camera_rig,
            restart_command: PLAY_SESSION_RESTART_COMMAND.to_string(),
            run_ticks,
            checkpoint_tick,
            orders,
        }
    }
}

pub fn capture_play_session(
    variants: Vec<PlaySessionVariantInput>,
    request: PlaySessionCaptureRequest,
) -> Result<PlaySessionCaptureLedger, EngineError> {
    validate_request(&request)?;
    let variant_snapshots = build_variant_snapshots(variants, request.camera_rig)?;
    require_variant(&variant_snapshots, &request.active_variant_id)?;
    let active = require_variant(&variant_snapshots, &request.active_variant_id)?;
    let replay = build_replay_proof(&active.document, request.camera_rig, &request)?;
    let checkpoint =
        build_checkpoint(&request.session_id, &replay.record, request.checkpoint_tick)?;
    let restart = restart_from_checkpoint(&checkpoint, replay.expected_final_hash)?;
    let events = vec![
        event(
            &request.session_id,
            1,
            PlaySessionCaptureAction::Captured,
            &request.actor_id,
            &request.active_variant_id,
            format!(
                "captured {} ticks and {} orders through {}",
                request.run_ticks,
                request.orders.len(),
                PLAY_SESSION_LOWERING_BOUNDARY
            ),
        ),
        event(
            &request.session_id,
            2,
            PlaySessionCaptureAction::RestartedAgain,
            &request.actor_id,
            &request.active_variant_id,
            format!(
                "restart command {} resumed from tick {}",
                PLAY_SESSION_RESTART_COMMAND, request.checkpoint_tick
            ),
        ),
    ];
    build_ledger(
        request.ledger_id,
        request.session_id,
        request.actor_id,
        request.active_variant_id,
        variant_snapshots,
        replay,
        checkpoint,
        restart,
        events,
    )
}

pub fn restart_session_again(
    ledger: &PlaySessionCaptureLedger,
) -> Result<PlaySessionCaptureLedger, EngineError> {
    validate_play_session_capture_ledger(ledger)?;
    let restart = restart_from_checkpoint(&ledger.checkpoint, ledger.replay.expected_final_hash)?;
    let mut events = ledger.events.clone();
    let sequence = events.len() + 1;
    events.push(event(
        &ledger.session_id,
        sequence,
        PlaySessionCaptureAction::RestartedAgain,
        &ledger.actor_id,
        &ledger.active_variant_id,
        format!(
            "restart command {} replayed checkpoint {}",
            PLAY_SESSION_RESTART_COMMAND, ledger.checkpoint.checkpoint_id
        ),
    ));
    build_ledger(
        ledger.ledger_id.clone(),
        ledger.session_id.clone(),
        ledger.actor_id.clone(),
        ledger.active_variant_id.clone(),
        ledger.variants.clone(),
        ledger.replay.clone(),
        ledger.checkpoint.clone(),
        restart,
        events,
    )
}

pub fn toggle_ab_variant(
    ledger: &PlaySessionCaptureLedger,
    target_variant_id: &str,
) -> Result<PlaySessionCaptureLedger, EngineError> {
    validate_play_session_capture_ledger(ledger)?;
    validate_variant_id(target_variant_id)?;
    if target_variant_id == ledger.active_variant_id {
        return invalid_session_capture("variant.target", "target variant is already active");
    }
    require_variant(&ledger.variants, target_variant_id)?;
    let mut events = ledger.events.clone();
    let sequence = events.len() + 1;
    events.push(event(
        &ledger.session_id,
        sequence,
        PlaySessionCaptureAction::VariantToggled,
        &ledger.actor_id,
        target_variant_id,
        format!(
            "A/B toggle changed active variant from {} to {}",
            ledger.active_variant_id, target_variant_id
        ),
    ));
    build_ledger(
        ledger.ledger_id.clone(),
        ledger.session_id.clone(),
        ledger.actor_id.clone(),
        target_variant_id.to_string(),
        ledger.variants.clone(),
        ledger.replay.clone(),
        ledger.checkpoint.clone(),
        ledger.restart.clone(),
        events,
    )
}

pub fn validate_play_session_capture_ledger(
    ledger: &PlaySessionCaptureLedger,
) -> Result<(), EngineError> {
    if ledger.schema != PLAY_SESSION_CAPTURE_LEDGER_SCHEMA
        || !crate::row_safe_ledger_id::is_row_safe_ledger_id(&ledger.ledger_id)
        || ledger.session_id.trim().is_empty()
        || ledger.actor_id.trim().is_empty()
        || ledger.gui_route != PLAY_SESSION_CAPTURE_GUI_ROUTE
        || ledger.capture_tool_name != PLAY_SESSION_CAPTURE_TOOL
        || ledger.restart_tool_name != PLAY_SESSION_RESTART_TOOL
        || ledger.variant_tool_name != PLAY_SESSION_VARIANT_TOOL
        || ledger.readback_tool_name != PLAY_SESSION_CAPTURE_READBACK_TOOL
        || ledger.event_count != ledger.events.len()
        || ledger.events.len() < 2
    {
        return invalid_session_capture("ledger", "required ledger fields are invalid");
    }
    validate_single_line("ledger.ledger_id", &ledger.ledger_id)?;
    validate_single_line("ledger.session_id", &ledger.session_id)?;
    validate_single_line("ledger.actor_id", &ledger.actor_id)?;
    validate_variant_snapshots(&ledger.variants)?;
    require_variant(&ledger.variants, &ledger.active_variant_id)?;
    validate_replay_proof(&ledger.replay)?;
    validate_checkpoint(&ledger.checkpoint, &ledger.replay)?;
    validate_restart(&ledger.restart, &ledger.checkpoint, &ledger.replay)?;
    validate_events(&ledger.events, ledger)?;
    let expected = build_readback(
        &ledger.session_id,
        &ledger.active_variant_id,
        &ledger.variants,
        &ledger.replay,
        &ledger.checkpoint,
        &ledger.restart,
    )?;
    if expected != ledger.readback {
        return invalid_session_capture(
            "ledger.readback",
            "stored readback does not match replayed session-capture state",
        );
    }
    Ok(())
}

fn build_ledger(
    ledger_id: String,
    session_id: String,
    actor_id: String,
    active_variant_id: String,
    variants: Vec<PlaySessionVariantSnapshot>,
    replay: PlaySessionReplayProof,
    checkpoint: PlaySessionCheckpoint,
    restart: PlaySessionRestartReadback,
    events: Vec<PlaySessionCaptureEvent>,
) -> Result<PlaySessionCaptureLedger, EngineError> {
    let readback = build_readback(
        &session_id,
        &active_variant_id,
        &variants,
        &replay,
        &checkpoint,
        &restart,
    )?;
    let ledger = PlaySessionCaptureLedger {
        schema: PLAY_SESSION_CAPTURE_LEDGER_SCHEMA.to_string(),
        ledger_id,
        session_id,
        actor_id,
        gui_route: PLAY_SESSION_CAPTURE_GUI_ROUTE.to_string(),
        capture_tool_name: PLAY_SESSION_CAPTURE_TOOL.to_string(),
        restart_tool_name: PLAY_SESSION_RESTART_TOOL.to_string(),
        variant_tool_name: PLAY_SESSION_VARIANT_TOOL.to_string(),
        readback_tool_name: PLAY_SESSION_CAPTURE_READBACK_TOOL.to_string(),
        active_variant_id,
        variants,
        replay,
        checkpoint,
        restart,
        event_count: events.len(),
        events,
        readback,
    };
    validate_play_session_capture_ledger(&ledger)?;
    Ok(ledger)
}

fn build_variant_snapshots(
    inputs: Vec<PlaySessionVariantInput>,
    camera_rig: PlayCameraRig,
) -> Result<Vec<PlaySessionVariantSnapshot>, EngineError> {
    if inputs.len() != 2 {
        return invalid_session_capture(
            "variants.count",
            "A/B capture requires exactly two variants",
        );
    }
    let mut snapshots = Vec::with_capacity(inputs.len());
    for input in inputs {
        validate_variant_id(&input.variant_id)?;
        validate_single_line("variant.label", &input.label)?;
        let session = PlaySession::start(&input.document, camera_rig)?;
        snapshots.push(PlaySessionVariantSnapshot {
            variant_id: input.variant_id.to_ascii_lowercase(),
            label: input.label,
            document_fingerprint: stable_fingerprint(&session.source_document)?,
            play_build_fingerprint: stable_fingerprint(&session.build)?,
            initial_state_hash: session.build.snapshot.state_hash,
            source_revision_id: session.build.source_revision_id,
            spawned_bodies: session.build.spawned_bodies.len(),
            visible_instances: session.build.visible_instance_ids.len(),
            draw_batches: session.build.draw_batches,
            document: session.source_document,
        });
    }
    snapshots.sort_by(|left, right| left.variant_id.cmp(&right.variant_id));
    validate_variant_snapshots(&snapshots)?;
    Ok(snapshots)
}

fn build_replay_proof(
    document: &EditorDocument,
    camera_rig: PlayCameraRig,
    request: &PlaySessionCaptureRequest,
) -> Result<PlaySessionReplayProof, EngineError> {
    let session = PlaySession::start(document, camera_rig)?;
    let expected_final_hash = replay_expected_hash(
        session.build.snapshot.clone(),
        &request.orders,
        request.run_ticks,
    )?;
    let record = SimReplayRecord {
        schema_version: SIM_REPLAY_SCHEMA_VERSION,
        initial_snapshot: session.build.snapshot,
        orders: request.orders.clone(),
        run_ticks: request.run_ticks,
        expected_final_hash,
    };
    let outcome = replay_record(&record)?;
    let proof = PlaySessionReplayProof {
        replay_schema_version: record.schema_version,
        lowering_boundary: PLAY_SESSION_LOWERING_BOUNDARY.to_string(),
        record_fingerprint: stable_fingerprint(&record)?,
        initial_hash: record.initial_snapshot.state_hash,
        expected_final_hash,
        replayed_final_hash: outcome.final_hash,
        final_tick: outcome.final_tick,
        steps: outcome.steps,
        orders_applied: outcome.orders_applied,
        deterministic_match: expected_final_hash == outcome.final_hash,
        record,
    };
    validate_replay_proof(&proof)?;
    Ok(proof)
}

fn build_checkpoint(
    session_id: &str,
    record: &SimReplayRecord,
    checkpoint_tick: u64,
) -> Result<PlaySessionCheckpoint, EngineError> {
    if checkpoint_tick == 0 || checkpoint_tick >= record.run_ticks {
        return invalid_session_capture(
            "checkpoint.tick",
            "checkpoint tick must be inside the captured run",
        );
    }
    let mut sim = record.initial_snapshot.restore::<MAX_CAPTURE_BODIES>()?;
    let prefix_orders = record
        .orders
        .iter()
        .copied()
        .filter(|order| order.execute_tick <= checkpoint_tick)
        .collect::<Vec<_>>();
    run_orders(&mut sim, &prefix_orders, checkpoint_tick)?;
    let checkpoint_snapshot = litd_engine::sim_replay::SimSnapshot::capture(&sim);
    let remaining_orders = record
        .orders
        .iter()
        .copied()
        .filter(|order| order.execute_tick > checkpoint_tick)
        .collect::<Vec<_>>();
    let restart_record = SimReplayRecord {
        schema_version: SIM_REPLAY_SCHEMA_VERSION,
        initial_snapshot: checkpoint_snapshot.clone(),
        orders: remaining_orders,
        run_ticks: record.run_ticks - checkpoint_tick,
        expected_final_hash: record.expected_final_hash,
    };
    let checkpoint = PlaySessionCheckpoint {
        checkpoint_id: format!("{session_id}.checkpoint.{checkpoint_tick}"),
        checkpoint_tick,
        checkpoint_hash: checkpoint_snapshot.state_hash,
        remaining_ticks: restart_record.run_ticks,
        remaining_order_count: restart_record.orders.len(),
        restart_record_fingerprint: stable_fingerprint(&restart_record)?,
        restart_record,
    };
    validate_checkpoint_record(&checkpoint)?;
    Ok(checkpoint)
}

fn restart_from_checkpoint(
    checkpoint: &PlaySessionCheckpoint,
    full_replay_final_hash: u64,
) -> Result<PlaySessionRestartReadback, EngineError> {
    validate_checkpoint_record(checkpoint)?;
    let outcome = replay_record(&checkpoint.restart_record)?;
    let readback = PlaySessionRestartReadback {
        command: PLAY_SESSION_RESTART_COMMAND.to_string(),
        checkpoint_id: checkpoint.checkpoint_id.clone(),
        checkpoint_tick: checkpoint.checkpoint_tick,
        restart_final_hash: outcome.final_hash,
        full_replay_final_hash,
        final_tick: outcome.final_tick,
        orders_applied: outcome.orders_applied,
        matches_full_replay: outcome.final_hash == full_replay_final_hash,
    };
    if !readback.matches_full_replay {
        return invalid_session_capture(
            "restart.hash",
            "checkpoint restart did not reproduce the full replay final hash",
        );
    }
    Ok(readback)
}

fn build_readback(
    session_id: &str,
    active_variant_id: &str,
    variants: &[PlaySessionVariantSnapshot],
    replay: &PlaySessionReplayProof,
    checkpoint: &PlaySessionCheckpoint,
    restart: &PlaySessionRestartReadback,
) -> Result<PlaySessionCaptureReadback, EngineError> {
    let active = require_variant(variants, active_variant_id)?;
    let lowered_order_count = replay
        .record
        .orders
        .iter()
        .filter(|order| {
            matches!(
                order.source.kind,
                litd_engine::sim_order::SimOrderSourceKind::LoweredAgent
            )
        })
        .count();
    let human_order_count = replay
        .record
        .orders
        .len()
        .saturating_sub(lowered_order_count);
    Ok(PlaySessionCaptureReadback {
        schema: PLAY_SESSION_CAPTURE_SCHEMA.to_string(),
        session_id: session_id.to_string(),
        active_variant_id: active_variant_id.to_string(),
        active_document_fingerprint: active.document_fingerprint.clone(),
        variant_count: variants.len(),
        variant_catalog_fingerprint: stable_fingerprint(&variants)?,
        a_b_isolated: variants_are_isolated(variants),
        run_ticks: replay.record.run_ticks,
        checkpoint_tick: checkpoint.checkpoint_tick,
        full_replay_final_hash: replay.expected_final_hash,
        replay_final_hash_matches: replay.deterministic_match,
        restart_final_hash: restart.restart_final_hash,
        restart_matches_full_replay: restart.matches_full_replay,
        lowering_boundary: replay.lowering_boundary.clone(),
        lowered_order_count,
        human_order_count,
        readback_tool_name: PLAY_SESSION_CAPTURE_READBACK_TOOL.to_string(),
    })
}

fn replay_expected_hash(
    initial_snapshot: litd_engine::sim_replay::SimSnapshot,
    orders: &[SimOrder],
    run_ticks: u64,
) -> Result<u64, EngineError> {
    let mut sim = initial_snapshot.restore::<MAX_CAPTURE_BODIES>()?;
    Ok(run_orders(&mut sim, orders, run_ticks)?.state_hash)
}

fn replay_record(record: &SimReplayRecord) -> Result<SimReplayOutcome, EngineError> {
    record.replay::<MAX_CAPTURE_BODIES, MAX_CAPTURE_ORDERS>()
}

fn run_orders(
    sim: &mut litd_engine::sim::FixedTickSim<MAX_CAPTURE_BODIES>,
    orders: &[SimOrder],
    run_ticks: u64,
) -> Result<litd_engine::sim::SimRunReport, EngineError> {
    let mut queue = litd_engine::sim_order::SimOrderQueue::<MAX_CAPTURE_ORDERS>::default();
    for order in orders {
        queue.enqueue(*order)?;
    }
    let report = queue.run_ticks(sim, run_ticks)?;
    if queue.pending_orders() != 0 {
        return invalid_session_capture(
            "orders.pending",
            format!(
                "{} orders remained pending after replay",
                queue.pending_orders()
            ),
        );
    }
    Ok(report)
}

fn validate_request(request: &PlaySessionCaptureRequest) -> Result<(), EngineError> {
    validate_single_line("request.ledger_id", &request.ledger_id)?;
    validate_single_line("request.session_id", &request.session_id)?;
    validate_single_line("request.actor_id", &request.actor_id)?;
    validate_variant_id(&request.active_variant_id)?;
    if request.restart_command != PLAY_SESSION_RESTART_COMMAND {
        return invalid_session_capture("request.restart_command", "restart command must be again");
    }
    if request.run_ticks == 0 || request.run_ticks > MAX_CAPTURE_TICKS {
        return invalid_session_capture(
            "request.run_ticks",
            format!("run ticks must be within 1..={MAX_CAPTURE_TICKS}"),
        );
    }
    if request.checkpoint_tick == 0 || request.checkpoint_tick >= request.run_ticks {
        return invalid_session_capture(
            "request.checkpoint_tick",
            "checkpoint tick must be inside the captured run",
        );
    }
    if request.orders.is_empty() || request.orders.len() > MAX_CAPTURE_ORDERS {
        return invalid_session_capture(
            "request.orders",
            format!("order count must be within 1..={MAX_CAPTURE_ORDERS}"),
        );
    }
    validate_orders(&request.orders, request.run_ticks)
}

fn validate_orders(orders: &[SimOrder], run_ticks: u64) -> Result<(), EngineError> {
    let mut seen = BTreeSet::new();
    for order in orders {
        if order.execute_tick == 0 || order.execute_tick > run_ticks {
            return invalid_session_capture(
                "orders.execute_tick",
                "order execute tick must fall inside the captured run",
            );
        }
        if !seen.insert(order.fingerprint()) {
            return invalid_session_capture("orders.duplicate", "duplicate order fingerprint");
        }
    }
    Ok(())
}

fn validate_variant_snapshots(variants: &[PlaySessionVariantSnapshot]) -> Result<(), EngineError> {
    if variants.len() != 2 {
        return invalid_session_capture(
            "variants.count",
            "ledger must contain exactly two variants",
        );
    }
    let mut ids = BTreeSet::new();
    let mut fingerprints = BTreeSet::new();
    for variant in variants {
        validate_variant_id(&variant.variant_id)?;
        validate_single_line("variant.label", &variant.label)?;
        validate_single_line(
            "variant.document_fingerprint",
            &variant.document_fingerprint,
        )?;
        validate_single_line(
            "variant.play_build_fingerprint",
            &variant.play_build_fingerprint,
        )?;
        validate_single_line("variant.source_revision_id", &variant.source_revision_id)?;
        if variant.spawned_bodies == 0
            || variant.visible_instances == 0
            || variant.draw_batches == 0
        {
            return invalid_session_capture(
                "variant.play_build",
                "variant must be playable and renderable",
            );
        }
        let rebuilt = PlaySession::start_from_document(&variant.document)?;
        if stable_fingerprint(&rebuilt.source_document)? != variant.document_fingerprint
            || stable_fingerprint(&rebuilt.build)? != variant.play_build_fingerprint
            || rebuilt.build.snapshot.state_hash != variant.initial_state_hash
        {
            return invalid_session_capture(
                "variant.readback",
                "variant snapshot does not match rebuilt play session",
            );
        }
        if !ids.insert(variant.variant_id.as_str()) {
            return invalid_session_capture("variants.duplicate", "duplicate variant id");
        }
        if !fingerprints.insert(variant.document_fingerprint.as_str()) {
            return invalid_session_capture(
                "variants.isolation",
                "A and B variants must have distinct document fingerprints",
            );
        }
    }
    if !ids.contains("a") || !ids.contains("b") {
        return invalid_session_capture("variants.ids", "variant ids must be a and b");
    }
    Ok(())
}

fn validate_replay_proof(replay: &PlaySessionReplayProof) -> Result<(), EngineError> {
    if replay.replay_schema_version != SIM_REPLAY_SCHEMA_VERSION
        || replay.lowering_boundary != PLAY_SESSION_LOWERING_BOUNDARY
        || replay.record.schema_version != SIM_REPLAY_SCHEMA_VERSION
        || replay.record.run_ticks == 0
        || replay.record.run_ticks > MAX_CAPTURE_TICKS
        || replay.record.orders.is_empty()
        || replay.record.orders.len() > MAX_CAPTURE_ORDERS
    {
        return invalid_session_capture("replay", "replay proof fields are invalid");
    }
    validate_orders(&replay.record.orders, replay.record.run_ticks)?;
    let outcome = replay_record(&replay.record)?;
    if stable_fingerprint(&replay.record)? != replay.record_fingerprint
        || replay.initial_hash != replay.record.initial_snapshot.state_hash
        || replay.expected_final_hash != replay.record.expected_final_hash
        || replay.replayed_final_hash != outcome.final_hash
        || replay.final_tick != outcome.final_tick
        || replay.steps != outcome.steps
        || replay.orders_applied != outcome.orders_applied
        || !replay.deterministic_match
        || replay.expected_final_hash != outcome.final_hash
    {
        return invalid_session_capture(
            "replay.readback",
            "replay proof does not reproduce the expected final hash",
        );
    }
    Ok(())
}

fn validate_checkpoint(
    checkpoint: &PlaySessionCheckpoint,
    replay: &PlaySessionReplayProof,
) -> Result<(), EngineError> {
    validate_checkpoint_record(checkpoint)?;
    if checkpoint.checkpoint_tick == 0
        || checkpoint.checkpoint_tick >= replay.record.run_ticks
        || checkpoint.remaining_ticks != replay.record.run_ticks - checkpoint.checkpoint_tick
        || checkpoint.restart_record.expected_final_hash != replay.expected_final_hash
    {
        return invalid_session_capture("checkpoint", "checkpoint does not match replay record");
    }
    Ok(())
}

fn validate_checkpoint_record(checkpoint: &PlaySessionCheckpoint) -> Result<(), EngineError> {
    validate_single_line("checkpoint.id", &checkpoint.checkpoint_id)?;
    if checkpoint.checkpoint_tick == 0
        || checkpoint.remaining_ticks == 0
        || checkpoint.remaining_order_count != checkpoint.restart_record.orders.len()
        || checkpoint.restart_record.initial_snapshot.state_hash != checkpoint.checkpoint_hash
        || stable_fingerprint(&checkpoint.restart_record)? != checkpoint.restart_record_fingerprint
    {
        return invalid_session_capture(
            "checkpoint.record",
            "checkpoint restart record is invalid",
        );
    }
    replay_record(&checkpoint.restart_record)?;
    Ok(())
}

fn validate_restart(
    restart: &PlaySessionRestartReadback,
    checkpoint: &PlaySessionCheckpoint,
    replay: &PlaySessionReplayProof,
) -> Result<(), EngineError> {
    if restart.command != PLAY_SESSION_RESTART_COMMAND
        || restart.checkpoint_id != checkpoint.checkpoint_id
        || restart.checkpoint_tick != checkpoint.checkpoint_tick
        || restart.full_replay_final_hash != replay.expected_final_hash
        || restart.restart_final_hash != replay.expected_final_hash
        || !restart.matches_full_replay
    {
        return invalid_session_capture("restart", "restart readback does not match replay");
    }
    Ok(())
}

fn validate_events(
    events: &[PlaySessionCaptureEvent],
    ledger: &PlaySessionCaptureLedger,
) -> Result<(), EngineError> {
    let mut seen = BTreeSet::new();
    for (index, event) in events.iter().enumerate() {
        validate_single_line("event.event_id", &event.event_id)?;
        validate_single_line("event.actor_id", &event.actor_id)?;
        validate_variant_id(&event.variant_id)?;
        validate_single_line("event.code", &event.code)?;
        validate_single_line("event.details", &event.details)?;
        if event.sequence != index + 1 || event.code != code_for_action(event.action) {
            return invalid_session_capture("event.sequence", "event sequence/code is invalid");
        }
        if event.actor_id != ledger.actor_id || !seen.insert(event.event_id.as_str()) {
            return invalid_session_capture("event.identity", "event identity is invalid");
        }
        require_variant(&ledger.variants, &event.variant_id)?;
    }
    if !events
        .iter()
        .any(|event| event.action == PlaySessionCaptureAction::RestartedAgain)
        || !events
            .iter()
            .any(|event| event.action == PlaySessionCaptureAction::Captured)
    {
        return invalid_session_capture(
            "event.required",
            "session capture ledger requires captured and restart events",
        );
    }
    Ok(())
}

fn require_variant<'a>(
    variants: &'a [PlaySessionVariantSnapshot],
    variant_id: &str,
) -> Result<&'a PlaySessionVariantSnapshot, EngineError> {
    variants
        .iter()
        .find(|variant| variant.variant_id == variant_id)
        .ok_or_else(|| {
            session_capture_error("variant.missing", format!("missing variant {variant_id}"))
        })
}

fn variants_are_isolated(variants: &[PlaySessionVariantSnapshot]) -> bool {
    variants.len() == 2
        && variants
            .iter()
            .map(|variant| variant.document_fingerprint.as_str())
            .collect::<BTreeSet<_>>()
            .len()
            == variants.len()
}

fn event(
    session_id: &str,
    sequence: usize,
    action: PlaySessionCaptureAction,
    actor_id: &str,
    variant_id: &str,
    details: String,
) -> PlaySessionCaptureEvent {
    PlaySessionCaptureEvent {
        event_id: format!(
            "{session_id}.event.{sequence:04}.{}",
            code_for_action(action).to_ascii_lowercase()
        ),
        sequence,
        action,
        actor_id: actor_id.to_string(),
        variant_id: variant_id.to_string(),
        code: code_for_action(action).to_string(),
        details,
    }
}

fn code_for_action(action: PlaySessionCaptureAction) -> &'static str {
    match action {
        PlaySessionCaptureAction::Captured => "LITD-SESSION-CAPTURED",
        PlaySessionCaptureAction::RestartedAgain => "LITD-SESSION-RESTARTED-AGAIN",
        PlaySessionCaptureAction::VariantToggled => "LITD-SESSION-VARIANT-TOGGLED",
    }
}

fn validate_variant_id(value: &str) -> Result<(), EngineError> {
    validate_single_line("variant.id", value)?;
    if !matches!(value, "a" | "b") {
        return invalid_session_capture("variant.id", "variant id must be a or b");
    }
    Ok(())
}

fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return invalid_session_capture(field, "value must be non-empty and single-line");
    }
    Ok(())
}

fn invalid_session_capture<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(session_capture_error(field, reason))
}

fn session_capture_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    let field = format!("editor.session_capture.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        field = %field,
        reason = %reason,
        code = "LITD-SESSION-CAPTURE-VALIDATION",
        "play-session capture rejected"
    );
    EngineError::UiRenderInvalidConfig { field, reason }
}

#[cfg(test)]
#[path = "play_session_capture_tests.rs"]
mod tests;
