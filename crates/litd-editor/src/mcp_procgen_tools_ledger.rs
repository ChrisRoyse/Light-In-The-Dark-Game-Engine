//! Append-only audit ledger for the procedural-geometry MCP tool.
//!
//! Each `generate_procedural_mesh` call appends a record and the file is read
//! straight back and re-hashed, so the returned `sha256` is proof of what
//! actually landed on disk (FSV, #800). The ledger holds only tool-call
//! provenance pointing at content-addressed blobs — no structured game data —
//! so it stays within the Calyx side-store doctrine (#1348).

use std::fs;
use std::path::Path;

use litd_engine::EngineError;
use litd_hash::sha256_hex;
use serde::{Deserialize, Serialize};

pub const PROCGEN_LEDGER_SCHEMA: &str = "litd.procgen_mcp_ledger.v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcGenToolRecord {
    pub request_id: String,
    pub requested_by: String,
    pub tool_name: String,
    pub operation_id: String,
    pub mesh_id: String,
    pub request_kind: String,
    pub content_hash: String,
    pub vertex_count: usize,
    pub index_count: usize,
    pub triangle_count: usize,
    pub manifest_path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcGenLedger {
    pub schema: String,
    pub records: Vec<ProcGenToolRecord>,
}

impl Default for ProcGenLedger {
    fn default() -> Self {
        Self {
            schema: PROCGEN_LEDGER_SCHEMA.to_string(),
            records: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcGenLedgerReadback {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
    pub record_count: usize,
    pub last_content_hash: Option<String>,
}

/// Append `record`, write the ledger, then read it back and re-hash it.
pub fn append_procgen_ledger(
    path: &Path,
    record: ProcGenToolRecord,
) -> Result<ProcGenLedgerReadback, EngineError> {
    let mut ledger = load_or_create(path)?;
    ledger.records.push(record);
    let bytes = serde_json::to_vec_pretty(&ledger)
        .map_err(|error| persistence("ledger.encode", error.to_string()))?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .map_err(|error| persistence("ledger.mkdir", error.to_string()))?;
    }
    fs::write(path, &bytes).map_err(|error| persistence("ledger.write", error.to_string()))?;
    read_procgen_ledger(path)
}

/// Read a ledger back off disk and re-verify its digest.
pub fn read_procgen_ledger(path: &Path) -> Result<ProcGenLedgerReadback, EngineError> {
    let bytes = fs::read(path).map_err(|error| persistence("ledger.read", error.to_string()))?;
    let ledger: ProcGenLedger = serde_json::from_slice(&bytes)
        .map_err(|error| persistence("ledger.decode", error.to_string()))?;
    if ledger.schema != PROCGEN_LEDGER_SCHEMA {
        return Err(EngineError::ProcGenReadbackMismatch {
            field: "ledger.schema".to_string(),
            expected: PROCGEN_LEDGER_SCHEMA.to_string(),
            actual: ledger.schema,
        });
    }
    Ok(ProcGenLedgerReadback {
        path: path.display().to_string(),
        sha256: sha256_hex(&bytes),
        bytes: bytes.len() as u64,
        record_count: ledger.records.len(),
        last_content_hash: ledger
            .records
            .last()
            .map(|record| record.content_hash.clone()),
    })
}

fn load_or_create(path: &Path) -> Result<ProcGenLedger, EngineError> {
    if !path.exists() {
        return Ok(ProcGenLedger::default());
    }
    let bytes = fs::read(path).map_err(|error| persistence("ledger.read", error.to_string()))?;
    let ledger: ProcGenLedger = serde_json::from_slice(&bytes)
        .map_err(|error| persistence("ledger.decode", error.to_string()))?;
    if ledger.schema != PROCGEN_LEDGER_SCHEMA {
        return Err(EngineError::ProcGenReadbackMismatch {
            field: "ledger.schema".to_string(),
            expected: PROCGEN_LEDGER_SCHEMA.to_string(),
            actual: ledger.schema,
        });
    }
    Ok(ledger)
}

fn persistence(op: &str, reason: String) -> EngineError {
    EngineError::ProcGenPersistenceFailed {
        op: op.to_string(),
        reason,
    }
}
