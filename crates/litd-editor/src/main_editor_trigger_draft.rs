//! Grounded Trigger preview controls with explicit Accept/Discard boundaries.

use std::path::PathBuf;

use egui::RichText;
use litd_editor::trigger_draft_suggestion::{
    GroundedTriggerDraftRequest, GroundedTriggerDraftSuggestion, accept_grounded_trigger_draft,
    suggest_grounded_trigger_draft,
};
use litd_engine::calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig};

use super::{EditorShellRuntime, GOLD, GOOD, TEXT, TEXT_DIM};

#[derive(Debug, Clone)]
pub(super) struct TriggerDraftUiState {
    vault_path_input: String,
    semantic_index_id_input: String,
    prompt_input: String,
    draft_id_input: String,
    pending: Option<GroundedTriggerDraftSuggestion>,
    status: String,
}

impl Default for TriggerDraftUiState {
    fn default() -> Self {
        Self {
            vault_path_input: String::new(),
            semantic_index_id_input: String::new(),
            prompt_input: "when a footman dies, spawn a skeleton".to_string(),
            draft_id_input: "trg_footman_dies_spawn_skeleton_draft".to_string(),
            pending: None,
            status: "no pending Trigger draft".to_string(),
        }
    }
}

pub(super) fn trigger_draft_controls(ui: &mut egui::Ui, runtime: &mut EditorShellRuntime) {
    egui::CollapsingHeader::new("Grounded Trigger draft")
        .default_open(runtime.trigger_draft.pending.is_some())
        .show(ui, |ui| {
            ui.label(
                RichText::new(
                    "Preview only. Grounding writes a Calyx provenance ledger; Accept changes the unsaved project.",
                )
                .size(10.0)
                .color(TEXT_DIM),
            );
            input_row(
                ui,
                "Calyx vault",
                &mut runtime.trigger_draft.vault_path_input,
            );
            input_row(
                ui,
                "Semantic index",
                &mut runtime.trigger_draft.semantic_index_id_input,
            );
            input_row(
                ui,
                "Draft id",
                &mut runtime.trigger_draft.draft_id_input,
            );
            ui.label(RichText::new("Prompt").size(10.0).color(TEXT_DIM));
            ui.add(
                egui::TextEdit::multiline(&mut runtime.trigger_draft.prompt_input)
                    .desired_rows(2),
            );
            if ui
                .add(egui::Button::new("Ground preview (ledger write)").small())
                .clicked()
            {
                request_preview(runtime);
            }
            pending_preview(ui, runtime);
            ui.label(
                RichText::new(&runtime.trigger_draft.status)
                    .size(10.0)
                    .color(if runtime.trigger_draft.pending.is_some() {
                        GOOD
                    } else {
                        TEXT_DIM
                    }),
            );
        });
}

fn input_row(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(10.0).color(TEXT_DIM));
        ui.add(egui::TextEdit::singleline(value).desired_width(250.0));
    });
}

fn pending_preview(ui: &mut egui::Ui, runtime: &mut EditorShellRuntime) {
    let Some(suggestion) = runtime.trigger_draft.pending.as_ref() else {
        return;
    };
    ui.group(|ui| {
        ui.label(
            RichText::new(&suggestion.graph.display_name)
                .size(12.0)
                .strong()
                .color(GOLD),
        );
        ui.label(
            RichText::new(format!(
                "{} events / {} conditions / {} actions",
                suggestion.graph.events.len(),
                suggestion.graph.conditions.len(),
                suggestion.graph.actions.len()
            ))
            .size(10.0)
            .color(TEXT),
        );
        ui.label(
            RichText::new(format!(
                "source={} fingerprint={}",
                suggestion.provenance.base_content_id,
                short_fingerprint(&suggestion.suggestion_fingerprint)
            ))
            .size(10.0)
            .color(TEXT_DIM),
        );
        ui.label(
            RichText::new(&suggestion.commit_policy)
                .size(10.0)
                .color(TEXT_DIM),
        );
    });
    let mut accept_requested = false;
    let mut discard_requested = false;
    ui.horizontal(|ui| {
        if ui.small_button("Accept into unsaved project").clicked() {
            accept_requested = true;
        }
        if ui.small_button("Discard preview").clicked() {
            discard_requested = true;
        }
    });
    if accept_requested {
        accept_pending(runtime);
    } else if discard_requested {
        discard_pending(runtime);
    }
}

