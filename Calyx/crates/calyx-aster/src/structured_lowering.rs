//! Structured-intelligence lowering artifacts for deterministic hot-path data.

use crate::cf::{ColumnFamily, KeyRange, prefix_range};
use crate::vault::AsterVault;
use calyx_core::{CalyxError, Clock, CxId, Result, Seq, content_address};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const STRUCTURED_LOWERING_SCHEMA: &str = "calyx.structured_lowered_artifact.v1";
pub const CALYX_STRUCTURED_LOWERING_INVALID: &str = "CALYX_STRUCTURED_LOWERING_INVALID";
pub const CALYX_STRUCTURED_LOWERING_COLLISION: &str = "CALYX_STRUCTURED_LOWERING_COLLISION";

const PRIMARY_PREFIX: &[u8] = b"structured-lowered-artifact/v1/primary\0";
const KIND_PREFIX: &[u8] = b"structured-lowered-artifact/v1/kind\0";
const DOMAIN_PREFIX: &[u8] = b"structured-lowered-artifact/v1/domain\0";
const SOURCE_PREFIX: &[u8] = b"structured-lowered-artifact/v1/source\0";
const ACTOR: &str = "calyx-aster-structured-lowering";
const MAX_TOKEN_BYTES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructuredLoweringKind {
    Kernel,
    Bits,
    Association,
    ImputedValue,
    Prediction,
}

