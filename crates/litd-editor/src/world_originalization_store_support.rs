use std::{
    fs::{File, OpenOptions},
    path::PathBuf,
    time::{Duration, Instant},
};

use litd_engine::calyx_persistence::EngineCalyxDatabaseReadback;
use litd_hash::sha256_hex;
use serde_json::{Map, Value};

use super::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ValidationContext {
    pub(super) source_inventory: BTreeSet<String>,
    pub(super) forbidden_player_facing_names: BTreeSet<String>,
}

pub(super) fn validate_ledger_against_context(
    ledger: &WorldOriginalizationLedger,
    context: &ValidationContext,
) -> Result<(), WorldOriginalizationStoreError> {
    validate_world_originalization_ledger_with_forbidden_names(
        ledger,
        &context.source_inventory,
        &context.forbidden_player_facing_names,
    )
    .map_err(|error| WorldOriginalizationStoreError::Validation {
        reason: error.to_string(),
    })
}

impl std::fmt::Display for WorldOriginalizationStoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Validation { reason } => {
                write!(
                    formatter,
                    "world originalization validation failed: {reason}"
                )
            }
            Self::Codec { op, reason } => write!(
                formatter,
                "world originalization codec operation {op} failed: {reason}"
            ),
            Self::Content {
                op,
                record_id,
                reason,
            } => write!(
                formatter,
                "world originalization content operation {op} for {record_id} failed: {reason}"
            ),
            Self::Database {
                op,
                record_id,
                reason,
            } => write!(
                formatter,
                "world originalization database operation {op} for {record_id} failed: {reason}"
            ),
            Self::PublishConflict { expected, actual } => write!(
                formatter,
                "world originalization publish conflict: expected active generation {expected:?}, actual {actual:?}"
            ),
            Self::NonIncreasingGeneration { active, requested } => write!(
                formatter,
                "world originalization generation must increase: active {active}, requested {requested}"
            ),
            Self::MissingActiveManifest => {
                formatter.write_str("world originalization active manifest is missing")
            }
            Self::ReadbackMismatch {
                stage,
                field,
                expected,
                actual,
            } => write!(
                formatter,
                "world originalization readback mismatch at {stage}.{field}: expected {expected}, actual {actual}"
            ),
            Self::LockTimeout { path, timeout_ms } => write!(
                formatter,
                "world originalization publish lock {path} timed out after {timeout_ms}ms"
            ),
            Self::Lock { op, path, reason } => write!(
                formatter,
                "world originalization publish lock operation {op} at {path} failed: {reason}"
            ),
        }
    }
}

impl std::error::Error for WorldOriginalizationStoreError {}

pub(super) fn validate_audit_field(
    field: &'static str,
    value: &str,
) -> Result<(), WorldOriginalizationStoreError> {
    if value.trim().is_empty()
        || value.trim() != value
        || value.len() > 256
        || value.chars().any(char::is_control)
    {
        return Err(WorldOriginalizationStoreError::Validation {
            reason: format!(
                "{field} must be non-empty bounded single-line text without outer whitespace or control characters"
            ),
        });
    }
    Ok(())
}

pub(super) fn manifest_payload(
    generation: &WorldOriginalizationGenerationReadback,
    request_id: &str,
    requested_by: &str,
) -> ManifestPayload {
    ManifestPayload {
        schema: WORLD_ORIGINALIZATION_MANIFEST_SCHEMA.to_string(),
        generation: generation.generation,
        generation_id: generation.generation_id.clone(),
        content_id: generation.content_id.clone(),
        ledger_sha256: generation.ledger_sha256.clone(),
        validation_context_sha256: generation.validation_context_sha256.clone(),
        content_row_sha256: generation.content_row_sha256.clone(),
        entry_count: generation.entry_count,
        request_id: request_id.to_string(),
        requested_by: requested_by.to_string(),
    }
}

pub(super) fn parse_manifest(
    row: EngineCalyxDatabaseReadback,
) -> Result<WorldOriginalizationManifestReadback, WorldOriginalizationStoreError> {
    let payload = serde_json::from_value::<ManifestPayload>(row.payload)
        .map_err(|error| codec("decode_manifest", error))?;
    mismatch(
        "manifest",
        "schema",
        WORLD_ORIGINALIZATION_MANIFEST_SCHEMA,
        &payload.schema,
    )?;
    mismatch(
        "manifest",
        "content_id",
        &content_id(&payload.generation_id),
        &payload.content_id,
    )?;
    validate_audit_field("request_id", &payload.request_id)?;
    validate_audit_field("requested_by", &payload.requested_by)?;
    Ok(WorldOriginalizationManifestReadback {
        generation: payload.generation,
        generation_id: payload.generation_id,
        content_id: payload.content_id,
        ledger_sha256: payload.ledger_sha256,
        validation_context_sha256: payload.validation_context_sha256,
        content_row_sha256: payload.content_row_sha256,
        entry_count: payload.entry_count,
        request_id: payload.request_id,
        requested_by: payload.requested_by,
        manifest_row_sha256: row.sha256,
        seq: row.seq,
    })
}

