//! Durable, content-addressed generations for the Ashen Reach originalization ledger.

use std::{collections::BTreeSet, path::PathBuf, time::Duration};

use litd_engine::{
    calyx_content::{
        EngineCalyxContentError, EngineCalyxContentStore, EngineContentKind, EngineContentRecord,
        EngineContentSource,
    },
    calyx_persistence::{
        EngineCalyxDatabase, EngineCalyxPersistenceError, EngineCalyxRecord, EngineCalyxRecordKind,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    world_originalization_ledger::WorldOriginalizationLedger,
    world_originalization_validation::validate_world_originalization_ledger_with_forbidden_names,
};

#[path = "world_originalization_store_support.rs"]
mod support;
use support::*;

pub const WORLD_ORIGINALIZATION_GENERATION_SCHEMA: &str =
    "litd.editor.world_originalization_generation.v1";
pub const WORLD_ORIGINALIZATION_MANIFEST_SCHEMA: &str =
    "litd.editor.world_originalization_active_manifest.v1";
const ACTIVE_MANIFEST_ID: &str = "world_originalization/active_manifest";
const GENERATION_ID_PREFIX: &str = "worg_";
const PUBLISH_LOCK_TIMEOUT: Duration = Duration::from_secs(30);
const PUBLISH_LOCK_POLL: Duration = Duration::from_millis(25);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldOriginalizationGenerationReadback {
    pub generation: u64,
    pub generation_id: String,
    pub content_id: String,
    pub ledger_sha256: String,
    pub validation_context_sha256: String,
    pub content_row_sha256: String,
    pub entry_count: usize,
    /// Aster snapshot sequence used for this read, not the row's creation sequence.
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldOriginalizationManifestReadback {
    pub generation: u64,
    pub generation_id: String,
    pub content_id: String,
    pub ledger_sha256: String,
    pub validation_context_sha256: String,
    pub content_row_sha256: String,
    pub entry_count: usize,
    pub request_id: String,
    pub requested_by: String,
    pub manifest_row_sha256: String,
    /// Aster snapshot sequence used for this read, not the row's creation sequence.
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldOriginalizationActiveReadback {
    pub manifest: WorldOriginalizationManifestReadback,
    pub generation: WorldOriginalizationGenerationReadback,
    pub ledger: WorldOriginalizationLedger,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GenerationPayload {
    schema: String,
    generation: u64,
    generation_id: String,
    ledger_sha256: String,
    validation_context_sha256: String,
    validation_context: ValidationContext,
    entry_count: usize,
    ledger: WorldOriginalizationLedger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestPayload {
    schema: String,
    generation: u64,
    generation_id: String,
    content_id: String,
    ledger_sha256: String,
    validation_context_sha256: String,
    content_row_sha256: String,
    entry_count: usize,
    request_id: String,
    requested_by: String,
}

#[derive(Debug)]
pub enum WorldOriginalizationStoreError {
    Validation {
        reason: String,
    },
    Codec {
        op: &'static str,
        reason: String,
    },
    Content {
        op: &'static str,
        record_id: String,
        reason: String,
    },
    Database {
        op: &'static str,
        record_id: String,
        reason: String,
    },
    PublishConflict {
        expected: Option<u64>,
        actual: Option<u64>,
    },
    NonIncreasingGeneration {
        active: u64,
        requested: u64,
    },
    MissingActiveManifest,
    ReadbackMismatch {
        stage: &'static str,
        field: &'static str,
        expected: String,
        actual: String,
    },
    LockTimeout {
        path: String,
        timeout_ms: u128,
    },
    Lock {
        op: &'static str,
        path: String,
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub struct WorldOriginalizationStore {
    content: EngineCalyxContentStore,
    database: EngineCalyxDatabase,
    validation_context: ValidationContext,
    publish_lock_timeout: Duration,
}

impl WorldOriginalizationStore {
    pub fn new(
        database: EngineCalyxDatabase,
        source_inventory: BTreeSet<String>,
        forbidden_player_facing_names: BTreeSet<String>,
    ) -> Self {
        Self {
            content: EngineCalyxContentStore::new(database.clone()),
            database,
            validation_context: ValidationContext {
                source_inventory,
                forbidden_player_facing_names,
            },
            publish_lock_timeout: PUBLISH_LOCK_TIMEOUT,
        }
    }

    pub fn stage(
        &self,
        ledger: &WorldOriginalizationLedger,
    ) -> Result<WorldOriginalizationGenerationReadback, WorldOriginalizationStoreError> {
        self.validate_ledger(ledger)?;
        let ledger_sha256 = ledger_hash(ledger)?;
        let validation_context_sha256 = validation_context_hash(&self.validation_context)?;
        let generation_id = generation_id(
            ledger.generation,
            &ledger_sha256,
            &validation_context_sha256,
        );
        let content_id = content_id(&generation_id);
        let payload = GenerationPayload {
            schema: WORLD_ORIGINALIZATION_GENERATION_SCHEMA.to_string(),
            generation: ledger.generation,
            generation_id: generation_id.clone(),
            ledger_sha256: ledger_sha256.clone(),
            validation_context_sha256,
            validation_context: self.validation_context.clone(),
            entry_count: ledger.entries.len(),
            ledger: ledger.clone(),
        };
        if let Some(existing) = self.read_generation_if_present(&generation_id)? {
            verify_generation_identity(&existing, &payload)?;
            return Ok(existing.0);
        }
        let record = EngineContentRecord {
            kind: EngineContentKind::Lore,
            id: content_id.clone(),
            display_name: format!(
                "Ashen Reach originalization generation {}",
                ledger.generation
            ),
            payload: serde_json::to_value(&payload)
                .map_err(|error| codec("encode_generation", error))?,
            source: EngineContentSource {
                path: format!("calyx://editor/world-originalization/generation/{generation_id}"),
                author: "litd-editor-world-originalization".to_string(),
                source_hash: ledger_sha256,
            },
            anchors: Vec::new(),
        };
        let write = self
            .content
            .put_content(&record)
            .map_err(|error| content_error("stage_put", &content_id, error))?;
        let loaded = self.read_generation_required(&generation_id)?;
        mismatch(
            "stage",
            "content_row_sha256",
            &write.database.sha256,
            &loaded.0.content_row_sha256,
        )?;
        verify_generation_identity(&loaded, &payload)?;
        Ok(loaded.0)
    }

    pub fn publish(
        &self,
        staged: &WorldOriginalizationGenerationReadback,
        expected_active_generation: Option<u64>,
        request_id: &str,
        requested_by: &str,
    ) -> Result<WorldOriginalizationActiveReadback, WorldOriginalizationStoreError> {
        let lock_path = self.publish_lock_path();
        let _lock = PublishLock::acquire(&lock_path, self.publish_lock_timeout)?;
        // A decodable manifest is not enough: validate every referenced field
        // against its immutable generation before using it for optimistic
        // concurrency. Otherwise a later publication could conceal corruption.
        let current = match self.read_active_manifest()? {
            Some(manifest) => {
                let generation = self.read_generation_required(&manifest.generation_id)?;
                Some(active_from_parts(manifest, generation)?)
            }
            None => None,
        };
        let actual = current.as_ref().map(|active| active.manifest.generation);
        if actual != expected_active_generation {
            return Err(WorldOriginalizationStoreError::PublishConflict {
                expected: expected_active_generation,
                actual,
            });
        }
        if let Some(active) = actual
            && staged.generation <= active
        {
            return Err(WorldOriginalizationStoreError::NonIncreasingGeneration {
                active,
                requested: staged.generation,
            });
        }
        let loaded = self.read_generation_required(&staged.generation_id)?;
        mismatch(
            "publish",
            "validation_context_sha256",
            &validation_context_hash(&self.validation_context)?,
            &loaded.0.validation_context_sha256,
        )?;
        mismatch(
            "publish",
            "staged_readback",
            &format!("{staged:?}"),
            &format!("{:?}", loaded.0),
        )?;
        if let Some(active) = &current {
            verify_identity_continuity(&active.ledger, &loaded.1)?;
        }
        validate_audit_field("request_id", request_id)?;
        validate_audit_field("requested_by", requested_by)?;
        let payload = manifest_payload(&loaded.0, request_id, requested_by);
        let value =
            serde_json::to_value(&payload).map_err(|error| codec("encode_manifest", error))?;
        let record = EngineCalyxRecord::new(
            EngineCalyxRecordKind::WorldActivationLedger,
            ACTIVE_MANIFEST_ID,
            value.clone(),
            json!({
                "author": "litd-editor-world-originalization",
                "source_issue": 1670,
                "operation": "publish_generation_last",
                "request_id": request_id,
                "requested_by": requested_by
            }),
        );
        let write = self
            .database
            .put_record(&record)
            .map_err(|error| database_error("publish_manifest", ACTIVE_MANIFEST_ID, error))?;
        let manifest = self
            .read_active_manifest()?
            .ok_or(WorldOriginalizationStoreError::MissingActiveManifest)?;
        mismatch(
            "publish",
            "manifest_payload",
            &value.to_string(),
            &write.payload.to_string(),
        )?;
        mismatch(
            "publish",
            "manifest_row_sha256",
            &write.sha256,
            &manifest.manifest_row_sha256,
        )?;
        // Re-read the generation after the manifest commit. The Aster readback
        // sequence is the snapshot used for the read, not the sequence where a
        // row was first written. Returning `loaded` here would combine the
        // pre-commit generation snapshot with the post-commit manifest snapshot
        // and make the publish result disagree with an immediate source-of-truth
        // read even though the persisted hashes are identical.
        let active = self.read_active()?;
        let mut expected_generation = loaded.0;
        expected_generation.seq = active.generation.seq;
        mismatch(
            "publish",
            "published_generation",
            &format!("{expected_generation:?}"),
            &format!("{:?}", active.generation),
        )?;
        Ok(active)
    }

    pub fn read_active(
        &self,
    ) -> Result<WorldOriginalizationActiveReadback, WorldOriginalizationStoreError> {
        let manifest = self
            .read_active_manifest()?
            .ok_or(WorldOriginalizationStoreError::MissingActiveManifest)?;
        let generation = self.read_generation_required(&manifest.generation_id)?;
        active_from_parts(manifest, generation)
    }

    pub fn read_active_manifest(
        &self,
    ) -> Result<Option<WorldOriginalizationManifestReadback>, WorldOriginalizationStoreError> {
        let row = match self.database.get_record(
            EngineCalyxRecordKind::WorldActivationLedger,
            ACTIVE_MANIFEST_ID,
        ) {
            Ok(row) => row,
            Err(EngineCalyxPersistenceError::MissingRecord { .. }) => return Ok(None),
            Err(error) => return Err(database_error("read_manifest", ACTIVE_MANIFEST_ID, error)),
        };
        parse_manifest(row).map(Some)
    }

    pub fn read_generation(
        &self,
        generation_id: &str,
    ) -> Result<
        (
            WorldOriginalizationGenerationReadback,
            WorldOriginalizationLedger,
        ),
        WorldOriginalizationStoreError,
    > {
        self.read_generation_required(generation_id)
    }

    fn read_generation_required(
        &self,
        generation_id: &str,
    ) -> Result<
        (
            WorldOriginalizationGenerationReadback,
            WorldOriginalizationLedger,
        ),
        WorldOriginalizationStoreError,
    > {
        self.read_generation_if_present(generation_id)?
            .ok_or_else(|| {
                content_error(
                    "read_generation",
                    content_id(generation_id),
                    "generation row is missing",
                )
            })
    }

    fn read_generation_if_present(
        &self,
        requested_generation_id: &str,
    ) -> Result<
        Option<(
            WorldOriginalizationGenerationReadback,
            WorldOriginalizationLedger,
        )>,
        WorldOriginalizationStoreError,
    > {
        let id = content_id(requested_generation_id);
        let row = match self
            .content
            .get_content_for_editor(EngineContentKind::Lore, &id)
        {
            Ok(row) => row,
            Err(EngineCalyxContentError::Persistence(
                EngineCalyxPersistenceError::MissingRecord { .. },
            )) => return Ok(None),
            Err(error) => return Err(content_error("read_generation", &id, error)),
        };
        let payload = serde_json::from_value::<GenerationPayload>(row.payload.clone())
            .map_err(|error| codec("decode_generation", error))?;
        mismatch(
            "generation",
            "schema",
            WORLD_ORIGINALIZATION_GENERATION_SCHEMA,
            &payload.schema,
        )?;
        mismatch(
            "generation",
            "validation_context_sha256",
            &validation_context_hash(&payload.validation_context)?,
            &payload.validation_context_sha256,
        )?;
        validate_ledger_against_context(&payload.ledger, &payload.validation_context)?;
        mismatch(
            "generation",
            "generation_id",
            requested_generation_id,
            &payload.generation_id,
        )?;
        mismatch(
            "generation",
            "embedded_ledger_generation",
            &payload.generation.to_string(),
            &payload.ledger.generation.to_string(),
        )?;
        let actual_hash = ledger_hash(&payload.ledger)?;
        mismatch(
            "generation",
            "ledger_sha256",
            &payload.ledger_sha256,
            &actual_hash,
        )?;
        mismatch(
            "generation",
            "entry_count",
            &payload.entry_count.to_string(),
            &payload.ledger.entries.len().to_string(),
        )?;
        let expected_id = generation_id(
            payload.generation,
            &actual_hash,
            &payload.validation_context_sha256,
        );
        mismatch(
            "generation",
            "content_address",
            &expected_id,
            requested_generation_id,
        )?;
        let readback = WorldOriginalizationGenerationReadback {
            generation: payload.generation,
            generation_id: payload.generation_id,
            content_id: id,
            ledger_sha256: payload.ledger_sha256,
            validation_context_sha256: payload.validation_context_sha256,
            content_row_sha256: row.database.sha256,
            entry_count: payload.entry_count,
            seq: row.database.seq,
        };
        Ok(Some((readback, payload.ledger)))
    }

    fn validate_ledger(
        &self,
        ledger: &WorldOriginalizationLedger,
    ) -> Result<(), WorldOriginalizationStoreError> {
        validate_ledger_against_context(ledger, &self.validation_context)
    }

    fn publish_lock_path(&self) -> PathBuf {
        self.database
            .config()
            .vault_dir
            .join("locks")
            .join("world-originalization.publish.lock")
    }
}

#[cfg(test)]
#[path = "world_originalization_store_tests.rs"]
mod tests;