impl StructuredLoweringKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Kernel => "kernel",
            Self::Bits => "bits",
            Self::Association => "association",
            Self::ImputedValue => "imputed_value",
            Self::Prediction => "prediction",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredLoweringDraft {
    pub kind: StructuredLoweringKind,
    pub domain: String,
    pub producer: String,
    pub source_cx_ids: Vec<CxId>,
    #[serde(default)]
    pub source_fingerprints: Vec<String>,
    pub payload: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredLoweredArtifactRecord {
    pub schema: String,
    pub artifact_id: String,
    pub kind: StructuredLoweringKind,
    pub domain: String,
    pub producer: String,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub source_cx_ids: Vec<CxId>,
    pub source_fingerprints: Vec<String>,
    pub payload_blake3: String,
    pub artifact_blake3: String,
    pub payload: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructuredLoweringCommit {
    pub key: Vec<u8>,
    pub write_seq: Seq,
    pub reused_existing: bool,
    pub record: StructuredLoweredArtifactRecord,
}

impl StructuredLoweringDraft {
    pub fn validate(&self) -> Result<()> {
        validate_token("domain", &self.domain)?;
        validate_token("producer", &self.producer)?;
        if self.source_cx_ids.is_empty() && self.source_fingerprints.is_empty() {
            return Err(lowering_error(
                "structured lowering requires at least one source CxId or source fingerprint",
            ));
        }
        for value in &self.source_fingerprints {
            validate_token("source_fingerprint", value)?;
        }
        validate_payload(&self.payload)
    }

    fn into_record(
        self,
        source_snapshot_seq: Seq,
        written_at_seq: Seq,
    ) -> Result<StructuredLoweredArtifactRecord> {
        self.validate()?;
        let payload_bytes = serde_json::to_vec(&self.payload)
            .map_err(|error| lowering_error(format!("encode lowered payload: {error}")))?;
        let payload_blake3 = hex(blake3::hash(&payload_bytes).as_bytes());
        let artifact_blake3 = artifact_hash(&self, &payload_blake3)?;
        Ok(StructuredLoweredArtifactRecord {
            schema: STRUCTURED_LOWERING_SCHEMA.to_string(),
            artifact_id: artifact_blake3.clone(),
            kind: self.kind,
            domain: self.domain,
            producer: self.producer,
            source_snapshot_seq,
            written_at_seq,
            source_cx_ids: self.source_cx_ids,
            source_fingerprints: self.source_fingerprints,
            payload_blake3,
            artifact_blake3,
            payload: self.payload,
        })
    }
}

impl StructuredLoweredArtifactRecord {
    pub fn validate(&self) -> Result<()> {
        if self.schema != STRUCTURED_LOWERING_SCHEMA {
            return Err(lowering_error(format!(
                "structured lowered artifact schema {} is unsupported",
                self.schema
            )));
        }
        validate_artifact_id(&self.artifact_id)?;
        validate_token("domain", &self.domain)?;
        validate_token("producer", &self.producer)?;
        validate_hash("payload_blake3", &self.payload_blake3)?;
        validate_hash("artifact_blake3", &self.artifact_blake3)?;
        if self.artifact_id != self.artifact_blake3 {
            return Err(lowering_error("artifact_id must equal artifact_blake3"));
        }
        if self.source_cx_ids.is_empty() && self.source_fingerprints.is_empty() {
            return Err(lowering_error(
                "structured lowered artifact has no source identifiers",
            ));
        }
        for value in &self.source_fingerprints {
            validate_token("source_fingerprint", value)?;
        }
        validate_payload(&self.payload)?;
        let payload_bytes = serde_json::to_vec(&self.payload)
            .map_err(|error| lowering_error(format!("encode lowered payload: {error}")))?;
        if hex(blake3::hash(&payload_bytes).as_bytes()) != self.payload_blake3 {
            return Err(lowering_error(
                "payload_blake3 does not match payload bytes",
            ));
        }
        Ok(())
    }
}

impl<C> AsterVault<C>
where
    C: Clock,
{
    pub fn materialize_structured_lowered_artifact(
        &self,
        draft: StructuredLoweringDraft,
    ) -> Result<StructuredLoweringCommit> {
        draft.validate()?;
        let source_snapshot_seq = self.latest_seq();
        let predicted_write_seq = source_snapshot_seq.saturating_add(1);
        let record = draft.into_record(source_snapshot_seq, predicted_write_seq)?;
        let key = structured_lowered_artifact_key(&record.artifact_id)?;
        if let Some(existing) = self.read_cf_at(source_snapshot_seq, ColumnFamily::Graph, &key)? {
            let existing = decode_structured_lowered_artifact(&existing)?;
            if existing.artifact_blake3 != record.artifact_blake3
                || existing.payload_blake3 != record.payload_blake3
            {
                return Err(CalyxError {
                    code: CALYX_STRUCTURED_LOWERING_COLLISION,
                    message: format!(
                        "structured lowered artifact id {} already exists with different bytes",
                        record.artifact_id
                    ),
                    remediation: "change the deterministic payload or investigate BLAKE3 collision",
                });
            }
            return Ok(StructuredLoweringCommit {
                key,
                write_seq: source_snapshot_seq,
                reused_existing: true,
                record: existing,
            });
        }
        let value = encode_record(&record)?;
        let rows = structured_lowered_artifact_rows(&record, value)?;
        let write_seq = self.write_cf_batch_with_ledger_entry(
            rows.into_iter().map(|row| (row.0, row.1, row.2)),
            EntryKind::Answer,
            SubjectId::Query(content_address([key.as_slice()]).to_vec()),
            ledger_payload(&record)?,
            ActorId::Service(ACTOR.to_string()),
        )?;
        self.flush()?;
        let readback = self
            .get_structured_lowered_artifact(write_seq, &record.artifact_id)?
            .ok_or_else(|| lowering_error("structured lowered artifact missing after write"))?;
        if readback != record {
            return Err(lowering_error(
                "structured lowered artifact readback differed after write",
            ));
        }
        Ok(StructuredLoweringCommit {
            key,
            write_seq,
            reused_existing: false,
            record,
        })
    }

    pub fn get_structured_lowered_artifact(
        &self,
        snapshot: Seq,
        artifact_id: &str,
    ) -> Result<Option<StructuredLoweredArtifactRecord>> {
        let Some(bytes) = self.read_cf_at(
            snapshot,
            ColumnFamily::Graph,
            &structured_lowered_artifact_key(artifact_id)?,
        )?
        else {
            return Ok(None);
        };
        Ok(Some(decode_structured_lowered_artifact(&bytes)?))
    }

    pub fn structured_lowered_artifacts_for_kind(
        &self,
        snapshot: Seq,
        kind: StructuredLoweringKind,
    ) -> Result<Vec<StructuredLoweredArtifactRecord>> {
        self.structured_lowered_artifacts_from_index(snapshot, &kind_range(kind))
    }

    pub fn structured_lowered_artifacts_for_domain(
        &self,
        snapshot: Seq,
        domain: &str,
    ) -> Result<Vec<StructuredLoweredArtifactRecord>> {
        validate_token("domain", domain)?;
        self.structured_lowered_artifacts_from_index(snapshot, &domain_range(domain))
    }

    pub fn structured_lowered_artifacts_for_source(
        &self,
        snapshot: Seq,
        source: CxId,
    ) -> Result<Vec<StructuredLoweredArtifactRecord>> {
        self.structured_lowered_artifacts_from_index(snapshot, &source_range(source))
    }

    fn structured_lowered_artifacts_from_index(
        &self,
        snapshot: Seq,
        range: &KeyRange,
    ) -> Result<Vec<StructuredLoweredArtifactRecord>> {
        let mut records = Vec::new();
        for (_, artifact_id_bytes) in self.scan_cf_range_at(snapshot, ColumnFamily::Graph, range)? {
            let artifact_id = std::str::from_utf8(&artifact_id_bytes)
                .map_err(|error| lowering_error(format!("artifact index is not utf-8: {error}")))?;
            let record = self
                .get_structured_lowered_artifact(snapshot, artifact_id)?
                .ok_or_else(|| {
                    CalyxError::aster_corrupt_shard(format!(
                        "structured lowered artifact index references missing {artifact_id}"
                    ))
                })?;
            records.push(record);
        }
        Ok(records)
    }
}

pub fn structured_lowered_artifact_key(artifact_id: &str) -> Result<Vec<u8>> {
    validate_artifact_id(artifact_id)?;
    Ok(prefixed(PRIMARY_PREFIX, artifact_id.as_bytes()))
}

pub fn decode_structured_lowered_artifact(bytes: &[u8]) -> Result<StructuredLoweredArtifactRecord> {
    let record: StructuredLoweredArtifactRecord = serde_json::from_slice(bytes)
        .map_err(|error| lowering_error(format!("decode structured lowered artifact: {error}")))?;
    record.validate()?;
    Ok(record)
}

fn structured_lowered_artifact_rows(
    record: &StructuredLoweredArtifactRecord,
    value: Vec<u8>,
) -> Result<Vec<(ColumnFamily, Vec<u8>, Vec<u8>)>> {
    record.validate()?;
    let mut rows = vec![
        (
            ColumnFamily::Graph,
            structured_lowered_artifact_key(&record.artifact_id)?,
            value,
        ),
        (
            ColumnFamily::Graph,
            index_key(
                KIND_PREFIX,
                record.kind.as_str().as_bytes(),
                &record.artifact_id,
            ),
            record.artifact_id.as_bytes().to_vec(),
        ),
        (
            ColumnFamily::Graph,
            index_key(DOMAIN_PREFIX, record.domain.as_bytes(), &record.artifact_id),
            record.artifact_id.as_bytes().to_vec(),
        ),
    ];
    for cx_id in &record.source_cx_ids {
        rows.push((
            ColumnFamily::Graph,
            index_key(SOURCE_PREFIX, cx_id.as_bytes(), &record.artifact_id),
            record.artifact_id.as_bytes().to_vec(),
        ));
    }
    Ok(rows)
}

fn encode_record(record: &StructuredLoweredArtifactRecord) -> Result<Vec<u8>> {
    record.validate()?;
    serde_json::to_vec(record)
        .map_err(|error| lowering_error(format!("encode structured lowered artifact: {error}")))
}

fn artifact_hash(draft: &StructuredLoweringDraft, payload_blake3: &str) -> Result<String> {
    let material = json!({
        "schema": STRUCTURED_LOWERING_SCHEMA,
        "kind": draft.kind,
        "domain": draft.domain,
        "producer": draft.producer,
        "source_cx_ids": draft.source_cx_ids,
        "source_fingerprints": draft.source_fingerprints,
        "payload_blake3": payload_blake3,
        "payload": draft.payload,
    });
    let bytes = serde_json::to_vec(&material)
        .map_err(|error| lowering_error(format!("encode artifact fingerprint: {error}")))?;
    Ok(hex(blake3::hash(&bytes).as_bytes()))
}

fn ledger_payload(record: &StructuredLoweredArtifactRecord) -> Result<Vec<u8>> {
    let payload = serde_json::to_vec(&json!({
        "mode": "structured_lowering",
        "artifact_id": record.artifact_id,
        "kind": record.kind.as_str(),
        "domain": record.domain,
        "producer": record.producer,
        "source_snapshot_seq": record.source_snapshot_seq,
        "written_at_seq": record.written_at_seq,
        "payload_blake3": record.payload_blake3,
    }))
    .map_err(|error| lowering_error(format!("encode lowering ledger payload: {error}")))?;
    RedactionPolicy::check_payload(&payload)?;
    Ok(payload)
}

fn kind_range(kind: StructuredLoweringKind) -> KeyRange {
    prefix_range(&prefixed(KIND_PREFIX, kind.as_str().as_bytes()))
}

fn domain_range(domain: &str) -> KeyRange {
    prefix_range(&prefixed(DOMAIN_PREFIX, domain.as_bytes()))
}

fn source_range(source: CxId) -> KeyRange {
    prefix_range(&prefixed(SOURCE_PREFIX, source.as_bytes()))
}

fn index_key(prefix: &[u8], segment: &[u8], artifact_id: &str) -> Vec<u8> {
    let mut key = prefixed(prefix, segment);
    key.push(0);
    key.extend_from_slice(artifact_id.as_bytes());
    key
}

fn prefixed(prefix: &[u8], segment: &[u8]) -> Vec<u8> {
    let mut key = Vec::with_capacity(prefix.len() + segment.len());
    key.extend_from_slice(prefix);
    key.extend_from_slice(segment);
    key
}

fn validate_payload(value: &Value) -> Result<()> {
    match value {
        Value::Object(map) if !map.is_empty() => Ok(()),
        _ => Err(lowering_error(
            "structured lowering payload must be a non-empty object",
        )),
    }
}

fn validate_artifact_id(value: &str) -> Result<()> {
    validate_hash("artifact_id", value)
}

fn validate_hash(field: &str, value: &str) -> Result<()> {
    if value.len() == 64 && value.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(lowering_error(format!(
            "structured lowering {field} must be a 64-char hex BLAKE3 digest"
        )))
    }
}

fn validate_token(field: &str, value: &str) -> Result<()> {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_TOKEN_BYTES {
        return Err(lowering_error(format!(
            "structured lowering {field} must be 1..={MAX_TOKEN_BYTES} bytes"
        )));
    }
    if bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
    {
        Ok(())
    } else {
        Err(lowering_error(format!(
            "structured lowering {field} must be stable ASCII"
        )))
    }
}

fn lowering_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_STRUCTURED_LOWERING_INVALID,
        message: message.into(),
        remediation: "lower structured intelligence through a deterministic, fingerprinted artifact",
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
