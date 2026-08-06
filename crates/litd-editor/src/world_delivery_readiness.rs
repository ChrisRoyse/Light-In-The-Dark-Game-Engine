use litd_editor::play::validate_document_playability;
use litd_engine::EngineError;

use litd_editor::history::EditorDocument;

pub(super) fn error_for(document: &EditorDocument) -> Option<EngineError> {
    validate_document_playability(document).err()
}
