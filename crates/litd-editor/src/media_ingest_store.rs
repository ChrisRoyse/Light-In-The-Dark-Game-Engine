//! Calyx Aster persistence for the media index and provenance ledger (#795).
//!
//! Both the index and the ledger are single JSON rows in a Calyx Aster plain column,
//! exactly like the MCP asset-tools state/ledger (#1363). No side stores: every write
//! goes through `write_calyx_json_bytes` and is immediately read back and byte-compared.

use std::path::Path;

use litd_engine::{
    EngineError,
    calyx_json_store::{CalyxJsonStoreSpec, read_calyx_json_bytes, write_calyx_json_bytes},
};
use litd_hash::sha256_hex;

use crate::media_ingest_types::{
    MEDIA_INDEX_SCHEMA, MEDIA_INGEST_ISSUE, MEDIA_LEDGER_SCHEMA, MediaIndex, MediaProvenanceLedger,
    MediaProvenanceRecord, MediaStoreReadback,
};

const MEDIA_VAULT_ID: &str = "01ARZ3NDEKTSV4RRFFQ69MED1A";
const MEDIA_VAULT_PURPOSE: &[u8] = b"litd-calyx-media-ingest-issue795";
const MEDIA_COLLECTION: &str = "litd_calyx_media_ingest";
const MEDIA_INDEX_ROW: &[u8] = b"media/index/latest";
const MEDIA_LEDGER_ROW: &[u8] = b"media/ledger/latest";
const MEDIA_INDEX_COLUMN: &[u8] = b"index_json";
const MEDIA_LEDGER_COLUMN: &[u8] = b"ledger_json";

pub(crate) fn store_error(field: impl Into<String>, reason: impl std::fmt::Display) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.media_ingest.store.{}", field.into()),
        reason: reason.to_string(),
    }
}

fn is_row_safe(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

fn index_spec(path: &Path) -> CalyxJsonStoreSpec<'_> {
    CalyxJsonStoreSpec {
        vault_dir: path,
        vault_id: MEDIA_VAULT_ID,
        purpose: MEDIA_VAULT_PURPOSE,
        collection: MEDIA_COLLECTION,
        row_key: MEDIA_INDEX_ROW,
        column: MEDIA_INDEX_COLUMN,
    }
}

fn ledger_spec(path: &Path) -> CalyxJsonStoreSpec<'_> {
    CalyxJsonStoreSpec {
        vault_dir: path,
        vault_id: MEDIA_VAULT_ID,
        purpose: MEDIA_VAULT_PURPOSE,
        collection: MEDIA_COLLECTION,
        row_key: MEDIA_LEDGER_ROW,
        column: MEDIA_LEDGER_COLUMN,
    }
}

pub fn new_media_index(index_id: impl Into<String>) -> Result<MediaIndex, EngineError> {
    let index = MediaIndex {
        schema: MEDIA_INDEX_SCHEMA.to_string(),
        issue: MEDIA_INGEST_ISSUE,
        index_id: index_id.into(),
        source_of_truth: "Calyx Aster media index row over real vault-resident asset bytes"
            .to_string(),
        update_count: 0,
        entries: Vec::new(),
    };
    validate_index(&index)?;
    Ok(index)
}

pub fn validate_index(index: &MediaIndex) -> Result<(), EngineError> {
    if index.schema != MEDIA_INDEX_SCHEMA
        || index.issue != MEDIA_INGEST_ISSUE
        || !is_row_safe(&index.index_id)
        || index.source_of_truth.trim().is_empty()
    {
        return Err(store_error("index", "schema, issue, or identity is invalid"));
    }
    for entry in &index.entries {
        if entry.content_sha256.len() != 64
            || entry.bytes_on_disk == 0
            || !is_row_safe(&entry.media_id)
            || entry.metadata_terms.is_empty()
        {
            return Err(store_error(
                "index.entry",
                format!("entry {} has invalid required fields", entry.media_id),
            ));
        }
    }
    Ok(())
}

pub fn validate_ledger(ledger: &MediaProvenanceLedger) -> Result<(), EngineError> {
    if ledger.schema != MEDIA_LEDGER_SCHEMA
        || ledger.issue != MEDIA_INGEST_ISSUE
        || !is_row_safe(&ledger.ledger_id)
        || ledger.record_count != ledger.records.len()
    {
        return Err(store_error("ledger", "schema, issue, or count is invalid"));
    }
    for record in &ledger.records {
        if record.request_id.trim().is_empty()
            || record.requested_by.trim().is_empty()
            || record.content_sha256.len() != 64
            || record.action_summary.trim().is_empty()
        {
            return Err(store_error("ledger.record", "required record fields are invalid"));
        }
    }
    Ok(())
}

pub fn load_or_create_media_index(
    path: impl AsRef<Path>,
    index_id: impl Into<String>,
) -> Result<MediaIndex, EngineError> {
    let path = path.as_ref();
    let index_id = index_id.into();
    match read_media_index(path)? {
        Some(readback) => {
            if readback.value.index_id != index_id {
                return Err(store_error(
                    "index.index_id",
                    format!(
                        "index_id mismatch: existing {}, requested {index_id}",
                        readback.value.index_id
                    ),
                ));
            }
            Ok(readback.value)
        }
        None => new_media_index(index_id),
    }
}

