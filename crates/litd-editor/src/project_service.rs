//! Executable project-authoring contract shared by the GUI and MCP transport.
//!
//! The service is the only boundary that owns world-create and terrain-stamp
//! validation, idempotency, Aster persistence, and persisted readback.  Callers
//! receive the record parsed from Aster rather than an in-memory mutation.

use std::path::PathBuf;

use litd_engine::EngineError;
use serde::Serialize;

use crate::{
    history::{EditorTerrainStamp, stable_fingerprint},
    world_creation::{
        EditorWorldCreationSpec, EditorWorldRecord, WorldAsterReadback, create_editor_world_record,
        parse_world_record, project_id_for_document_id, read_world_record, validate_world_record,
        write_world_record,
    },
};

pub const PROJECT_SERVICE_GUI_ACTOR: &str = "litd-editor-gui";
pub const PROJECT_SERVICE_MCP_ACTOR: &str = "litd-editor-mcp";
pub const PROJECT_SERVICE_SOURCE_OF_TRUTH: &str = "Calyx Aster world record readback";

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectServiceCreateRequest {
    pub request_id: String,
    pub requested_by: String,
    pub idempotency_key: String,
    pub spec: EditorWorldCreationSpec,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectServiceTerrainStampRequest {
    pub request_id: String,
    pub requested_by: String,
    pub idempotency_key: String,
    pub document_id: String,
    pub stamp: EditorTerrainStamp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectServiceReadback {
    pub record: EditorWorldRecord,
    pub aster: WorldAsterReadback,
    pub idempotent_replay: bool,
}

#[derive(Debug, Clone)]
pub struct ProjectService {
    aster_dir: PathBuf,
}

impl ProjectService {
    pub fn new(aster_dir: impl Into<PathBuf>) -> Self {
        Self {
            aster_dir: aster_dir.into(),
        }
    }

    pub fn create_world(
        &self,
        request: ProjectServiceCreateRequest,
    ) -> Result<ProjectServiceReadback, EngineError> {
        validate_identity(
            &request.request_id,
            &request.requested_by,
            &request.idempotency_key,
        )?;
        request.spec.validate()?;
        let fingerprint = request_fingerprint("editor.world.create", &request.spec)?;
        if let Some(aster) = read_world_record(&self.aster_dir, &request.spec.calyx_document_id)? {
            let record = parse_world_record(&aster.bytes)?;
            validate_project_identity(&record)?;
            return if record
                .idempotency_records
                .get(&request.idempotency_key)
                .is_some_and(|stored| stored == &fingerprint)
            {
                Ok(ProjectServiceReadback {
                    record,
                    aster,
                    idempotent_replay: true,
                })
            } else if record
                .idempotency_records
                .contains_key(&request.idempotency_key)
            {
                Err(invalid_service(
                    "idempotency_key",
                    "key was already used for a different world-create request",
                ))
            } else {
                Err(invalid_service(
                    "idempotency_key",
                    "world already exists without a matching persisted idempotency receipt",
                ))
            };
        }

        let mut record = create_editor_world_record(request.spec)?;
        record
            .idempotency_records
            .insert(request.idempotency_key, fingerprint);
        self.write_and_readback(record, false)
    }

    pub fn apply_terrain_stamp(
        &self,
        request: ProjectServiceTerrainStampRequest,
    ) -> Result<ProjectServiceReadback, EngineError> {
        validate_identity(
            &request.request_id,
            &request.requested_by,
            &request.idempotency_key,
        )?;
        validate_single_line("document_id", &request.document_id)?;
        let fingerprint = request_fingerprint(
            "editor.world.apply_terrain_stamp",
            &(&request.document_id, &request.stamp),
        )?;
        let aster = read_world_record(&self.aster_dir, &request.document_id)?.ok_or_else(|| {
            invalid_service(
                "document_id",
                "no persisted world record exists for document id",
            )
        })?;
        let mut record = parse_world_record(&aster.bytes)?;
        validate_project_identity(&record)?;
        if let Some(stored) = record.idempotency_records.get(&request.idempotency_key) {
            return if stored == &fingerprint {
                Ok(ProjectServiceReadback {
                    record,
                    aster,
                    idempotent_replay: true,
                })
            } else {
                Err(invalid_service(
                    "idempotency_key",
                    "key was already used for a different terrain-stamp request",
                ))
            };
        }
        if record
            .document
            .terrain_stamps
            .contains_key(&request.stamp.id)
        {
            return Err(invalid_service(
                "stamp.id",
                "terrain stamp id already exists without a matching persisted idempotency receipt",
            ));
        }

        record
            .idempotency_records
            .insert(request.idempotency_key, fingerprint);
        record.document.upsert_terrain_stamp(request.stamp)?;
        record.document.validate()?;
        record.document_fingerprint = stable_fingerprint(&record.document)?;
        record.terrain_cell_count = record.document.terrain_cells.len();
        record.default_tile_count = record
            .document
            .terrain_cells
            .values()
            .filter(|cell| cell.tile_id == record.spec.properties.initial_tile_id)
            .count();
        record.summary = format!(
            "{}; terrain_stamps={}",
            record.summary,
            record.document.terrain_stamps.len()
        );
        validate_world_record(&record)?;
        self.write_and_readback(record, false)
    }

    fn write_and_readback(
        &self,
        record: EditorWorldRecord,
        idempotent_replay: bool,
    ) -> Result<ProjectServiceReadback, EngineError> {
        validate_project_identity(&record)?;
        let expected_fingerprint = record.document_fingerprint.clone();
        let aster = write_world_record(&self.aster_dir, &record)?;
        let record = parse_world_record(&aster.bytes)?;
        if record.document_fingerprint != expected_fingerprint {
            return Err(invalid_service(
                "readback",
                "persisted world document fingerprint differs from the service mutation",
            ));
        }
        validate_project_identity(&record)?;
        Ok(ProjectServiceReadback {
            record,
            aster,
            idempotent_replay,
        })
    }
}

fn validate_identity(
    request_id: &str,
    requested_by: &str,
    idempotency_key: &str,
) -> Result<(), EngineError> {
    for (field, value) in [
        ("request_id", request_id),
        ("requested_by", requested_by),
        ("idempotency_key", idempotency_key),
    ] {
        validate_single_line(field, value)?;
    }
    Ok(())
}

fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return Err(invalid_service(field, "must be non-empty single-line text"));
    }
    Ok(())
}

#[derive(Serialize)]
struct RequestFingerprint<'a, T: Serialize> {
    operation: &'a str,
    payload: &'a T,
}

fn request_fingerprint<T: Serialize>(operation: &str, payload: &T) -> Result<String, EngineError> {
    stable_fingerprint(&RequestFingerprint { operation, payload })
}

fn validate_project_identity(record: &EditorWorldRecord) -> Result<(), EngineError> {
    let expected = project_id_for_document_id(&record.spec.calyx_document_id)?;
    if record.project_id != expected {
        return Err(invalid_service(
            "project_id",
            format!(
                "persisted project id {} does not match derived {}",
                record.project_id, expected
            ),
        ));
    }
    if record.spec.calyx_document_id != record.document.calyx_document_id {
        return Err(invalid_service(
            "document_id",
            "spec and persisted document identifiers disagree",
        ));
    }
    Ok(())
}

fn invalid_service(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    let field = format!("editor.project_service.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        target: "litd_editor::project_service",
        field = %field,
        reason = %reason,
        "project service request rejected"
    );
    EngineError::UiRenderInvalidConfig { field, reason }
}