fn request_preview(runtime: &mut EditorShellRuntime) {
    let vault_text = runtime.trigger_draft.vault_path_input.trim();
    if vault_text.is_empty()
        || runtime
            .trigger_draft
            .semantic_index_id_input
            .trim()
            .is_empty()
        || runtime.trigger_draft.prompt_input.trim().is_empty()
        || runtime.trigger_draft.draft_id_input.trim().is_empty()
    {
        preview_failure(
            runtime,
            "vault, semantic index, prompt, and draft id are required".to_string(),
        );
        return;
    }
    let vault_path = PathBuf::from(vault_text);
    if !vault_path.is_dir() {
        preview_failure(
            runtime,
            format!("Calyx vault must already exist: {}", vault_path.display()),
        );
        return;
    }
    let database =
        match EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_path)) {
            Ok(database) => database,
            Err(error) => {
                preview_failure(runtime, error.to_string());
                return;
            }
        };
    let request = GroundedTriggerDraftRequest {
        action_id: format!(
            "trigger-draft-{}",
            runtime.trigger_draft.draft_id_input.trim()
        ),
        semantic_index_id: runtime
            .trigger_draft
            .semantic_index_id_input
            .trim()
            .to_string(),
        prompt: runtime.trigger_draft.prompt_input.trim().to_string(),
        draft_id: runtime.trigger_draft.draft_id_input.trim().to_string(),
    };
    match suggest_grounded_trigger_draft(&database, &runtime.trigger_editor_project, &request) {
        Ok(suggestion) => {
            runtime.trigger_draft.status =
                format!("preview ready: {} (project unchanged)", suggestion.draft_id);
            runtime.trigger_draft.pending = Some(suggestion);
        }
        Err(error) => preview_failure(runtime, error.to_string()),
    }
}

fn accept_pending(runtime: &mut EditorShellRuntime) {
    let Some(suggestion) = runtime.trigger_draft.pending.clone() else {
        preview_failure(runtime, "no pending Trigger preview".to_string());
        return;
    };
    match accept_grounded_trigger_draft(&mut runtime.trigger_editor_project, &suggestion) {
        Ok(graph) => {
            if let Err(error) = runtime.trigger_editor_project.synchronize() {
                preview_failure(runtime, error.to_string());
                return;
            }
            runtime.trigger_editor_selected_graph = runtime
                .trigger_editor_project
                .graphs
                .len()
                .saturating_sub(1);
            runtime.mark_trigger_editor_dirty();
            runtime.trigger_draft.pending = None;
            runtime.trigger_draft.status = format!(
                "accepted {} into unsaved project; use Save to persist",
                graph.trigger_id
            );
            runtime.trigger_editor_last_action = runtime.trigger_draft.status.clone();
        }
        Err(error) => preview_failure(runtime, error.to_string()),
    }
}

fn discard_pending(runtime: &mut EditorShellRuntime) {
    match runtime.trigger_draft.pending.take() {
        Some(suggestion) => {
            runtime.trigger_draft.status = format!(
                "discarded {} preview; project unchanged",
                suggestion.draft_id
            );
            runtime.trigger_editor_last_action = runtime.trigger_draft.status.clone();
        }
        None => preview_failure(runtime, "no pending Trigger preview".to_string()),
    }
}

fn preview_failure(runtime: &mut EditorShellRuntime, error: String) {
    runtime.trigger_draft.status = format!("Trigger draft failed: {error}");
    runtime.trigger_editor_last_action = runtime.trigger_draft.status.clone();
    tracing::error!(error = %error, "grounded Trigger draft action failed");
}

fn short_fingerprint(fingerprint: &str) -> &str {
    fingerprint.get(..12).unwrap_or(fingerprint)
}

#[cfg(test)]
mod tests {
    use litd_editor::{
        history::stable_fingerprint,
        trigger_draft_suggestion::{
            GroundedTriggerDraftSuggestion, TRIGGER_DRAFT_COMMIT_POLICY,
            TRIGGER_DRAFT_SUGGESTION_SCHEMA, TriggerDraftCommitSemantics, TriggerDraftProvenance,
        },
    };
    use litd_engine::calyx_editor_intelligence::EngineEditorDraftKind;

