use litd_editor::play::validate_document_playability;
use litd_engine::EngineError;

use litd_editor::history::EditorDocument;

pub(super) const NO_ACTIVE_WORLD_SUMMARY: &str =
    "Draft only. Create World or Load persisted before Package, Publish, or Host.";
pub(super) const READY_SUMMARY: &str =
    "Ready: verify, package, publish, and host the active world.";
pub(super) const BLOCKED_SUMMARY: &str =
    "Delivery actions are disabled until a persisted playable world is active.";

pub(super) fn error_for(document: &EditorDocument) -> Option<EngineError> {
    validate_document_playability(document).err()
}

pub(super) fn missing_active_world_error() -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: "editor.world_delivery.active_world".to_string(),
        reason: "create or load a persisted world before delivery actions become available"
            .to_string(),
    }
}

/// Truthful one-line status for the delivery chrome (#1906).
pub(super) fn summary_for(has_active_record: bool, ready: bool) -> &'static str {
    match (has_active_record, ready) {
        (false, _) => NO_ACTIVE_WORLD_SUMMARY,
        (true, true) => READY_SUMMARY,
        (true, false) => BLOCKED_SUMMARY,
    }
}

#[cfg(all(test, feature = "full-tests"))]
mod tests {
    use super::*;

    #[test]
    fn issue1906_delivery_copy_is_truthful_without_active_record() {
        assert_eq!(summary_for(false, false), NO_ACTIVE_WORLD_SUMMARY);
        assert_eq!(summary_for(false, true), NO_ACTIVE_WORLD_SUMMARY);
        let error = missing_active_world_error().to_string();
        assert!(error.contains("persisted world"), "{error}");
    }

    #[test]
    fn issue1906_delivery_copy_is_truthful_with_active_record() {
        assert_eq!(summary_for(true, true), READY_SUMMARY);
        assert_eq!(summary_for(true, false), BLOCKED_SUMMARY);
    }
}
