use calyx_core::{CalyxError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::entry::{HASH_BYTES, LedgerEntry};
use crate::kind::EntryKind;

pub const AUTHORED_ARTIFACT_PAYLOAD_TAG: &str = "authored_artifacts_v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthoredArtifactRecord {
    pub artifact_id: String,
    pub collection: String,
    pub namespace: u64,
    pub tenant: u64,
    pub object_name: String,
    pub op: String,
    pub present: bool,
    pub payload_hash: Option<String>,
    pub payload_bytes: Option<u64>,
    pub ledger_seq: u64,
    pub ledger_hash: [u8; HASH_BYTES],
}

pub fn authored_artifact_id(
    collection: &str,
    namespace: u64,
    tenant: u64,
    object_name: &str,
) -> [u8; HASH_BYTES] {
    let mut hasher = blake3::Hasher::new();
    frame(&mut hasher, b"calyx:authored-artifact:kv:v1");
    frame(&mut hasher, collection.as_bytes());
    frame(&mut hasher, &namespace.to_be_bytes());
    frame(&mut hasher, &tenant.to_be_bytes());
    frame(&mut hasher, object_name.as_bytes());
    *hasher.finalize().as_bytes()
}

pub fn authored_artifact_subject(
    vault_id: &[u8],
    snapshot_seq: u64,
    artifact_ids: &[[u8; HASH_BYTES]],
) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    frame(&mut hasher, b"calyx:authored-artifacts-batch:v1");
    frame(&mut hasher, vault_id);
    frame(&mut hasher, &snapshot_seq.to_be_bytes());
    for artifact_id in artifact_ids {
        frame(&mut hasher, artifact_id);
    }
    hasher.finalize().as_bytes().to_vec()
}

pub fn find_latest_authored_artifact(
    entries: &[LedgerEntry],
    artifact_id: &[u8],
) -> Result<Option<AuthoredArtifactRecord>> {
    let artifact_id = hex(artifact_id);
    for entry in entries.iter().rev() {
        if entry.kind != EntryKind::Admin {
            continue;
        }
        let Ok(payload) = serde_json::from_slice::<Value>(&entry.payload) else {
            continue;
        };
        if payload.get("type").and_then(Value::as_str) != Some(AUTHORED_ARTIFACT_PAYLOAD_TAG) {
            continue;
        }
        let artifacts = payload
            .get("artifacts")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                CalyxError::ledger_corrupt("authored artifact payload has no artifacts array")
            })?;
        for artifact in artifacts.iter().rev() {
            if artifact.get("artifact_id").and_then(Value::as_str) != Some(&artifact_id) {
                continue;
            }
            return Ok(Some(parse_record(artifact, entry)?));
        }
    }
    Ok(None)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn parse_record(value: &Value, entry: &LedgerEntry) -> Result<AuthoredArtifactRecord> {
    Ok(AuthoredArtifactRecord {
        artifact_id: required_str(value, "artifact_id")?.to_string(),
        collection: required_str(value, "collection")?.to_string(),
        namespace: required_u64(value, "namespace")?,
        tenant: required_u64(value, "tenant")?,
        object_name: required_str(value, "object_name")?.to_string(),
        op: required_str(value, "op")?.to_string(),
        present: value
            .get("present")
            .and_then(Value::as_bool)
            .ok_or_else(|| {
                CalyxError::ledger_corrupt("authored artifact present must be boolean")
            })?,
        payload_hash: optional_str(value, "payload_hash")?,
        payload_bytes: value.get("payload_bytes").and_then(Value::as_u64),
        ledger_seq: entry.seq,
        ledger_hash: entry.entry_hash,
    })
}

fn required_str<'a>(value: &'a Value, field: &'static str) -> Result<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| CalyxError::ledger_corrupt(format!("authored artifact missing {field}")))
}

fn required_u64(value: &Value, field: &'static str) -> Result<u64> {
    value
        .get(field)
        .and_then(Value::as_u64)
        .ok_or_else(|| CalyxError::ledger_corrupt(format!("authored artifact missing {field}")))
}

fn optional_str(value: &Value, field: &'static str) -> Result<Option<String>> {
    match value.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(CalyxError::ledger_corrupt(format!(
            "authored artifact {field} must be string or null"
        ))),
    }
}

fn frame(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
}
