use std::{
    fs,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

use litd_hash::sha256_hex;

use super::{ShapedTextRun, verify_shaped_text_run_integrity};
use crate::EngineError;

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
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            persistence_failed(
                "create_shaped_text_parent",
                format!("{}: {error}", parent.display()),
            )
        })?;
    }
    let bytes = serde_json::to_vec_pretty(run)
        .map_err(|error| persistence_failed("serialize_shaped_text_json", error.to_string()))?;
    write_synced(path, &bytes)?;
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
    let bytes = fs::read(path).map_err(|error| {
        persistence_failed(
            "read_shaped_text_json",
            format!("{}: {error}", path.display()),
        )
    })?;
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

fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), EngineError> {
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)
        .map_err(|error| {
            persistence_failed(
                "open_shaped_text_artifact",
                format!("{}: {error}", path.display()),
            )
        })?;
    file.write_all(bytes).map_err(|error| {
        persistence_failed(
            "write_shaped_text_artifact",
            format!("{}: {error}", path.display()),
        )
    })?;
    file.sync_all().map_err(|error| {
        persistence_failed(
            "sync_shaped_text_artifact",
            format!("{}: {error}", path.display()),
        )
    })?;
    Ok(())
}

fn persistence_failed(op: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::TextShapingPersistenceFailed {
        op: op.into(),
        reason: reason.into(),
    }
}
