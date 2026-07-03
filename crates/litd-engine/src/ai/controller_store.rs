use std::{
    fs,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

use litd_hash::sha256_hex;

use crate::{
    EngineError,
    ai::{AiControllerRunReport, verify_ai_controller_run_integrity},
};

#[derive(Debug, Clone)]
pub struct AiControllerRunFileReadback {
    pub path: PathBuf,
    pub bytes: usize,
    pub sha256: String,
    pub fnv1a64: String,
    pub report: AiControllerRunReport,
}

pub fn write_ai_controller_run_json(
    path: impl AsRef<Path>,
    report: &AiControllerRunReport,
) -> Result<AiControllerRunFileReadback, EngineError> {
    verify_ai_controller_run_integrity(report)?;
    let path = path.as_ref();
    validate_path(path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            persistence_failed(
                "create_controller_parent",
                format!("{}: {error}", parent.display()),
            )
        })?;
    }
    let bytes = serde_json::to_vec_pretty(report)
        .map_err(|error| persistence_failed("serialize_controller_json", error.to_string()))?;
    write_synced(path, &bytes)?;
    let readback = load_ai_controller_run_json(path)?;
    if readback.report != *report {
        return Err(EngineError::AiReadbackMismatch {
            field: "ai_controller_run_json".to_string(),
            expected: report.fnv1a64.clone(),
            actual: readback.fnv1a64,
        });
    }
    Ok(readback)
}

pub fn load_ai_controller_run_json(
    path: impl AsRef<Path>,
) -> Result<AiControllerRunFileReadback, EngineError> {
    let path = path.as_ref();
    validate_path(path)?;
    let bytes = fs::read(path).map_err(|error| {
        persistence_failed(
            "read_controller_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    let report = serde_json::from_slice::<AiControllerRunReport>(&bytes).map_err(|error| {
        persistence_failed(
            "deserialize_controller_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    verify_ai_controller_run_integrity(&report)?;
    Ok(AiControllerRunFileReadback {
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
            "controller_path",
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
                "open_controller_json",
                format!("{}: {error}", path.display()),
            )
        })?;
    file.write_all(bytes).map_err(|error| {
        persistence_failed(
            "write_controller_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    file.sync_all().map_err(|error| {
        persistence_failed(
            "sync_controller_json",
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
