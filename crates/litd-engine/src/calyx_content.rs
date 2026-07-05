//! Calyx constellation-backed world/content/asset data.
//!
//! Editor tools write full Calyx-shaped records here; runtime systems consume
//! frozen lowering metadata outside the deterministic hot path.

use std::collections::BTreeMap;

use calyx_core::{
    Anchor, Constellation, CxFlags, CxId, InputRef, LedgerRef, Modality, VaultId, content_address,
};
use litd_hash::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::calyx_persistence::{
    EngineCalyxDatabase, EngineCalyxDatabaseReadback, EngineCalyxPersistenceError,
    EngineCalyxRecord, EngineCalyxRecordKind,
};

pub const ENGINE_CALYX_CONTENT_SCHEMA: &str = "litd.engine.calyx_content_constellation.v1";
pub const ENGINE_CALYX_CONTENT_READBACK_SCHEMA: &str =
    "litd.engine.calyx_content_constellation_readback.v1";
pub const ENGINE_LOWERED_CONTENT_SCHEMA: &str = "litd.engine.lowered_content_artifact.v1";
pub const ENGINE_CONTENT_PANEL_VERSION: u32 = 1_116;
const ENGINE_CONTENT_CREATED_AT: u64 = 1_786_000_000;
const ENGINE_CONTENT_VAULT_SALT: &[u8] = b"litd-engine-content-constellation-issue1116";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineContentKind {
    Unit,
    Ability,
    Item,
    Trigger,
    Terrain,
    Story,
    Lore,
    Asset,
    Agent,
}

