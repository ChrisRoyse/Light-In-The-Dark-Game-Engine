use litd_editor::world_creation::{
    EditorWorldRecord, parse_world_record, project_id_for_document_id, read_world_record,
    write_world_record,
};
use litd_engine::EngineError;

use super::main_editor_world_creation::WorldCreationDraft;
use super::*;

impl EditorShellRuntime {
    pub(crate) fn verify_created_world_command(&mut self) -> Result<(), EngineError> {
        let expected = self.world_creation.active_record.as_ref().ok_or_else(|| {
            EngineError::UiRenderInvalidConfig {
                field: "editor.world_creation.verify.active_world".to_string(),
                reason: "create a world before verifying its persisted record".to_string(),
            }
        })?;
        let document_id = expected.spec.calyx_document_id.clone();
        let expected_fingerprint = expected.document_fingerprint.clone();
        let readback = read_world_record(&self.world_creation.aster_dir, &document_id)?
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.world_creation.verify.persisted_record".to_string(),
                reason: format!("Aster has no world record for {document_id}"),
            })?;
        let parsed = self.ensure_persisted_project_id(parse_world_record(&readback.bytes)?)?;
        if parsed.document_fingerprint != expected_fingerprint
            || readback.document_fingerprint != expected_fingerprint
        {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "editor.world_creation.verify.fingerprint".to_string(),
                reason: format!(
                    "persisted fingerprint drifted: expected {expected_fingerprint}, record {}, readback {}",
                    parsed.document_fingerprint, readback.document_fingerprint
                ),
            });
        }
        self.world_creation.status = format!("verified:{}", parsed.document_fingerprint);
        self.world_creation.last_error.clear();
        self.world_creation.last_document_id = document_id;
        self.world_creation.last_summary = parsed.summary.clone();
        self.world_creation.last_terrain_cell_count = parsed.terrain_cell_count;
        self.world_creation.last_default_tile_count = parsed.default_tile_count;
        self.world_creation.last_aster_seq = readback.seq;
        self.world_creation.last_aster_graph_rows = readback.graph_rows;
        self.world_creation.active_record = Some(parsed);
        Ok(())
    }

    pub(crate) fn load_persisted_world_command(&mut self) -> Result<(), EngineError> {
        let document_id = self
            .world_creation
            .draft
            .calyx_document_id
            .trim()
            .to_string();
        if document_id.is_empty() {
            let error = EngineError::UiRenderInvalidConfig {
                field: "editor.world_creation.load.document_id".to_string(),
                reason: "a document id is required to load a persisted world".to_string(),
            };
            self.world_creation.record_error(&error);
            return Err(error);
        }
        let result = (|| {
            let readback = read_world_record(&self.world_creation.aster_dir, &document_id)?
                .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                    field: "editor.world_creation.load.persisted_record".to_string(),
                    reason: format!("Aster has no world record for {document_id}"),
                })?;
            let parsed = self.ensure_persisted_project_id(parse_world_record(&readback.bytes)?)?;
            if parsed.document_fingerprint != readback.document_fingerprint {
                return Err(EngineError::UiRenderInvalidConfig {
                    field: "editor.world_creation.load.fingerprint".to_string(),
                    reason: format!(
                        "Aster readback fingerprint drifted: record {}, readback {}",
                        parsed.document_fingerprint, readback.document_fingerprint
                    ),
                });
            }
            self.world_creation.draft = WorldCreationDraft::from_spec(&parsed.spec);
            self.world_creation.status = format!("loaded:{}", parsed.document_fingerprint);
            self.world_creation.last_error.clear();
            self.world_creation.last_document_id = document_id;
            self.world_creation.last_summary = parsed.summary.clone();
            self.world_creation.last_terrain_cell_count = parsed.terrain_cell_count;
            self.world_creation.last_default_tile_count = parsed.default_tile_count;
            self.world_creation.last_aster_seq = readback.seq;
            self.world_creation.last_aster_graph_rows = readback.graph_rows;
            self.world_scenario
                .restore_from_options(parsed.spec.properties.scenario_options.as_ref());
            self.world_creation.active_record = Some(parsed);
            Ok(())
        })();
        if let Err(error) = &result {
            self.world_creation.record_error(error);
        }
        result
    }

    fn ensure_persisted_project_id(
        &self,
        mut record: EditorWorldRecord,
    ) -> Result<EditorWorldRecord, EngineError> {
        if record.project_id.trim().is_empty() {
            record.project_id = project_id_for_document_id(&record.spec.calyx_document_id)?;
            let readback = write_world_record(&self.world_creation.aster_dir, &record)?;
            return parse_world_record(&readback.bytes);
        }
        Ok(record)
    }
}
