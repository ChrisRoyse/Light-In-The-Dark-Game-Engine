use std::{fs, path::Path};

use calyx_aster::{cf::ColumnFamily, plain_column::PlainColumn, vault::AsterVault};
use calyx_core::{SystemClock, VaultId};
use litd_engine::EngineError;
use sha2::{Digest, Sha256};

use super::{ContentTrustLedger, trust_error, validate_content_trust_ledger};

const CONTENT_TRUST_ASTER_COLLECTION: &str = "litd_content_trust";
const CONTENT_TRUST_ASTER_COLUMN: &[u8] = b"content_trust_ledger_json";
const CONTENT_TRUST_ROW_PREFIX: &str = "content_trust/ledger/";
const CONTENT_TRUST_VAULT_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAX";
const CONTENT_TRUST_VAULT_PURPOSE: &[u8] = b"litd-content-trust-issue1208";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentTrustAsterReadback {
    pub bytes: Vec<u8>,
    pub seq: u64,
    pub graph_rows: usize,
    pub cell_key: String,
    pub index_key: String,
    pub sha256: String,
    pub decision_count: usize,
}

pub fn write_content_trust_ledger(
    state_path: &Path,
    aster_dir: &Path,
    ledger: &ContentTrustLedger,
) -> Result<ContentTrustAsterReadback, EngineError> {
    validate_content_trust_ledger(ledger)?;
    let bytes = serialize_ledger(ledger)?;
    write_state_file(state_path, &bytes)?;
    let readback = write_aster_ledger(aster_dir, ledger, &bytes)?;
    if readback.bytes != bytes {
        return invalid_store(
            "aster.readback",
            "Aster content-trust bytes did not match serialized ledger",
        );
    }
    verify_state_file(state_path, &bytes)?;
    Ok(readback)
}

pub fn read_content_trust_ledger(
    aster_dir: &Path,
    ledger_id: &str,
) -> Result<Option<ContentTrustAsterReadback>, EngineError> {
    validate_ledger_id(ledger_id)?;
    let vault = open_aster(aster_dir)?;
    let column = PlainColumn::new(&vault, CONTENT_TRUST_ASTER_COLLECTION)
        .map_err(|error| store_error("aster.column", error))?;
    let seq = vault.latest_seq();
    let row = ledger_row(ledger_id);
    let Some(bytes) = column
        .get(seq, &row, CONTENT_TRUST_ASTER_COLUMN)
        .map_err(|error| store_error("aster.get", error))?
    else {
        return Ok(None);
    };
    let ledger = parse_content_trust_ledger(&bytes)?;
    let raw = vault
        .scan_cf_at(seq, ColumnFamily::Graph)
        .map_err(|error| store_error("aster.graph_scan", error))?;
    Ok(Some(ContentTrustAsterReadback {
        sha256: sha256_hex(&bytes),
        bytes,
        seq,
        graph_rows: raw.len(),
        cell_key: "loaded".to_string(),
        index_key: "loaded".to_string(),
        decision_count: ledger.decision_count,
    }))
}

pub fn parse_content_trust_ledger(bytes: &[u8]) -> Result<ContentTrustLedger, EngineError> {
    let ledger = serde_json::from_slice::<ContentTrustLedger>(bytes).map_err(|error| {
        EngineError::SerializationFailed {
            format: "json",
            reason: format!("parse content-trust ledger: {error}"),
        }
    })?;
    validate_content_trust_ledger(&ledger)?;
    Ok(ledger)
}

