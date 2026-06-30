use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use litd_engine::{
    EngineError,
    math::{Transform, Vec3},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    history::{EditorDocument, EditorObject, stable_fingerprint},
    play::{PlayCameraRig, PlaySession, PlaySessionState},
    semantic_authoring_ops::{
        SemanticAuthoringOperation, SemanticAuthoringReport, SemanticAuthoringRequest,
        run_semantic_authoring_action,
    },
    world_memory::{
        WorldMemoryConstellation, WorldMemoryFeatureVector, WorldMemoryIndex, WorldMemoryLens,
        WorldMemoryLensKind, WorldMemorySearchHit, WorldMemorySlotKind, WorldMemorySourceKind,
        query_world_memory, typed_slot, validate_typed_slots, validate_world_memory_index,
    },
};

#[path = "in_context_feedback_store.rs"]
mod in_context_feedback_store;

pub use in_context_feedback_store::{
    ContextFeedbackAsterReadback, parse_context_feedback_ledger, read_context_feedback_ledger,
    write_context_feedback_ledger,
};

pub const IN_CONTEXT_FEEDBACK_SCHEMA: &str = "litd.in_context_feedback.readback.v1";
pub const IN_CONTEXT_FEEDBACK_LEDGER_SCHEMA: &str = "litd.in_context_feedback.ledger.v1";
pub const IN_CONTEXT_FEEDBACK_GUI_ROUTE: &str = "egui://editor.project/context_feedback";
pub const IN_CONTEXT_FEEDBACK_AGENT_ROUTE: &str = "mcp://litd.editor.agents/context_feedback";
pub const IN_CONTEXT_FEEDBACK_CAPTURE_TOOL: &str = "litd.editor.play.capture_context_feedback";
pub const IN_CONTEXT_FEEDBACK_READBACK_TOOL: &str = "litd.editor.play.read_context_feedback";
const TOKEN_VECTOR_DIMENSION: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextFeedbackAction {
    SessionStarted,
    FeedbackCaptured,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextFeedbackSessionRequest {
    pub ledger_id: String,
    pub session_id: String,
    pub project_id: String,
    pub actor_id: String,
    pub correlation_id: String,
    pub traceparent: String,
    pub camera_rig: PlayCameraRig,
    pub max_feedback_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackMarker {
    pub target_object_id: String,
    pub label: String,
    pub world_position: Vec3,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextFeedbackScreenshotInput {
    pub path: String,
    pub expected_sha256: String,
    pub media_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackCaptureRequest {
    pub feedback_id: String,
    pub actor_id: String,
    pub note: String,
    pub severity: String,
    pub marker: ContextFeedbackMarker,
    pub screenshot: ContextFeedbackScreenshotInput,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackSessionSnapshot {
    pub play_session_state: PlaySessionState,
    pub play_session_fingerprint: String,
    pub play_build_fingerprint: String,
    pub calyx_document_id: String,
    pub source_revision_id: String,
    pub source_fingerprint: String,
    pub generation: u64,
    pub camera_rig: PlayCameraRig,
    pub sim_seed: u64,
    pub spawned_bodies: usize,
    pub visible_instances: usize,
    pub draw_batches: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextFeedbackBody {
    pub purpose: String,
    pub value: String,
    pub format: String,
    pub creator: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackSelector {
    pub selector_type: String,
    pub marker_object_id: String,
    pub marker_label: String,
    pub coordinate_space: String,
    pub world_position: Vec3,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextFeedbackTargetState {
    pub source_revision_id: String,
    pub source_document_fingerprint: String,
    pub play_session_fingerprint: String,
    pub play_build_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackTarget {
    pub source: String,
    pub selector: ContextFeedbackSelector,
    pub state: ContextFeedbackTargetState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackAnnotation {
    pub annotation_id: String,
    pub motivation: String,
    pub body: ContextFeedbackBody,
    pub target: ContextFeedbackTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextFeedbackScreenshotEvidence {
    pub source_path: String,
    pub media_type: String,
    pub size_bytes: usize,
    pub sha256: String,
    pub blob: ContextFeedbackScreenshotBlobRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextFeedbackScreenshotBlobRef {
    pub blob_id: String,
    pub chunk_row_prefix: String,
    pub chunk_count: usize,
    pub chunk_size_bytes: usize,
    pub total_bytes: usize,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackWorldState {
    pub document_id: String,
    pub source_revision_id: String,
    pub source_document_fingerprint: String,
    pub target_object_id: String,
    pub target_object_kind: String,
    pub target_transform: Transform,
    pub target_object_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackRepro {
    pub camera_rig: PlayCameraRig,
    pub sim_seed: u64,
    pub generation: u64,
    pub play_session_state: PlaySessionState,
    pub play_session_fingerprint: String,
    pub play_build_fingerprint: String,
    pub spawned_bodies: usize,
    pub visible_instances: usize,
    pub draw_batches: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackSextantReadback {
    pub query: String,
    pub world_memory_hit_count: usize,
    pub self_constellation_id: String,
    pub self_hit_rank: usize,
    pub self_found: bool,
    pub definition: SemanticAuthoringReport,
    pub neighbors: SemanticAuthoringReport,
    pub hits: Vec<WorldMemorySearchHit>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackLoomAssociation {
    pub association_id: String,
    pub source_feedback_id: String,
    pub duplicate_feedback_ids: Vec<String>,
    pub highest_overlap: f32,
    pub matched_target_object_id: String,
    pub method: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackRecord {
    pub feedback_id: String,
    pub actor_id: String,
    pub severity: String,
    pub annotation: ContextFeedbackAnnotation,
    pub screenshot: ContextFeedbackScreenshotEvidence,
    pub world_state: ContextFeedbackWorldState,
    pub repro: ContextFeedbackRepro,
    pub constellation: WorldMemoryConstellation,
    pub sextant: ContextFeedbackSextantReadback,
    pub loom: ContextFeedbackLoomAssociation,
    pub editor_route: String,
    pub agent_route: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackEvent {
    pub event_id: String,
    pub sequence: usize,
    pub action: ContextFeedbackAction,
    pub actor_id: String,
    pub code: String,
    pub details: String,
    pub feedback: Option<ContextFeedbackRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackReadback {
    pub schema: String,
    pub session_id: String,
    pub project_id: String,
    pub document_id: String,
    pub source_revision_id: String,
    pub source_document_fingerprint: String,
    pub play_session_fingerprint: String,
    pub play_build_fingerprint: String,
    pub feedback_count: usize,
    pub screenshot_count: usize,
    pub marker_count: usize,
    pub latest_feedback_id: Option<String>,
    pub latest_constellation_id: Option<String>,
    pub latest_sextant_self_found: bool,
    pub latest_loom_duplicate_count: usize,
    pub world_state_attached: bool,
    pub repro_attached: bool,
    pub screenshot_blob_retrievable: bool,
    pub gui_route: String,
    pub agent_route: String,
    pub capture_tool_name: String,
    pub readback_tool_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedbackLedger {
    pub schema: String,
    pub ledger_id: String,
    pub session: ContextFeedbackSessionRequest,
    pub source_document: EditorDocument,
    pub session_snapshot: ContextFeedbackSessionSnapshot,
    pub gui_route: String,
    pub agent_route: String,
    pub capture_tool_name: String,
    pub readback_tool_name: String,
    pub event_count: usize,
    pub events: Vec<ContextFeedbackEvent>,
    pub readback: ContextFeedbackReadback,
}

impl ContextFeedbackSessionRequest {
    pub fn new(
        ledger_id: impl Into<String>,
        session_id: impl Into<String>,
        project_id: impl Into<String>,
        actor_id: impl Into<String>,
        camera_rig: PlayCameraRig,
    ) -> Self {
        Self {
            ledger_id: ledger_id.into(),
            session_id: session_id.into(),
            project_id: project_id.into(),
            actor_id: actor_id.into(),
            correlation_id: "issue1184-context-feedback-correlation".to_string(),
            traceparent: "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01".to_string(),
            camera_rig,
            max_feedback_count: 64,
        }
    }
}

pub fn start_context_feedback_session(
    document: &EditorDocument,
    request: ContextFeedbackSessionRequest,
) -> Result<ContextFeedbackLedger, EngineError> {
    validate_session_request(&request)?;
    document.validate()?;
    let session = PlaySession::start(document, request.camera_rig)?;
    let snapshot = session_snapshot(&session)?;
    let event = ContextFeedbackEvent {
        event_id: event_id(
            &request.session_id,
            1,
            ContextFeedbackAction::SessionStarted,
        ),
        sequence: 1,
        action: ContextFeedbackAction::SessionStarted,
        actor_id: request.actor_id.clone(),
        code: code_for_action(ContextFeedbackAction::SessionStarted).to_string(),
        details: "in-context feedback session started from live play state".to_string(),
        feedback: None,
    };
    build_ledger(request, document.clone(), snapshot, vec![event])
}

pub fn capture_context_feedback(
    ledger: &ContextFeedbackLedger,
    request: ContextFeedbackCaptureRequest,
) -> Result<ContextFeedbackLedger, EngineError> {
    validate_context_feedback_ledger(ledger)?;
    if ledger.readback.feedback_count >= ledger.session.max_feedback_count {
        return invalid_context_feedback(
            "feedback.limit",
            format!(
                "feedback count {} reached configured limit {}",
                ledger.readback.feedback_count, ledger.session.max_feedback_count
            ),
        );
    }
    let existing = feedback_records(ledger);
    let feedback = build_feedback_record(ledger, &request, &existing)?;
    let mut events = ledger.events.clone();
    let sequence = events.len() + 1;
    events.push(ContextFeedbackEvent {
        event_id: event_id(
            &ledger.session.session_id,
            sequence,
            ContextFeedbackAction::FeedbackCaptured,
        ),
        sequence,
        action: ContextFeedbackAction::FeedbackCaptured,
        actor_id: request.actor_id,
        code: code_for_action(ContextFeedbackAction::FeedbackCaptured).to_string(),
        details: format!("captured in-context feedback {}", request.feedback_id),
        feedback: Some(feedback),
    });
    build_ledger(
        ledger.session.clone(),
        ledger.source_document.clone(),
        ledger.session_snapshot.clone(),
        events,
    )
}

pub fn readback_context_feedback_session(
    ledger: &ContextFeedbackLedger,
) -> Result<ContextFeedbackReadback, EngineError> {
    validate_context_feedback_ledger(ledger)?;
    Ok(ledger.readback.clone())
}

pub fn validate_context_feedback_ledger(ledger: &ContextFeedbackLedger) -> Result<(), EngineError> {
    validate_session_request(&ledger.session)?;
    ledger.source_document.validate()?;
    validate_session_snapshot(&ledger.session_snapshot)?;
    if ledger.schema != IN_CONTEXT_FEEDBACK_LEDGER_SCHEMA
        || ledger.ledger_id != ledger.session.ledger_id
        || ledger.gui_route != IN_CONTEXT_FEEDBACK_GUI_ROUTE
        || ledger.agent_route != IN_CONTEXT_FEEDBACK_AGENT_ROUTE
        || ledger.capture_tool_name != IN_CONTEXT_FEEDBACK_CAPTURE_TOOL
        || ledger.readback_tool_name != IN_CONTEXT_FEEDBACK_READBACK_TOOL
        || ledger.event_count != ledger.events.len()
        || ledger.events.is_empty()
    {
        return invalid_context_feedback("ledger", "required ledger fields are invalid");
    }
    validate_single_line("ledger.ledger_id", &ledger.ledger_id)?;
    let mut seen = BTreeSet::new();
    for (index, event) in ledger.events.iter().enumerate() {
        validate_event(event, ledger)?;
        if event.sequence != index + 1 || !seen.insert(event.event_id.clone()) {
            return invalid_context_feedback(
                "event.sequence",
                "events must be unique and contiguous",
            );
        }
    }
    if ledger.events[0].action != ContextFeedbackAction::SessionStarted {
        return invalid_context_feedback("event.start", "first event must start the session");
    }
    let expected = build_readback(
        &ledger.session,
        &ledger.source_document,
        &ledger.session_snapshot,
        &ledger.events,
    )?;
    if expected != ledger.readback {
        return invalid_context_feedback(
            "ledger.readback",
            "stored readback does not match replayed context-feedback state",
        );
    }
    Ok(())
}

fn build_ledger(
    session: ContextFeedbackSessionRequest,
    source_document: EditorDocument,
    session_snapshot: ContextFeedbackSessionSnapshot,
    events: Vec<ContextFeedbackEvent>,
) -> Result<ContextFeedbackLedger, EngineError> {
    let readback = build_readback(&session, &source_document, &session_snapshot, &events)?;
    let ledger = ContextFeedbackLedger {
        schema: IN_CONTEXT_FEEDBACK_LEDGER_SCHEMA.to_string(),
        ledger_id: session.ledger_id.clone(),
        session,
        source_document,
        session_snapshot,
        gui_route: IN_CONTEXT_FEEDBACK_GUI_ROUTE.to_string(),
        agent_route: IN_CONTEXT_FEEDBACK_AGENT_ROUTE.to_string(),
        capture_tool_name: IN_CONTEXT_FEEDBACK_CAPTURE_TOOL.to_string(),
        readback_tool_name: IN_CONTEXT_FEEDBACK_READBACK_TOOL.to_string(),
        event_count: events.len(),
        events,
        readback,
    };
    validate_context_feedback_ledger(&ledger)?;
    Ok(ledger)
}

fn build_feedback_record(
    ledger: &ContextFeedbackLedger,
    request: &ContextFeedbackCaptureRequest,
    existing: &[&ContextFeedbackRecord],
) -> Result<ContextFeedbackRecord, EngineError> {
    validate_capture_request(request)?;
    if request.actor_id != ledger.session.actor_id {
        return invalid_context_feedback("feedback.actor", "feedback actor must own the session");
    }
    let target = ledger
        .source_document
        .objects
        .get(&request.marker.target_object_id)
        .ok_or_else(|| {
            context_feedback_error(
                "marker.target",
                format!("missing marker target {}", request.marker.target_object_id),
            )
        })?;
    if target.transform.translation != request.marker.world_position {
        return invalid_context_feedback(
            "marker.position",
            "marker world position must match the target object transform",
        );
    }
    let screenshot = read_screenshot(&request.screenshot)?;
    let annotation = annotation(ledger, request)?;
    let world_state = world_state(ledger, target)?;
    let repro = repro(&ledger.session_snapshot);
    let source_fingerprint = stable_fingerprint(&(&annotation, &screenshot.sha256, &world_state))?;
    let constellation = feedback_constellation(
        &ledger.session.project_id,
        request,
        &annotation,
        &screenshot,
        &world_state,
        source_fingerprint,
    )?;
    let index = feedback_index(
        &ledger.session.project_id,
        existing
            .iter()
            .map(|record| record.constellation.clone())
            .chain([constellation.clone()])
            .collect(),
    )?;
    let query = format!(
        "{} {} {}",
        request.note, request.marker.target_object_id, request.severity
    );
    let hits = query_world_memory(&index, &query, 8)?;
    let self_rank = hits
        .iter()
        .position(|hit| hit.constellation_id == constellation.constellation_id)
        .map(|index| index + 1)
        .ok_or_else(|| {
            context_feedback_error(
                "sextant.self",
                "captured feedback constellation was not returned by semantic search",
            )
        })?;
    let definition = run_semantic_authoring_action(
        "ContextFeedbackLedger.feedback_constellations",
        &index,
        &SemanticAuthoringRequest {
            query_id: format!("{}.sextant.define", request.feedback_id),
            operation: SemanticAuthoringOperation::Define,
            subject_constellation_id: constellation.constellation_id.clone(),
            lens: Some(WorldMemoryLensKind::Text),
            slot_filter: Vec::new(),
            k: 1,
            requested_by: request.actor_id.clone(),
        },
    )?;
    let neighbors = run_semantic_authoring_action(
        "ContextFeedbackLedger.feedback_constellations",
        &index,
        &SemanticAuthoringRequest {
            query_id: format!("{}.sextant.neighbors", request.feedback_id),
            operation: SemanticAuthoringOperation::Neighbors,
            subject_constellation_id: constellation.constellation_id.clone(),
            lens: Some(WorldMemoryLensKind::Text),
            slot_filter: Vec::new(),
            k: 4,
            requested_by: request.actor_id.clone(),
        },
    )?;
    let loom = loom_association(request, existing)?;
    let record = ContextFeedbackRecord {
        feedback_id: request.feedback_id.clone(),
        actor_id: request.actor_id.clone(),
        severity: request.severity.clone(),
        annotation,
        screenshot,
        world_state,
        repro,
        constellation: constellation.clone(),
        sextant: ContextFeedbackSextantReadback {
            query,
            world_memory_hit_count: hits.len(),
            self_constellation_id: constellation.constellation_id,
            self_hit_rank: self_rank,
            self_found: true,
            definition,
            neighbors,
            hits,
        },
        loom,
        editor_route: IN_CONTEXT_FEEDBACK_GUI_ROUTE.to_string(),
        agent_route: IN_CONTEXT_FEEDBACK_AGENT_ROUTE.to_string(),
    };
    validate_feedback_record(&record)?;
    tracing::info!(
        feedback_id = %record.feedback_id,
        target_object_id = %record.world_state.target_object_id,
        screenshot_sha256 = %record.screenshot.sha256,
        code = code_for_action(ContextFeedbackAction::FeedbackCaptured),
        "context feedback captured"
    );
    Ok(record)
}

fn build_readback(
    session: &ContextFeedbackSessionRequest,
    source_document: &EditorDocument,
    snapshot: &ContextFeedbackSessionSnapshot,
    events: &[ContextFeedbackEvent],
) -> Result<ContextFeedbackReadback, EngineError> {
    let records = events
        .iter()
        .filter_map(|event| event.feedback.as_ref())
        .collect::<Vec<_>>();
    let latest = records.last();
    Ok(ContextFeedbackReadback {
        schema: IN_CONTEXT_FEEDBACK_SCHEMA.to_string(),
        session_id: session.session_id.clone(),
        project_id: session.project_id.clone(),
        document_id: source_document.calyx_document_id.clone(),
        source_revision_id: source_document.revision_id.clone(),
        source_document_fingerprint: stable_fingerprint(source_document)?,
        play_session_fingerprint: snapshot.play_session_fingerprint.clone(),
        play_build_fingerprint: snapshot.play_build_fingerprint.clone(),
        feedback_count: records.len(),
        screenshot_count: records.len(),
        marker_count: records.len(),
        latest_feedback_id: latest.map(|record| record.feedback_id.clone()),
        latest_constellation_id: latest.map(|record| record.constellation.constellation_id.clone()),
        latest_sextant_self_found: latest
            .map(|record| record.sextant.self_found)
            .unwrap_or(false),
        latest_loom_duplicate_count: latest
            .map(|record| record.loom.duplicate_feedback_ids.len())
            .unwrap_or(0),
        world_state_attached: records.iter().all(|record| {
            record.world_state.source_document_fingerprint
                == stable_fingerprint(source_document).unwrap_or_default()
        }),
        repro_attached: records.iter().all(|record| {
            record.repro.play_session_fingerprint == snapshot.play_session_fingerprint
        }),
        screenshot_blob_retrievable: records
            .iter()
            .all(|record| screenshot_blob_manifest_ok(&record.screenshot)),
        gui_route: IN_CONTEXT_FEEDBACK_GUI_ROUTE.to_string(),
        agent_route: IN_CONTEXT_FEEDBACK_AGENT_ROUTE.to_string(),
        capture_tool_name: IN_CONTEXT_FEEDBACK_CAPTURE_TOOL.to_string(),
        readback_tool_name: IN_CONTEXT_FEEDBACK_READBACK_TOOL.to_string(),
    })
}

fn session_snapshot(session: &PlaySession) -> Result<ContextFeedbackSessionSnapshot, EngineError> {
    Ok(ContextFeedbackSessionSnapshot {
        play_session_state: session.state,
        play_session_fingerprint: stable_fingerprint(session)?,
        play_build_fingerprint: stable_fingerprint(&session.build)?,
        calyx_document_id: session.build.calyx_document_id.clone(),
        source_revision_id: session.build.source_revision_id.clone(),
        source_fingerprint: session.build.source_fingerprint.clone(),
        generation: session.generation,
        camera_rig: session.build.camera_rig,
        sim_seed: session.build.sim_seed,
        spawned_bodies: session.build.spawned_bodies.len(),
        visible_instances: session.build.visible_instance_ids.len(),
        draw_batches: session.build.draw_batches,
    })
}

fn annotation(
    ledger: &ContextFeedbackLedger,
    request: &ContextFeedbackCaptureRequest,
) -> Result<ContextFeedbackAnnotation, EngineError> {
    Ok(ContextFeedbackAnnotation {
        annotation_id: format!("annotation://issue1184/{}", request.feedback_id),
        motivation: "commenting".to_string(),
        body: ContextFeedbackBody {
            purpose: "commenting".to_string(),
            value: request.note.clone(),
            format: "text/plain".to_string(),
            creator: request.actor_id.clone(),
        },
        target: ContextFeedbackTarget {
            source: ledger.source_document.calyx_document_id.clone(),
            selector: ContextFeedbackSelector {
                selector_type: "WorldMarkerSelector".to_string(),
                marker_object_id: request.marker.target_object_id.clone(),
                marker_label: request.marker.label.clone(),
                coordinate_space: "world".to_string(),
                world_position: request.marker.world_position,
            },
            state: ContextFeedbackTargetState {
                source_revision_id: ledger.source_document.revision_id.clone(),
                source_document_fingerprint: stable_fingerprint(&ledger.source_document)?,
                play_session_fingerprint: ledger.session_snapshot.play_session_fingerprint.clone(),
                play_build_fingerprint: ledger.session_snapshot.play_build_fingerprint.clone(),
            },
        },
    })
}

fn world_state(
    ledger: &ContextFeedbackLedger,
    target: &EditorObject,
) -> Result<ContextFeedbackWorldState, EngineError> {
    Ok(ContextFeedbackWorldState {
        document_id: ledger.source_document.calyx_document_id.clone(),
        source_revision_id: ledger.source_document.revision_id.clone(),
        source_document_fingerprint: stable_fingerprint(&ledger.source_document)?,
        target_object_id: target.id.clone(),
        target_object_kind: target.kind.clone(),
        target_transform: target.transform,
        target_object_fingerprint: stable_fingerprint(target)?,
    })
}

fn repro(snapshot: &ContextFeedbackSessionSnapshot) -> ContextFeedbackRepro {
    ContextFeedbackRepro {
        camera_rig: snapshot.camera_rig,
        sim_seed: snapshot.sim_seed,
        generation: snapshot.generation,
        play_session_state: snapshot.play_session_state,
        play_session_fingerprint: snapshot.play_session_fingerprint.clone(),
        play_build_fingerprint: snapshot.play_build_fingerprint.clone(),
        spawned_bodies: snapshot.spawned_bodies,
        visible_instances: snapshot.visible_instances,
        draw_batches: snapshot.draw_batches,
    }
}

fn feedback_constellation(
    project_id: &str,
    request: &ContextFeedbackCaptureRequest,
    annotation: &ContextFeedbackAnnotation,
    screenshot: &ContextFeedbackScreenshotEvidence,
    world_state: &ContextFeedbackWorldState,
    source_fingerprint: String,
) -> Result<WorldMemoryConstellation, EngineError> {
    let constellation_id = format!("{project_id}::feedback::{}", request.feedback_id);
    let source_id = request.feedback_id.clone();
    let text = format!(
        "{} {} {} {}",
        request.note, request.severity, request.marker.label, request.marker.target_object_id
    );
    let structured = format!(
        "feedback {} actor {} target {} kind {} screenshot_sha {} screenshot_bytes {} annotation {} x {} y {} z {}",
        request.feedback_id,
        request.actor_id,
        request.marker.target_object_id,
        world_state.target_object_kind,
        screenshot.sha256,
        screenshot.size_bytes,
        annotation.annotation_id,
        request.marker.world_position.x,
        request.marker.world_position.y,
        request.marker.world_position.z
    );
    let text_lens = lens(text)?;
    let structured_lens = lens(structured)?;
    let slots = vec![
        typed_slot(
            WorldMemorySlotKind::Text,
            &source_id,
            Some(&text_lens),
            Vec::new(),
            [("source_lens", "Text".to_string())],
        ),
        typed_slot(
            WorldMemorySlotKind::Structured,
            &source_id,
            Some(&structured_lens),
            Vec::new(),
            [("source_lens", "Structured".to_string())],
        ),
        typed_slot(
            WorldMemorySlotKind::VectorSet,
            &source_id,
            None,
            vec![
                token_vector(&source_id, WorldMemoryLensKind::Text, &text_lens.terms),
                token_vector(
                    &source_id,
                    WorldMemoryLensKind::Structured,
                    &structured_lens.terms,
                ),
            ],
            [("vector_source", "context_feedback_token_terms".to_string())],
        ),
    ];
    validate_typed_slots(WorldMemorySourceKind::Feedback, &slots)?;
    Ok(WorldMemoryConstellation {
        constellation_id,
        world_id: project_id.to_string(),
        source_kind: WorldMemorySourceKind::Feedback,
        source_id,
        title: format!("Feedback {}", request.feedback_id),
        source_fingerprint,
        provenance_refs: vec![
            annotation.annotation_id.clone(),
            format!("screenshot://sha256/{}", screenshot.sha256),
        ],
        lenses: BTreeMap::from([
            (WorldMemoryLensKind::Text, text_lens),
            (WorldMemoryLensKind::Structured, structured_lens),
        ]),
        slots,
        reuse_prompt: None,
    })
}

fn feedback_index(
    project_id: &str,
    constellations: Vec<WorldMemoryConstellation>,
) -> Result<WorldMemoryIndex, EngineError> {
    let index = WorldMemoryIndex {
        schema: "litd.authoring.world_memory.v2.no_flatten_slots".to_string(),
        source_of_truth: "ContextFeedbackLedger.feedback_records persisted in Aster Graph CF"
            .to_string(),
        world_count: 1,
        constellation_count: constellations.len(),
        constellations,
        conflicts: Vec::new(),
    };
    if index
        .constellations
        .iter()
        .any(|constellation| constellation.world_id != project_id)
    {
        return invalid_context_feedback(
            "index.project",
            "feedback constellation project mismatch",
        );
    }
    validate_world_memory_index(&index)?;
    Ok(index)
}

fn loom_association(
    request: &ContextFeedbackCaptureRequest,
    existing: &[&ContextFeedbackRecord],
) -> Result<ContextFeedbackLoomAssociation, EngineError> {
    let query_terms = token_set(&request.note);
    let mut duplicates = Vec::new();
    let mut highest = 0.0_f32;
    for record in existing {
        if record.annotation.target.selector.marker_object_id != request.marker.target_object_id {
            continue;
        }
        let candidate = token_set(&record.annotation.body.value);
        let overlap = overlap_ratio(&query_terms, &candidate);
        highest = highest.max(overlap);
        if overlap >= 0.6 {
            duplicates.push(record.feedback_id.clone());
        }
    }
    Ok(ContextFeedbackLoomAssociation {
        association_id: format!("loom://issue1184/{}", request.feedback_id),
        source_feedback_id: request.feedback_id.clone(),
        duplicate_feedback_ids: duplicates,
        highest_overlap: highest,
        matched_target_object_id: request.marker.target_object_id.clone(),
        method: "calyx_loom.normalized_note_marker_overlap.v1".to_string(),
    })
}

fn read_screenshot(
    input: &ContextFeedbackScreenshotInput,
) -> Result<ContextFeedbackScreenshotEvidence, EngineError> {
    validate_screenshot_input(input)?;
    let bytes = fs::read(Path::new(&input.path)).map_err(|error| {
        context_feedback_error(
            "screenshot.read",
            format!("failed to read screenshot {}: {error}", input.path),
        )
    })?;
    if bytes.is_empty() {
        return invalid_context_feedback("screenshot.bytes", "screenshot file is empty");
    }
    let sha256 = sha256_hex(&bytes);
    if sha256 != input.expected_sha256 {
        return invalid_context_feedback(
            "screenshot.sha256",
            format!(
                "screenshot sha256 mismatch expected {} actual {}",
                input.expected_sha256, sha256
            ),
        );
    }
    Ok(ContextFeedbackScreenshotEvidence {
        source_path: input.path.clone(),
        media_type: input.media_type.clone(),
        size_bytes: bytes.len(),
        blob: screenshot_blob_ref(&sha256, bytes.len()),
        sha256,
    })
}

fn validate_event(
    event: &ContextFeedbackEvent,
    ledger: &ContextFeedbackLedger,
) -> Result<(), EngineError> {
    validate_single_line("event.id", &event.event_id)?;
    validate_single_line("event.actor", &event.actor_id)?;
    validate_single_line("event.code", &event.code)?;
    validate_single_line("event.details", &event.details)?;
    if event.sequence == 0 || event.code != code_for_action(event.action) {
        return invalid_context_feedback("event", "event sequence and code must match action");
    }
    match event.action {
        ContextFeedbackAction::SessionStarted => {
            if event.feedback.is_some() || event.actor_id != ledger.session.actor_id {
                return invalid_context_feedback("event.start", "start event payload is invalid");
            }
        }
        ContextFeedbackAction::FeedbackCaptured => {
            let record = event.feedback.as_ref().ok_or_else(|| {
                context_feedback_error("event.feedback", "feedback event needs a record")
            })?;
            if event.actor_id != record.actor_id {
                return invalid_context_feedback("event.feedback", "event actor mismatch");
            }
            validate_feedback_record(record)?;
        }
    }
    Ok(())
}

fn validate_feedback_record(record: &ContextFeedbackRecord) -> Result<(), EngineError> {
    validate_single_line("feedback.id", &record.feedback_id)?;
    validate_single_line("feedback.actor", &record.actor_id)?;
    validate_single_line("feedback.severity", &record.severity)?;
    validate_annotation(&record.annotation)?;
    validate_screenshot_evidence(&record.screenshot)?;
    if record.world_state.target_object_id != record.annotation.target.selector.marker_object_id
        || record.world_state.source_document_fingerprint
            != record.annotation.target.state.source_document_fingerprint
        || record.repro.play_session_fingerprint
            != record.annotation.target.state.play_session_fingerprint
        || record.editor_route != IN_CONTEXT_FEEDBACK_GUI_ROUTE
        || record.agent_route != IN_CONTEXT_FEEDBACK_AGENT_ROUTE
        || !record.sextant.self_found
        || record.sextant.self_constellation_id != record.constellation.constellation_id
        || record.sextant.self_hit_rank == 0
        || record.loom.source_feedback_id != record.feedback_id
    {
        return invalid_context_feedback(
            "feedback.record",
            "feedback record readbacks are inconsistent",
        );
    }
    validate_world_memory_index(&feedback_index(
        &record.constellation.world_id,
        vec![record.constellation.clone()],
    )?)?;
    Ok(())
}

fn validate_annotation(annotation: &ContextFeedbackAnnotation) -> Result<(), EngineError> {
    validate_single_line("annotation.id", &annotation.annotation_id)?;
    validate_single_line("annotation.motivation", &annotation.motivation)?;
    validate_single_line("annotation.body", &annotation.body.value)?;
    validate_single_line("annotation.target", &annotation.target.source)?;
    validate_single_line(
        "annotation.selector.target",
        &annotation.target.selector.marker_object_id,
    )?;
    validate_single_line(
        "annotation.selector.label",
        &annotation.target.selector.marker_label,
    )?;
    if annotation.motivation != "commenting"
        || annotation.body.purpose != "commenting"
        || annotation.body.format != "text/plain"
        || annotation.target.selector.coordinate_space != "world"
    {
        return invalid_context_feedback("annotation", "annotation body/target semantics invalid");
    }
    Ok(())
}

fn validate_screenshot_evidence(
    screenshot: &ContextFeedbackScreenshotEvidence,
) -> Result<(), EngineError> {
    validate_single_line("screenshot.path", &screenshot.source_path)?;
    validate_single_line("screenshot.media_type", &screenshot.media_type)?;
    validate_sha256("screenshot.sha256", &screenshot.sha256)?;
    if screenshot.media_type != "image/png" || !screenshot_blob_manifest_ok(screenshot) {
        return invalid_context_feedback(
            "screenshot.blob",
            "screenshot blob manifest must be chunked and match sha256",
        );
    }
    Ok(())
}

fn validate_session_request(request: &ContextFeedbackSessionRequest) -> Result<(), EngineError> {
    validate_single_line("request.ledger_id", &request.ledger_id)?;
    validate_single_line("request.session_id", &request.session_id)?;
    validate_single_line("request.project_id", &request.project_id)?;
    validate_single_line("request.actor_id", &request.actor_id)?;
    validate_single_line("request.correlation_id", &request.correlation_id)?;
    validate_traceparent(&request.traceparent)?;
    if request.max_feedback_count == 0 {
        return invalid_context_feedback("request.max_feedback_count", "limit must be non-zero");
    }
    Ok(())
}

fn validate_capture_request(request: &ContextFeedbackCaptureRequest) -> Result<(), EngineError> {
    validate_single_line("feedback.id", &request.feedback_id)?;
    validate_single_line("feedback.actor", &request.actor_id)?;
    validate_single_line("feedback.note", &request.note)?;
    validate_single_line("feedback.severity", &request.severity)?;
    validate_single_line("marker.target", &request.marker.target_object_id)?;
    validate_single_line("marker.label", &request.marker.label)?;
    validate_screenshot_input(&request.screenshot)
}

fn validate_screenshot_input(input: &ContextFeedbackScreenshotInput) -> Result<(), EngineError> {
    validate_single_line("screenshot.path", &input.path)?;
    validate_single_line("screenshot.media_type", &input.media_type)?;
    validate_sha256("screenshot.expected_sha256", &input.expected_sha256)?;
    if input.media_type != "image/png" {
        return invalid_context_feedback("screenshot.media_type", "only image/png is accepted");
    }
    Ok(())
}

fn validate_session_snapshot(snapshot: &ContextFeedbackSessionSnapshot) -> Result<(), EngineError> {
    validate_single_line("snapshot.document_id", &snapshot.calyx_document_id)?;
    validate_single_line("snapshot.source_revision", &snapshot.source_revision_id)?;
    validate_single_line("snapshot.source_fingerprint", &snapshot.source_fingerprint)?;
    validate_single_line(
        "snapshot.session_fingerprint",
        &snapshot.play_session_fingerprint,
    )?;
    validate_single_line(
        "snapshot.build_fingerprint",
        &snapshot.play_build_fingerprint,
    )?;
    if snapshot.play_session_state != PlaySessionState::Running
        || snapshot.spawned_bodies == 0
        || snapshot.visible_instances == 0
        || snapshot.draw_batches == 0
    {
        return invalid_context_feedback(
            "snapshot",
            "context-feedback play snapshot must be running and renderable",
        );
    }
    Ok(())
}

fn feedback_records(ledger: &ContextFeedbackLedger) -> Vec<&ContextFeedbackRecord> {
    ledger
        .events
        .iter()
        .filter_map(|event| event.feedback.as_ref())
        .collect()
}

fn lens(text: String) -> Result<WorldMemoryLens, EngineError> {
    let terms = token_counts(&text);
    if terms.is_empty() {
        return invalid_context_feedback("lens.terms", "feedback lens has no searchable terms");
    }
    Ok(WorldMemoryLens { text, terms })
}

fn token_counts(text: &str) -> BTreeMap<String, u32> {
    let mut counts = BTreeMap::new();
    for token in text
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| token.to_ascii_lowercase())
    {
        *counts.entry(token).or_insert(0) += 1;
    }
    counts
}

fn token_set(text: &str) -> BTreeSet<String> {
    token_counts(text).into_keys().collect()
}

fn overlap_ratio(left: &BTreeSet<String>, right: &BTreeSet<String>) -> f32 {
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let overlap = left.intersection(right).count() as f32;
    overlap / left.len().max(right.len()) as f32
}

fn token_vector(
    source_id: &str,
    source_lens: WorldMemoryLensKind,
    terms: &BTreeMap<String, u32>,
) -> WorldMemoryFeatureVector {
    let mut values = vec![0_i32; TOKEN_VECTOR_DIMENSION];
    for (term, count) in terms {
        values[stable_bucket(term, TOKEN_VECTOR_DIMENSION)] +=
            i32::try_from(*count).unwrap_or(i32::MAX);
    }
    WorldMemoryFeatureVector {
        vector_id: format!("{source_id}::{source_lens:?}::context_feedback_terms"),
        source_lens,
        dimension: TOKEN_VECTOR_DIMENSION,
        values,
    }
}

fn stable_bucket(value: &str, dimension: usize) -> usize {
    let digest = Sha256::digest(value.as_bytes());
    let mut first = [0_u8; 8];
    first.copy_from_slice(&digest[..8]);
    (u64::from_be_bytes(first) as usize) % dimension
}

fn screenshot_blob_manifest_ok(screenshot: &ContextFeedbackScreenshotEvidence) -> bool {
    screenshot.blob.sha256 == screenshot.sha256
        && screenshot.blob.total_bytes == screenshot.size_bytes
        && screenshot.blob.chunk_size_bytes > 0
        && screenshot.blob.chunk_count > 0
        && screenshot
            .blob
            .chunk_row_prefix
            .starts_with("play/context_feedback/screenshot/")
}

pub(crate) fn screenshot_blob_ref(
    sha256: &str,
    total_bytes: usize,
) -> ContextFeedbackScreenshotBlobRef {
    const CHUNK_SIZE_BYTES: usize = 256 * 1024;
    ContextFeedbackScreenshotBlobRef {
        blob_id: format!("screenshot://sha256/{sha256}"),
        chunk_row_prefix: format!("play/context_feedback/screenshot/{sha256}/chunk/"),
        chunk_count: total_bytes.div_ceil(CHUNK_SIZE_BYTES),
        chunk_size_bytes: CHUNK_SIZE_BYTES,
        total_bytes,
        sha256: sha256.to_string(),
    }
}

fn validate_sha256(field: &str, value: &str) -> Result<(), EngineError> {
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return invalid_context_feedback(field, "sha256 must be 64 hex characters");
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
        return invalid_context_feedback(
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

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn event_id(session_id: &str, sequence: usize, action: ContextFeedbackAction) -> String {
    format!(
        "{session_id}.event.{sequence:04}.{}",
        code_for_action(action).to_ascii_lowercase()
    )
}

fn code_for_action(action: ContextFeedbackAction) -> &'static str {
    match action {
        ContextFeedbackAction::SessionStarted => "LITD-CONTEXT-FEEDBACK-SESSION-STARTED",
        ContextFeedbackAction::FeedbackCaptured => "LITD-CONTEXT-FEEDBACK-CAPTURED",
    }
}

fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return invalid_context_feedback(field, "value must be non-empty and single-line");
    }
    Ok(())
}

fn invalid_context_feedback<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(context_feedback_error(field, reason))
}

fn context_feedback_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    let field = format!("editor.context_feedback.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        field = %field,
        reason = %reason,
        code = "LITD-CONTEXT-FEEDBACK-VALIDATION",
        "context feedback rejected"
    );
    EngineError::UiRenderInvalidConfig { field, reason }
}

#[cfg(test)]
#[path = "in_context_feedback_tests.rs"]
mod tests;
