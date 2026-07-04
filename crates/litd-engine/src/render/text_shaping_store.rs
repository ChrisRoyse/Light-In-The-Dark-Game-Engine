use std::path::{Path, PathBuf};

use litd_hash::sha256_hex;

use super::{ShapedTextRun, verify_shaped_text_run_integrity};
use crate::{
    EngineError,
    calyx_json_store::{CalyxJsonStoreSpec, read_calyx_json_bytes, write_calyx_json_bytes},
};

const SHAPED_TEXT_VAULT_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FCF";
const SHAPED_TEXT_VAULT_PURPOSE: &[u8] = b"litd-engine-shaped-text-issue1363";
const SHAPED_TEXT_COLLECTION: &str = "litd_engine_shaped_text";
const SHAPED_TEXT_ROW: &[u8] = b"text/shaped_run/latest";
const SHAPED_TEXT_COLUMN: &[u8] = b"run_json";

#[derive(Debug, Clone)]
pub struct ShapedTextRunJsonReadback {
    pub path: PathBuf,
    pub bytes: usize,
    pub sha256: String,
    pub fnv1a64: String,
    pub run: ShapedTextRun,
}

pub fn write_shaped_text_run_json(
    path: impl AsRef<Path>,
    run: &ShapedTextRun,
) -> Result<ShapedTextRunJsonReadback, EngineError> {
    verify_shaped_text_run_integrity(run)?;
    let path = path.as_ref();
    validate_path(path)?;
    let bytes = serde_json::to_vec_pretty(run)
        .map_err(|error| persistence_failed("serialize_shaped_text_json", error.to_string()))?;
    let stored = write_calyx_json_bytes(&shaped_text_spec(path), &bytes)
        .map_err(|error| persistence_failed("write_shaped_text_json", error))?;
    if stored.bytes != bytes {
        return Err(persistence_failed(
            "verify_shaped_text_json",
            "Aster shaped text bytes did not match serialized JSON",
        ));
    }
    let readback = load_shaped_text_run_json(path)?;
    if readback.run != *run {
        return Err(EngineError::TextShapingReadbackMismatch {
            field: "shaped_text_json".to_string(),
            expected: run.fnv1a64.clone(),
            actual: readback.fnv1a64,
        });
    }
    Ok(readback)
}

pub fn load_shaped_text_run_json(
    path: impl AsRef<Path>,
) -> Result<ShapedTextRunJsonReadback, EngineError> {
    let path = path.as_ref();
    validate_path(path)?;
    let readback = read_calyx_json_bytes(&shaped_text_spec(path))
        .map_err(|error| persistence_failed("read_shaped_text_json", error))?
        .ok_or_else(|| {
            persistence_failed(
                "read_shaped_text_json",
                format!("missing Calyx Aster shaped text row at {}", path.display()),
            )
        })?;
    let bytes = readback.bytes;
    let run = serde_json::from_slice::<ShapedTextRun>(&bytes).map_err(|error| {
        persistence_failed(
            "deserialize_shaped_text_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    verify_shaped_text_run_integrity(&run)?;
    Ok(ShapedTextRunJsonReadback {
        path: path.to_path_buf(),
        bytes: bytes.len(),
        sha256: sha256_hex(&bytes),
        fnv1a64: run.fnv1a64.clone(),
        run,
    })
}

fn validate_path(path: &Path) -> Result<(), EngineError> {
    if path.as_os_str().is_empty() {
        return Err(persistence_failed(
            "shaped_text_path",
            "path must be non-empty",
        ));
    }
    Ok(())
}

fn persistence_failed(op: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::TextShapingPersistenceFailed {
        op: op.into(),
        reason: reason.into(),
    }
}

fn shaped_text_spec(path: &Path) -> CalyxJsonStoreSpec<'_> {
    CalyxJsonStoreSpec {
        vault_dir: path,
        vault_id: SHAPED_TEXT_VAULT_ID,
        purpose: SHAPED_TEXT_VAULT_PURPOSE,
        collection: SHAPED_TEXT_COLLECTION,
        row_key: SHAPED_TEXT_ROW,
        column: SHAPED_TEXT_COLUMN,
    }
}
