use std::{
    fs,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

use litd_hash::sha256_hex;

use crate::{
    EngineError,
    ai::{PerceptionRunReport, verify_perception_run_integrity},
};

#[derive(Debug, Clone)]
pub struct PerceptionRunFileReadback {
    pub path: PathBuf,
    pub bytes: usize,
    pub sha256: String,
    pub fnv1a64: String,
    pub report: PerceptionRunReport,
}

pub fn write_perception_run_json(
    path: impl AsRef<Path>,
    report: &PerceptionRunReport,
) -> Result<PerceptionRunFileReadback, EngineError> {
    verify_perception_run_integrity(report)?;
    let path = path.as_ref();
    validate_path(path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            persistence_failed(
                "create_perception_parent",
                format!("{}: {error}", parent.display()),
            )
        })?;
    }
    let bytes = serde_json::to_vec_pretty(report)
        .map_err(|error| persistence_failed("serialize_perception_json", error.to_string()))?;
    write_synced(path, &bytes)?;
    let readback = load_perception_run_json(path)?;
    if readback.report != *report {
        return Err(EngineError::AiReadbackMismatch {
            field: "perception_run_json".to_string(),
            expected: report.fnv1a64.clone(),
            actual: readback.fnv1a64,
        });
    }
    Ok(readback)
}

pub fn load_perception_run_json(
    path: impl AsRef<Path>,
) -> Result<PerceptionRunFileReadback, EngineError> {
    let path = path.as_ref();
    validate_path(path)?;
    let bytes = fs::read(path).map_err(|error| {
        persistence_failed(
            "read_perception_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    let report = serde_json::from_slice::<PerceptionRunReport>(&bytes).map_err(|error| {
        persistence_failed(
            "deserialize_perception_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    verify_perception_run_integrity(&report)?;
    Ok(PerceptionRunFileReadback {
        path: path.to_path_buf(),
        bytes: bytes.len(),
        sha256: sha256_hex(&bytes),
        fnv1a64: report.fnv1a64.clone(),
        report,
    })
}

fn validate_path(path: &Path) -> Result<(), EngineError> {
    if path.as_os_str().is_empty() {
        return Err(persistence_failed(
            "perception_path",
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
                "open_perception_json",
                format!("{}: {error}", path.display()),
            )
        })?;
    file.write_all(bytes).map_err(|error| {
        persistence_failed(
            "write_perception_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    file.sync_all().map_err(|error| {
        persistence_failed(
            "sync_perception_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    Ok(())
}

fn persistence_failed(op: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::AiPersistenceFailed {
        op: op.into(),
        reason: reason.into(),
    }
}