    use super::*;

    #[test]
    fn accept_marks_unsaved_project_dirty_but_does_not_save_it() {
        let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
        runtime.trigger_editor_file.dirty = false;
        runtime.trigger_draft.pending = Some(suggestion(&runtime));
        let before_len = runtime.trigger_editor_project.graphs.len();
        let before_association = runtime
            .trigger_editor_project
            .world_project()
            .trigger_association_fingerprint
            .clone();
        let before_generation = runtime.trigger_editor_generation;

        accept_pending(&mut runtime);

        assert_eq!(runtime.trigger_editor_project.graphs.len(), before_len + 1);
        assert_eq!(
            runtime.trigger_editor_generation,
            before_generation.wrapping_add(1)
        );
        assert!(runtime.trigger_editor_file.dirty);
        assert!(runtime.trigger_draft.pending.is_none());
        assert!(runtime.trigger_draft.status.contains("use Save to persist"));
        assert_ne!(
            runtime
                .trigger_editor_project
                .world_project()
                .trigger_association_fingerprint,
            before_association
        );
        litd_editor::mcp_project_tools::validate_litdworld_project(
            runtime.trigger_editor_project.world_project(),
        )
        .unwrap();
    }

    #[test]
    fn discard_clears_preview_without_mutating_or_dirtying_project() {
        let mut runtime = EditorShellRuntime::new(1920, 1080).unwrap();
        runtime.trigger_editor_file.dirty = false;
        runtime.trigger_draft.pending = Some(suggestion(&runtime));
        let before = runtime.trigger_editor_project.clone();
        let before_generation = runtime.trigger_editor_generation;

        discard_pending(&mut runtime);

        assert_eq!(runtime.trigger_editor_project, before);
        assert_eq!(runtime.trigger_editor_generation, before_generation);
        assert!(!runtime.trigger_editor_file.dirty);
        assert!(runtime.trigger_draft.pending.is_none());
        assert!(runtime.trigger_draft.status.contains("project unchanged"));
    }

    fn suggestion(runtime: &EditorShellRuntime) -> GroundedTriggerDraftSuggestion {
        let source_project_fingerprint =
            runtime.trigger_editor_project.stable_fingerprint().unwrap();
        let mut graph = runtime.trigger_editor_project.graphs[0].clone();
        graph.trigger_id = "trg_issue728_ui_preview".to_string();
        graph.display_name = "Issue 728 UI Preview".to_string();
        let mut candidate = runtime.trigger_editor_project.clone();
        candidate.graphs.push(graph.clone());
        candidate.validate().unwrap();
        let candidate_project_fingerprint = candidate.stable_fingerprint().unwrap();
        let mut suggestion = GroundedTriggerDraftSuggestion {
            schema: TRIGGER_DRAFT_SUGGESTION_SCHEMA.to_string(),
            draft_id: graph.trigger_id.clone(),
            draft_kind: EngineEditorDraftKind::Trigger,
            graph,
            provenance: TriggerDraftProvenance {
                base_content_id: "trigger.issue728.source".to_string(),
                base_cx_id: "cx-issue728".to_string(),
                source_path: "test://issue728/source".to_string(),
                source_input_sha256: "source-sha".to_string(),
                lowered_fingerprint: "lowered-fingerprint".to_string(),
                semantic_provenance_refs: vec!["test://issue728/source#sha".to_string()],
                intelligence_action_id: "issue728-ui-action".to_string(),
                intelligence_ledger_fingerprint: "ledger-fingerprint".to_string(),
            },
            source_project_fingerprint,
            candidate_project_fingerprint,
            commit_semantics: TriggerDraftCommitSemantics::PreviewOnly,
            committed: false,
            commit_policy: TRIGGER_DRAFT_COMMIT_POLICY.to_string(),
            suggestion_fingerprint: String::new(),
        };
        suggestion.suggestion_fingerprint = stable_fingerprint(&suggestion).unwrap();
        suggestion
    }
}
