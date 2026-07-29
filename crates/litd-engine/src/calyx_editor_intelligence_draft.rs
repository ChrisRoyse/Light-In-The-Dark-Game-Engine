use std::collections::BTreeSet;

use serde_json::json;

use super::{
    EngineEditorAuthoringRequest, EngineEditorDraft, EngineEditorDraftKind,
    EngineEditorIntelligenceError,
};
use crate::{
    calyx_content::EngineCalyxContentStore,
    calyx_content_measurement_absent::addon_absent_content_measurement,
    calyx_persistence::EngineCalyxDatabase,
    calyx_semantic::EngineCalyxSemanticHit,
};

pub(super) fn draft_from_hit(
    database: &EngineCalyxDatabase,
    request: &EngineEditorAuthoringRequest,
    hit: &EngineCalyxSemanticHit,
) -> Result<EngineEditorDraft, EngineEditorIntelligenceError> {
    let terms = prompt_terms(&request.prompt);
    let payload = if request.draft_kind == EngineEditorDraftKind::Trigger {
        let store = EngineCalyxContentStore::with_measurement_config(
            database.clone(),
            addon_absent_content_measurement("editor-intelligence-trigger-read"),
        );
        let source = store.get_content_for_editor(hit.kind, &hit.id)?;
        if source.cx_id != hit.cx_id || source.input_sha256 != hit.source_fingerprint {
            return Err(EngineEditorIntelligenceError::InvalidInput {
                field: "trigger_source".to_string(),
                reason:
                    "semantic hit provenance does not match the retrieved Trigger content row"
                        .to_string(),
            });
        }
        source.payload
    } else {
        json!({
            "draft_id": request.draft_id,
            "draft_kind": request.draft_kind.as_str(),
            "base_content_id": hit.id,
            "display_name": format!("Draft {} {}", request.draft_kind.as_str(), request.draft_id),
            "summary": request.prompt.trim(),
            "grounded_delta_terms": terms,
        })
    };
    Ok(EngineEditorDraft {
        draft_id: request.draft_id.clone(),
        draft_kind: request.draft_kind,
        base_content_id: hit.id.clone(),
        base_display_name: hit.display_name.clone(),
        payload,
        provenance_refs: hit
            .provenance_refs
            .iter()
            .map(|reference| format!("{}#{}", reference.source_path, reference.input_sha256))
            .collect(),
        warnings: Vec::new(),
    })
}

fn prompt_terms(prompt: &str) -> Vec<String> {
    let mut terms = BTreeSet::new();
    let mut current = String::new();
    for ch in prompt.chars() {
        if ch.is_ascii_alphanumeric() {
            current.push(ch.to_ascii_lowercase());
        } else if current.len() >= 2 {
            terms.insert(std::mem::take(&mut current));
        } else {
            current.clear();
        }
    }
    if current.len() >= 2 {
        terms.insert(current);
    }
    terms.into_iter().collect()
}