pub fn read_media_index(
    path: impl AsRef<Path>,
) -> Result<Option<MediaStoreReadback<MediaIndex>>, EngineError> {
    let path = path.as_ref();
    let Some(readback) = read_calyx_json_bytes(&index_spec(path))
        .map_err(|error| store_error("index.read", error))?
    else {
        return Ok(None);
    };
    let index: MediaIndex =
        serde_json::from_slice(&readback.bytes).map_err(|error| EngineError::SerializationFailed {
            format: "media-index-json",
            reason: format!("parse media index {}: {error}", path.display()),
        })?;
    validate_index(&index)?;
    Ok(Some(MediaStoreReadback {
        path: path.display().to_string(),
        bytes: readback.bytes.len() as u64,
        sha256: sha256_hex(&readback.bytes),
        value: index,
    }))
}

pub fn write_media_index(
    path: impl AsRef<Path>,
    index: &MediaIndex,
) -> Result<MediaStoreReadback<MediaIndex>, EngineError> {
    validate_index(index)?;
    let path = path.as_ref();
    let bytes =
        serde_json::to_vec_pretty(index).map_err(|error| EngineError::SerializationFailed {
            format: "media-index-json",
            reason: format!("serialize media index: {error}"),
        })?;
    let stored = write_calyx_json_bytes(&index_spec(path), &bytes)
        .map_err(|error| store_error("index.write", error))?;
    if stored.bytes != bytes {
        return Err(store_error(
            "index.write",
            "Aster media index bytes did not match serialized bytes",
        ));
    }
    let readback = read_media_index(path)?
        .ok_or_else(|| store_error("index.readback", "index missing immediately after write"))?;
    if readback.value != *index {
        return Err(store_error("index.readback", "index readback mismatch"));
    }
    Ok(readback)
}

pub fn read_media_ledger(
    path: impl AsRef<Path>,
) -> Result<Option<MediaStoreReadback<MediaProvenanceLedger>>, EngineError> {
    let path = path.as_ref();
    let Some(readback) = read_calyx_json_bytes(&ledger_spec(path))
        .map_err(|error| store_error("ledger.read", error))?
    else {
        return Ok(None);
    };
    let ledger: MediaProvenanceLedger = serde_json::from_slice(&readback.bytes).map_err(|error| {
        EngineError::SerializationFailed {
            format: "media-ledger-json",
            reason: format!("parse media ledger {}: {error}", path.display()),
        }
    })?;
    validate_ledger(&ledger)?;
    Ok(Some(MediaStoreReadback {
        path: path.display().to_string(),
        bytes: readback.bytes.len() as u64,
        sha256: sha256_hex(&readback.bytes),
        value: ledger,
    }))
}

/// Appends one provenance record to the ledger row (append-only, never overwrites the
/// prior audit trail; see #1521) and reads the whole ledger back.
pub fn append_media_ledger(
    path: impl AsRef<Path>,
    ledger_id: impl Into<String>,
    record: MediaProvenanceRecord,
) -> Result<MediaStoreReadback<MediaProvenanceLedger>, EngineError> {
    let path = path.as_ref();
    let ledger_id = ledger_id.into();
    let mut ledger = match read_media_ledger(path)? {
        Some(readback) => {
            if readback.value.ledger_id != ledger_id {
                return Err(store_error(
                    "ledger.ledger_id",
                    format!(
                        "ledger_id mismatch: existing {}, requested {ledger_id}",
                        readback.value.ledger_id
                    ),
                ));
            }
            readback.value
        }
        None => MediaProvenanceLedger {
            schema: MEDIA_LEDGER_SCHEMA.to_string(),
            issue: MEDIA_INGEST_ISSUE,
            ledger_id,
            source_of_truth: "Calyx Aster media provenance ledger row (append-only)".to_string(),
            record_count: 0,
            records: Vec::new(),
        },
    };
    ledger.records.push(record);
    ledger.record_count = ledger.records.len();
    validate_ledger(&ledger)?;
    let bytes =
        serde_json::to_vec_pretty(&ledger).map_err(|error| EngineError::SerializationFailed {
            format: "media-ledger-json",
            reason: format!("serialize media ledger: {error}"),
        })?;
    let stored = write_calyx_json_bytes(&ledger_spec(path), &bytes)
        .map_err(|error| store_error("ledger.write", error))?;
    if stored.bytes != bytes {
        return Err(store_error(
            "ledger.write",
            "Aster media ledger bytes did not match serialized bytes",
        ));
    }
    let readback = read_media_ledger(path)?
        .ok_or_else(|| store_error("ledger.readback", "ledger missing immediately after write"))?;
    if readback.value != ledger {
        return Err(store_error("ledger.readback", "ledger readback mismatch"));
    }
    Ok(readback)
}