pub(super) fn active_from_parts(
    manifest: WorldOriginalizationManifestReadback,
    generation: (
        WorldOriginalizationGenerationReadback,
        WorldOriginalizationLedger,
    ),
) -> Result<WorldOriginalizationActiveReadback, WorldOriginalizationStoreError> {
    mismatch(
        "active",
        "generation",
        &manifest.generation.to_string(),
        &generation.0.generation.to_string(),
    )?;
    mismatch(
        "active",
        "content_id",
        &manifest.content_id,
        &generation.0.content_id,
    )?;
    mismatch(
        "active",
        "ledger_sha256",
        &manifest.ledger_sha256,
        &generation.0.ledger_sha256,
    )?;
    mismatch(
        "active",
        "validation_context_sha256",
        &manifest.validation_context_sha256,
        &generation.0.validation_context_sha256,
    )?;
    mismatch(
        "active",
        "content_row_sha256",
        &manifest.content_row_sha256,
        &generation.0.content_row_sha256,
    )?;
    mismatch(
        "active",
        "entry_count",
        &manifest.entry_count.to_string(),
        &generation.0.entry_count.to_string(),
    )?;
    Ok(WorldOriginalizationActiveReadback {
        manifest,
        generation: generation.0,
        ledger: generation.1,
    })
}

pub(super) fn verify_generation_identity(
    actual: &(
        WorldOriginalizationGenerationReadback,
        WorldOriginalizationLedger,
    ),
    expected: &GenerationPayload,
) -> Result<(), WorldOriginalizationStoreError> {
    mismatch(
        "immutable_generation",
        "ledger",
        &format!("{:?}", expected.ledger),
        &format!("{:?}", actual.1),
    )?;
    mismatch(
        "immutable_generation",
        "validation_context_sha256",
        &expected.validation_context_sha256,
        &actual.0.validation_context_sha256,
    )?;
    mismatch(
        "immutable_generation",
        "ledger_sha256",
        &expected.ledger_sha256,
        &actual.0.ledger_sha256,
    )
}

pub(super) fn verify_identity_continuity(
    previous: &WorldOriginalizationLedger,
    next: &WorldOriginalizationLedger,
) -> Result<(), WorldOriginalizationStoreError> {
    use crate::world_originalization_ledger::WorldOriginalizationEntryStatus;

    mismatch(
        "identity_continuity",
        "ledger_id",
        &previous.ledger_id,
        &next.ledger_id,
    )?;
    for old in &previous.entries {
        let Some(new) = next
            .entries
            .iter()
            .find(|entry| entry.entry_id == old.entry_id)
        else {
            return Err(WorldOriginalizationStoreError::ReadbackMismatch {
                stage: "identity_continuity",
                field: "entry_id",
                expected: format!("{} retained as active row or tombstone", old.entry_id),
                actual: "missing".to_string(),
            });
        };
        mismatch(
            "identity_continuity",
            "source_node_id",
            &old.source_node_id,
            &new.source_node_id,
        )?;
        mismatch(
            "identity_continuity",
            "entity_kind",
            &format!("{:?}", old.entity_kind),
            &format!("{:?}", new.entity_kind),
        )?;
        if old.status == WorldOriginalizationEntryStatus::Tombstone
            && new.status != WorldOriginalizationEntryStatus::Tombstone
        {
            return Err(WorldOriginalizationStoreError::ReadbackMismatch {
                stage: "identity_continuity",
                field: "tombstone_status",
                expected: "tombstone remains permanent".to_string(),
                actual: format!("{:?}", new.status),
            });
        }
    }
    Ok(())
}

pub(super) fn ledger_hash(
    ledger: &WorldOriginalizationLedger,
) -> Result<String, WorldOriginalizationStoreError> {
    let value = serde_json::to_value(ledger).map_err(|error| codec("encode_ledger", error))?;
    let bytes = serde_json::to_vec(&canonicalize(value))
        .map_err(|error| codec("canonical_ledger", error))?;
    Ok(sha256_hex(&bytes))
}

