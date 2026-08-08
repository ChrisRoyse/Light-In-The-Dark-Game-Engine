use super::{EditorWorldRecord, invalid_world_creation};
use crate::{history::stable_fingerprint, scenario::MapOptions};
use litd_engine::EngineError;

/// Fill the canonical per-world option projection before a world record is written.
///
/// Older records may omit the optional field in either projection. They are migrated
/// to the explicit default at the write boundary; if both projections exist, a
/// disagreement is an integrity error rather than an implicit source-of-truth choice.
pub fn canonicalize_world_record(record: &mut EditorWorldRecord) -> Result<(), EngineError> {
    let expected_project_id =
        super::project_id_for_document_id(&record.document.calyx_document_id)?;
    if !record.project_id.trim().is_empty() && record.project_id != expected_project_id {
        return invalid_world_creation(
            "record.project_id",
            "project identity must be derived from the persisted document id",
        );
    }
    record.project_id = expected_project_id;
    let spec_options = record.spec.properties.scenario_options.clone();
    let document_options = record.document.world_properties.scenario_options.clone();
    let options = match (&spec_options, &document_options) {
        (Some(spec_options), Some(document_options)) if spec_options != document_options => {
            return invalid_world_creation(
                "record.scenario_options",
                "spec and document scenario options disagree",
            );
        }
        (Some(options), _) | (_, Some(options)) => options.clone(),
        (None, None) => MapOptions::default(),
    };
    let was_canonical = spec_options.is_some()
        && document_options.is_some()
        && spec_options == Some(options.clone())
        && document_options == Some(options.clone());
    record.spec.properties.scenario_options = Some(options.clone());
    record.document.world_properties.scenario_options = Some(options);
    if !was_canonical {
        record.document_fingerprint = stable_fingerprint(&record.document)?;
    }
    Ok(())
}
