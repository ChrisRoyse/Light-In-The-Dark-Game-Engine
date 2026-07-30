//! Grounded Calyx Trigger content adapted into a validated editor-only ECA suggestion.

use litd_engine::{
    EngineError,
    calyx_content::{EngineCalyxContentStore, EngineContentKind},
    calyx_content_measurement_absent::addon_absent_content_measurement,
    calyx_editor_intelligence::{
        EngineEditorAuthoringRequest, EngineEditorDraft, EngineEditorDraftKind,
        draft_editor_content,
    },
    calyx_persistence::EngineCalyxDatabase,
};
use serde::{Deserialize, Serialize};

use crate::{
    history::stable_fingerprint, mcp_trigger_tools::EcaGraph, trigger_editor::TriggerEditorProject,
};

pub const TRIGGER_DRAFT_CONTENT_SCHEMA: &str = "litd.editor.trigger_draft_content.v1";
pub const TRIGGER_DRAFT_SUGGESTION_SCHEMA: &str = "litd.editor.trigger_draft_suggestion.v1";
pub const TRIGGER_DRAFT_COMMIT_POLICY: &str =
    "preview_only; human review and an explicit trigger-editor commit are required";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundedTriggerDraftRequest {
    pub action_id: String,
    pub semantic_index_id: String,
    pub prompt: String,
    pub draft_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerDraftContentPayload {
    pub schema: String,
    pub draft_kind: EngineEditorDraftKind,
    pub graph: EcaGraph,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerDraftCommitSemantics {
    PreviewOnly,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerDraftProvenance {
    pub base_content_id: String,
    pub base_cx_id: String,
    pub source_path: String,
    pub source_input_sha256: String,
    pub lowered_fingerprint: String,
    pub semantic_provenance_refs: Vec<String>,
    pub intelligence_action_id: String,
    pub intelligence_ledger_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundedTriggerDraftSuggestion {
    pub schema: String,
    pub draft_id: String,
    pub draft_kind: EngineEditorDraftKind,
    pub graph: EcaGraph,
    pub provenance: TriggerDraftProvenance,
    pub source_project_fingerprint: String,
    pub candidate_project_fingerprint: String,
    pub commit_semantics: TriggerDraftCommitSemantics,
    pub committed: bool,
    pub commit_policy: String,
    pub suggestion_fingerprint: String,
}

pub fn suggest_grounded_trigger_draft(
    database: &EngineCalyxDatabase,
    project: &TriggerEditorProject,
    request: &GroundedTriggerDraftRequest,
) -> Result<GroundedTriggerDraftSuggestion, EngineError> {
    project.validate()?;
    let source_project_fingerprint = project.stable_fingerprint()?;
    let stored = draft_editor_content(
        database,
        EngineEditorAuthoringRequest {
            action_id: request.action_id.clone(),
            semantic_index_id: request.semantic_index_id.clone(),
            prompt: request.prompt.clone(),
            draft_kind: EngineEditorDraftKind::Trigger,
            draft_id: request.draft_id.clone(),
        },
    )
    .map_err(|error| trigger_draft_error("intelligence", error.to_string()))?;
    let draft: EngineEditorDraft = serde_json::from_value(stored.ledger.payload.clone())
        .map_err(|error| trigger_draft_error("intelligence.payload", error.to_string()))?;
    if draft.draft_kind != EngineEditorDraftKind::Trigger || draft.draft_id != request.draft_id {
        return Err(trigger_draft_error(
            "intelligence.draft",
            "stored intelligence draft identity does not match the Trigger request",
        ));
    }

    let store = EngineCalyxContentStore::with_measurement_config(
        database.clone(),
        addon_absent_content_measurement("editor-trigger-draft-read"),
    );
    let source = store
        .get_content_for_editor(EngineContentKind::Trigger, &draft.base_content_id)
        .map_err(|error| trigger_draft_error("source_content", error.to_string()))?;
    if source.payload != draft.payload {
        return Err(trigger_draft_error(
            "source_content.payload",
            "intelligence draft payload differs from the retrieved Trigger content row",
        ));
    }
    let payload: TriggerDraftContentPayload = serde_json::from_value(source.payload.clone())
        .map_err(|error| trigger_draft_error("source_content.payload", error.to_string()))?;
    validate_content_payload(&payload)?;

    let mut graph = payload.graph;
    graph.trigger_id = request.draft_id.clone();
    if graph.wasm_escape.is_some() {
        return Err(trigger_draft_error(
            "graph.wasm_escape",
            "grounded Trigger suggestions must use first-class ECA nodes",
        ));
    }
    let mut candidate_project = project.clone();
    candidate_project.graphs.push(graph.clone());
    candidate_project.validate()?;
    let candidate_project_fingerprint = candidate_project.stable_fingerprint()?;
    if project.stable_fingerprint()? != source_project_fingerprint {
        return Err(trigger_draft_error(
            "commit_semantics",
            "Trigger project changed while producing a preview-only suggestion",
        ));
    }

    let mut suggestion = GroundedTriggerDraftSuggestion {
        schema: TRIGGER_DRAFT_SUGGESTION_SCHEMA.to_string(),
        draft_id: request.draft_id.clone(),
        draft_kind: EngineEditorDraftKind::Trigger,
        graph,
        provenance: TriggerDraftProvenance {
            base_content_id: source.id,
            base_cx_id: source.cx_id,
            source_path: source.source_path,
            source_input_sha256: source.input_sha256,
            lowered_fingerprint: source.lowering.fingerprint,
            semantic_provenance_refs: draft.provenance_refs,
            intelligence_action_id: stored.ledger.action_id,
            intelligence_ledger_fingerprint: stored.ledger.result_fingerprint,
        },
        source_project_fingerprint,
        candidate_project_fingerprint,
        commit_semantics: TriggerDraftCommitSemantics::PreviewOnly,
        committed: false,
        commit_policy: TRIGGER_DRAFT_COMMIT_POLICY.to_string(),
        suggestion_fingerprint: String::new(),
    };
    suggestion.suggestion_fingerprint = suggestion_fingerprint(&suggestion)?;
    validate_grounded_trigger_draft_suggestion(project, &suggestion)?;
    Ok(suggestion)
}

pub fn validate_grounded_trigger_draft_suggestion(
    project: &TriggerEditorProject,
    suggestion: &GroundedTriggerDraftSuggestion,
) -> Result<(), EngineError> {
    project.validate()?;
    if suggestion.schema != TRIGGER_DRAFT_SUGGESTION_SCHEMA
        || suggestion.draft_kind != EngineEditorDraftKind::Trigger
        || suggestion.draft_id != suggestion.graph.trigger_id
    {
        return Err(trigger_draft_error(
            "suggestion.identity",
            "Trigger suggestion schema, kind, draft id, and graph id must agree",
        ));
    }
    if suggestion.committed
        || suggestion.commit_semantics != TriggerDraftCommitSemantics::PreviewOnly
        || suggestion.commit_policy != TRIGGER_DRAFT_COMMIT_POLICY
    {
        return Err(trigger_draft_error(
            "suggestion.commit_semantics",
            "Trigger suggestions must remain preview-only until an explicit human commit",
        ));
    }
    if suggestion.graph.wasm_escape.is_some() {
        return Err(trigger_draft_error(
            "suggestion.graph.wasm_escape",
            "grounded Trigger suggestions must use first-class ECA nodes",
        ));
    }
    validate_provenance(&suggestion.provenance)?;
    if project.stable_fingerprint()? != suggestion.source_project_fingerprint {
        return Err(trigger_draft_error(
            "suggestion.source_project_fingerprint",
            "Trigger project changed after this suggestion was grounded",
        ));
    }
    let mut candidate_project = project.clone();
    candidate_project.graphs.push(suggestion.graph.clone());
    candidate_project.validate()?;
    if candidate_project.stable_fingerprint()? != suggestion.candidate_project_fingerprint {
        return Err(trigger_draft_error(
            "suggestion.candidate_project_fingerprint",
            "validated candidate Trigger project fingerprint changed",
        ));
    }
    if suggestion.suggestion_fingerprint.trim().is_empty()
        || suggestion_fingerprint(suggestion)? != suggestion.suggestion_fingerprint
    {
        return Err(trigger_draft_error(
            "suggestion.fingerprint",
            "Trigger suggestion fingerprint is missing or mismatched",
        ));
    }
    Ok(())
}

pub fn accept_grounded_trigger_draft(
    project: &mut TriggerEditorProject,
    suggestion: &GroundedTriggerDraftSuggestion,
) -> Result<EcaGraph, EngineError> {
    validate_grounded_trigger_draft_suggestion(project, suggestion)?;
    let before = project.clone();
    project.graphs.push(suggestion.graph.clone());
    if let Err(error) = project.validate() {
        *project = before;
        return Err(error);
    }
    if project.stable_fingerprint()? != suggestion.candidate_project_fingerprint {
        *project = before;
        return Err(trigger_draft_error(
            "accept.candidate_project_fingerprint",
            "accepted Trigger project differs from the validated preview candidate",
        ));
    }
    Ok(suggestion.graph.clone())
}

fn validate_content_payload(payload: &TriggerDraftContentPayload) -> Result<(), EngineError> {
    if payload.schema != TRIGGER_DRAFT_CONTENT_SCHEMA
        || payload.draft_kind != EngineEditorDraftKind::Trigger
    {
        return Err(trigger_draft_error(
            "source_content.payload",
            "grounded content must be a versioned Trigger draft payload",
        ));
    }
    Ok(())
}

fn validate_provenance(provenance: &TriggerDraftProvenance) -> Result<(), EngineError> {
    if provenance.base_content_id.trim().is_empty()
        || provenance.base_cx_id.trim().is_empty()
        || provenance.source_path.trim().is_empty()
        || provenance.source_input_sha256.trim().is_empty()
        || provenance.lowered_fingerprint.trim().is_empty()
        || provenance.semantic_provenance_refs.is_empty()
        || provenance.intelligence_action_id.trim().is_empty()
        || provenance.intelligence_ledger_fingerprint.trim().is_empty()
    {
        return Err(trigger_draft_error(
            "suggestion.provenance",
            "Trigger suggestion requires complete Calyx and intelligence provenance",
        ));
    }
    Ok(())
}

fn suggestion_fingerprint(
    suggestion: &GroundedTriggerDraftSuggestion,
) -> Result<String, EngineError> {
    let mut preimage = suggestion.clone();
    preimage.suggestion_fingerprint.clear();
    stable_fingerprint(&preimage)
}

fn trigger_draft_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.trigger_draft.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "trigger_draft_suggestion_tests.rs"]
mod tests;
