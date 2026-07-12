//! Aster-vault persistence for a [`PerceptionGauntletReport`] with round-trip
//! readback. The source of truth for FSV (#1624) is the bytes written here, read
//! back and re-verified — never the in-memory return value.

use std::path::{Path, PathBuf};

use litd_hash::sha256_hex;

use crate::{
    EngineError,
    ai::{PerceptionGauntletReport, verify_gauntlet_integrity},
    calyx_json_store::{CalyxJsonStoreSpec, read_calyx_json_bytes, write_calyx_json_bytes},
};

const PERCEPT_GAUNTLET_VAULT_ID: &str = "01JZ8P7QK3RF5NTWABCDEF2637";
const PERCEPT_GAUNTLET_VAULT_PURPOSE: &[u8] = b"litd-ai-percept-gauntlet-issue1624";
const PERCEPT_GAUNTLET_COLLECTION: &str = "litd_ai_percept_gauntlet";
const PERCEPT_GAUNTLET_ROW: &[u8] = b"ai/percept/gauntlet/latest";
const PERCEPT_GAUNTLET_COLUMN: &[u8] = b"percept_gauntlet_json";

#[derive(Debug, Clone)]
pub struct PerceptGauntletFileReadback {
    pub path: PathBuf,
    pub bytes: usize,
    pub sha256: String,
    pub fnv1a64: String,
    pub report: PerceptionGauntletReport,
}

pub fn write_percept_gauntlet_json(
    path: impl AsRef<Path>,
    report: &PerceptionGauntletReport,
) -> Result<PerceptGauntletFileReadback, EngineError> {
    verify_gauntlet_integrity(report)?;
    let path = path.as_ref();
    validate_path(path)?;
    let bytes = serde_json::to_vec_pretty(report)
        .map_err(|error| persistence_failed("serialize_percept_aster", error.to_string()))?;
    write_calyx_json_bytes(&gauntlet_spec(path), &bytes)
        .map_err(|error| persistence_failed("write_percept_aster", error))?;
    let readback = load_percept_gauntlet_json(path)?;
    if readback.report != *report {
        return Err(EngineError::AiReadbackMismatch {
            field: "percept_gauntlet_aster".to_string(),
            expected: report.fnv1a64.clone(),
            actual: readback.fnv1a64,
        });
    }
    Ok(readback)
}

pub fn load_percept_gauntlet_json(
    path: impl AsRef<Path>,
) -> Result<PerceptGauntletFileReadback, EngineError> {
    let path = path.as_ref();
    validate_path(path)?;
    let readback = read_calyx_json_bytes(&gauntlet_spec(path))
        .map_err(|error| persistence_failed("read_percept_aster", error))?
        .ok_or_else(|| {
            persistence_failed(
                "read_percept_aster",
                format!("{} has no percept gauntlet row", path.display()),
            )
        })?;
    let bytes = readback.bytes;
    let report = serde_json::from_slice::<PerceptionGauntletReport>(&bytes).map_err(|error| {
        persistence_failed(
            "deserialize_percept_aster",
            format!("{}: {error}", path.display()),
        )
    })?;
    verify_gauntlet_integrity(&report)?;
    Ok(PerceptGauntletFileReadback {
        path: path.to_path_buf(),
        bytes: bytes.len(),
        sha256: sha256_hex(&bytes),
        fnv1a64: report.fnv1a64.clone(),
        report,
    })
}

fn validate_path(path: &Path) -> Result<(), EngineError> {
    if path.as_os_str().is_empty() {
        return Err(persistence_failed("percept_path", "path must be non-empty"));
    }
    if path.is_file() {
        return Err(persistence_failed(
            "percept_path",
            format!(
                "{} is a file; expected Aster vault directory",
                path.display()
            ),
        ));
    }
    Ok(())
}

fn gauntlet_spec(path: &Path) -> CalyxJsonStoreSpec<'_> {
    CalyxJsonStoreSpec {
        vault_dir: path,
        vault_id: PERCEPT_GAUNTLET_VAULT_ID,
        purpose: PERCEPT_GAUNTLET_VAULT_PURPOSE,
        collection: PERCEPT_GAUNTLET_COLLECTION,
        row_key: PERCEPT_GAUNTLET_ROW,
        column: PERCEPT_GAUNTLET_COLUMN,
    }
}

fn persistence_failed(op: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::AiPersistenceFailed {
        op: op.into(),
        reason: reason.into(),
    }
}
