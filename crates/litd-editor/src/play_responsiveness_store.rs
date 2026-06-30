use std::{fs, path::Path};

use calyx_aster::{cf::ColumnFamily, plain_column::PlainColumn, vault::AsterVault};
use calyx_core::{SystemClock, VaultId};
use litd_engine::EngineError;
use sha2::{Digest, Sha256};

use super::{PlayResponsivenessLedger, validate_play_responsiveness_ledger};

const PLAY_RESPONSIVENESS_ASTER_COLLECTION: &str = "litd_play_responsiveness";
const PLAY_RESPONSIVENESS_LEDGER_COLUMN: &[u8] = b"play_responsiveness_ledger_json";
const PLAY_RESPONSIVENESS_ROW_PREFIX: &str = "play/responsiveness/ledger/";
const PLAY_RESPONSIVENESS_VAULT_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FB6";
const PLAY_RESPONSIVENESS_VAULT_PURPOSE: &[u8] = b"litd-play-responsiveness-issue1183";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayResponsivenessAsterReadback {
    pub bytes: Vec<u8>,
    pub seq: u64,
    pub graph_rows: usize,
    pub cell_key: String,
    pub index_key: String,
    pub sha256: String,
    pub run_count: usize,
    pub input_count: usize,
    pub over_100ms_count: usize,
    pub frame_spike_count: usize,
    pub overlay_non_perturbing: bool,
}

pub fn write_play_responsiveness_ledger(
    state_path: &Path,
    aster_dir: &Path,
    ledger: &PlayResponsivenessLedger,
) -> Result<PlayResponsivenessAsterReadback, EngineError> {
    validate_play_responsiveness_ledger(ledger)?;
    let bytes = serialize_ledger(ledger)?;
    write_state_file(state_path, &bytes)?;
    let readback = write_aster_ledger(aster_dir, ledger, &bytes)?;
    if readback.bytes != bytes {
        return invalid_store(
            "aster.readback",
            "Aster play-responsiveness bytes did not match serialized ledger",
        );
    }
    verify_state_file(state_path, &bytes)?;
    Ok(readback)
}

pub fn read_play_responsiveness_ledger(
    aster_dir: &Path,
    ledger_id: &str,
) -> Result<Option<PlayResponsivenessAsterReadback>, EngineError> {
    validate_ledger_id(ledger_id)?;
    let vault = open_aster(aster_dir)?;
    let column = PlainColumn::new(&vault, PLAY_RESPONSIVENESS_ASTER_COLLECTION)
        .map_err(|error| store_error("aster.column", error))?;
    let seq = vault.latest_seq();
    let row = ledger_row(ledger_id);
    let Some(bytes) = column
        .get(seq, &row, PLAY_RESPONSIVENESS_LEDGER_COLUMN)
        .map_err(|error| store_error("aster.get", error))?
    else {
        return Ok(None);
    };
    let ledger = parse_play_responsiveness_ledger(&bytes)?;
    let raw = vault
        .scan_cf_at(seq, ColumnFamily::Graph)
        .map_err(|error| store_error("aster.graph_scan", error))?;
    Ok(Some(readback_from_ledger(bytes, seq, raw.len(), ledger)))
}

pub fn parse_play_responsiveness_ledger(
    bytes: &[u8],
) -> Result<PlayResponsivenessLedger, EngineError> {
    let ledger = serde_json::from_slice::<PlayResponsivenessLedger>(bytes).map_err(|error| {
        EngineError::SerializationFailed {
            format: "json",
            reason: format!("parse play-responsiveness ledger: {error}"),
        }
    })?;
    validate_play_responsiveness_ledger(&ledger)?;
    Ok(ledger)
}

fn write_aster_ledger(
    dir: &Path,
    ledger: &PlayResponsivenessLedger,
    bytes: &[u8],
) -> Result<PlayResponsivenessAsterReadback, EngineError> {
    let vault = open_aster(dir)?;
    let column = PlainColumn::new(&vault, PLAY_RESPONSIVENESS_ASTER_COLLECTION)
        .map_err(|error| store_error("aster.column", error))?;
    let row = ledger_row(&ledger.ledger_id);
    let commit = column
        .put(&row, PLAY_RESPONSIVENESS_LEDGER_COLUMN, bytes)
        .map_err(|error| store_error("aster.put", error))?;
    let value = column
        .get(commit.seq, &row, PLAY_RESPONSIVENESS_LEDGER_COLUMN)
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
            "Aster Graph CF did not contain both play-responsiveness ledger rows",
        );
    }
    let mut readback = readback_from_ledger(value, commit.seq, raw.len(), ledger.clone());
    readback.cell_key = hex_preview(&commit.cell_key);
    readback.index_key = hex_preview(&commit.index_key);
    Ok(readback)
}

fn readback_from_ledger(
    bytes: Vec<u8>,
    seq: u64,
    graph_rows: usize,
    ledger: PlayResponsivenessLedger,
) -> PlayResponsivenessAsterReadback {
    PlayResponsivenessAsterReadback {
        sha256: sha256_hex(&bytes),
        bytes,
        seq,
        graph_rows,
        cell_key: "loaded".to_string(),
        index_key: "loaded".to_string(),
        run_count: ledger.readback.run_count,
        input_count: ledger.readback.input_count,
        over_100ms_count: ledger.readback.over_100ms_count,
        frame_spike_count: ledger.readback.frame_spike_count,
        overlay_non_perturbing: ledger.readback.overlay_non_perturbing,
    }
}

fn serialize_ledger(ledger: &PlayResponsivenessLedger) -> Result<Vec<u8>, EngineError> {
    serde_json::to_vec_pretty(ledger).map_err(|error| EngineError::SerializationFailed {
        format: "json",
        reason: format!("serialize play-responsiveness ledger: {error}"),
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
            format!(
                "{} does not match play-responsiveness ledger",
                path.display()
            ),
        );
    }
    Ok(())
}

fn open_aster(dir: &Path) -> Result<AsterVault<SystemClock>, EngineError> {
    let vault_id = PLAY_RESPONSIVENESS_VAULT_ID
        .parse::<VaultId>()
        .map_err(|error| store_error("aster.vault_id", error))?;
    AsterVault::open(
        dir,
        vault_id,
        PLAY_RESPONSIVENESS_VAULT_PURPOSE.to_vec(),
        Default::default(),
    )
    .map_err(|error| store_error("aster.open", error))
}

fn ledger_row(ledger_id: &str) -> Vec<u8> {
    format!("{PLAY_RESPONSIVENESS_ROW_PREFIX}{ledger_id}").into_bytes()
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
    let field = format!("editor.play_responsiveness.store.{}", field.into());
    let reason = reason.to_string();
    tracing::error!(
        field = %field,
        reason = %reason,
        code = "LITD-PLAY-RESPONSIVENESS-STORE",
        "play-responsiveness store rejected"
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