fn write_aster_ledger(
    dir: &Path,
    ledger: &ContentTrustLedger,
    bytes: &[u8],
) -> Result<ContentTrustAsterReadback, EngineError> {
    let vault = open_aster(dir)?;
    let column = PlainColumn::new(&vault, CONTENT_TRUST_ASTER_COLLECTION)
        .map_err(|error| store_error("aster.column", error))?;
    let row = ledger_row(&ledger.ledger_id);
    let commit = column
        .put(&row, CONTENT_TRUST_ASTER_COLUMN, bytes)
        .map_err(|error| store_error("aster.put", error))?;
    let value = column
        .get(commit.seq, &row, CONTENT_TRUST_ASTER_COLUMN)
        .map_err(|error| store_error("aster.get", error))?
        .ok_or_else(|| store_error("aster.get", "ledger missing immediately after put"))?;
    if value != bytes {
        return invalid_store(
            "aster.readback",
            "ledger bytes differed immediately after put",
        );
    }
    let raw = vault
        .scan_cf_at(commit.seq, ColumnFamily::Graph)
        .map_err(|error| store_error("aster.graph_scan", error))?;
    let cell_ok = raw
        .iter()
        .any(|(key, value)| key == &commit.cell_key && value.as_slice() == bytes);
    let index_ok = raw
        .iter()
        .any(|(key, value)| key == &commit.index_key && value.as_slice() == bytes);
    if !cell_ok || !index_ok {
        return invalid_store(
            "aster.graph_cf",
            "Aster Graph CF did not contain both content-trust ledger rows",
        );
    }
    Ok(ContentTrustAsterReadback {
        bytes: value,
        seq: commit.seq,
        graph_rows: raw.len(),
        cell_key: hex_preview(&commit.cell_key),
        index_key: hex_preview(&commit.index_key),
        sha256: sha256_hex(bytes),
        decision_count: ledger.decision_count,
    })
}

fn serialize_ledger(ledger: &ContentTrustLedger) -> Result<Vec<u8>, EngineError> {
    serde_json::to_vec_pretty(ledger).map_err(|error| EngineError::SerializationFailed {
        format: "json",
        reason: format!("serialize content-trust ledger: {error}"),
    })
}

fn write_state_file(path: &Path, bytes: &[u8]) -> Result<(), EngineError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            store_error(
                "state.mkdir",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, bytes).map_err(|error| {
        store_error(
            "state.write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            store_error(
                "state.replace",
                format!("remove {}: {error}", path.display()),
            )
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        store_error(
            "state.rename",
            format!(
                "rename {} -> {}: {error}",
                tmp_path.display(),
                path.display()
            ),
        )
    })
}

fn verify_state_file(path: &Path, expected: &[u8]) -> Result<(), EngineError> {
    let bytes = fs::read(path).map_err(|error| {
        store_error(
            "state.readback",
            format!("read {}: {error}", path.display()),
        )
    })?;
    if bytes != expected {
        return invalid_store(
            "state.readback",
            format!("{} does not match content-trust ledger", path.display()),
        );
    }
    Ok(())
}

fn open_aster(dir: &Path) -> Result<AsterVault<SystemClock>, EngineError> {
    let vault_id = CONTENT_TRUST_VAULT_ID
        .parse::<VaultId>()
        .map_err(|error| store_error("aster.vault_id", error))?;
    AsterVault::open(
        dir,
        vault_id,
        CONTENT_TRUST_VAULT_PURPOSE.to_vec(),
        Default::default(),
    )
    .map_err(|error| store_error("aster.open", error))
}

fn ledger_row(ledger_id: &str) -> Vec<u8> {
    format!("{CONTENT_TRUST_ROW_PREFIX}{ledger_id}").into_bytes()
}

fn validate_ledger_id(ledger_id: &str) -> Result<(), EngineError> {
    if ledger_id.trim().is_empty() || ledger_id.contains(['\n', '\r', '\t']) {
        return invalid_store("row", "ledger id must be non-empty and single-line");
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn invalid_store<T>(field: impl Into<String>, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(store_error(field, reason.into()))
}

fn store_error(field: impl Into<String>, reason: impl ToString) -> EngineError {
    trust_error(format!("store.{}", field.into()), reason.to_string())
}

fn hex_preview(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(18)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("")
}
