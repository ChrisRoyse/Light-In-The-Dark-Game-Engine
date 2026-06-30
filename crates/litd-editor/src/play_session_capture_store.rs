use std::{fs, path::Path};

use calyx_aster::{cf::ColumnFamily, plain_column::PlainColumn, vault::AsterVault};
use calyx_core::{SystemClock, VaultId};
use litd_engine::EngineError;
use sha2::{Digest, Sha256};

use super::{PlaySessionCaptureLedger, validate_play_session_capture_ledger};

const SESSION_CAPTURE_ASTER_COLLECTION: &str = "litd_session_capture";
const SESSION_CAPTURE_LEDGER_COLUMN: &[u8] = b"session_capture_ledger_json";
const SESSION_CAPTURE_ROW_PREFIX: &str = "play_session/capture/ledger/";
const SESSION_CAPTURE_VAULT_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FB4";
const SESSION_CAPTURE_VAULT_PURPOSE: &[u8] = b"litd-session-capture-issue1186";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaySessionCaptureAsterReadback {
    pub bytes: Vec<u8>,
    pub seq: u64,
    pub graph_rows: usize,
    pub cell_key: String,
    pub index_key: String,
    pub sha256: String,
    pub session_id: String,
    pub active_variant_id: String,
    pub full_replay_final_hash: u64,
    pub restart_final_hash: u64,
    pub restart_matches_full_replay: bool,
    pub a_b_isolated: bool,
}

pub fn write_play_session_capture_ledger(
    state_path: &Path,
    aster_dir: &Path,
    ledger: &PlaySessionCaptureLedger,
) -> Result<PlaySessionCaptureAsterReadback, EngineError> {
    validate_play_session_capture_ledger(ledger)?;
    let bytes = serialize_ledger(ledger)?;
    write_state_file(state_path, &bytes)?;
    let readback = write_aster_ledger(aster_dir, ledger, &bytes)?;
    if readback.bytes != bytes {
        return invalid_store(
            "aster.readback",
            "Aster session-capture bytes did not match serialized ledger",
        );
    }
    verify_state_file(state_path, &bytes)?;
    Ok(readback)
}

pub fn read_play_session_capture_ledger(
    aster_dir: &Path,
    ledger_id: &str,
) -> Result<Option<PlaySessionCaptureAsterReadback>, EngineError> {
    validate_ledger_id(ledger_id)?;
    let vault = open_aster(aster_dir)?;
    let column = PlainColumn::new(&vault, SESSION_CAPTURE_ASTER_COLLECTION)
        .map_err(|error| store_error("aster.column", error))?;
    let seq = vault.latest_seq();
    let row = ledger_row(ledger_id);
    let Some(bytes) = column
        .get(seq, &row, SESSION_CAPTURE_LEDGER_COLUMN)
        .map_err(|error| store_error("aster.get", error))?
    else {
        return Ok(None);
    };
    let ledger = parse_play_session_capture_ledger(&bytes)?;
    let raw = vault
        .scan_cf_at(seq, ColumnFamily::Graph)
        .map_err(|error| store_error("aster.graph_scan", error))?;
    Ok(Some(PlaySessionCaptureAsterReadback {
        sha256: sha256_hex(&bytes),
        bytes,
        seq,
        graph_rows: raw.len(),
        cell_key: "loaded".to_string(),
        index_key: "loaded".to_string(),
        session_id: ledger.session_id,
        active_variant_id: ledger.active_variant_id,
        full_replay_final_hash: ledger.readback.full_replay_final_hash,
        restart_final_hash: ledger.readback.restart_final_hash,
        restart_matches_full_replay: ledger.readback.restart_matches_full_replay,
        a_b_isolated: ledger.readback.a_b_isolated,
    }))
}

pub fn parse_play_session_capture_ledger(
    bytes: &[u8],
) -> Result<PlaySessionCaptureLedger, EngineError> {
    let ledger = serde_json::from_slice::<PlaySessionCaptureLedger>(bytes).map_err(|error| {
        EngineError::SerializationFailed {
            format: "json",
            reason: format!("parse play-session capture ledger: {error}"),
        }
    })?;
    validate_play_session_capture_ledger(&ledger)?;
    Ok(ledger)
}

fn write_aster_ledger(
    dir: &Path,
    ledger: &PlaySessionCaptureLedger,
    bytes: &[u8],
) -> Result<PlaySessionCaptureAsterReadback, EngineError> {
    let vault = open_aster(dir)?;
    let column = PlainColumn::new(&vault, SESSION_CAPTURE_ASTER_COLLECTION)
        .map_err(|error| store_error("aster.column", error))?;
    let row = ledger_row(&ledger.ledger_id);
    let commit = column
        .put(&row, SESSION_CAPTURE_LEDGER_COLUMN, bytes)
        .map_err(|error| store_error("aster.put", error))?;
    let value = column
        .get(commit.seq, &row, SESSION_CAPTURE_LEDGER_COLUMN)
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
            "Aster Graph CF did not contain both session-capture ledger rows",
        );
    }
    Ok(PlaySessionCaptureAsterReadback {
        bytes: value,
        seq: commit.seq,
        graph_rows: raw.len(),
        cell_key: hex_preview(&commit.cell_key),
        index_key: hex_preview(&commit.index_key),
        sha256: sha256_hex(bytes),
        session_id: ledger.session_id.clone(),
        active_variant_id: ledger.active_variant_id.clone(),
        full_replay_final_hash: ledger.readback.full_replay_final_hash,
        restart_final_hash: ledger.readback.restart_final_hash,
        restart_matches_full_replay: ledger.readback.restart_matches_full_replay,
        a_b_isolated: ledger.readback.a_b_isolated,
    })
}

fn serialize_ledger(ledger: &PlaySessionCaptureLedger) -> Result<Vec<u8>, EngineError> {
    serde_json::to_vec_pretty(ledger).map_err(|error| EngineError::SerializationFailed {
        format: "json",
        reason: format!("serialize play-session capture ledger: {error}"),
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
            format!("{} does not match session-capture ledger", path.display()),
        );
    }
    Ok(())
}

fn open_aster(dir: &Path) -> Result<AsterVault<SystemClock>, EngineError> {
    let vault_id = SESSION_CAPTURE_VAULT_ID
        .parse::<VaultId>()
        .map_err(|error| store_error("aster.vault_id", error))?;
    AsterVault::open(
        dir,
        vault_id,
        SESSION_CAPTURE_VAULT_PURPOSE.to_vec(),
        Default::default(),
    )
    .map_err(|error| store_error("aster.open", error))
}

fn ledger_row(ledger_id: &str) -> Vec<u8> {
    format!("{SESSION_CAPTURE_ROW_PREFIX}{ledger_id}").into_bytes()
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
    let field = format!("editor.session_capture.store.{}", field.into());
    let reason = reason.to_string();
    tracing::error!(
        field = %field,
        reason = %reason,
        code = "LITD-SESSION-CAPTURE-STORE",
        "play-session capture store rejected"
    );
    EngineError::UiRenderInvalidConfig { field, reason }
}

fn hex_preview(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(18)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("")
}
