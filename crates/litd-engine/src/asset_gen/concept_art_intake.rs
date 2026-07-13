//! Versioned, content-addressed concept-art intake with Calyx provenance (#789).
//!
//! Intake is the framework's system of record. It:
//!
//! * writes the PNG bytes to a content-addressed file (`<dir>/<sha256>.png`),
//! * appends an immutable, per-asset *version* record to a Calyx Aster store carrying the full
//!   provenance (prompt/model/seed/ts) plus the content hash, and
//! * maintains a per-asset *head ledger* enumerating every version and every seen content hash,
//!   which is what makes duplicate detection and readback-by-hash possible.
//!
//! Every write is proved by an independent Aster readback (the `.sha256` the store returns),
//! never by trusting the in-memory value (FSV #800). Exact-duplicate intake is refused loudly
//! (`DuplicateAsset`) rather than silently overwriting or re-versioning identical bytes.

use std::{fs, path::PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::calyx_persistence::{
    EngineCalyxDatabase, EngineCalyxPersistenceError, EngineCalyxRecord, EngineCalyxRecordKind,
};

use super::{concept_art::GeneratedImage, AssetGenError};

/// Schema tag for the per-version provenance record.
pub const CONCEPT_ART_VERSION_SCHEMA: &str = "litd.asset_gen.concept_art_version.v1";
/// Schema tag for the per-asset head ledger.
pub const CONCEPT_ART_LEDGER_SCHEMA: &str = "litd.asset_gen.concept_art_ledger.v1";

/// One immutable version of a concept-art asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConceptArtVersionEntry {
    pub version: u32,
    pub bytes_sha256: String,
    pub byte_len: u64,
    pub width: u32,
    pub height: u32,
    pub png_path: String,
    pub generated_at_unix: i64,
}

/// The per-asset head ledger: an append-only list of versions and the set of content hashes seen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConceptArtLedger {
    pub schema: String,
    pub asset_id: String,
    pub versions: Vec<ConceptArtVersionEntry>,
}

impl ConceptArtLedger {
    fn empty(asset_id: &str) -> Self {
        Self {
            schema: CONCEPT_ART_LEDGER_SCHEMA.to_string(),
            asset_id: asset_id.to_string(),
            versions: Vec::new(),
        }
    }

    fn find_hash(&self, bytes_sha256: &str) -> Option<&ConceptArtVersionEntry> {
        self.versions
            .iter()
            .find(|entry| entry.bytes_sha256 == bytes_sha256)
    }
}

/// Receipt returned by a successful intake, carrying everything needed to prove the store write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConceptArtIntakeReceipt {
    pub asset_id: String,
    pub version: u32,
    pub bytes_sha256: String,
    pub png_path: String,
    /// Aster sha256 the store returned for the version record (independent readback proof).
    pub version_record_sha256: String,
    /// Aster sha256 the store returned for the head ledger record.
    pub ledger_record_sha256: String,
}

/// Full version record as stored (provenance + image metadata).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConceptArtVersionRecord {
    pub schema: String,
    pub asset_id: String,
    pub version: u32,
    pub entry: ConceptArtVersionEntry,
    pub provenance: super::concept_art::ConceptArtProvenance,
}

/// Calyx-backed concept-art intake store.
#[derive(Debug, Clone)]
pub struct ConceptArtIntake {
    database: EngineCalyxDatabase,
    image_dir: PathBuf,
}

impl ConceptArtIntake {
    /// Create an intake bound to a Calyx database and a directory for the content-addressed PNGs.
    pub fn new(database: EngineCalyxDatabase, image_dir: impl Into<PathBuf>) -> Self {
        Self {
            database,
            image_dir: image_dir.into(),
        }
    }