impl EngineContentKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unit => "unit",
            Self::Ability => "ability",
            Self::Item => "item",
            Self::Trigger => "trigger",
            Self::Terrain => "terrain",
            Self::Story => "story",
            Self::Lore => "lore",
            Self::Asset => "asset",
            Self::Agent => "agent",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineContentSource {
    pub path: String,
    pub author: String,
    pub source_hash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineContentRecord {
    pub kind: EngineContentKind,
    pub id: String,
    pub display_name: String,
    pub payload: Value,
    pub source: EngineContentSource,
    pub anchors: Vec<Anchor>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineContentConstellationPayload {
    pub schema: String,
    pub kind: EngineContentKind,
    pub id: String,
    pub display_name: String,
    pub source: EngineContentSource,
    pub payload: Value,
    pub constellation: Constellation,
    pub lowering: EngineLoweredContentArtifact,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineContentConstellationReadback {
    pub schema: String,
    pub database: EngineCalyxDatabaseReadback,
    pub kind: EngineContentKind,
    pub id: String,
    pub cx_id: String,
    pub display_name: String,
    pub source_path: String,
    pub input_sha256: String,
    pub lowering: EngineLoweredContentArtifact,
    pub constellation: Constellation,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineLoweredContentArtifact {
    pub schema: String,
    pub artifact_id: String,
    pub source_cx_id: String,
    pub source_kind: EngineContentKind,
    pub source_id: String,
    pub fingerprint: String,
    pub hot_path_policy: String,
}

#[derive(Debug, Clone)]
pub struct EngineCalyxContentStore {
    database: EngineCalyxDatabase,
}

impl EngineCalyxContentStore {
    pub fn new(database: EngineCalyxDatabase) -> Self {
        Self { database }
    }

    pub fn put_content(
        &self,
        record: &EngineContentRecord,
    ) -> Result<EngineContentConstellationReadback, EngineCalyxContentError> {
        validate_content_record(record)?;
        let payload = constellation_payload(&self.database, record)?;
        let db_record = EngineCalyxRecord::new(
            EngineCalyxRecordKind::ContentConstellation,
            content_row_id(record.kind, &record.id),
            serde_json::to_value(&payload).map_err(content_store_failed)?,
            json!({
                "source_path": record.source.path,
                "source_hash": record.source.source_hash,
                "author": record.source.author,
                "source_issue": 1116,
                "constellation_id": payload.constellation.cx_id.to_string()
            }),
        );
        let database = self.database.put_record(&db_record)?;
        parse_content_readback(database)
    }

    pub fn get_content_for_editor(
        &self,
        kind: EngineContentKind,
        id: &str,
    ) -> Result<EngineContentConstellationReadback, EngineCalyxContentError> {
        validate_content_id(id)?;
        let database = self.database.get_record(
            EngineCalyxRecordKind::ContentConstellation,
            &content_row_id(kind, id),
        )?;
        parse_content_readback(database)
    }

    pub fn lowered_content_for_engine(
        &self,
        kind: EngineContentKind,
        id: &str,
    ) -> Result<EngineLoweredContentArtifact, EngineCalyxContentError> {
        Ok(self.get_content_for_editor(kind, id)?.lowering)
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EngineCalyxContentError {
    #[error("engine Calyx content field {field} is invalid: {reason}")]
    InvalidContent { field: String, reason: String },
    #[error("engine Calyx content persistence failed: {0}")]
    Persistence(#[from] EngineCalyxPersistenceError),
    #[error("engine Calyx content codec failed: {0}")]
    Codec(String),
    #[error(
        "engine Calyx content readback mismatch for {field}: expected {expected}, actual {actual}"
    )]
    ReadbackMismatch {
        field: String,
        expected: String,
        actual: String,
    },
}

fn constellation_payload(
    database: &EngineCalyxDatabase,
    record: &EngineContentRecord,
) -> Result<EngineContentConstellationPayload, EngineCalyxContentError> {
    let input = canonical_input(record)?;
    let input_hash = sha256_bytes(&input);
    let input_sha256 = sha256_hex(&input);
    let cx_id = CxId::from_bytes(content_address([
        ENGINE_CONTENT_VAULT_SALT,
        record.kind.as_str().as_bytes(),
        record.id.as_bytes(),
        input.as_slice(),
    ]));
    let source_pointer = format!(
        "calyx://engine-content/{}/{}",
        record.kind.as_str(),
        record.id
    );
    let mut metadata = BTreeMap::new();
    metadata.insert(
        "engine_content_kind".to_string(),
        record.kind.as_str().to_string(),
    );
    metadata.insert("engine_content_id".to_string(), record.id.clone());
    metadata.insert("display_name".to_string(), record.display_name.clone());
    metadata.insert("source_path".to_string(), record.source.path.clone());
    metadata.insert("source_hash".to_string(), record.source.source_hash.clone());
    metadata.insert(
        "lowering_policy".to_string(),
        "frozen_fingerprinted".to_string(),
    );

    let constellation = Constellation {
        cx_id,
        vault_id: database
            .config()
            .vault_id
            .parse::<VaultId>()
            .map_err(|error| EngineCalyxContentError::InvalidContent {
                field: "vault_id".to_string(),
                reason: error.to_string(),
            })?,
        panel_version: ENGINE_CONTENT_PANEL_VERSION,
        created_at: ENGINE_CONTENT_CREATED_AT,
        input_ref: InputRef {
            hash: input_hash,
            pointer: Some(source_pointer),
            redacted: false,
        },
        modality: Modality::Structured,
        slots: BTreeMap::new(),
        scalars: BTreeMap::new(),
        metadata,
        anchors: record.anchors.clone(),
        provenance: LedgerRef {
            seq: 0,
            hash: input_hash,
        },
        flags: CxFlags {
            ungrounded: record.anchors.is_empty(),
            degraded: false,
            novel_region: false,
            redacted_input: false,
        },
    };
    constellation
        .validate_schema()
        .map_err(|error| EngineCalyxContentError::InvalidContent {
            field: "constellation".to_string(),
            reason: error.to_string(),
        })?;
    let lowering = EngineLoweredContentArtifact {
        schema: ENGINE_LOWERED_CONTENT_SCHEMA.to_string(),
        artifact_id: format!(
            "lowered://engine-content/{}/{}",
            record.kind.as_str(),
            cx_id
        ),
        source_cx_id: cx_id.to_string(),
        source_kind: record.kind,
        source_id: record.id.clone(),
        fingerprint: input_sha256,
        hot_path_policy: "frozen_fingerprinted_data_only".to_string(),
    };
    Ok(EngineContentConstellationPayload {
        schema: ENGINE_CALYX_CONTENT_SCHEMA.to_string(),
        kind: record.kind,
        id: record.id.clone(),
        display_name: record.display_name.clone(),
        source: record.source.clone(),
        payload: record.payload.clone(),
        constellation,
        lowering,
    })
}

fn parse_content_readback(
    database: EngineCalyxDatabaseReadback,
) -> Result<EngineContentConstellationReadback, EngineCalyxContentError> {
    let stored =
        serde_json::from_value::<EngineContentConstellationPayload>(database.payload.clone())
            .map_err(content_store_failed)?;
    if stored.schema != ENGINE_CALYX_CONTENT_SCHEMA {
        return mismatch(
            "schema",
            ENGINE_CALYX_CONTENT_SCHEMA,
            stored.schema.as_str(),
        );
    }
    if stored.constellation.modality != Modality::Structured {
        return mismatch("constellation.modality", "structured", "non_structured");
    }
    let expected_row = content_row_id(stored.kind, &stored.id);
    if database.id != expected_row {
        return mismatch("database.id", expected_row.as_str(), database.id.as_str());
    }
    if stored.lowering.source_cx_id != stored.constellation.cx_id.to_string() {
        return mismatch(
            "lowering.source_cx_id",
            stored.constellation.cx_id.to_string().as_str(),
            stored.lowering.source_cx_id.as_str(),
        );
    }
    Ok(EngineContentConstellationReadback {
        schema: ENGINE_CALYX_CONTENT_READBACK_SCHEMA.to_string(),
        kind: stored.kind,
        id: stored.id,
        cx_id: stored.constellation.cx_id.to_string(),
        display_name: stored.display_name,
        source_path: stored.source.path,
        input_sha256: stored.lowering.fingerprint.clone(),
        lowering: stored.lowering,
        constellation: stored.constellation,
        payload: stored.payload,
        database,
    })
}

fn validate_content_record(record: &EngineContentRecord) -> Result<(), EngineCalyxContentError> {
    validate_content_id(&record.id)?;
    if record.display_name.trim().is_empty() {
        return invalid_content("display_name", "display name must be non-empty");
    }
    if record.payload.is_null() {
        return invalid_content("payload", "payload must be non-null JSON");
    }
    if record.source.path.trim().is_empty() {
        return invalid_content("source.path", "source path must be non-empty");
    }
    if record.source.source_hash.trim().is_empty() {
        return invalid_content("source.source_hash", "source hash must be non-empty");
    }
    for anchor in &record.anchors {
        anchor
            .validate_schema()
            .map_err(|error| EngineCalyxContentError::InvalidContent {
                field: "anchors".to_string(),
                reason: error.to_string(),
            })?;
    }
    Ok(())
}

fn validate_content_id(id: &str) -> Result<(), EngineCalyxContentError> {
    if id.trim().is_empty() {
        return invalid_content("id", "id must be non-empty");
    }
    if id.chars().any(char::is_control) {
        return invalid_content("id", "id must not contain control characters");
    }
    Ok(())
}

fn canonical_input(record: &EngineContentRecord) -> Result<Vec<u8>, EngineCalyxContentError> {
    serde_json::to_vec(&json!({
        "kind": record.kind,
        "id": record.id,
        "display_name": record.display_name,
        "payload": record.payload,
        "source": record.source,
    }))
    .map_err(content_store_failed)
}

fn content_row_id(kind: EngineContentKind, id: &str) -> String {
    format!("{}/{}", kind.as_str(), id)
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0_u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn invalid_content<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineCalyxContentError> {
    Err(EngineCalyxContentError::InvalidContent {
        field: field.into(),
        reason: reason.into(),
    })
}

fn mismatch<T>(field: &str, expected: &str, actual: &str) -> Result<T, EngineCalyxContentError> {
    Err(EngineCalyxContentError::ReadbackMismatch {
        field: field.to_string(),
        expected: expected.to_string(),
        actual: actual.to_string(),
    })
}

fn content_store_failed(error: impl std::fmt::Display) -> EngineCalyxContentError {
    EngineCalyxContentError::Codec(error.to_string())
}