pub(super) fn validation_context_hash(
    context: &ValidationContext,
) -> Result<String, WorldOriginalizationStoreError> {
    let value =
        serde_json::to_value(context).map_err(|error| codec("encode_validation_context", error))?;
    let bytes = serde_json::to_vec(&canonicalize(value))
        .map_err(|error| codec("canonical_validation_context", error))?;
    Ok(sha256_hex(&bytes))
}

fn canonicalize(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys = map.into_iter().collect::<Vec<_>>();
            keys.sort_by(|left, right| left.0.cmp(&right.0));
            Value::Object(
                keys.into_iter()
                    .map(|(key, value)| (key, canonicalize(value)))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(values) => Value::Array(values.into_iter().map(canonicalize).collect()),
        other => other,
    }
}

pub(super) fn generation_id(
    generation: u64,
    ledger_sha256: &str,
    validation_context_sha256: &str,
) -> String {
    let address =
        sha256_hex(format!("v1\0{ledger_sha256}\0{validation_context_sha256}").as_bytes());
    format!("{GENERATION_ID_PREFIX}{generation:020}_{address}")
}

pub(super) fn content_id(generation_id: &str) -> String {
    format!("world-originalization-{generation_id}")
}

pub(super) fn mismatch(
    stage: &'static str,
    field: &'static str,
    expected: &str,
    actual: &str,
) -> Result<(), WorldOriginalizationStoreError> {
    if expected == actual {
        return Ok(());
    }
    Err(WorldOriginalizationStoreError::ReadbackMismatch {
        stage,
        field,
        expected: expected.to_string(),
        actual: actual.to_string(),
    })
}

pub(super) fn codec(
    op: &'static str,
    error: impl std::fmt::Display,
) -> WorldOriginalizationStoreError {
    WorldOriginalizationStoreError::Codec {
        op,
        reason: error.to_string(),
    }
}

pub(super) fn content_error(
    op: &'static str,
    id: impl Into<String>,
    error: impl std::fmt::Display,
) -> WorldOriginalizationStoreError {
    WorldOriginalizationStoreError::Content {
        op,
        record_id: id.into(),
        reason: error.to_string(),
    }
}

pub(super) fn database_error(
    op: &'static str,
    id: impl Into<String>,
    error: impl std::fmt::Display,
) -> WorldOriginalizationStoreError {
    WorldOriginalizationStoreError::Database {
        op,
        record_id: id.into(),
        reason: error.to_string(),
    }
}

pub(super) struct PublishLock {
    file: File,
    path: PathBuf,
}

impl PublishLock {
    pub(super) fn acquire(
        path: &PathBuf,
        timeout: Duration,
    ) -> Result<Self, WorldOriginalizationStoreError> {
        let parent = path
            .parent()
            .ok_or_else(|| WorldOriginalizationStoreError::Lock {
                op: "resolve_parent",
                path: path.display().to_string(),
                reason: "lock path has no parent".to_string(),
            })?;
        std::fs::create_dir_all(parent).map_err(|error| WorldOriginalizationStoreError::Lock {
            op: "create_directory",
            path: parent.display().to_string(),
            reason: error.to_string(),
        })?;
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(path)
            .map_err(|error| WorldOriginalizationStoreError::Lock {
                op: "open",
                path: path.display().to_string(),
                reason: error.to_string(),
            })?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => {
                    return Ok(Self {
                        file,
                        path: path.clone(),
                    });
                }
                Err(std::fs::TryLockError::WouldBlock) if started.elapsed() < timeout => {
                    std::thread::sleep(
                        PUBLISH_LOCK_POLL.min(timeout.max(Duration::from_millis(1))),
                    );
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(WorldOriginalizationStoreError::LockTimeout {
                        path: path.display().to_string(),
                        timeout_ms: timeout.as_millis(),
                    });
                }
                Err(std::fs::TryLockError::Error(error)) => {
                    return Err(WorldOriginalizationStoreError::Lock {
                        op: "try_lock",
                        path: path.display().to_string(),
                        reason: error.to_string(),
                    });
                }
            }
        }
    }
}

impl Drop for PublishLock {
    fn drop(&mut self) {
        if let Err(error) = self.file.unlock() {
            tracing::error!(
                operation = "unlock",
                path = %self.path.display(),
                error = %error,
                "world originalization publish lock release failed"
            );
        }
    }
}