    /// Intake a generated image as the next version of `asset_id`. Fails loud on exact duplicate.
    pub fn intake(
        &self,
        asset_id: &str,
        image: &GeneratedImage,
    ) -> Result<ConceptArtIntakeReceipt, AssetGenError> {
        if asset_id.trim().is_empty() {
            return super::invalid_request("asset_id", "asset id must be non-empty");
        }

        let mut ledger = self.read_ledger(asset_id)?;
        if let Some(existing) = ledger.find_hash(&image.bytes_sha256) {
            return Err(AssetGenError::DuplicateAsset {
                asset_id: asset_id.to_string(),
                version: existing.version,
                bytes_sha256: image.bytes_sha256.clone(),
            });
        }

        let version = ledger.versions.len() as u32 + 1;
        let png_path = self.write_image_file(image)?;
        let entry = ConceptArtVersionEntry {
            version,
            bytes_sha256: image.bytes_sha256.clone(),
            byte_len: image.png.len() as u64,
            width: image.width,
            height: image.height,
            png_path: png_path.clone(),
            generated_at_unix: image.provenance.generated_at_unix,
        };

        // Immutable version record (provenance is the payload; the content hash is the anchor).
        let version_record = ConceptArtVersionRecord {
            schema: CONCEPT_ART_VERSION_SCHEMA.to_string(),
            asset_id: asset_id.to_string(),
            version,
            entry: entry.clone(),
            provenance: image.provenance.clone(),
        };
        let version_payload = serde_json::to_value(&version_record).map_err(store_codec)?;
        let stored_version = self
            .database
            .put_record(&EngineCalyxRecord::new(
                EngineCalyxRecordKind::Provenance,
                version_row_id(asset_id, version),
                version_payload,
                json!({
                    "source_issue": 789,
                    "asset_id": asset_id,
                    "version": version,
                    "bytes_sha256": image.bytes_sha256,
                    "generator_kind": image.provenance.generator_kind.as_str(),
                }),
            ))
            .map_err(store_err)?;

        // Update the append-only head ledger.
        ledger.versions.push(entry);
        let ledger_payload = serde_json::to_value(&ledger).map_err(store_codec)?;
        let stored_ledger = self
            .database
            .put_record(&EngineCalyxRecord::new(
                EngineCalyxRecordKind::Provenance,
                ledger_row_id(asset_id),
                ledger_payload,
                json!({
                    "source_issue": 789,
                    "asset_id": asset_id,
                    "version_count": ledger.versions.len(),
                }),
            ))
            .map_err(store_err)?;

        Ok(ConceptArtIntakeReceipt {
            asset_id: asset_id.to_string(),
            version,
            bytes_sha256: image.bytes_sha256.clone(),
            png_path,
            version_record_sha256: stored_version.sha256,
            ledger_record_sha256: stored_ledger.sha256,
        })
    }

    /// Read a stored version record back from Aster, proving persistence by hash.
    pub fn read_version(
        &self,
        asset_id: &str,
        version: u32,
    ) -> Result<ConceptArtVersionRecord, AssetGenError> {
        let readback = self
            .database
            .get_record(
                EngineCalyxRecordKind::Provenance,
                &version_row_id(asset_id, version),
            )
            .map_err(store_err)?;
        serde_json::from_value(readback.payload).map_err(store_codec)
    }

    /// Read the per-asset head ledger. Returns an empty ledger for an unknown asset.
    pub fn read_ledger(&self, asset_id: &str) -> Result<ConceptArtLedger, AssetGenError> {
        match self
            .database
            .get_record(EngineCalyxRecordKind::Provenance, &ledger_row_id(asset_id))
        {
            Ok(readback) => serde_json::from_value(readback.payload).map_err(store_codec),
            Err(EngineCalyxPersistenceError::MissingRecord { .. }) => {
                Ok(ConceptArtLedger::empty(asset_id))
            }
            Err(other) => Err(store_err(other)),
        }
    }

    /// Look up a stored version by its content hash (readback-by-hash, the #789 acceptance path).
    pub fn version_for_hash(
        &self,
        asset_id: &str,
        bytes_sha256: &str,
    ) -> Result<Option<ConceptArtVersionRecord>, AssetGenError> {
        let ledger = self.read_ledger(asset_id)?;
        match ledger.find_hash(bytes_sha256) {
            Some(entry) => Ok(Some(self.read_version(asset_id, entry.version)?)),
            None => Ok(None),
        }
    }

    fn write_image_file(&self, image: &GeneratedImage) -> Result<String, AssetGenError> {
        fs::create_dir_all(&self.image_dir).map_err(|err| {
            AssetGenError::Store(format!("create image dir {:?}: {err}", self.image_dir))
        })?;
        let path = self.image_dir.join(format!("{}.png", image.bytes_sha256));
        fs::write(&path, &image.png)
            .map_err(|err| AssetGenError::Store(format!("write image {path:?}: {err}")))?;
        Ok(path.to_string_lossy().into_owned())
    }
}

fn version_row_id(asset_id: &str, version: u32) -> String {
    format!("concept-art/{asset_id}/v{version}")
}

fn ledger_row_id(asset_id: &str) -> String {
    format!("concept-art/{asset_id}")
}

fn store_err(err: EngineCalyxPersistenceError) -> AssetGenError {
    AssetGenError::Store(err.to_string())
}

fn store_codec(err: serde_json::Error) -> AssetGenError {
    AssetGenError::Store(format!("codec: {err}"))
}
