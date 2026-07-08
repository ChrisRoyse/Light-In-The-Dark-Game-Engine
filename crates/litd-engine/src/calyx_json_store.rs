use std::path::{Path, PathBuf};

use calyx_aster::{cf::ColumnFamily, plain_column::PlainColumn, vault::AsterVault};
use calyx_core::{SystemClock, VaultId};
use litd_hash::sha256_hex;

use crate::determinism_boundary;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalyxJsonStoreSpec<'a> {
    pub vault_dir: &'a Path,
    pub vault_id: &'a str,
    pub purpose: &'a [u8],
    pub collection: &'a str,
    pub row_key: &'a [u8],
    pub column: &'a [u8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalyxJsonStoreReadback {
    pub vault_dir: PathBuf,
    pub collection: String,
    pub row_key: String,
    pub column: String,
    pub bytes: Vec<u8>,
    pub byte_len: usize,
    pub sha256: String,
    pub seq: u64,
    pub graph_rows: usize,
    pub cell_key: String,
    pub index_key: String,
}

pub fn write_calyx_json_bytes(
    spec: &CalyxJsonStoreSpec<'_>,
    bytes: &[u8],
) -> Result<CalyxJsonStoreReadback, String> {
    determinism_boundary::record_calyx_access("calyx_json_store.write")
        .map_err(|error| error.to_string())?;
    validate_spec(spec)?;
    if bytes.is_empty() {
        return Err("refusing to write an empty Calyx JSON payload".to_string());
    }
    let vault = open_vault(spec)?;
    let column = PlainColumn::new(&vault, spec.collection)
        .map_err(|error| format!("open Aster plain column {}: {error}", spec.collection))?;
    let commit = column
        .put(spec.row_key, spec.column, bytes)
        .map_err(|error| format!("put Aster row: {error}"))?;
    let stored = column
        .get(commit.seq, spec.row_key, spec.column)
        .map_err(|error| format!("read Aster row after put: {error}"))?
        .ok_or_else(|| "Aster row missing immediately after put".to_string())?;
    if stored != bytes {
        return Err("Aster row bytes did not match immediately after put".to_string());
    }
    let graph = vault
        .scan_cf_at(commit.seq, ColumnFamily::Graph)
        .map_err(|error| format!("scan Aster Graph CF after put: {error}"))?;
    for expected_key in [&commit.cell_key, &commit.index_key] {
        if !graph
            .iter()
            .any(|(key, value)| key == expected_key && value == bytes)
        {
            return Err(
                "Aster Graph CF did not contain both row-major and column-major rows".to_string(),
            );
        }
    }
    Ok(readback(
        spec,
        stored,
        commit.seq,
        graph.len(),
        hex_preview(&commit.cell_key),
        hex_preview(&commit.index_key),
    ))
}

pub fn read_calyx_json_bytes(
    spec: &CalyxJsonStoreSpec<'_>,
) -> Result<Option<CalyxJsonStoreReadback>, String> {
    determinism_boundary::record_calyx_access("calyx_json_store.read")
        .map_err(|error| error.to_string())?;
    validate_spec(spec)?;
    if !spec.vault_dir.exists() {
        return Ok(None);
    }
    let vault = open_vault(spec)?;
    let column = PlainColumn::new(&vault, spec.collection)
        .map_err(|error| format!("open Aster plain column {}: {error}", spec.collection))?;
    let seq = vault.latest_seq();
    let Some(bytes) = column
        .get(seq, spec.row_key, spec.column)
        .map_err(|error| format!("read Aster row: {error}"))?
    else {
        return Ok(None);
    };
    let graph = vault
        .scan_cf_at(seq, ColumnFamily::Graph)
        .map_err(|error| format!("scan Aster Graph CF: {error}"))?;
    Ok(Some(readback(
        spec,
        bytes,
        seq,
        graph.len(),
        "loaded".to_string(),
        "loaded".to_string(),
    )))
}

fn validate_spec(spec: &CalyxJsonStoreSpec<'_>) -> Result<(), String> {
    if spec.vault_dir.as_os_str().is_empty() {
        return Err("Aster vault directory must be non-empty".to_string());
    }
    if spec.vault_dir.is_file() {
        return Err(format!(
            "{} is a file; expected a Calyx Aster vault directory",
            spec.vault_dir.display()
        ));
    }
    if spec.vault_id.trim().is_empty()
        || spec.collection.trim().is_empty()
        || spec.row_key.is_empty()
        || spec.column.is_empty()
        || spec.purpose.is_empty()
    {
        return Err(
            "Aster vault id, purpose, collection, row key, and column must be non-empty"
                .to_string(),
        );
    }
    Ok(())
}

fn open_vault(spec: &CalyxJsonStoreSpec<'_>) -> Result<AsterVault<SystemClock>, String> {
    let vault_id = spec
        .vault_id
        .parse::<VaultId>()
        .map_err(|error| format!("parse Aster vault id {}: {error}", spec.vault_id))?;
    AsterVault::open(
        spec.vault_dir,
        vault_id,
        spec.purpose.to_vec(),
        Default::default(),
    )
    .map_err(|error| format!("open Aster vault {}: {error}", spec.vault_dir.display()))
}

fn readback(
    spec: &CalyxJsonStoreSpec<'_>,
    bytes: Vec<u8>,
    seq: u64,
    graph_rows: usize,
    cell_key: String,
    index_key: String,
) -> CalyxJsonStoreReadback {
    CalyxJsonStoreReadback {
        vault_dir: spec.vault_dir.to_path_buf(),
        collection: spec.collection.to_string(),
        row_key: String::from_utf8_lossy(spec.row_key).to_string(),
        column: String::from_utf8_lossy(spec.column).to_string(),
        byte_len: bytes.len(),
        sha256: sha256_hex(&bytes),
        bytes,
        seq,
        graph_rows,
        cell_key,
        index_key,
    }
}

fn hex_preview(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(24)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("")
}
